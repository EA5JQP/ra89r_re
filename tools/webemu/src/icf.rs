//! The .icf firmware container, decoding only.  tools/ra89r.py is the
//! authority on the format; its docstring explains it.
//!
//! One record per line, in hex: a 6-byte header XOR'd with the radio family's
//! baseline, then the payload and a check byte XOR'd with a key made from the
//! header.  A record is valid when header, payload and check sum to zero.

/// Whether a file is an .icf rather than a raw image: hex text throughout.
pub fn looks_like(data: &[u8]) -> bool {
    !data.is_empty() && data.iter().all(|b| b.is_ascii_hexdigit() || matches!(b, b'\r' | b'\n' | b' ' | b'\t' | b'n'))
}

fn unhex(line: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16);
    if line.len() % 2 != 0 {
        return None;
    }
    line.chunks(2).map(|p| Some((digit(p[0])? * 16 + digit(p[1])?) as u8)).collect()
}

// (flash address, payload) of a record, if it is valid under `baseline`
fn record(raw: &[u8], baseline: u8) -> Option<(u32, Vec<u8>)> {
    if raw.len() < 8 {
        return None;
    }
    let mut h = [0u8; 6];
    for (out, &b) in h.iter_mut().zip(raw) {
        *out = b ^ baseline;
    }
    let length = (h[0] as usize) << 8 | h[1] as usize;
    if raw.len() != length + 7 {
        return None;
    }
    let key = h.iter().fold(baseline, |k, &b| k ^ b);
    let plain: Vec<u8> = raw[6..].iter().map(|&b| b ^ key).collect();
    if h.iter().chain(&plain).fold(0u8, |sum, &b| sum.wrapping_add(b)) != 0 {
        return None;
    }
    let address = ((h[2] as u32) << 16 | (h[3] as u32) << 8 | h[4] as u32).wrapping_mul(0x100);
    Some((address, plain[..length].to_vec()))
}

/// The image in an .icf, which must be an application: starting at `base` and
/// no longer than `limit`.  Gaps between records read as erased flash.
pub fn decode(data: &[u8], base: u32, limit: usize) -> Result<Vec<u8>, String> {
    let lines: Vec<Vec<u8>> = data
        .split(|&b| b == b'\r' || b == b'\n')
        .map(|l| l.trim_ascii())
        .map(|l| &l[l.iter().take_while(|&&b| b == b'n').count()..])
        .filter(|l| l.len() >= 2)
        .map(|l| unhex(l).ok_or("the .icf has a line that is not hex"))
        .collect::<Result<_, _>>()?;
    if lines.is_empty() {
        return Err("no records in the .icf".into());
    }
    // RA89R, UV8800, TH9000D first, then anything
    let records = [0x66u8, 0x88, 0x90]
        .into_iter()
        .chain(0..=255)
        .find_map(|baseline| lines.iter().map(|l| record(l, baseline)).collect::<Option<Vec<_>>>())
        .ok_or("the .icf is damaged: its records do not check")?;
    let lowest = records.iter().map(|r| r.0).min().unwrap_or(0);
    if lowest != base {
        return Err(format!("the .icf loads at {lowest:08x}; this radio's application starts at {base:08x}"));
    }
    let mut image = Vec::new();
    for (address, payload) in records {
        let at = (address - base) as usize;
        let end = at.checked_add(payload.len()).filter(|&e| e <= limit).ok_or("the .icf does not fit in flash")?;
        if image.len() < end {
            image.resize(end, 0xFF);
        }
        image[at..end].copy_from_slice(&payload);
    }
    Ok(image)
}
