//! ra89r-emu: run a firmware image from the command line.
//!
//!     ra89r-emu APP.bin [--bootloader IMAGE] [--eeprom IMAGE] [--rf-trace FILE] [-c COMMANDS]
//!
//! Commands come from -c (separated by ";") or else from standard input, one
//! per line.  See docs/ra89r_emulator.md.
use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

mod serial;

use ra89remu::cpu::Cpu;
use ra89remu::devices::{is_key, EEPROM_LEN, FRAME_LEN};
use ra89remu::periph::CYCLES_PER_US;

const HELP: &str = "run SECONDS            advance the radio's time
send TEXT              type TEXT on the console, 0.1 s a character
key NAME...            press keys in turn, running as long as it takes
tap NAME...            only queue the presses; they happen during the next run
down NAME / up NAME    hold or release a key
signal MHZ DBM [TONE]  put a signal on the air (ctcss:88.5, dcs:023N)
signal off
screen                 print the display
png FILE               save the display
uart                   print the console output not yet printed
reg CHIP REGISTER      a transceiver register, e.g. reg 4829 0x47
serial tcp PORT [S]    run in real time with the console on a TCP port
serial pty PATH [S]    or on a PTY linked at PATH (Linux); for S seconds or
                       until interrupted
speed                  how fast it has run so far
quit";

struct Session {
    cpu: Cpu,
    printed: usize,
    wall: f64,
    trace: Option<std::fs::File>,
}

impl Session {
    fn run(&mut self, seconds: f64) -> Result<(), String> {
        let started = Instant::now();
        let end = self.cpu.now + (seconds * 1e6) as u64 * CYCLES_PER_US;
        // in slices, so that the trace reaches its file as the radio runs
        while self.cpu.now < end && self.cpu.fault.is_none() {
            self.cpu.run(end.min(self.cpu.now + 100_000 * CYCLES_PER_US));
            if let (Some(file), Some(text)) = (&mut self.trace, &mut self.cpu.io.rf.trace) {
                file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                text.clear();
            }
        }
        self.wall += started.elapsed().as_secs_f64();
        match &self.cpu.fault {
            Some(f) => Err(f.clone()),
            None => Ok(()),
        }
    }

    fn uart(&mut self) {
        let out = std::io::stdout();
        let mut out = out.lock();
        let _ = out.write_all(&self.cpu.io.console[self.printed..]);
        let _ = out.flush();
        self.printed = self.cpu.io.console.len();
    }

    /// Run in real time with the console connected to `port`.
    fn serve(&mut self, port: &mut dyn serial::Port, seconds: f64) -> Result<(), String> {
        const BYTE: u64 = 87 * CYCLES_PER_US; // one character at 115200
        const SLICE: u64 = 5_000 * CYCLES_PER_US;
        let (started, first) = (Instant::now(), self.cpu.now);
        let end = first.saturating_add((seconds * 1e6 * CYCLES_PER_US as f64) as u64);
        let mut incoming = std::collections::VecDeque::new();
        let mut bytes = Vec::new();
        let mut sent = self.cpu.io.console.len();
        while self.cpu.now < end {
            port.receive(&mut bytes);
            incoming.extend(bytes.drain(..));
            let slice_end = self.cpu.now + SLICE;
            while self.cpu.now < slice_end && self.cpu.fault.is_none() {
                let until = match incoming.pop_front() {
                    Some(b) => {
                        self.cpu.io.receive(0, b);
                        self.cpu.now + BYTE
                    }
                    None => slice_end,
                };
                self.cpu.run(until);
            }
            port.send(&self.cpu.io.console[sent..]);
            sent = self.cpu.io.console.len();
            if let Some(f) = &self.cpu.fault {
                return Err(f.clone());
            }
            let ahead = Duration::from_micros((self.cpu.now - first) / CYCLES_PER_US).saturating_sub(started.elapsed());
            std::thread::sleep(ahead);
        }
        self.printed = self.cpu.io.console.len(); // it went to the port
        Ok(())
    }

