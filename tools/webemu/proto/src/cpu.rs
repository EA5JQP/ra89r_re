//! Speed prototype: a Thumb-2 interpreter with a decoded-instruction cache.
//! Covers what the benchmark functions execute; anything else stops with
//! `bad` set.  No exceptions, FPU or DSP.

pub const FLASH: u32 = 0x0800_0000;
pub const RAM: u32 = 0x2000_0000;
pub const FLASH_LEN: usize = 0x60000;
pub const RAM_LEN: usize = 0x10000;
pub const DONE: u32 = 0x0800_0101; // return address that ends a call

#[derive(Clone, Copy, PartialEq)]
pub enum Op {
    None, Bad, Nop, It,
    // data processing: rd = rn <op> operand2
    And, Bic, Orr, Orn, Eor, Add, Adc, Sbc, Sub, Rsb, Mov, Mvn, Tst, Teq, Cmp, Cmn,
    Lsl, Lsr, Asr, Ror, // shift by register
    Movt, Sbfx, Ubfx, Bfi, Bfc, Sxth, Sxtb, Uxth, Uxtb, Rev, Rev16, Clz, Rbit,
    Mul, Mla, Mls, Umull, Smull, Umlal, Smlal, Udiv, Sdiv,
    Ldr, Str, Ldrd, Strd, LdrLit, Ldm, Stm, Tbb, Tbh,
    B, Bl, Bx, Blx, Cbz, Cbnz, Cps, Mrs, Msr,
}

#[derive(Clone, Copy)]
pub struct Insn {
    pub op: Op,
    pub cond: u8,
    pub s: bool,      // sets flags
    pub len: u8,
    pub rd: u8,
    pub rn: u8,
    pub rm: u8,
    pub ra: u8,
    pub shift: u8,    // shift type of operand2 (0 lsl 1 lsr 2 asr 3 ror 4 rrx)
    pub amount: u8,
    pub has_rm: bool,
    pub carry: u8,    // modified immediate: 0 keep C, 1 clear, 2 set
    // load/store
    pub size: u8,
    pub signed: bool,
    pub index: bool,
    pub add: bool,
    pub wback: bool,
    pub imm: u32,
}

const EMPTY: Insn = Insn {
    op: Op::None, cond: 14, s: false, len: 2, rd: 0, rn: 0, rm: 0, ra: 0, shift: 0, amount: 0,
    has_rm: false, carry: 0, size: 4, signed: false, index: true, add: true, wback: false, imm: 0,
};

pub struct Cpu {
    pub r: [u32; 16],
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub flash: Vec<u8>,
    pub ram: Vec<u8>,
    cache: Vec<Insn>,
    pub count: u64,
    pub bad: Option<(u32, u32)>,
    pub io: Io,
}

/// The stand-in peripherals shared with the other trials: storage and a few
/// ready bits.  Every write is hashed so two cores can be compared.
pub struct Io {
    regs: Vec<u32>,
    gpio: Vec<u32>,
    pub writes: u64,
    pub hash: u64,
}

impl Io {
    fn slot(&mut self, a: u32) -> Option<&mut u32> {
        match a {
            0x4000_0000..=0x4002_FFFF => Some(&mut self.regs[((a - 0x4000_0000) / 4) as usize]),
            0x4800_0000..=0x4800_1FFF => Some(&mut self.gpio[((a - 0x4800_0000) / 4) as usize]),
            _ => None,
        }
    }
    pub fn read(&mut self, a: u32, size: u8) -> u32 {
        let mut v = self.slot(a & !3).map_or(0, |s| *s);
        match a & !3 {
            0x4001_3800 | 0x4000_4400 | 0x4000_4800 => v = 0xC0,
            0x4002_1000 => v |= (v & 0x0101_0001) << 1,
            0x4002_1004 => v = (v & !0xC) | ((v & 3) << 2),
            0x4001_2408 => v &= !0xC,
            _ => {}
        }
        let mask = if size >= 4 { u32::MAX } else { (1u32 << (size * 8)) - 1 };
        (v >> ((a & 3) * 8)) & mask
    }
    pub fn write(&mut self, a: u32, size: u8, value: u32) {
        let shift = (a & 3) * 8;
        let mask = if size >= 4 { u32::MAX } else { (1u32 << (size * 8)) - 1 };
        self.writes += 1;
        self.hash = (self.hash ^ (((a as u64) << 32) | (value & mask) as u64)).wrapping_mul(0x100_0000_01B3);
        if let Some(s) = self.slot(a & !3) {
            *s = (*s & !(mask << shift)) | ((value & mask) << shift);
        }
        if a >= 0x4800_0000 && a < 0x4800_2000 {
            if a & 0x3FF == 0x18 {
                if let Some(odr) = self.slot(a - 4) {
                    *odr = (*odr | (value & 0xFFFF)) & !(value >> 16);
                }
            }
            if a & 0x3FF == 0x28 {
                if let Some(odr) = self.slot(a - 0x14) {
                    *odr &= !value;
                }
            }
        }
    }
}

