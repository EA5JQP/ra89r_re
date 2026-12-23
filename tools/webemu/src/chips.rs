//! The two transceivers and one simulated signal for them to hear; a port of
//! tools/emulator/ra89r_rf.cs.  Nothing here is RF: the levels are straight
//! lines fitted to the few figures in docs/.

#[derive(Default)]
struct Signal {
    present: bool,
    frequency: i64, // 10 Hz units
    level: i32,
    ctcss: f64,
    dcs: u32,
}

pub struct RfBus {
    selected: Option<usize>, // 0 = BK4829, 1 = BK4815
    clock: bool,
    data: bool,
    reading: bool,
    addressed: bool,
    bits: u32,
    address: usize,
    shift: u32,
    output: u16,
    registers: [[u16; 0x80]; 2],
    signal: Signal,
    squelch_open: bool,
    heard4815: bool,
    inverse: bool,
    pending: i32,
    latched: i32,
    flags15: i32,
    heard4829: i32,
    code_type: i32,
    ctcss_word: i32,
    dcs_high: u32,
    dcs_low: u32,
    /// Register writes, "BK4829 30 BFF1" per line, when tracing is on.
    pub trace: Option<String>,
}

/// The 23-bit DCS word, as dcs.c computes it.
fn golay(code: u32) -> u32 {
    let mut word = code;
    for _ in 0..12 {
        word <<= 1;
        if word & 0x1000 != 0 {
            word ^= 0x08EA;
        }
    }
    code | ((word & 0x0FFE) << 11)
}

impl RfBus {
    pub fn new() -> Self {
        RfBus {
            selected: None, clock: false, data: false, reading: false, addressed: false, bits: 0, address: 0,
            shift: 0, output: 0, registers: [[0; 0x80]; 2], signal: Signal::default(), squelch_open: false,
            heard4815: false, inverse: false, pending: 0, latched: 0, flags15: 0, heard4829: 0, code_type: 0,
            ctcss_word: 0, dcs_high: 0, dcs_low: 0, trace: None,
        }
    }

    /// tone: "none", "ctcss:88.5", "dcs:023N" or "dcs:023I" (inverted)
    pub fn set_signal(&mut self, mhz: f64, dbm: i32, tone: &str) -> Result<(), String> {
        let (mut ctcss, mut dcs) = (0.0, 0);
        let bad = || format!("bad tone {tone}");
        if let Some(t) = tone.strip_prefix("ctcss:") {
            ctcss = t.parse().map_err(|_| bad())?;
        } else if let Some(t) = tone.strip_prefix("dcs:") {
            let code = u32::from_str_radix(t.get(..3).ok_or_else(bad)?, 8).map_err(|_| bad())?;
            let word = golay(code + 0x800);
            dcs = if tone.ends_with('I') { word ^ 0x7F_FFFF } else { word };
        } else if tone != "none" {
            return Err(bad());
        }
        self.signal = Signal { present: true, frequency: (mhz * 100_000.0).round() as i64, level: dbm, ctcss, dcs };
        Ok(())
    }

    pub fn no_signal(&mut self) {
        self.signal.present = false;
    }

    /// A select line changed (0 = BK4829, 1 = BK4815; active low).
    pub fn select(&mut self, chip: usize, value: bool) {
        if !value {
            self.selected = Some(chip);
            self.bits = 0;
            self.shift = 0;
            self.reading = false;
            self.addressed = false;
        } else if self.selected == Some(chip) {
            self.selected = None;
        }
    }

    pub fn set_data(&mut self, value: bool) {
        self.data = value;
    }

