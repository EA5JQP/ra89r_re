//! Real functions of ra89r_fw, called directly.  Addresses are from the
//! build measured on 2026-12-23 (work.h is generated from the same table).
use crate::cpu::{Cpu, FLASH, RAM};

pub const NAMES: [&str; 6] = ["lcd blit", "bus write", "bus read", "draw text", "draw line", "sprintf"];
const BLIT: u32 = 0x0800_e818;
const BUS_WRITE: u32 = 0x0800_c040;
const BUS_READ: u32 = 0x0800_c010;
const PRINT: u32 = 0x0800_ea58;
const LINE: u32 = 0x0800_ee78;
const SPRINTF: u32 = 0x0802_1584;
const FRAME: u32 = 0x2000_0e64;
const SIDATA: u32 = 0x0802_aea4;
const SDATA_LEN: usize = 0xf8;
const TEXT: u32 = RAM + 0xE000;
const FORMAT: u32 = RAM + 0xE100;
const BUFFER: u32 = RAM + 0xE200;

pub struct Bench {
    pub cpu: Cpu,
}

impl Bench {
    pub fn new(image: &[u8]) -> Self {
        let mut cpu = Cpu::new();
        cpu.flash[0x4000..0x4000 + image.len()].copy_from_slice(image);
        let from = (SIDATA - FLASH) as usize;
        let data = cpu.flash[from..from + SDATA_LEN].to_vec();
        cpu.ram[..SDATA_LEN].copy_from_slice(&data);
        for (at, text) in [(TEXT, &b"144.97500\0"[..]), (FORMAT, &b"%u.%05u MHz %s\0"[..])] {
            let o = (at - RAM) as usize;
            cpu.ram[o..o + text.len()].copy_from_slice(text);
        }
        Bench { cpu }
    }

    pub fn one(&mut self, k: usize) -> bool {
        const LIMIT: u64 = 20_000_000;
        match k {
            0 => self.cpu.call(BLIT, &[], LIMIT),
            1 => self.cpu.call(BUS_WRITE, &[0x38, 0x36dc], LIMIT),
            2 => self.cpu.call(BUS_READ, &[0x67], LIMIT),
            3 => self.cpu.call(PRINT, &[TEXT, 0, 127, 0, 8], LIMIT),
            4 => self.cpu.call(LINE, &[FRAME, 0, 0, 127, 55, 1], LIMIT),
            _ => self.cpu.call(SPRINTF, &[BUFFER, FORMAT, 144, 97500, TEXT], LIMIT),
        }
    }

    /// Registers that a call must preserve or return, all of RAM, and every
    /// peripheral write so far.
    pub fn fingerprint(&self) -> (u32, u64, u64) {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in &self.cpu.ram {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01B3);
        }
        (self.cpu.r[0], h, self.cpu.io.hash)
    }
}
