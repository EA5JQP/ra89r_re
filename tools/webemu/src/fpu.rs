//! FPv4-SP, the Cortex-M4's single-precision unit.  The stock firmware uses a
//! little of it, so instructions are picked apart as they execute rather than
//! being predecoded.  Not here: the fixed-point conversions.

use crate::cpu::Cpu;

impl Cpu {
    /// Execute one coprocessor 10/11 instruction, `w` = first half << 16 |
    /// second half.  Returns false if it is not one handled here.
    pub(crate) fn fpu(&mut self, pc: u32, w: u32) -> bool {
        let bit = |n: u32| (w >> n) & 1;
        let field = |low: u32| (w >> low) & 0xF;
        let double = bit(8) != 0;
        // single register numbers; a double register is two of them
        let number = |top: u32, extra: u32| {
            if double { ((extra << 4 | field(top)) * 2) as usize % 32 } else { (field(top) << 1 | extra) as usize }
        };
        let d = number(12, bit(22));
        self.fpca = true;

        if w >> 21 == 0b111_0110_0010 {
            // VMOV between two core registers and two singles or a double
            let (rt, rt2) = (field(12) as usize, field(16) as usize);
            let m = number(0, bit(5));
            if bit(20) != 0 {
                self.r[rt] = self.s[m];
                self.r[rt2] = self.s[(m + 1) % 32];
            } else {
                self.s[m] = self.r[rt];
                self.s[(m + 1) % 32] = self.r[rt2];
            }
            return true;
        }
        if w >> 25 == 0b111_0110 {
            // VLDR, VSTR, VLDM, VSTM (and so VPUSH, VPOP)
            let (p, u, writeback, load) = (bit(24) != 0, bit(23) != 0, bit(21) != 0, bit(20) != 0);
            let rn = field(16) as usize;
            let base = if rn == 15 { (pc + 4) & !3 } else { self.r[rn] };
            let offset = (w & 0xFF) * 4;
            let (mut at, count) = if p && !writeback {
                (if u { base.wrapping_add(offset) } else { base.wrapping_sub(offset) }, if double { 2 } else { 1 })
            } else {
                if writeback {
                    self.r[rn] = if u { base.wrapping_add(offset) } else { base.wrapping_sub(offset) };
                }
                (if u { base } else { base.wrapping_sub(offset) }, w & 0xFF)
            };
            for k in 0..count as usize {
                if load {
                    self.s[(d + k) % 32] = self.read(at, 4);
                } else {
                    self.write(at, 4, self.s[(d + k) % 32]);
                }
                at = at.wrapping_add(4);
            }
            return true;
        }
        if w >> 24 != 0xEE {
            return false;
        }
        if bit(4) != 0 {
            let rt = field(12) as usize;
            let to_core = bit(20) != 0;
            if !double && w >> 21 & 7 == 0 {
                let n = (field(16) << 1 | bit(7)) as usize;
                if to_core { self.r[rt] = self.s[n] } else { self.s[n] = self.r[rt] }
            } else if !double && w >> 21 & 7 == 7 {
                // VMRS / VMSR: only FPSCR
                if !to_core {
                    self.fpscr = self.r[rt];
                } else if rt == 15 {
                    self.set_flags(self.fpscr);
                } else {
                    self.r[rt] = self.fpscr;
                }
            } else if double && bit(23) == 0 && bit(22) == 0 {
                // VMOV.32 Dd[x]
                let n = ((bit(7) << 4 | field(16)) * 2 + bit(21)) as usize % 32;
                if to_core { self.r[rt] = self.s[n] } else { self.s[n] = self.r[rt] }
            } else {
                return false;
            }
            return true;
        }
        if double {
            return false; // no double-precision arithmetic on this core
        }
        let n = (field(16) << 1 | bit(7)) as usize;
        let m = (field(0) << 1 | bit(5)) as usize;
        let value = |r: u32| f32::from_bits(r);
        let (a, b, c) = (value(self.s[n]), value(self.s[m]), value(self.s[d]));
        let op = bit(6) != 0;
        let result = match (bit(23), bit(21), bit(20)) {
            (0, 0, 0) => c + if op { -(a * b) } else { a * b },
            (0, 0, 1) => -c + if op { -(a * b) } else { a * b },
            (0, 1, 0) => if op { -(a * b) } else { a * b },
            (0, 1, 1) => if op { a - b } else { a + b },
            (1, 0, 0) if !op => a / b,
            (1, 0, 1) => (if op { -a } else { a }).mul_add(b, -c),
            (1, 1, 0) => (if op { -a } else { a }).mul_add(b, c),
            (1, 1, 1) if !op => {
                // VMOV immediate: aBbbbbbc defgh000 ...
                let i = field(16) << 4 | field(0);
                let exponent = if i & 0x40 != 0 { 0x7C } else { 0x80 } | (i >> 4 & 3);
                f32::from_bits((i & 0x80) << 24 | exponent << 23 | (i & 0xF) << 19)
            }
            (1, 1, 1) => {
                let top = bit(7) != 0;
                match field(16) {
                    0 => if top { b.abs() } else { b },
                    1 => if top { b.sqrt() } else { -b },
                    4 | 5 => {
                        let other = if field(16) == 5 { 0.0 } else { b };
                        let flags = match c.partial_cmp(&other) {
                            Some(std::cmp::Ordering::Equal) => 0x6,
                            Some(std::cmp::Ordering::Less) => 0x8,
                            Some(std::cmp::Ordering::Greater) => 0x2,
                            None => 0x3,
                        };
                        self.fpscr = (self.fpscr & 0x0FFF_FFFF) | flags << 28;
                        return true;
                    }
                    8 => if top { self.s[m] as i32 as f32 } else { self.s[m] as f32 },
                    kind @ (12 | 13) => {
                        let v = if top {
                            b.trunc() // toward zero
                        } else {
                            match self.fpscr >> 22 & 3 { 0 => b.round_ties_even(), 1 => b.ceil(), 2 => b.floor(), _ => b.trunc() }
                        };
                        // `as` saturates, and turns a NaN into 0, as the chip does
                        self.s[d] = if kind == 13 { v as i32 as u32 } else { v as u32 };
                        return true;
                    }
                    _ => return false,
                }
            }
            _ => return false,
        };
        self.s[d] = result.to_bits();
        true
    }
}