    /// SCL changed; returns a new level for SDA when the chip drives it.
    pub fn set_clock(&mut self, value: bool) -> Option<bool> {
        let rising = value && !self.clock;
        self.clock = value;
        let chip = self.selected?;
        if !rising {
            return None;
        }
        if self.reading {
            return Some(self.shift_out());
        }
        self.shift = (self.shift << 1) | self.data as u32;
        self.bits += 1;
        if !self.addressed && self.bits == 8 {
            // BK4829: R/W in bit 7.  BK4815: R/W in bit 0.
            let read = if chip == 0 { self.shift & 0x80 != 0 } else { self.shift & 1 != 0 };
            self.address = if chip == 0 { self.shift & 0x7F } else { (self.shift >> 1) & 0x7F } as usize;
            self.addressed = true;
            self.bits = 0;
            self.shift = 0;
            if read {
                self.reading = true;
                self.output = self.get(chip, self.address);
                return Some(self.shift_out());
            }
        } else if self.addressed && self.bits == 16 {
            let value = self.shift as u16;
            if let Some(t) = &mut self.trace {
                t.push_str(&format!("{} {:02X} {:04X}\n", ["BK4829", "BK4815"][chip], self.address, value));
            }
            self.set(chip, self.address, value);
            self.address = (self.address + 1) & 0x7F; // burst write
            self.bits = 0;
            self.shift = 0;
        }
        None
    }

    fn shift_out(&mut self) -> bool {
        let bit = self.output & 0x8000 != 0;
        self.output <<= 1;
        bit
    }

    fn set(&mut self, chip: usize, register: usize, value: u16) {
        let v = value as i32;
        if chip == 0 {
            if register == 0x02 {
                // writing clears the request
                self.latched = self.pending;
                self.pending = 0;
            }
            if register == 0x07 && value >> 13 == 0 {
                self.ctcss_word = v & 0x1FFF;
            }
            if register == 0x08 {
                if value & 0x8000 != 0 {
                    self.dcs_high = value as u32 & 0xFFF;
                } else {
                    self.dcs_low = value as u32 & 0xFFF;
                }
            }
            if matches!(register, 0x07 | 0x08 | 0x51 | 0x3F) {
                self.heard4829 = 0;
            }
        } else {
            if register == 0x74 {
                // write 1 to clear
                self.flags15 &= !v;
                return;
            }
            if matches!(register, 0x42 | 0x5B | 0x5C | 0x5F) {
                self.heard4815 = false;
            }
        }
        self.registers[chip][register] = value;
    }

    /// What the chip would answer (chip 0 = BK4829, 1 = BK4815).
    pub fn get(&mut self, chip: usize, register: usize) -> u16 {
        match (register, chip) {
            (0, 0) => 0x4829,
            (0, _) => 0x4816,
            (_, 0) => self.read4829(register),
            _ => self.read4815(register),
        }
    }

    fn tuned(&self, tuned: i64) -> bool {
        self.signal.present && (tuned - self.signal.frequency).abs() <= 750 // +-7.5 kHz
    }

    fn tuned4829(&self) -> i64 {
        ((self.registers[0][0x39] as i64) << 16) | self.registers[0][0x38] as i64
    }

    // 0x67 is (dBm + 160) * 2; the floors are the ones measured on the radio
    fn rssi4829(&self) -> i32 {
        let floor = if self.tuned4829() >= 28_000_000 { 58 } else { 100 };
        if self.tuned(self.tuned4829()) { ((self.signal.level + 160) * 2).clamp(floor, 511) } else { floor }
    }

    fn read4829(&mut self, register: usize) -> u16 {
        let heard = self.tuned(self.tuned4829());
        let level = self.signal.level;
        (match register {
            0x67 => self.rssi4829(),
            0x65 => if heard { ((-90 - level) * 2).clamp(5, 70) } else { 70 },
            0x63 => if heard { ((-90 - level) * 4).clamp(2, 120) } else { 120 },
            0x0C => {
                self.update4829();
                let mut v = (self.registers[0][0x0C] & 0x3FFC) as i32;
                v |= (self.pending != 0) as i32;
                v |= if self.squelch_open { 2 } else { 0 };
                v | (self.code_type << 14)
            }
            0x02 => self.latched,
            // measured CTCSS; bit 15: none
            0x68 => if heard && self.signal.ctcss > 0.0 { (self.signal.ctcss * 10.0).round() as i32 * 10000 / 4843 } else { 0x8000 },
            0x69 => if heard && self.signal.dcs != 0 { (self.signal.dcs >> 12) as i32 } else { 0x8000 },
            0x6A => (self.signal.dcs & 0xFFF) as i32,
            _ => self.registers[0][register] as i32,
        }) as u16
    }

