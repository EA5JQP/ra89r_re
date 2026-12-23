//! The PY32F403's peripherals, as far as the two firmwares need them; ports
//! of the classes in tools/emulator/ra89r_peripherals.cs.  No electrical
//! behaviour.  Time is in CPU cycles, 48 per microsecond.
use std::collections::VecDeque;

use crate::chips::RfBus;
use crate::devices::{Panel, SpiFlash, KEYS};

pub const CYCLES_PER_US: u64 = 48;
pub const NEVER: u64 = u64::MAX;
const PANEL_PERIOD: u64 = 20_000 * CYCLES_PER_US;

/// Flash and RAM, which the DMA also reaches.
pub struct Mem {
    pub flash: Vec<u8>,
    pub ram: Vec<u8>,
}

impl Mem {
    pub fn read8(&self, a: u32) -> u8 {
        let flash = if a >= 0x0800_0000 { a - 0x0800_0000 } else { a } as usize;
        if let Some(&v) = self.ram.get(a.wrapping_sub(0x2000_0000) as usize) {
            v
        } else {
            self.flash.get(flash).copied().unwrap_or(0)
        }
    }
    fn write32(&mut self, a: u32, v: u32) {
        let o = a.wrapping_sub(0x2000_0000) as usize;
        if o + 4 <= self.ram.len() {
            self.ram[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Port {
    regs: [u32; 16],
    external: u32, // levels driven into input pins
    levels: u32,   // what was last forwarded to the chip models
}

impl Port {
    fn output_mask(&self) -> u32 {
        (0..16).filter(|p| (self.regs[0] >> (2 * p)) & 3 == 1).fold(0, |m, p| m | 1 << p)
    }
    fn set_external(&mut self, pin: u32, value: bool) {
        if value { self.external |= 1 << pin } else { self.external &= !(1 << pin) }
    }
}

/// TIM2 / TIM4: up-counter with an update interrupt.
#[derive(Clone, Copy)]
struct Timer {
    regs: [u32; 0x100],
    next: u64, // cycle of the next update, when enabled
}

impl Timer {
    fn period(&self) -> u64 {
        (self.regs[0x28 / 4] as u64 + 1) * (self.regs[0x2C / 4] as u64 + 1)
    }
    fn enabled(&self) -> bool {
        self.regs[0] & 1 != 0
    }
}

#[derive(Default)]
pub struct Uart {
    cr: [u32; 8],
    tc_cleared: bool,
    pub rx: VecDeque<u8>,
}

pub struct Periph {
    /// Registers that just read back what was written, 0x40000000-0x4002FFFF.
    store: Vec<u32>,
    ports: [Port; 5],
    timers: [Timer; 2],
    pub uarts: [Uart; 3],
    /// Everything USART1 sent.
    pub console: Vec<u8>,
    dma: [u32; 0x100],
    dma_lengths: [u32; 7],
    dma_send_at: [u64; 7],
    dma_reads: u32,
    samples: [u32; 6],
    spi1: u32,
    spi1_pending: bool,
    pub flash: SpiFlash,
    pub rf: RfBus,
    pub panel: Panel,
    panel_next: u64,
    /// Interrupt request levels, one bit per NVIC line.
    pub lines: u64,
    /// Set when lines or event times may have changed.
    pub changed: bool,
}

const USART: [u32; 3] = [0x4001_3800, 0x4000_4400, 0x4000_4800];
const TIMER: [(u32, u32); 2] = [(0x4000_0000, 28), (0x4000_0800, 30)]; // base, irq
const DMA: u32 = 0x4002_0000;
const RCC: u32 = 0x4002_1000;

impl Periph {
    pub fn new() -> Self {
        let mut timer = Timer { regs: [0; 0x100], next: NEVER };
        timer.regs[0x2C / 4] = 0xFFFF;
        let mut p = Periph {
            store: vec![0; 0x30000 / 4],
            ports: [Port { external: 0xFFFF, ..Port::default() }; 5],
            timers: [timer; 2],
            uarts: Default::default(),
            console: Vec::new(),
            dma: [0; 0x100],
            dma_lengths: [0; 7],
            dma_send_at: [NEVER; 7],
            dma_reads: 0,
            // ranks: PA2 PA3 PA6 PA7 PB0 (keys, idle high), PB1 (pack sense)
            samples: [0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xC30],
            spi1: 0,
            spi1_pending: false,
            flash: SpiFlash::new(),
            rf: RfBus::new(),
            panel: Panel::new(),
            panel_next: PANEL_PERIOD,
            lines: 0,
            changed: true,
        };
        p.store[((RCC - 0x4000_0000) / 4) as usize] = 1; // CR: HSION
        p.store[((RCC + 0x24 - 0x4000_0000) / 4) as usize] = 1 << 27; // CSR: power-on reset
        p
    }

    fn line(&mut self, irq: u32, level: bool) {
        let old = self.lines;
        if level { self.lines |= 1 << irq } else { self.lines &= !(1 << irq) }
        if old != self.lines {
            self.changed = true;
        }
    }

    fn uart_update(&mut self, n: usize) {
        let u = &self.uarts[n];
        let cr1 = u.cr[3];
        let level = (cr1 & (1 << 5) != 0 && !u.rx.is_empty())
            || cr1 & (1 << 7) != 0
            || (cr1 & (1 << 6) != 0 && !u.tc_cleared);
        self.line(37 + n as u32, level);
    }

    /// A character arriving on a UART.
    pub fn receive(&mut self, n: usize, byte: u8) {
        self.uarts[n].rx.push_back(byte);
        self.uart_update(n);
    }

    fn uart_send(&mut self, n: usize, byte: u8) {
        if n == 0 {
            self.console.push(byte);
        }
        self.uarts[n].tc_cleared = false;
        self.uart_update(n);
    }

    fn dma_scans(&self, n: usize) -> bool {
        let block = (0x08 + 0x14 * n) / 4; // CCR CNDTR CPAR CMAR
        self.dma[block] & 1 != 0 && self.dma[block + 2] == 0x4001_244C
    }

    fn dma_fill(&mut self, n: usize, mem: &mut Mem) {
        let target = self.dma[(0x14 + 0x14 * n) / 4];
        for i in 0..self.dma_lengths[n].min(0x1000) {
            mem.write32(target + 4 * i, self.samples[i as usize % self.samples.len()]);
        }
    }

    fn dma_interrupts(&mut self) {
        for n in 0..7 {
            let done = self.dma[0] & (2 << (4 * n)) != 0;
            self.line(11 + n as u32, done && self.dma[(0x08 + 0x14 * n) / 4] & 2 != 0);
        }
    }

    fn dma_send(&mut self, n: usize, mem: &Mem) {
        let block = (0x08 + 0x14 * n) / 4;
        let target = self.dma[block + 2];
        let Some(u) = USART.iter().position(|&b| b + 4 == target) else { return };
        if self.dma[block] & 1 == 0 {
            return;
        }
        for i in 0..self.dma[block + 1].min(0x10000) {
            let byte = mem.read8(self.dma[block + 3] + i);
            self.uart_send(u, byte);
        }
        self.dma[block + 1] = 0;
        self.dma[0] |= 3 << (4 * n); // GIF, TCIF
        self.dma_interrupts();
    }

    fn dma_write(&mut self, offset: u32, mut value: u32, mem: &mut Mem, now: u64) {
        let index = (offset / 4) as usize;
        if offset == 0x04 {
            // IFCR clears ISR; CGIF clears all four
            for n in 0..7 {
                if value & (1 << (4 * n)) != 0 {
                    value |= 0xF << (4 * n);
                }
            }
            self.dma[0] &= !value;
            self.dma_interrupts();
            return;
        }
        let was = self.dma[index];
        self.dma[index] = value;
        if offset >= 0x08 && (offset - 0x08) % 0x14 == 0 && (offset - 0x08) / 0x14 < 7 {
            let n = ((offset - 0x08) / 0x14) as usize;
            if value & 1 != 0 && was & 1 == 0 {
                // our firmware keeps one round of the scan, the stock eight
                self.dma_lengths[n] = self.dma[(0x0C + 0x14 * n) / 4].max(1);
                if self.dma_scans(n) {
                    self.dma_fill(n, mem);
                } else if value & 0x10 != 0 {
                    // Later, not now: the driver clears the USART's TC flag
                    // after it enables the channel.
                    self.dma_send_at[n] = now + 500 * CYCLES_PER_US;
                    self.changed = true;
                }
            }
            self.dma_interrupts();
        }
    }

    fn sample(&mut self, rank: usize, value: u32, mem: &mut Mem) {
        self.samples[rank] = value;
        for n in 0..7 {
            if self.dma_scans(n) {
                self.dma_fill(n, mem);
            }
        }
    }

    /// Forward the pins of one port that changed to the chips wired to them.
    fn drive(&mut self, port: usize) {
        let p = &self.ports[port];
        let outputs = p.output_mask();
        let levels = (p.regs[5] & outputs) | (0xFFFF & !outputs);
        let changed = levels ^ p.levels;
        self.ports[port].levels = levels;
        let mut left = changed;
        while left != 0 {
            let pin = left.trailing_zeros();
            left &= left - 1;
            let v = levels & (1 << pin) != 0;
            match (port, pin) {
                (0, 8) => self.panel.set_sck(v),
                (0, 9) => self.panel.set_rst(v),
                (0, 10) => self.panel.set_dc(v),
                (0, 11) => self.panel.set_cs(v),
                (0, 12) => {
                    if let Some(sda) = self.rf.set_clock(v) {
                        self.ports[1].set_external(12, sda);
                    }
                }
                (0, 13) => self.panel.red = v,
                (0, 14) => self.panel.green = v,
                (0, 15) => self.flash.set_cs(v),
                (1, 3) => {
                    if let Some(miso) = self.flash.set_clock(v) {
                        self.ports[1].set_external(4, miso);
                    }
                }
                (1, 5) => self.flash.set_mosi(v),
                (1, 8) => self.rf.select(0, v),
                (1, 12) => self.rf.set_data(v),
                (1, 13) => self.rf.select(1, v),
                (1, 15) => self.panel.set_sda(v),
                _ => {}
            }
        }
    }

    fn gpio_read(&self, port: usize, offset: u32) -> u32 {
        let p = &self.ports[port];
        if offset == 0x10 {
            let outputs = p.output_mask();
            (p.regs[5] & outputs) | (p.external & !outputs)
        } else {
            p.regs[(offset / 4) as usize & 15]
        }
    }

    fn gpio_write(&mut self, port: usize, offset: u32, value: u32) {
        let regs = &mut self.ports[port].regs;
        match offset {
            0x18 => regs[5] = (regs[5] & !(value >> 16)) | (value & 0xFFFF), // BSRR: set wins
            0x28 => regs[5] &= !(value & 0xFFFF),                            // BRR
            _ => regs[(offset / 4) as usize & 15] = value,
        }
        if matches!(offset, 0x00 | 0x14 | 0x18 | 0x28) {
            self.drive(port);
        }
    }

    fn timer_read(&self, n: usize, offset: u32, now: u64) -> u32 {
        let t = &self.timers[n];
        if offset == 0x24 && t.enabled() {
            let left = t.next.saturating_sub(now) % t.period().max(1);
            return ((t.period() - left) / (t.regs[0x28 / 4] as u64 + 1)) as u32;
        }
        t.regs[(offset / 4) as usize]
    }

    fn timer_write(&mut self, n: usize, offset: u32, value: u32, now: u64) {
        let t = &mut self.timers[n];
        let was = t.enabled();
        if offset == 0x10 {
            t.regs[0x10 / 4] &= value; // SR: write 0 to clear
        } else {
            t.regs[(offset / 4) as usize] = value;
        }
        if offset == 0x00 && t.enabled() != was {
            t.next = if t.enabled() { now + t.period() } else { NEVER };
        }
        let level = t.regs[0x10 / 4] & t.regs[0x0C / 4] & 1 != 0;
        self.line(TIMER[n].1, level);
        self.changed = true;
    }

    fn word(&self, a: u32) -> usize {
        ((a - 0x4000_0000) / 4) as usize
    }

    /// The whole register holding address `a` (which is word aligned).
    fn read_word(&mut self, a: u32, now: u64) -> u32 {
        if (0x4800_0000..0x4800_1400).contains(&a) {
            let o = a - 0x4800_0000;
            return self.gpio_read((o / 0x400) as usize, o & 0x3FF);
        }
        if !(0x4000_0000..0x4003_0000).contains(&a) {
            return 0;
        }
        if let Some(n) = USART.iter().position(|&b| a >= b && a < b + 0x20) {
            return match a - USART[n] {
                0x00 => {
                    let u = &self.uarts[n];
                    0x80 | (!u.tc_cleared as u32) << 6 | (!u.rx.is_empty() as u32) << 5
                }
                0x04 => {
                    let v = self.uarts[n].rx.pop_front().unwrap_or(0) as u32;
                    self.uart_update(n);
                    v
                }
                o => self.uarts[n].cr[(o / 4) as usize],
            };
        }
        if let Some(n) = TIMER.iter().position(|&(b, _)| a >= b && a < b + 0x400) {
            return self.timer_read(n, a - TIMER[n].0, now);
        }
        if (DMA..DMA + 0x400).contains(&a) {
            let o = a - DMA;
            if o >= 0x0C && (o - 0x0C) % 0x14 == 0 && (o - 0x0C) / 0x14 < 7 {
                let n = ((o - 0x0C) / 0x14) as usize;
                if self.dma_scans(n) {
                    // counts down on each read, so "is the scan running" succeeds
                    self.dma_reads = self.dma_reads.wrapping_add(1);
                    let length = self.dma_lengths[n].max(1);
                    return length - (self.dma_reads % length);
                }
            }
            return self.dma[(o / 4) as usize];
        }
        match a {
            0x4001_3008 => return if self.spi1_pending { 3 } else { 2 }, // SPI1 SR
            0x4001_300C => {
                self.spi1_pending = false;
                return self.spi1;
            }
            _ => {}
        }
        let v = self.store[self.word(a)];
        match a.wrapping_sub(RCC) {
            // every oscillator and PLL is ready as soon as it is switched on
            0x00 => (v & !(1 << 1 | 1 << 17 | 1 << 25)) | ((v & (1 | 1 << 16 | 1 << 24)) << 1),
            0x04 => (v & !0xC) | ((v & 3) << 2), // SWS follows SW
            0x20 | 0x24 => (v & !2) | ((v & 1) << 1),
            _ => v,
        }
    }

    pub fn read(&mut self, a: u32, size: u8, now: u64) -> u32 {
        let v = self.read_word(a & !3, now);
        let mask = if size >= 4 { u32::MAX } else { (1u32 << (size * 8)) - 1 };
        (v >> ((a & 3) * 8)) & mask
    }

    pub fn write(&mut self, a: u32, size: u8, value: u32, mem: &mut Mem, now: u64) {
        let aligned = a & !3;
        let mut v = value;
        if size < 4 {
            let shift = (a & 3) * 8;
            let mask = (1u32 << (size * 8)) - 1;
            // data registers take the byte or halfword as it is
            if !USART.iter().any(|&b| aligned == b + 4) && aligned != 0x4001_300C {
                let old = if (0x4800_0000..0x4800_1400).contains(&a) && matches!(a & 0x3FC, 0x18 | 0x28) {
                    0
                } else {
                    self.read_word(aligned, now)
                };
                v = (old & !(mask << shift)) | ((value & mask) << shift);
            }
        }
        if (0x4800_0000..0x4800_1400).contains(&aligned) {
            let o = aligned - 0x4800_0000;
            return self.gpio_write((o / 0x400) as usize, o & 0x3FF, v);
        }
        if !(0x4000_0000..0x4003_0000).contains(&aligned) {
            return;
        }
        if let Some(n) = USART.iter().position(|&b| aligned >= b && aligned < b + 0x20) {
            match aligned - USART[n] {
                0x00 => {
                    if v & (1 << 6) == 0 {
                        self.uarts[n].tc_cleared = true;
                    }
                    self.uart_update(n);
                }
                0x04 => self.uart_send(n, v as u8),
                o => {
                    self.uarts[n].cr[(o / 4) as usize] = v;
                    self.uart_update(n);
                }
            }
            return;
        }
        if let Some(n) = TIMER.iter().position(|&(b, _)| aligned >= b && aligned < b + 0x400) {
            return self.timer_write(n, aligned - TIMER[n].0, v, now);
        }
        if (DMA..DMA + 0x400).contains(&aligned) {
            return self.dma_write(aligned - DMA, v, mem, now);
        }
        if aligned == 0x4001_300C {
            self.spi1 = self.flash.transfer(v as u8) as u32;
            self.spi1_pending = true;
            return;
        }
        if aligned == 0x4001_2408 {
            v &= !(1 << 2 | 1 << 3); // ADC CR2: calibration bits clear themselves
        }
        let i = self.word(aligned);
        self.store[i] = v;
    }

    pub fn next_event(&self) -> u64 {
        let dma = self.dma_send_at.iter().copied().min().unwrap_or(NEVER);
        self.timers[0].next.min(self.timers[1].next).min(dma).min(self.panel_next)
    }

    pub fn advance(&mut self, now: u64, mem: &mut Mem) {
        for n in 0..2 {
            while self.timers[n].next <= now {
                let period = self.timers[n].period().max(1);
                self.timers[n].next += period;
                self.timers[n].regs[0x10 / 4] |= 1;
                let level = self.timers[n].regs[0x0C / 4] & 1 != 0;
                self.line(TIMER[n].1, level);
            }
        }
        for n in 0..7 {
            if self.dma_send_at[n] <= now {
                self.dma_send_at[n] = NEVER;
                self.dma_send(n, mem);
            }
        }
        while self.panel_next <= now {
            self.panel_next += PANEL_PERIOD;
            if let Some((down, name)) = self.panel.tick() {
                if name == "PTT2" {
                    self.ports[1].set_external(9, !down);
                } else if let Some(&(_, rank, level)) = KEYS.iter().find(|k| k.0 == name) {
                    self.sample(rank, if down { level } else { 0xFFF }, mem);
                }
            }
        }
    }
}