fn bits(v: u32, hi: u32, lo: u32) -> u32 {
    (v >> lo) & ((1u32 << (hi - lo + 1)) - 1)
}
fn sext(v: u32, width: u32) -> u32 {
    (((v << (32 - width)) as i32) >> (32 - width)) as u32
}

/// ThumbExpandImm: value and the carry it produces.
fn expand_imm(i12: u32) -> (u32, u8) {
    if i12 >> 10 == 0 {
        let b = i12 & 0xFF;
        let v = match (i12 >> 8) & 3 {
            0 => b,
            1 => b * 0x0001_0001,
            2 => b * 0x0100_0100,
            _ => b * 0x0101_0101,
        };
        (v, 0)
    } else {
        let v = (0x80 | (i12 & 0x7F)).rotate_right(i12 >> 7);
        (v, if v >> 31 != 0 { 2 } else { 1 })
    }
}

fn imm_shift(kind: u32, amount: u32) -> (u8, u8) {
    match (kind, amount) {
        (1, 0) => (1, 32),
        (2, 0) => (2, 32),
        (3, 0) => (4, 1),
        _ => (kind as u8, amount as u8),
    }
}

fn dp(i: &mut Insn, op4: u32, rd: u32, rn: u32, s: bool) -> bool {
    i.op = match op4 {
        0 => if rd == 15 && s { Op::Tst } else { Op::And },
        1 => Op::Bic,
        2 => if rn == 15 { Op::Mov } else { Op::Orr },
        3 => if rn == 15 { Op::Mvn } else { Op::Orn },
        4 => if rd == 15 && s { Op::Teq } else { Op::Eor },
        8 => if rd == 15 && s { Op::Cmn } else { Op::Add },
        10 => Op::Adc,
        11 => Op::Sbc,
        13 => if rd == 15 && s { Op::Cmp } else { Op::Sub },
        14 => Op::Rsb,
        _ => return false,
    };
    i.rd = rd as u8;
    i.rn = rn as u8;
    i.s = s;
    true
}