    // Squelch from the chip's RSSI marks (0x78), tones from what was
    // programmed; every change raises its interrupt bit if 0x3F allows it.
    fn update4829(&mut self) {
        let heard = self.tuned(self.tuned4829());
        let marks = self.registers[0][0x78] as i32;
        let rssi = self.rssi4829();
        let open = heard && rssi >= if self.squelch_open { marks & 0xFF } else { marks >> 8 };
        if open != self.squelch_open {
            self.squelch_open = open;
            self.raise(if open { 1 << 2 } else { 1 << 3 });
        }
        let sub = self.registers[0][0x51];
        let mut found = 0; // 1 CTCSS, 2 DCS, 3 DCS inverted
        if heard && sub & 0x8000 != 0 {
            if sub & 0x1000 != 0 {
                // the chip's own match is wide (docs/ra89r_ctcss.md)
                if self.signal.ctcss > 0.0 && (self.ctcss_word as f64 / 20.64888 - self.signal.ctcss).abs() < 3.0 {
                    found = 1;
                }
            } else if self.signal.dcs != 0 {
                let programmed = (self.dcs_high << 12) | self.dcs_low;
                found = if programmed == self.signal.dcs {
                    2
                } else if programmed == self.signal.dcs ^ 0x7F_FFFF {
                    3
                } else {
                    0
                };
            }
        }
        if found == self.heard4829 {
            return;
        }
        // The K1 names are inverted: "lost" reports a tone that is there.
        if found == 1 {
            self.raise(1 << 6);
        } else if found != 0 {
            self.code_type = if found == 2 { 1 } else { 2 };
            self.raise(1 << 8);
        } else if self.heard4829 == 1 {
            self.raise(1 << 7);
        } else {
            self.raise(1 << 9);
        }
        self.heard4829 = found;
    }

    fn raise(&mut self, bit: i32) {
        self.pending |= bit & self.registers[0][0x3F] as i32;
    }

    fn tuned4815(&self) -> i64 {
        let word = ((self.registers[1][0x71] as u64) << 16) | self.registers[1][0x72] as u64;
        let divider = [8u64, 16, 12, 24][((self.registers[1][0x04] >> 7) & 3) as usize];
        (((word * 26_000_000) / (divider << 24) + 5) / 10) as i64
    }

    fn read4815(&mut self, register: usize) -> u16 {
        let heard = self.tuned(self.tuned4815());
        let level = self.signal.level;
        (match register {
            // SNR 13:8, RSSI 6:0
            0x44 => {
                let rssi = if heard { (level + 126).clamp(12, 127) } else { 12 };
                let snr = if heard { (level + 120).clamp(0, 63) } else { 0 };
                (snr << 8) | rssi
            }
            0x43 => if heard { ((-90 - level) * 20).clamp(40, 1500) } else { 1500 },
            0x74 => { self.update4815(); self.flags15 }
            0x5E => { self.update4815(); (self.registers[1][0x5E] as i32 & 0xFFF9) | if self.inverse { 4 } else { 0 } }
            0x5C => self.registers[1][0x5C] as i32 & !(1 << 13),
            _ => self.registers[1][register] as i32,
        }) as u16
    }

    fn update4815(&mut self) {
        let r = &self.registers[1];
        let demodulator = r[0x42];
        let digital = demodulator == 0xD083;
        let mut found = false;
        if self.tuned(self.tuned4815()) {
            if demodulator == 0xD103 && r[0x5C] == 0x4001 && self.signal.ctcss > 0.0 {
                let programmed = (r[0x5B] & 0x1FFF) as f64 * 18466.0 / (1 << 19) as f64;
                found = (programmed - self.signal.ctcss).abs() < 1.0;
            } else if digital && self.signal.dcs != 0 {
                let programmed = ((r[0x5F] as u32 & 0x7FF) << 12) | (r[0x60] as u32 & 0xFFF);
                // the chip is given the inverted word for a normal code
                found = programmed == self.signal.dcs ^ 0x7F_FFFF || programmed == self.signal.dcs;
                self.inverse = programmed == self.signal.dcs;
            }
        }
        if found == self.heard4815 {
            return;
        }
        self.heard4815 = found;
        let on = if digital { 1 << 5 } else { 1 << 8 }; // found
        let off = if digital { 1 << 4 } else { 1 << 7 }; // lost
        self.flags15 = (self.flags15 & !(on | off)) | if found { on } else { off };
    }
}
