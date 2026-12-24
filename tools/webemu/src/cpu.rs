//! Cortex-M4 core: a decoded-instruction cache, exceptions, SysTick and
//! sleep.  Time is counted in cycles of 48 MHz, with the Cortex-M4's usual
//! costs, taking the low end where the manual gives a range: 1 for most
//! instructions, 2 for a load or a taken branch, 1+N for N registers, 6 for a
//! divide.  An estimate -- nothing here was timed on the radio.

use crate::decode::{decode16, decode32, Insn, Op, EMPTY};
use crate::periph::{Mem, Periph, NEVER};

pub const FLASH: u32 = 0x0800_0000;
pub const RAM: u32 = 0x2000_0000;
pub const FLASH_LEN: usize = 0x60000;
pub const RAM_LEN: usize = 0x10000;
const SCS: u32 = 0xE000_E000;

const PENDSV: u32 = 14;
const SYSTICK: u32 = 15;

pub struct Cpu {
    pub r: [u32; 16],
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    cache: Vec<Insn>,
    pub mem: Mem,
    pub io: Periph,
    /// Cycles since reset.
    pub now: u64,
    /// Instructions executed since reset.
    pub executed: u64,
    /// The part of them spent asleep, which costs nothing to emulate.
    pub slept: u64,
    /// Makes WFI do nothing, to measure speed with the CPU always busy.
    pub never_sleep: bool,
    stop_at: u64,
    // the other stack pointer; r[13] is the one in use
    other_sp: u32,
    control: u32,
    /// The FPU's registers; `fpca` is CONTROL bit 2, "this context used them".
    pub(crate) s: [u32; 32],
    pub(crate) fpscr: u32,
    pub(crate) fpca: bool,
    primask: bool,
    basepri: u32,
    faultmask: bool,
    handler: u32,       // exception number being served, 0 in thread mode
    stack: Vec<u32>,    // preempted exception numbers
    sleeping: bool,
    scs: Vec<u32>,
    enabled: u64,
    pending: u64,       // external interrupts
    lines_seen: u64,
    system_pending: u32, // bit per system exception number
    systick_at: u64,    // next time the counter reaches zero
    pub fault: Option<String>,
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            r: [0; 16], n: false, z: false, c: false, v: false,
            cache: vec![EMPTY; FLASH_LEN / 2],
            mem: Mem { flash: vec![0xFF; FLASH_LEN], ram: vec![0; RAM_LEN] },
            io: Periph::new(),
            now: 0, executed: 0, slept: 0, never_sleep: false, stop_at: 0, other_sp: 0, control: 0, s: [0; 32], fpscr: 0, fpca: false, primask: false, basepri: 0, faultmask: false,
            handler: 0, stack: Vec::new(), sleeping: false, scs: vec![0; 0x1000 / 4], enabled: 0,
            pending: 0, lines_seen: 0, system_pending: 0, systick_at: NEVER, fault: None,
        }
    }

    /// Load an application image linked at 0x08004000, raw or as the .icf the
    /// radio's updater takes.  Starts at its vector
    /// table, as the bootloader would -- or, given the bootloader, at reset.
    pub fn boot(&mut self, app: &[u8], bootloader: Option<&[u8]>) -> Result<(), String> {
        let decoded;
        let app = if crate::icf::looks_like(app) {
            decoded = crate::icf::decode(app, FLASH + 0x4000, FLASH_LEN - 0x4000)?;
            &decoded[..]
        } else {
            app
        };
        let mut table = FLASH + 0x4000;
        if let Some(image) = bootloader {
            if image.len() > 0x4000 {
                return Err("bootloader is larger than 16K".into());
            }
            self.mem.flash[..image.len()].copy_from_slice(image);
            table = FLASH;
        }
        if app.len() < 8 || app.len() > FLASH_LEN - 0x4000 {
            return Err(format!("application of {} bytes does not fit in flash", app.len()));
        }
        self.mem.flash[0x4000..0x4000 + app.len()].copy_from_slice(app);
        self.scs[0xD08 / 4] = table; // VTOR
        self.r[13] = self.read(table, 4);
        self.r[15] = self.read(table + 4, 4) & !1;
        self.r[14] = 0xFFFF_FFFF;
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn read(&mut self, a: u32, size: u8) -> u32 {
        let off = a.wrapping_sub(RAM) as usize;
        let src = if off < RAM_LEN - 3 {
            &self.mem.ram[off..off + 4]
        } else {
            let off = a.wrapping_sub(FLASH) as usize;
            if off < FLASH_LEN - 3 { &self.mem.flash[off..off + 4] } else { return self.read_slow(a, size) }
        };
        let v = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
        match size { 1 => v & 0xFF, 2 => v & 0xFFFF, _ => v }
    }

    fn read_slow(&mut self, a: u32, size: u8) -> u32 {
        if a < FLASH_LEN as u32 - 3 {
            return self.read(a + FLASH, size); // flash is also at address 0
        }
        let v = if (SCS..SCS + 0x1000).contains(&a) {
            self.scs_read(a & 0xFFC) >> ((a & 3) * 8)
        } else if a == 0xE000_1004 {
            self.now as u32 // DWT CYCCNT
        } else {
            let v = self.io.read(a, size, self.now);
            if self.io.changed {
                self.stop_at = 0;
            }
            return v;
        };
        match size { 1 => v & 0xFF, 2 => v & 0xFFFF, _ => v }
    }

    #[inline(always)]
    pub(crate) fn write(&mut self, a: u32, size: u8, v: u32) {
        let off = a.wrapping_sub(RAM) as usize;
        if off < RAM_LEN - 3 {
            match size {
                1 => self.mem.ram[off] = v as u8,
                2 => self.mem.ram[off..off + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                _ => self.mem.ram[off..off + 4].copy_from_slice(&v.to_le_bytes()),
            }
        } else {
            self.write_slow(a, size, v);
        }
    }

    fn write_slow(&mut self, a: u32, size: u8, v: u32) {
        let off = a.wrapping_sub(FLASH) as usize;
        if off < FLASH_LEN {
            // flash programming: the memory changes, and so may the code
            for k in 0..(size as usize).min(FLASH_LEN - off) {
                self.mem.flash[off + k] = (v >> (8 * k)) as u8;
            }
            for slot in (off / 2).saturating_sub(2)..((off + size as usize + 1) / 2).min(self.cache.len()) {
                self.cache[slot] = EMPTY;
            }
        } else if (SCS..SCS + 0x1000).contains(&a) {
            let shift = (a & 3) * 8;
            let value = if size >= 4 {
                v
            } else {
                let mask = ((1u32 << (size * 8)) - 1) << shift;
                (self.scs[((a & 0xFFC) / 4) as usize] & !mask) | ((v << shift) & mask)
            };
            self.scs_write(a & 0xFFC, value);
        } else {
            self.io.write(a, size, v, &mut self.mem, self.now);
            if self.io.changed {
                self.stop_at = 0;
            }
        }
    }

    fn scs_read(&mut self, o: u32) -> u32 {
        let word = |bits: u64, o: u32| (bits >> (32 * ((o / 4) & 1))) as u32;
        match o {
            0x010 => {
                let v = self.scs[0x010 / 4];
                self.scs[0x010 / 4] = v & !(1 << 16); // COUNTFLAG clears on read
                v
            }
            0x018 => {
                if self.systick_at == NEVER {
                    0
                } else {
                    (self.systick_at.saturating_sub(self.now) % (self.scs[0x014 / 4] as u64 + 1)) as u32
                }
            }
            0x100 | 0x104 | 0x180 | 0x184 => word(self.enabled, o),
            0x200 | 0x204 | 0x280 | 0x284 => word(self.pending, o),
            0xD04 => {
                let mut v = self.handler;
                if self.system_pending & (1 << PENDSV) != 0 { v |= 1 << 28 }
                if self.system_pending & (1 << SYSTICK) != 0 { v |= 1 << 26 }
                v
            }
            0xD00 => 0x410F_C241, // CPUID: Cortex-M4
            _ => self.scs[(o / 4) as usize],
        }
    }

    fn scs_write(&mut self, o: u32, v: u32) {
        let shift = 32 * ((o / 4) & 1);
        match o {
            0x100 | 0x104 => self.enabled |= (v as u64) << shift,
            0x180 | 0x184 => self.enabled &= !((v as u64) << shift),
            0x200 | 0x204 => self.pending |= (v as u64) << shift,
            0x280 | 0x284 => self.pending &= !((v as u64) << shift),
            0x010 | 0x014 | 0x018 => {
                let was = self.scs[0x010 / 4] & 1 != 0;
                if o == 0x018 {
                    self.scs[0x010 / 4] &= !(1 << 16);
                } else {
                    self.scs[(o / 4) as usize] = v;
                }
                let on = self.scs[0x010 / 4] & 1 != 0;
                if !on {
                    self.systick_at = NEVER;
                } else if !was || o != 0x010 {
                    self.systick_at = self.now + self.scs[0x014 / 4] as u64 + 1;
                }
            }
            0xD04 => {
                if v & (1 << 28) != 0 { self.system_pending |= 1 << PENDSV }
                if v & (1 << 27) != 0 { self.system_pending &= !(1 << PENDSV) }
                if v & (1 << 26) != 0 { self.system_pending |= 1 << SYSTICK }
                if v & (1 << 25) != 0 { self.system_pending &= !(1 << SYSTICK) }
            }
            0xD0C => {
                if v >> 16 == 0x05FA && v & 4 != 0 {
                    self.fault = Some("the firmware asked for a system reset".into());
                } else {
                    self.scs[(o / 4) as usize] = v;
                }
            }
            _ => self.scs[(o / 4) as usize] = v,
        }
        self.stop_at = 0;
    }

    // ---- exceptions ----

    fn priority(&self, number: u32) -> u32 {
        let byte = |o: u32| (self.scs[(o / 4) as usize] >> ((o & 3) * 8)) & 0xF0;
        match number {
            0..=3 => 0,
            4..=15 => byte(0xD18 + number - 4),
            _ => byte(0x400 + number - 16),
        }
    }

    /// The most urgent pending exception that is enabled, ignoring masks.
    fn most_urgent(&self) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        let mut consider = |n: u32, p: u32| {
            if best.map_or(true, |(_, q)| p < q) {
                best = Some((n, p));
            }
        };
        let mut system = self.system_pending;
        while system != 0 {
            let n = system.trailing_zeros();
            system &= system - 1;
            consider(n, self.priority(n));
        }
        let mut external = self.pending & self.enabled;
        while external != 0 {
            let n = external.trailing_zeros();
            external &= external - 1;
            consider(16 + n, self.priority(16 + n));
        }
        best
    }

    fn execution_priority(&self) -> u32 {
        let mut p = 0x100;
        for &n in self.stack.iter().chain([self.handler].iter()) {
            if n != 0 {
                p = p.min(self.priority(n));
            }
        }
        if self.basepri != 0 {
            p = p.min(self.basepri);
        }
        if self.primask || self.faultmask {
            p = 0;
        }
        p
    }

    fn xpsr(&self) -> u32 {
        (self.n as u32) << 31 | (self.z as u32) << 30 | (self.c as u32) << 29 | (self.v as u32) << 28 | 1 << 24 | self.handler
    }

    pub(crate) fn set_flags(&mut self, v: u32) {
        self.n = v >> 31 & 1 != 0;
        self.z = v >> 30 & 1 != 0;
        self.c = v >> 29 & 1 != 0;
        self.v = v >> 28 & 1 != 0;
    }

    // Exception frames: r0-r3, r12, lr, pc, xPSR and, for a context that has
    // used the FPU, s0-s15, FPSCR and a spare word.
    fn take_exception(&mut self, number: u32) {
        let from_psp = self.handler == 0 && self.control & 2 != 0;
        let mut sp = self.r[13];
        let padded = sp & 4 != 0;
        if padded {
            sp -= 4;
        }
        let size = if self.fpca { 0x68 } else { 0x20 };
        sp -= size;
        let frame = [self.r[0], self.r[1], self.r[2], self.r[3], self.r[12], self.r[14], self.r[15],
                     self.xpsr() | (padded as u32) << 9];
        for (k, &v) in frame.iter().enumerate() {
            self.write(sp + 4 * k as u32, 4, v);
        }
        if self.fpca {
            for k in 0..16 {
                self.write(sp + 0x20 + 4 * k as u32, 4, self.s[k]);
            }
            self.write(sp + 0x60, 4, self.fpscr);
        }
        self.r[13] = sp;
        self.r[14] = if self.handler != 0 { 0xFFFF_FFF1 } else if from_psp { 0xFFFF_FFFD } else { 0xFFFF_FFF9 };
        if self.fpca {
            self.r[14] &= !0x10;
            self.fpca = false;
        }
        if from_psp {
            std::mem::swap(&mut self.r[13], &mut self.other_sp);
        }
        self.stack.push(self.handler);
        self.handler = number;
        if number >= 16 {
            self.pending &= !(1 << (number - 16));
        } else {
            self.system_pending &= !(1 << number);
        }
        let vector = self.scs[0xD08 / 4] + 4 * number;
        self.r[15] = self.read(vector, 4) & !1;
    }

    fn exception_return(&mut self, code: u32) {
        let finished = self.handler;
        self.handler = self.stack.pop().unwrap_or(0);
        let to_psp = code & 0xF == 0xD;
        if to_psp {
            std::mem::swap(&mut self.r[13], &mut self.other_sp);
        }
        if self.handler == 0 {
            self.control = (self.control & !2) | if to_psp { 2 } else { 0 };
        }
        let mut sp = self.r[13];
        let mut frame = [0u32; 8];
        for (k, v) in frame.iter_mut().enumerate() {
            *v = self.read(sp + 4 * k as u32, 4);
        }
        self.fpca = code & 0x10 == 0;
        if self.fpca {
            for k in 0..16 {
                self.s[k] = self.read(sp + 0x20 + 4 * k as u32, 4);
            }
            self.fpscr = self.read(sp + 0x60, 4);
            sp += 0x68;
        } else {
            sp += 32;
        }
        if frame[7] & (1 << 9) != 0 {
            sp += 4;
        }
        self.r[13] = sp;
        self.r[..4].copy_from_slice(&frame[..4]);
        self.r[12] = frame[4];
        self.r[14] = frame[5];
        self.r[15] = frame[6] & !1;
        self.set_flags(frame[7]);
        // a level-triggered request that is still asserted pends again
        if finished >= 16 && self.io.lines & (1 << (finished - 16)) != 0 {
            self.pending |= 1 << (finished - 16);
        }
        self.stop_at = 0;
    }

    // ---- the run loop ----

    fn events(&mut self) {
        while self.systick_at <= self.now {
            let period = self.scs[0x014 / 4] as u64 + 1;
            self.systick_at += period;
            self.scs[0x010 / 4] |= 1 << 16;
            if self.scs[0x010 / 4] & 2 != 0 {
                self.system_pending |= 1 << SYSTICK;
            }
        }
        if self.io.next_event() <= self.now {
            self.io.advance(self.now, &mut self.mem);
        }
        // rising request lines pend their interrupt
        self.pending |= self.io.lines & !self.lines_seen;
        self.lines_seen = self.io.lines;
        self.io.changed = false;
    }

    /// Run until `end` cycles or a fault.
    pub fn run(&mut self, end: u64) {
        while self.now < end && self.fault.is_none() {
            self.events();
            let next = self.systick_at.min(self.io.next_event()).min(end);
            if let Some((number, priority)) = self.most_urgent() {
                // WFI wakes on a pending interrupt even with PRIMASK set
                self.sleeping = false;
                if priority < self.execution_priority() {
                    self.take_exception(number);
                }
            }
            if self.sleeping {
                let until = next.max(self.now);
                self.slept += until - self.now;
                self.now = until;
                continue;
            }
            self.stop_at = next;
            self.execute();
        }
    }

    #[inline(always)]
    fn passes(&self, cond: u8) -> bool {
        let base = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => return true,
        };
        base != (cond & 1 != 0)
    }

    #[inline(always)]
    fn nz(&mut self, v: u32) {
        self.n = v >> 31 != 0;
        self.z = v == 0;
    }

    #[inline(always)]
    fn adder(&mut self, a: u32, b: u32, carry: bool, s: bool) -> u32 {
        let wide = a as u64 + b as u64 + carry as u64;
        let v = wide as u32;
        if s {
            self.nz(v);
            self.c = wide >> 32 != 0;
            self.v = (!(a ^ b) & (a ^ v)) >> 31 != 0;
        }
        v
    }

    #[inline(always)]
    fn shifted(&self, v: u32, kind: u8, amount: u32) -> (u32, bool) {
        if amount == 0 {
            return (v, self.c);
        }
        match kind {
            0 => if amount < 32 { (v << amount, (v >> (32 - amount)) & 1 != 0) } else { (0, amount == 32 && v & 1 != 0) },
            1 => if amount < 32 { (v >> amount, (v >> (amount - 1)) & 1 != 0) } else { (0, amount == 32 && v >> 31 != 0) },
            2 => if amount < 32 { (((v as i32) >> amount) as u32, (v >> (amount - 1)) & 1 != 0) } else { (((v as i32) >> 31) as u32, v >> 31 != 0) },
            3 => { let o = v.rotate_right(amount % 32); (o, o >> 31 != 0) }
            _ => ((v >> 1) | ((self.c as u32) << 31), v & 1 != 0),
        }
    }

    /// An interworking branch: may be a return from an exception.
    #[inline(always)]
    fn branch(&mut self, target: u32) {
        if target >= 0xFFFF_FF00 && self.handler != 0 {
            self.exception_return(target);
        } else {
            self.jump(target);
        }
    }

    /// A taken branch refills the pipeline.
    #[inline(always)]
    fn jump(&mut self, target: u32) {
        self.r[15] = target & !1;
        self.now += 1;
    }

    fn decode_at(&self, pc: u32, in_it: bool) -> Insn {
        let half = |a: u32| {
            let lo = self.mem.read8(a) as u32;
            lo | (self.mem.read8(a + 1) as u32) << 8
        };
        let h = half(pc);
        if h >> 11 >= 0b11101 { decode32(h, half(pc + 2), pc) } else { decode16(h, pc, in_it) }
    }

    /// Decode into the cache.  An IT block is decoded as a whole, so its
    /// members carry their condition and execution needs no IT state -- which
    /// also makes an interrupt in the middle of a block harmless.
    fn decode(&mut self, pc: u32) -> Insn {
        let i = self.decode_at(pc, false);
        if pc.wrapping_sub(FLASH) >= FLASH_LEN as u32 {
            return i; // code elsewhere (RAM) is decoded every time
        }
        let slot = ((pc - FLASH) / 2) as usize;
        if i.op != Op::It {
            self.cache[slot] = i;
            return i;
        }
        let first = (i.imm >> 4) as u8;
        let mask = i.imm & 0xF;
        let count = 4 - mask.trailing_zeros();
        let mut at = pc + 2;
        for k in 0..count {
            let mut m = self.decode_at(at, true);
            let then = k == 0 || ((mask >> (4 - k)) & 1) == (first & 1) as u32;
            if m.op != Op::B || m.cond == 14 {
                m.cond = if then { first } else { first ^ 1 };
            }
            self.cache[((at - FLASH) / 2) as usize] = m;
            at += m.len as u32;
        }
        let mut n = i;
        n.op = Op::Nop;
        self.cache[slot] = n;
        n
    }

    fn stop(&mut self, pc: u32, what: &str) {
        self.r[15] = pc;
        let opcode = (self.mem.read8(pc) as u32) | (self.mem.read8(pc + 1) as u32) << 8
            | (self.mem.read8(pc + 2) as u32) << 16 | (self.mem.read8(pc + 3) as u32) << 24;
        self.fault = Some(format!("{what} at {pc:08x} (opcode {:04x} {:04x})", opcode & 0xFFFF, opcode >> 16));
        self.stop_at = 0;
    }

    fn execute(&mut self) {
        while self.now < self.stop_at {
            let pc = self.r[15];
            let slot = (pc.wrapping_sub(FLASH) / 2) as usize;
            let mut i = if slot < self.cache.len() { self.cache[slot] } else { EMPTY };
            if i.op == Op::None {
                i = self.decode(pc);
            }
            self.now += 1;
            self.executed += 1;
            let next = pc.wrapping_add(i.len as u32);
            self.r[15] = next;
            if i.cond != 14 && !self.passes(i.cond) {
                continue;
            }
            let (rd, rn, rm) = (i.rd as usize & 15, i.rn as usize & 15, i.rm as usize & 15);
            // register reads of PC see the instruction address + 4
            macro_rules! reg { ($x:expr) => { if $x == 15 { pc + 4 } else { self.r[$x] } } }
            macro_rules! operand {
                () => {
                    if i.has_rm {
                        let v = reg!(rm);
                        self.shifted(v, i.shift, i.amount as u32)
                    } else {
                        (i.imm, match i.carry { 0 => self.c, 1 => false, _ => true })
                    }
                };
            }
            macro_rules! logical {
                ($v:expr, $carry:expr, $store:expr) => {{
                    let v = $v;
                    if i.s { self.nz(v); self.c = $carry; }
                    if $store { if rd == 15 { self.branch(v) } else { self.r[rd] = v } }
                }};
            }
            macro_rules! put { ($v:expr) => {{ let v = $v; if rd == 15 { self.branch(v) } else { self.r[rd] = v } }} }
            match i.op {
                Op::And => { let (b, k) = operand!(); logical!(reg!(rn) & b, k, true) }
                Op::Tst => { let (b, k) = operand!(); logical!(reg!(rn) & b, k, false) }
                Op::Bic => { let (b, k) = operand!(); logical!(reg!(rn) & !b, k, true) }
                Op::Orr => { let (b, k) = operand!(); logical!(reg!(rn) | b, k, true) }
                Op::Orn => { let (b, k) = operand!(); logical!(reg!(rn) | !b, k, true) }
                Op::Eor => { let (b, k) = operand!(); logical!(reg!(rn) ^ b, k, true) }
                Op::Teq => { let (b, k) = operand!(); logical!(reg!(rn) ^ b, k, false) }
                Op::Mov => { let (b, k) = operand!(); logical!(b, k, true) }
                Op::Mvn => { let (b, k) = operand!(); logical!(!b, k, true) }
                Op::Add => { let (b, _) = operand!(); let a = reg!(rn); put!(self.adder(a, b, false, i.s)) }
                Op::Adc => { let (b, _) = operand!(); let a = reg!(rn); let c = self.c; put!(self.adder(a, b, c, i.s)) }
                Op::Sub => { let (b, _) = operand!(); let a = reg!(rn); put!(self.adder(a, !b, true, i.s)) }
                Op::Sbc => { let (b, _) = operand!(); let a = reg!(rn); let c = self.c; put!(self.adder(a, !b, c, i.s)) }
                Op::Rsb => { let (b, _) = operand!(); let a = reg!(rn); put!(self.adder(!a, b, true, i.s)) }
                Op::Cmp => { let (b, _) = operand!(); let a = reg!(rn); self.adder(a, !b, true, true); }
                Op::Cmn => { let (b, _) = operand!(); let a = reg!(rn); self.adder(a, b, false, true); }
                Op::Lsl | Op::Lsr | Op::Asr | Op::Ror => {
                    let kind = match i.op { Op::Lsl => 0, Op::Lsr => 1, Op::Asr => 2, _ => 3 };
                    let (v, k) = self.shifted(self.r[rn], kind, self.r[rm] & 0xFF);
                    logical!(v, k, true)
                }
                Op::Movt => self.r[rd] = (self.r[rd] & 0xFFFF) | (i.imm << 16),
                Op::Ubfx => self.r[rd] = (self.r[rn] >> i.amount) & (u32::MAX >> (32 - i.imm)),
                Op::Sbfx => {
                    let v = (self.r[rn] >> i.amount) & (u32::MAX >> (32 - i.imm));
                    self.r[rd] = (((v << (32 - i.imm)) as i32) >> (32 - i.imm)) as u32;
                }
                Op::Bfi | Op::Bfc => {
                    let lsb = i.amount as u32;
                    let mask = (u32::MAX >> (31 - i.imm)) & (u32::MAX << lsb);
                    let src = if i.op == Op::Bfi { self.r[rn] << lsb } else { 0 };
                    self.r[rd] = (self.r[rd] & !mask) | (src & mask);
                }
                Op::Ssat | Op::Usat => {
                    let v = self.shifted(self.r[rn], i.shift, i.amount as u32).0 as i32 as i64;
                    let (low, high) = if i.op == Op::Ssat { (-(1i64 << i.imm), (1i64 << i.imm) - 1) } else { (0, (1i64 << i.imm) - 1) };
                    self.r[rd] = v.clamp(low, high) as u32;
                }
                Op::Sxth => self.r[rd] = self.r[rm] as u16 as i16 as i32 as u32,
                Op::Sxtb => self.r[rd] = self.r[rm] as u8 as i8 as i32 as u32,
                Op::Uxth => self.r[rd] = self.r[rm] & 0xFFFF,
                Op::Uxtb => self.r[rd] = self.r[rm] & 0xFF,
                Op::Sxtah => self.r[rd] = self.r[rn].wrapping_add(self.r[rm].rotate_right(i.amount as u32) as u16 as i16 as i32 as u32),
                Op::Sxtab => self.r[rd] = self.r[rn].wrapping_add(self.r[rm].rotate_right(i.amount as u32) as u8 as i8 as i32 as u32),
                Op::Uxtah => self.r[rd] = self.r[rn].wrapping_add(self.r[rm].rotate_right(i.amount as u32) & 0xFFFF),
                Op::Uxtab => self.r[rd] = self.r[rn].wrapping_add(self.r[rm].rotate_right(i.amount as u32) & 0xFF),
                Op::Rev => self.r[rd] = self.r[rm].swap_bytes(),
                Op::Rev16 => self.r[rd] = self.r[rm].swap_bytes().rotate_right(16),
                Op::Revsh => self.r[rd] = (self.r[rm] as u16).swap_bytes() as i16 as i32 as u32,
                Op::Clz => self.r[rd] = self.r[rm].leading_zeros(),
                Op::Rbit => self.r[rd] = self.r[rm].reverse_bits(),
                Op::Mul => { let v = self.r[rn].wrapping_mul(self.r[rm]); self.r[rd] = v; if i.s { self.nz(v) } }
                Op::Mla => self.r[rd] = self.r[rn].wrapping_mul(self.r[rm]).wrapping_add(self.r[i.ra as usize]),
                Op::Mls => self.r[rd] = self.r[i.ra as usize].wrapping_sub(self.r[rn].wrapping_mul(self.r[rm])),
                Op::Smulxy | Op::Smlaxy => {
                    let half = |v: u32, top: bool| (if top { v >> 16 } else { v }) as u16 as i16 as i32;
                    let p = half(self.r[rn], i.imm & 2 != 0) * half(self.r[rm], i.imm & 1 != 0);
                    self.r[rd] = if i.op == Op::Smlaxy { p.wrapping_add(self.r[i.ra as usize] as i32) } else { p } as u32;
                }
                Op::Umull | Op::Smull | Op::Umlal | Op::Smlal | Op::Umaal => {
                    let (lo, hi) = (rd, i.ra as usize);
                    let mut p = if matches!(i.op, Op::Smull | Op::Smlal) {
                        (self.r[rn] as i32 as i64 * self.r[rm] as i32 as i64) as u64
                    } else {
                        self.r[rn] as u64 * self.r[rm] as u64
                    };
                    if matches!(i.op, Op::Umlal | Op::Smlal) {
                        p = p.wrapping_add(((self.r[hi] as u64) << 32) | self.r[lo] as u64);
                    }
                    if i.op == Op::Umaal {
                        p = p.wrapping_add(self.r[hi] as u64).wrapping_add(self.r[lo] as u64);
                    }
                    self.r[lo] = p as u32;
                    self.r[hi] = (p >> 32) as u32;
                }
                Op::Udiv => { self.now += 5; self.r[rd] = self.r[rn].checked_div(self.r[rm]).unwrap_or(0) }
                Op::Sdiv => {
                    self.now += 5;
                    let d = self.r[rm] as i32;
                    self.r[rd] = if d == 0 { 0 } else { (self.r[rn] as i32).wrapping_div(d) as u32 };
                }
                Op::LdrLit => {
                    self.now += 1;
                    let v = self.read(i.imm, i.size);
                    let v = self.extend(v, i);
                    put!(v)
                }
                Op::Ldr | Op::Str => {
                    let base = self.r[rn];
                    let off = if i.has_rm { self.r[rm] << i.amount } else { i.imm };
                    let moved = if i.add { base.wrapping_add(off) } else { base.wrapping_sub(off) };
                    let at = if i.index { moved } else { base };
                    if i.op == Op::Str {
                        let v = self.r[rd];
                        if i.wback { self.r[rn] = moved; }
                        self.write(at, i.size, v);
                    } else {
                        self.now += 1;
                        let v = self.read(at, i.size);
                        let v = self.extend(v, i);
                        if i.wback { self.r[rn] = moved; }
                        put!(v)
                    }
                }
                Op::Strex => {
                    let (at, v) = (self.r[rn].wrapping_add(i.imm), self.r[rd]);
                    self.write(at, i.size, v);
                    self.r[i.ra as usize] = 0;
                }
                Op::Ldrd | Op::Strd => {
                    self.now += 2;
                    let base = if rn == 15 { (pc + 4) & !3 } else { self.r[rn] };
                    let moved = if i.add { base.wrapping_add(i.imm) } else { base.wrapping_sub(i.imm) };
                    let at = if i.index { moved } else { base };
                    let second = i.ra as usize;
                    if i.op == Op::Strd {
                        let (a, b) = (self.r[rd], self.r[second]);
                        self.write(at, 4, a);
                        self.write(at + 4, 4, b);
                        if i.wback { self.r[rn] = moved; }
                    } else {
                        let a = self.read(at, 4);
                        let b = self.read(at + 4, 4);
                        if i.wback { self.r[rn] = moved; }
                        self.r[rd] = a;
                        self.r[second] = b;
                    }
                }
                Op::Ldm | Op::Stm => {
                    let n = (i.imm & 0xFFFF).count_ones() * 4;
                    self.now += n as u64 / 4;
                    let base = self.r[rn];
                    let mut at = if i.add { base } else { base.wrapping_sub(n) };
                    let after = if i.add { base.wrapping_add(n) } else { base.wrapping_sub(n) };
                    let mut list = i.imm & 0xFFFF;
                    let mut target = None;
                    if i.wback { self.r[rn] = after; }
                    while list != 0 {
                        let k = list.trailing_zeros() as usize;
                        list &= list - 1;
                        if i.op == Op::Stm {
                            let v = if k == rn { base } else { self.r[k] };
                            self.write(at, 4, v);
                        } else {
                            let v = self.read(at, 4);
                            if k == 15 { target = Some(v) } else { self.r[k] = v }
                        }
                        at = at.wrapping_add(4);
                    }
                    // last, so that an exception return sees the final SP
                    if let Some(t) = target { self.branch(t) }
                }
                Op::Tbb | Op::Tbh => {
                    let base = reg!(rn);
                    let half = if i.op == Op::Tbb {
                        self.read(base.wrapping_add(self.r[rm]), 1)
                    } else {
                        self.read(base.wrapping_add(self.r[rm] * 2), 2)
                    };
                    self.now += 1;
                    self.jump(pc + 4 + half * 2);
                }
                Op::B => self.jump(i.imm),
                Op::Bl => { self.r[14] = next | 1; self.jump(i.imm); }
                Op::Bx => { let t = reg!(rm); self.branch(t) }
                Op::Blx => { let t = self.r[rm]; self.r[14] = next | 1; self.jump(t); }
                Op::Cbz => if self.r[rn] == 0 { self.jump(i.imm) },
                Op::Cbnz => if self.r[rn] != 0 { self.jump(i.imm) },
                Op::Nop => {}
                Op::Wfi => if !self.never_sleep { self.sleeping = true; self.stop_at = 0; },
                Op::Svc => { self.system_pending |= 1 << 11; self.stop_at = 0; }
                Op::Cps => {
                    let disable = i.imm & 0x10 != 0;
                    if i.imm & 2 != 0 { self.primask = disable }
                    if i.imm & 1 != 0 { self.faultmask = disable }
                    self.stop_at = 0;
                }
                Op::Msr => {
                    let v = self.r[rn];
                    let psp_active = self.handler == 0 && self.control & 2 != 0;
                    match i.imm {
                        0..=3 => self.set_flags(v),
                        8 => if psp_active { self.other_sp = v } else { self.r[13] = v },
                        9 => if psp_active { self.r[13] = v } else { self.other_sp = v },
                        16 => self.primask = v & 1 != 0,
                        17 => self.basepri = v & 0xF0,
                        18 => if v & 0xF0 != 0 && (self.basepri == 0 || v & 0xF0 < self.basepri) { self.basepri = v & 0xF0 },
                        19 => self.faultmask = v & 1 != 0,
                        20 => {
                            if self.handler == 0 && (v ^ self.control) & 2 != 0 {
                                std::mem::swap(&mut self.r[13], &mut self.other_sp);
                            }
                            self.control = v & 3;
                            self.fpca = v & 4 != 0;
                        }
                        _ => {}
                    }
                    self.stop_at = 0;
                }
                Op::Mrs => {
                    let psp_active = self.handler == 0 && self.control & 2 != 0;
                    self.r[rd] = match i.imm {
                        0..=3 => self.xpsr() & !(1 << 24),
                        5 => self.handler,
                        8 => if psp_active { self.other_sp } else { self.r[13] },
                        9 => if psp_active { self.r[13] } else { self.other_sp },
                        16 => self.primask as u32,
                        17 | 18 => self.basepri,
                        19 => self.faultmask as u32,
                        20 => self.control | (self.fpca as u32) << 2,
                        _ => 0,
                    };
                }
                Op::Fpu => if !self.fpu(pc, i.imm) { return self.stop(pc, "unsupported FPU instruction") },
                Op::Bkpt => return self.stop(pc, "breakpoint"),
                Op::It | Op::None | Op::Bad => return self.stop(pc, "unsupported instruction"),
            }
        }
    }

    #[inline(always)]
    fn extend(&self, v: u32, i: Insn) -> u32 {
        match (i.signed, i.size) {
            (true, 1) => v as u8 as i8 as i32 as u32,
            (true, 2) => v as u16 as i16 as i32 as u32,
            _ => v,
        }
    }
}