fn decode16(h: u32, pc: u32, in_it: bool) -> Insn {
    let mut i = EMPTY;
    let s = !in_it;
    let lo = |p: u32| ((h >> p) & 7) as u8;
    let mem = |i: &mut Insn, load: bool, size: u8, rt: u8, rn: u8, imm: u32| {
        i.op = if load { Op::Ldr } else { Op::Str };
        i.size = size;
        i.rd = rt;
        i.rn = rn;
        i.imm = imm;
    };
    match h >> 11 {
        0..=2 => {
            let (kind, amount) = imm_shift(h >> 11, bits(h, 10, 6));
            i.op = Op::Mov; i.rd = lo(0); i.rm = lo(3); i.has_rm = true; i.shift = kind; i.amount = amount; i.s = s;
        }
        3 => {
            i.op = if h & 0x200 != 0 { Op::Sub } else { Op::Add };
            i.rd = lo(0); i.rn = lo(3); i.s = s;
            if h & 0x400 != 0 { i.imm = bits(h, 8, 6); } else { i.rm = lo(6); i.has_rm = true; }
        }
        4..=7 => {
            i.op = [Op::Mov, Op::Cmp, Op::Add, Op::Sub][((h >> 11) - 4) as usize];
            i.rd = lo(8); i.rn = lo(8); i.imm = h & 0xFF; i.s = s || i.op == Op::Cmp;
        }
        8 => {
            if h & 0x400 == 0 {
                let code = bits(h, 9, 6);
                i.rd = lo(0); i.rn = lo(0); i.rm = lo(3); i.has_rm = true; i.s = s;
                i.op = match code {
                    0 => Op::And, 1 => Op::Eor, 2 => Op::Lsl, 3 => Op::Lsr, 4 => Op::Asr,
                    5 => Op::Adc, 6 => Op::Sbc, 7 => Op::Ror, 8 => Op::Tst, 9 => Op::Rsb,
                    10 => Op::Cmp, 11 => Op::Cmn, 12 => Op::Orr, 13 => Op::Mul, 14 => Op::Bic, _ => Op::Mvn,
                };
                if matches!(code, 8 | 10 | 11) { i.s = true; }
                if code == 9 { i.rn = lo(3); i.has_rm = false; i.imm = 0; }
                if matches!(code, 2 | 3 | 4 | 7) { i.rn = lo(0); }
                if code == 13 { i.rn = lo(3); i.rm = lo(0); }
            } else {
                let rm = bits(h, 6, 3) as u8;
                let rd = (bits(h, 2, 0) | (bits(h, 7, 7) << 3)) as u8;
                i.rd = rd; i.rn = rd; i.rm = rm; i.has_rm = true;
                match bits(h, 9, 8) {
                    0 => i.op = Op::Add,
                    1 => { i.op = Op::Cmp; i.s = true; }
                    2 => i.op = Op::Mov,
                    _ => i.op = if h & 0x80 != 0 { Op::Blx } else { Op::Bx },
                }
            }
        }
        9 => { i.op = Op::LdrLit; i.rd = lo(8); i.imm = ((pc + 4) & !3) + (h & 0xFF) * 4; }
        10 | 11 => {
            let (load, size, signed) = [(false, 4, false), (false, 2, false), (false, 1, false), (true, 1, true),
                                        (true, 4, false), (true, 2, false), (true, 1, false), (true, 2, true)][bits(h, 11, 9) as usize];
            mem(&mut i, load, size, lo(0), lo(3), 0);
            i.signed = signed; i.rm = lo(6); i.has_rm = true;
        }
        12 | 13 => mem(&mut i, h & 0x800 != 0, 4, lo(0), lo(3), bits(h, 10, 6) * 4),
        14 | 15 => mem(&mut i, h & 0x800 != 0, 1, lo(0), lo(3), bits(h, 10, 6)),
        16 | 17 => mem(&mut i, h & 0x800 != 0, 2, lo(0), lo(3), bits(h, 10, 6) * 2),
        18 | 19 => mem(&mut i, h & 0x800 != 0, 4, lo(8), 13, (h & 0xFF) * 4),
        20 => { i.op = Op::Mov; i.rd = lo(8); i.imm = ((pc + 4) & !3) + (h & 0xFF) * 4; }
        21 => { i.op = Op::Add; i.rd = lo(8); i.rn = 13; i.imm = (h & 0xFF) * 4; }
        22 | 23 => match bits(h, 11, 8) {
            0 => { i.op = if h & 0x80 != 0 { Op::Sub } else { Op::Add }; i.rd = 13; i.rn = 13; i.imm = (h & 0x7F) * 4; }
            1 | 3 | 9 | 11 => {
                i.op = if h & 0x800 != 0 { Op::Cbnz } else { Op::Cbz };
                i.rn = lo(0);
                i.imm = pc + 4 + ((bits(h, 9, 9) << 6) | (bits(h, 7, 3) << 1));
            }
            2 => { i.op = [Op::Sxth, Op::Sxtb, Op::Uxth, Op::Uxtb][bits(h, 7, 6) as usize]; i.rd = lo(0); i.rm = lo(3); }
            4 | 5 => { i.op = Op::Stm; i.rn = 13; i.imm = (h & 0xFF) | (bits(h, 8, 8) << 14); i.wback = true; i.add = false; }
            12 | 13 => { i.op = Op::Ldm; i.rn = 13; i.imm = (h & 0xFF) | (bits(h, 8, 8) << 15); i.wback = true; }
            6 => { i.op = Op::Cps; i.imm = bits(h, 4, 4); }
            10 => { i.op = match bits(h, 7, 6) { 0 => Op::Rev, 1 => Op::Rev16, _ => Op::Bad }; i.rd = lo(0); i.rm = lo(3); }
            15 => if h & 0xF != 0 { i.op = Op::It; i.imm = h & 0xFF; } else { i.op = Op::Nop; },
            _ => i.op = Op::Bad,
        },
        24 => { i.op = Op::Stm; i.rn = lo(8); i.imm = h & 0xFF; i.wback = true; }
        25 => { i.op = Op::Ldm; i.rn = lo(8); i.imm = h & 0xFF; i.wback = h & (1 << ((h >> 8) & 7)) == 0; }
        26 | 27 => {
            let c = bits(h, 11, 8);
            if c >= 14 { i.op = Op::Bad; } else { i.op = Op::B; i.cond = c as u8; i.imm = pc.wrapping_add(4).wrapping_add(sext(h & 0xFF, 8) << 1); }
        }
        28 => { i.op = Op::B; i.imm = pc.wrapping_add(4).wrapping_add(sext(h & 0x7FF, 11) << 1); }
        _ => i.op = Op::Bad,
    }
    i
}