    /// Returns false to stop.
    fn command(&mut self, line: &str) -> Result<bool, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("bad command: {line}");
        let number = |w: &str| w.parse::<f64>().map_err(|_| bad());
        match words.as_slice() {
            [] => {}
            ["quit"] => return Ok(false),
            ["help"] => println!("{HELP}"),
            ["run", s] => self.run(number(s)?)?,
            ["send", ..] => {
                let text = line.trim_start().strip_prefix("send").unwrap().trim_start_matches(' ');
                for byte in text.bytes() {
                    self.cpu.io.receive(0, byte);
                    self.run(0.1)?;
                }
            }
            ["key", names @ ..] if !names.is_empty() => {
                for name in names {
                    if !is_key(name) {
                        return Err(format!("unknown key {name}"));
                    }
                    self.cpu.io.panel.queue(true, name);
                    self.cpu.io.panel.queue(false, name);
                }
                while self.cpu.io.panel.keys_pending() {
                    self.run(0.02)?;
                }
                self.run(0.2)?;
            }
            ["tap", names @ ..] => {
                for name in names {
                    if !is_key(name) {
                        return Err(format!("unknown key {name}"));
                    }
                    self.cpu.io.panel.queue(true, name);
                    self.cpu.io.panel.queue(false, name);
                }
            }
            [way @ ("down" | "up"), name] if is_key(name) => {
                self.cpu.io.panel.queue(*way == "down", name);
                self.run(0.05)?;
            }
            ["signal", "off"] => self.cpu.io.rf.no_signal(),
            ["signal", mhz, dbm, rest @ ..] => {
                let tone = rest.first().copied().unwrap_or("none");
                self.cpu.io.rf.set_signal(number(mhz)?, number(dbm)? as i32, tone)?;
            }
            ["screen"] => println!("{}", ascii_art(&self.cpu.io.panel.frame())),
            ["png", file] => std::fs::write(file, png(&self.cpu.io.panel.frame(), 4)).map_err(|e| e.to_string())?,
            ["uart"] => self.uart(),
            ["reg", chip, register] => {
                let chip = match *chip { "4829" => 0, "4815" => 1, _ => return Err(bad()) };
                let digits = register.trim_start_matches("0x");
                let register = usize::from_str_radix(digits, if digits.len() < register.len() { 16 } else { 10 }).map_err(|_| bad())?;
                println!("0x{:04X}", self.cpu.io.rf.get(chip, register & 0x7F));
            }
            ["serial", kind, at, rest @ ..] => {
                let seconds = match rest.first() { Some(s) => number(s)?, None => f64::INFINITY };
                match *kind {
                    "tcp" => {
                        let mut port = serial::Tcp::open(at.parse().map_err(|_| bad())?).map_err(|e| e.to_string())?;
                        self.serve(&mut port, seconds)?;
                    }
                    #[cfg(target_os = "linux")]
                    "pty" => {
                        let mut port = serial::Pty::open(at).map_err(|e| format!("{at}: {e}"))?;
                        self.serve(&mut port, seconds)?;
                    }
                    _ => return Err(bad()),
                }
            }
            ["speed"] => println!("{:.2} x real time; {:.0} million instructions/s",
                                  self.cpu.now as f64 / CYCLES_PER_US as f64 / 1e6 / self.wall,
                                  (self.cpu.now - self.cpu.slept) as f64 / 1e6 / self.wall),
            _ => return Err(bad()),
        }
        Ok(true)
    }
}

/// Two pixel rows per text line, as tools/emulator/panel.py draws it.
fn ascii_art(frame: &[u8; FRAME_LEN]) -> String {
    let lit = |x: usize, y: usize| frame[(y / 8) * 128 + x] >> (y % 8) & 1 != 0;
    let edge = format!("+{}+", "-".repeat(128));
    let mut out = vec![edge.clone()];
    for y in (0..64).step_by(2) {
        let row: String = (0..128).map(|x| match (lit(x, y), lit(x, y + 1)) {
            (false, false) => ' ',
            (true, false) => '\u{2580}',
            (false, true) => '\u{2584}',
            (true, true) => '\u{2588}',
        }).collect();
        out.push(format!("|{row}|"));
    }
    out.push(edge);
    out.join("\n")
}

/// The display as a PNG, stored (uncompressed) so that no library is needed.
fn png(frame: &[u8; FRAME_LEN], scale: usize) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |mut c, &b| {
            c ^= b as u32;
            for _ in 0..8 {
                c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
            }
            c
        })
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], body: &[u8]) {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(body);
        let sum = crc(&out[start..]);
        out.extend(sum.to_be_bytes());
    }
    let (w, h) = (128 * scale, 64 * scale);
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let lit = frame[(y / scale / 8) * 128 + x / scale] >> (y / scale % 8) & 1 != 0;
            raw.extend(if lit { [20, 30, 20] } else { [255, 170, 60] });
        }
    }
    let mut z = vec![0x78, 0x01];
    for (k, block) in raw.chunks(0xFFFF).enumerate() {
        z.push(((k + 1) * 0xFFFF >= raw.len()) as u8);
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend((w as u32).to_be_bytes());
    header.extend((h as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", b"");
    out
}

fn start() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut app, mut bootloader, mut eeprom, mut trace, mut commands) = (None, None, None, None, None);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--bootloader" => bootloader = Some(value()?),
            "--eeprom" => eeprom = Some(value()?),
            "--rf-trace" => trace = Some(value()?),
            "-c" => commands = Some(value()?),
            "-h" | "--help" => {
                println!("ra89r-emu APP.bin [--bootloader IMAGE] [--eeprom IMAGE] [--rf-trace FILE] [-c \"COMMAND; ...\"]\n\n{HELP}");
                return Ok(());
            }
            _ if app.is_none() && !a.starts_with('-') => app = Some(a),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let app = app.ok_or("no firmware image given")?;
    let read = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let mut cpu = Cpu::new();
    let bootloader = bootloader.map(|p| read(&p)).transpose()?;
    cpu.boot(&read(&app)?, bootloader.as_deref())?;
    if let Some(p) = eeprom {
        let data = read(&p)?;
        let n = data.len().min(EEPROM_LEN);
        cpu.io.flash.memory[..n].copy_from_slice(&data[..n]); // never written back
    }
    let trace = match trace {
        Some(p) => {
            cpu.io.rf.trace = Some(String::new());
            Some(std::fs::File::create(&p).map_err(|e| format!("{p}: {e}"))?)
        }
        None => None,
    };
    let mut session = Session { cpu, printed: 0, wall: 1e-9, trace };
    let result = (|| {
        if let Some(text) = commands {
            for line in text.split(';') {
                if !session.command(line)? {
                    break;
                }
            }
        } else {
            for line in std::io::stdin().lock().lines() {
                if !session.command(&line.map_err(|e| e.to_string())?)? {
                    break;
                }
            }
        }
        Ok(())
    })();
    session.uart(); // whatever was not asked for
    result
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ra89r-emu: {e}");
            ExitCode::FAILURE
        }
    }
}
