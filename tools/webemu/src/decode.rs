//! Thumb / Thumb-2 decoding into a fixed record, so that execution does no
//! bit picking.  Covers what the two firmwares have executed; the rest
//! decodes as `Bad` and stops the machine.  FPU instructions are left to fpu.rs.  No DSP yet.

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
    Wfi, Svc, Bkpt, Ssat, Usat, Strex, Sxtah, Uxtah, Sxtab, Uxtab, Umaal, Revsh, Smulxy, Smlaxy, Fpu,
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

pub const EMPTY: Insn = Insn {
    op: Op::None, cond: 14, s: false, len: 2, rd: 0, rn: 0, rm: 0, ra: 0, shift: 0, amount: 0,
    has_rm: false, carry: 0, size: 4, signed: false, index: true, add: true, wback: false, imm: 0,
};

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

pub fn decode16(h: u32, pc: u32, in_it: bool) -> Insn {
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
            6 => { i.op = Op::Cps; i.imm = h & 0x13; }
            14 => i.op = Op::Bkpt,
            10 => { i.op = match bits(h, 7, 6) { 0 => Op::Rev, 1 => Op::Rev16, 3 => Op::Revsh, _ => Op::Bad }; i.rd = lo(0); i.rm = lo(3); }
            15 => if h & 0xF != 0 { i.op = Op::It; i.imm = h & 0xFF; } else { i.op = if matches!(h, 0xBF20 | 0xBF30) { Op::Wfi } else { Op::Nop }; },
            _ => i.op = Op::Bad,
        },
        24 => { i.op = Op::Stm; i.rn = lo(8); i.imm = h & 0xFF; i.wback = true; }
        25 => { i.op = Op::Ldm; i.rn = lo(8); i.imm = h & 0xFF; i.wback = h & (1 << ((h >> 8) & 7)) == 0; }
        26 | 27 => {
            let c = bits(h, 11, 8);
            if c == 15 { i.op = Op::Svc; i.imm = h & 0xFF; } else if c == 14 { i.op = Op::Bad; } else { i.op = Op::B; i.cond = c as u8; i.imm = pc.wrapping_add(4).wrapping_add(sext(h & 0xFF, 8) << 1); }
        }
        28 => { i.op = Op::B; i.imm = pc.wrapping_add(4).wrapping_add(sext(h & 0x7FF, 11) << 1); }
        _ => i.op = Op::Bad,
    }
    i
}

pub fn decode32(h1: u32, h2: u32, pc: u32) -> Insn {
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
                0x10 | 0x12 | 0x18 | 0x1A => {
                    i.op = if h1 & 0x80 != 0 { Op::Usat } else { Op::Ssat };
                    i.imm = h2 & 0x1F;
                    i.shift = if h1 & 0x20 != 0 { 2 } else { 0 };
                    i.amount = shamt as u8;
                }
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
    } else if h1 & 0xFFF0 == 0xE850 || h1 & 0xFFF0 == 0xE840 {
        // LDREX / STREX: one core, so the store always succeeds
        i.op = if h1 & 0x10 != 0 { Op::Ldr } else { Op::Strex };
        i.rd = rt as u8; i.rn = rn as u8; i.ra = rd as u8; i.imm = (h2 & 0xFF) * 4;
    } else if (h1 & 0xFFF0 == 0xE8D0 || h1 & 0xFFF0 == 0xE8C0) && h2 & 0xE0 == 0x40 {
        i.op = if h1 & 0x10 != 0 { Op::Ldr } else { Op::Strex };
        i.size = if h2 & 0x10 != 0 { 2 } else { 1 };
        i.rd = rt as u8; i.rn = rn as u8; i.ra = rm as u8;
    } else if h1 >> 10 == 0b111011 && h2 & 0x0E00 == 0x0A00 {
        // coprocessors 10 and 11: the FPU picks it apart when it runs
        i.op = Op::Fpu;
        i.imm = h1 << 16 | h2;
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
        } else if h2 & 0xF0C0 == 0xF080 && h1 & 0x80 == 0 {
            i.op = match bits(h1, 6, 4) { 0 => Op::Sxtah, 1 => Op::Uxtah, 4 => Op::Sxtab, 5 => Op::Uxtab, _ => Op::Bad };
            i.amount = (bits(h2, 5, 4) * 8) as u8;
        } else if h1 & 0xFFF0 == 0xFAB0 {
            i.op = Op::Clz;
        } else if h1 & 0xFFF0 == 0xFA90 {
            i.op = match bits(h2, 5, 4) { 0 => Op::Rev, 1 => Op::Rev16, 2 => Op::Rbit, _ => Op::Bad };
        }
    } else if h1 >> 7 == 0b111110110 {
        i.rd = rd as u8; i.rn = rn as u8; i.rm = rm as u8; i.ra = rt as u8; i.has_rm = true;
        if bits(h1, 6, 4) == 1 && h2 & 0xC0 == 0 {
            // SMULBB and friends: imm says which halves
            i.op = if rt == 15 { Op::Smulxy } else { Op::Smlaxy };
            i.imm = bits(h2, 5, 4);
        } else if bits(h1, 6, 4) == 0 {
            i.op = match bits(h2, 7, 4) { 0 => if rt == 15 { Op::Mul } else { Op::Mla }, 1 => Op::Mls, _ => Op::Bad };
        }
    } else if h1 >> 7 == 0b111110111 {
        i.rd = rt as u8; i.ra = rd as u8; i.rn = rn as u8; i.rm = rm as u8;
        i.op = match (bits(h1, 6, 4), bits(h2, 7, 4)) {
            (0, 0) => Op::Smull, (1, 15) => Op::Sdiv, (2, 0) => Op::Umull, (3, 15) => Op::Udiv,
            (4, 0) => Op::Smlal, (6, 0) => Op::Umlal, (6, 6) => Op::Umaal, _ => Op::Bad,
        };
        if matches!(i.op, Op::Sdiv | Op::Udiv) { i.rd = rd as u8; }
    }
    i
}