fn decode32(h1: u32, h2: u32, pc: u32) -> Insn {
    let mut i = EMPTY;
    i.len = 4;
    i.op = Op::Bad;
    let rn = h1 & 0xF;
    let rt = bits(h2, 15, 12);
    let rd = bits(h2, 11, 8);
    let rm = h2 & 0xF;
    let i12 = (bits(h1, 10, 10) << 11) | (bits(h2, 14, 12) << 8) | (h2 & 0xFF);
    let shamt = (bits(h2, 14, 12) << 2) | bits(h2, 7, 6);

    if h1 >> 11 == 0b11110 && h2 & 0x8000 != 0 {
        // branches and miscellaneous control
        let s = bits(h1, 10, 10);
        let j1 = bits(h2, 13, 13);
        let j2 = bits(h2, 11, 11);
        if h2 & 0x1000 != 0 {
            let i1 = 1 ^ (j1 ^ s);
            let i2 = 1 ^ (j2 ^ s);
            let off = sext((s << 24) | (i1 << 23) | (i2 << 22) | ((h1 & 0x3FF) << 12) | ((h2 & 0x7FF) << 1), 25);
            i.op = if h2 & 0x4000 != 0 { Op::Bl } else { Op::B };
            i.imm = pc.wrapping_add(4).wrapping_add(off);
        } else if bits(h1, 9, 7) != 7 {
            let off = sext((s << 20) | (j2 << 19) | (j1 << 18) | ((h1 & 0x3F) << 12) | ((h2 & 0x7FF) << 1), 21);
            i.op = Op::B;
            i.cond = bits(h1, 9, 6) as u8;
            i.imm = pc.wrapping_add(4).wrapping_add(off);
        } else {
            match bits(h1, 10, 4) {
                0x38 | 0x39 => { i.op = Op::Msr; i.rn = rn as u8; i.imm = h2 & 0xFF; }
                0x3E | 0x3F => { i.op = Op::Mrs; i.rd = rd as u8; i.imm = h2 & 0xFF; }
                0x3A | 0x3B => i.op = Op::Nop,
                _ => {}
            }
        }
    } else if h1 >> 11 == 0b11110 {
        if h1 & 0x200 == 0 {
            let (v, carry) = expand_imm(i12);
            if dp(&mut i, bits(h1, 8, 5), rd, rn, h1 & 0x10 != 0) { i.imm = v; i.carry = carry; }
        } else {
            i.rd = rd as u8;
            i.rn = rn as u8;
            match bits(h1, 8, 4) {
                0x00 => { i.op = if rn == 15 { Op::Mov } else { Op::Add }; i.imm = if rn == 15 { ((pc + 4) & !3) + i12 } else { i12 }; }
                0x0A => { i.op = if rn == 15 { Op::Mov } else { Op::Sub }; i.imm = if rn == 15 { ((pc + 4) & !3) - i12 } else { i12 }; }
                0x04 => { i.op = Op::Mov; i.imm = (rn << 12) | i12; }
                0x0C => { i.op = Op::Movt; i.imm = (rn << 12) | i12; }
                0x14 => { i.op = Op::Sbfx; i.amount = shamt as u8; i.imm = (h2 & 0x1F) + 1; }
                0x1C => { i.op = Op::Ubfx; i.amount = shamt as u8; i.imm = (h2 & 0x1F) + 1; }
                0x16 => { i.op = if rn == 15 { Op::Bfc } else { Op::Bfi }; i.amount = shamt as u8; i.imm = h2 & 0x1F; }
                _ => {}
            }
        }
    } else if h1 >> 9 == 0b1110101 {
        // shifted register
        if dp(&mut i, bits(h1, 8, 5), rd, rn, h1 & 0x10 != 0) {
            let (kind, amount) = imm_shift(bits(h2, 5, 4), shamt);
            i.rm = rm as u8; i.has_rm = true; i.shift = kind; i.amount = amount;
        }
    } else if h1 >> 9 == 0b1110100 {
        if h1 & 0x40 == 0 {
            // load/store multiple
            i.op = if h1 & 0x10 != 0 { Op::Ldm } else { Op::Stm };
            i.rn = rn as u8; i.imm = h2; i.wback = h1 & 0x20 != 0; i.add = bits(h1, 8, 7) == 1;
        } else if h1 & 0x120 != 0 {
            i.op = if h1 & 0x10 != 0 { Op::Ldrd } else { Op::Strd };
            i.rd = rt as u8; i.ra = rd as u8; i.rn = rn as u8; i.imm = (h2 & 0xFF) * 4;
            i.index = h1 & 0x100 != 0; i.add = h1 & 0x80 != 0; i.wback = h1 & 0x20 != 0;
        } else if h1 & 0xFFF0 == 0xE8D0 && h2 & 0xFFE0 == 0xF000 {
            i.op = if h2 & 0x10 != 0 { Op::Tbh } else { Op::Tbb };
            i.rn = rn as u8; i.rm = rm as u8;
        }
    } else if h1 >> 9 == 0b1111100 {
        let load = h1 & 0x10 != 0;
        i.op = if load { Op::Ldr } else { Op::Str };
        i.size = 1 << bits(h1, 6, 5);
        i.signed = h1 & 0x100 != 0;
        i.rd = rt as u8;
        i.rn = rn as u8;
        if load && rt == 15 && i.size != 4 {
            i.op = Op::Nop; // preload hint
        } else if rn == 15 {
            let base = (pc + 4) & !3;
            i.imm = if h1 & 0x80 != 0 { base + (h2 & 0xFFF) } else { base - (h2 & 0xFFF) };
            i.op = Op::LdrLit;
        } else if h1 & 0x80 != 0 {
            i.imm = h2 & 0xFFF;
        } else if h2 & 0x800 != 0 {
            i.imm = h2 & 0xFF;
            i.index = h2 & 0x400 != 0; i.add = h2 & 0x200 != 0; i.wback = h2 & 0x100 != 0;
        } else if h2 & 0xFC0 == 0 {
            i.rm = rm as u8; i.has_rm = true; i.amount = bits(h2, 5, 4) as u8;
        } else {
            i.op = Op::Bad;
        }
    } else if h1 >> 8 == 0b11111010 {
        i.rd = rd as u8; i.rn = rn as u8; i.rm = rm as u8;
        if h2 & 0xF0F0 == 0xF000 && h1 & 0x80 == 0 {
            i.op = [Op::Lsl, Op::Lsr, Op::Asr, Op::Ror][bits(h1, 6, 5) as usize];
            i.has_rm = true; i.s = h1 & 0x10 != 0;
        } else if rn == 15 && h2 & 0xF0F0 == 0xF080 {
            i.op = match bits(h1, 6, 4) { 0 => Op::Sxth, 1 => Op::Uxth, 4 => Op::Sxtb, 5 => Op::Uxtb, _ => Op::Bad };
        } else if h1 & 0xFFF0 == 0xFAB0 {
            i.op = Op::Clz;
        } else if h1 & 0xFFF0 == 0xFA90 {
            i.op = match bits(h2, 5, 4) { 0 => Op::Rev, 1 => Op::Rev16, 2 => Op::Rbit, _ => Op::Bad };
        }
    } else if h1 >> 7 == 0b111110110 {
        i.rd = rd as u8; i.rn = rn as u8; i.rm = rm as u8; i.ra = rt as u8; i.has_rm = true;
        if bits(h1, 6, 4) == 0 {
            i.op = match bits(h2, 7, 4) { 0 => if rt == 15 { Op::Mul } else { Op::Mla }, 1 => Op::Mls, _ => Op::Bad };
        }
    } else if h1 >> 7 == 0b111110111 {
        i.rd = rt as u8; i.ra = rd as u8; i.rn = rn as u8; i.rm = rm as u8;
        i.op = match (bits(h1, 6, 4), bits(h2, 7, 4)) {
            (0, 0) => Op::Smull, (1, 15) => Op::Sdiv, (2, 0) => Op::Umull, (3, 15) => Op::Udiv,
            (4, 0) => Op::Smlal, (6, 0) => Op::Umlal, _ => Op::Bad,
        };
        if matches!(i.op, Op::Sdiv | Op::Udiv) { i.rd = rd as u8; }
    }
    i
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            r: [0; 16], n: false, z: false, c: false, v: false,
            flash: vec![0xFF; FLASH_LEN], ram: vec![0; RAM_LEN],
            cache: vec![EMPTY; FLASH_LEN / 2], count: 0, bad: None,
            io: Io { regs: vec![0; 0x30000 / 4], gpio: vec![0; 0x2000 / 4], writes: 0, hash: 0 },
        }
    }

    #[inline(always)]
    pub fn read(&mut self, a: u32, size: u8) -> u32 {
        let off = a.wrapping_sub(RAM) as usize;
        let src = if off < RAM_LEN - 3 {
            &self.ram[off..off + 4]
        } else {
            let off = a.wrapping_sub(FLASH) as usize;
            if off < FLASH_LEN - 3 { &self.flash[off..off + 4] } else { return self.io.read(a, size) }
        };
        let v = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
        match size { 1 => v & 0xFF, 2 => v & 0xFFFF, _ => v }
    }

    #[inline(always)]
    pub fn write(&mut self, a: u32, size: u8, v: u32) {
        let off = a.wrapping_sub(RAM) as usize;
        if off < RAM_LEN - 3 {
            match size {
                1 => self.ram[off] = v as u8,
                2 => self.ram[off..off + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                _ => self.ram[off..off + 4].copy_from_slice(&v.to_le_bytes()),
            }
        } else {
            self.io.write(a, size, v);
        }
    }

    fn fetch(&self, pc: u32) -> u32 {
        let o = (pc - FLASH) as usize;
        u16::from_le_bytes([self.flash[o], self.flash[o + 1]]) as u32
    }

    fn decode_at(&self, pc: u32, in_it: bool) -> Insn {
        let h = self.fetch(pc);
        if h >> 11 >= 0b11101 { decode32(h, self.fetch(pc + 2), pc) } else { decode16(h, pc, in_it) }
    }

    /// Decode into the cache.  An IT block is decoded as a whole, so its
    /// members carry their condition and execution needs no IT state.
    fn decode(&mut self, pc: u32) {
        let i = self.decode_at(pc, false);
        let slot = ((pc - FLASH) / 2) as usize;
        if i.op != Op::It {
            self.cache[slot] = i;
            return;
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

    #[inline(always)]
    fn branch(&mut self, target: u32) {
        self.r[15] = target & !1;
    }

    /// Run until the call returns, something is unsupported, or `limit`.
    pub fn run(&mut self, limit: u64) {
        let end = self.count + limit;
        while self.count < end {
            let pc = self.r[15];
            if pc == DONE & !1 {
                return;
            }
            let slot = (pc.wrapping_sub(FLASH) / 2) as usize;
            if slot >= self.cache.len() {
                self.bad = Some((pc, 0));
                return;
            }
            if self.cache[slot].op == Op::None {
                self.decode(pc);
            }
            let i = self.cache[slot];
            self.count += 1;
            let next = pc + i.len as u32;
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
                Op::Sbfx => self.r[rd] = sext((self.r[rn] >> i.amount) & (u32::MAX >> (32 - i.imm)), i.imm),
                Op::Bfi | Op::Bfc => {
                    let lsb = i.amount as u32;
                    let mask = (u32::MAX >> (31 - i.imm)) & (u32::MAX << lsb);
                    let src = if i.op == Op::Bfi { self.r[rn] << lsb } else { 0 };
                    self.r[rd] = (self.r[rd] & !mask) | (src & mask);
                }
                Op::Sxth => self.r[rd] = self.r[rm] as u16 as i16 as i32 as u32,
                Op::Sxtb => self.r[rd] = self.r[rm] as u8 as i8 as i32 as u32,
                Op::Uxth => self.r[rd] = self.r[rm] & 0xFFFF,
                Op::Uxtb => self.r[rd] = self.r[rm] & 0xFF,
                Op::Rev => self.r[rd] = self.r[rm].swap_bytes(),
                Op::Rev16 => self.r[rd] = self.r[rm].swap_bytes().rotate_right(16),
                Op::Clz => self.r[rd] = self.r[rm].leading_zeros(),
                Op::Rbit => self.r[rd] = self.r[rm].reverse_bits(),
                Op::Mul => { let v = self.r[rn].wrapping_mul(self.r[rm]); self.r[rd] = v; if i.s { self.nz(v) } }
                Op::Mla => self.r[rd] = self.r[rn].wrapping_mul(self.r[rm]).wrapping_add(self.r[i.ra as usize]),
                Op::Mls => self.r[rd] = self.r[i.ra as usize].wrapping_sub(self.r[rn].wrapping_mul(self.r[rm])),
                Op::Umull | Op::Smull | Op::Umlal | Op::Smlal => {
                    let (lo, hi) = (rd, i.ra as usize);
                    let mut p = if matches!(i.op, Op::Umull | Op::Umlal) {
                        self.r[rn] as u64 * self.r[rm] as u64
                    } else {
                        (self.r[rn] as i32 as i64 * self.r[rm] as i32 as i64) as u64
                    };
                    if matches!(i.op, Op::Umlal | Op::Smlal) {
                        p = p.wrapping_add(((self.r[hi] as u64) << 32) | self.r[lo] as u64);
                    }
                    self.r[lo] = p as u32;
                    self.r[hi] = (p >> 32) as u32;
                }
                Op::Udiv => self.r[rd] = self.r[rn].checked_div(self.r[rm]).unwrap_or(0),
                Op::Sdiv => {
                    let d = self.r[rm] as i32;
                    self.r[rd] = if d == 0 { 0 } else { (self.r[rn] as i32).wrapping_div(d) as u32 };
                }
                Op::LdrLit => {
                    let v = self.read(i.imm, i.size);
                    let v = if i.signed { sext(v, i.size as u32 * 8) } else { v };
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
                        let v = self.read(at, i.size);
                        let v = if i.signed { sext(v, i.size as u32 * 8) } else { v };
                        if i.wback { self.r[rn] = moved; }
                        put!(v)
                    }
                }
                Op::Ldrd | Op::Strd => {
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
                    let base = self.r[rn];
                    let mut at = if i.add { base } else { base.wrapping_sub(n) };
                    let after = if i.add { base.wrapping_add(n) } else { base.wrapping_sub(n) };
                    let mut list = i.imm & 0xFFFF;
                    if i.wback { self.r[rn] = after; }
                    while list != 0 {
                        let k = list.trailing_zeros() as usize;
                        list &= list - 1;
                        if i.op == Op::Stm {
                            let v = if k == rn { base } else { self.r[k] };
                            self.write(at, 4, v);
                        } else {
                            let v = self.read(at, 4);
                            if k == 15 { self.branch(v) } else { self.r[k] = v }
                        }
                        at = at.wrapping_add(4);
                    }
                }
                Op::Tbb | Op::Tbh => {
                    let base = reg!(rn);
                    let half = if i.op == Op::Tbb {
                        self.read(base + self.r[rm], 1)
                    } else {
                        self.read(base + self.r[rm] * 2, 2)
                    };
                    self.r[15] = pc + 4 + half * 2;
                }
                Op::B => self.r[15] = i.imm,
                Op::Bl => { self.r[14] = next | 1; self.r[15] = i.imm; }
                Op::Bx => { let t = reg!(rm); self.branch(t) }
                Op::Blx => { let t = self.r[rm]; self.r[14] = next | 1; self.branch(t) }
                Op::Cbz => if self.r[rn] == 0 { self.r[15] = i.imm },
                Op::Cbnz => if self.r[rn] != 0 { self.r[15] = i.imm },
                Op::Nop | Op::Cps | Op::Msr => {}
                Op::Mrs => self.r[rd] = 0,
                Op::It | Op::None | Op::Bad => {
                    self.r[15] = pc;
                    self.bad = Some((pc, self.fetch(pc) << 16 | self.fetch(pc + 2)));
                    return;
                }
            }
        }
    }

    /// Call a function with up to four register arguments plus stacked ones.
    pub fn call(&mut self, f: u32, args: &[u32], limit: u64) -> bool {
        self.r[13] = RAM + 0xF000;
        for (k, &a) in args.iter().enumerate() {
            if k < 4 { self.r[k] = a } else { self.write(self.r[13] + 4 * (k as u32 - 4), 4, a) }
        }
        self.r[14] = DONE | 1;
        self.r[15] = f & !1;
        self.run(limit);
        self.bad.is_none() && self.r[15] == DONE & !1
    }
}
