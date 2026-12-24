//! ra89r-emu: run a firmware image from the command line.
//!
//!     ra89r-emu APP.bin [--bootloader IMAGE] [--eeprom IMAGE] [--rf-trace FILE] [-c COMMANDS]
//!
//! Commands come from -c (separated by ";") or else from standard input, one
//! per line.  --keep-going prints a failed command and reads the next, for a
//! program that drives this one.  See docs/ra89r_emulator.md.
use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

mod serial;
mod web;

use ra89remu::commands;
use ra89remu::cpu::Cpu;
use ra89remu::devices::{EEPROM_LEN, FRAME_LEN};
use ra89remu::periph::CYCLES_PER_US;

const HOST_HELP: &str = "png FILE               save the display
serial tcp PORT [S]    run in real time with the console on a TCP port
serial pty PATH [S]    or on a PTY linked at PATH (Linux); for S seconds or
                       until interrupted
serve PORT [S]         open the radio in a browser, and take these commands
                       from POST /cmd while it runs there
speed                  how fast it has run so far
quit";

struct Session {
    cpu: Cpu,
    printed: usize,
    wall: f64,
    trace: Option<std::fs::File>,
    /// The files loaded, for the web page to load the same.
    images: web::Images,
}

impl Session {
    fn flush_trace(&mut self) -> Result<(), String> {
        if let (Some(file), Some(text)) = (&mut self.trace, &mut self.cpu.io.rf.trace) {
            file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            text.clear();
        }
        Ok(())
    }

    fn print(&mut self, bytes: &[u8]) {
        let out = std::io::stdout();
        let mut out = out.lock();
        let _ = out.write_all(bytes);
        let _ = out.flush();
    }

    /// What has not been shown of the console.
    fn rest_of_console(&mut self) {
        let rest = self.cpu.io.console[self.printed..].to_vec();
        self.print(&rest);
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
        let started = Instant::now();
        let mut out = Vec::new();
        let handled = commands::command(&mut self.cpu, &mut self.printed, line, &mut out);
        self.wall += started.elapsed().as_secs_f64();
        self.print(&out);
        self.flush_trace()?;
        if !handled? {
            self.host_command(line)?;
        }
        Ok(line.trim() != "quit")
    }

    fn host_command(&mut self, line: &str) -> Result<(), String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("bad command: {line}");
        let seconds = |w: Option<&&str>| match w {
            Some(s) => s.parse::<f64>().map_err(|_| bad()),
            None => Ok(f64::INFINITY),
        };
        match words.as_slice() {
            ["quit"] => {}
            ["help"] => println!("{}\n{HOST_HELP}", commands::HELP),
            ["png", file] => std::fs::write(file, png(&self.cpu.io.panel.frame(), 4)).map_err(|e| e.to_string())?,
            ["serial", kind, at, rest @ ..] => {
                let seconds = seconds(rest.first())?;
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
            ["serve", port, rest @ ..] => {
                let port = port.parse().map_err(|_| bad())?;
                web::serve(port, &self.images, seconds(rest.first())?).map_err(|e| e.to_string())?;
            }
            ["speed"] => println!("{:.2} x real time; {:.0} million instructions/s",
                                  self.cpu.now as f64 / CYCLES_PER_US as f64 / 1e6 / self.wall,
                                  self.cpu.executed as f64 / 1e6 / self.wall),
            _ => return Err(bad()),
        }
        Ok(())
    }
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
    let mut keep_going = false;
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--bootloader" => bootloader = Some(value()?),
            "--eeprom" => eeprom = Some(value()?),
            "--keep-going" => keep_going = true,
            "--rf-trace" => trace = Some(value()?),
            "-c" => commands = Some(value()?),
            "-h" | "--help" => {
                println!("ra89r-emu APP.bin [--bootloader IMAGE] [--eeprom IMAGE] [--rf-trace FILE] [--keep-going] [-c \"COMMAND; ...\"]\n\n{}\n{HOST_HELP}", commands::HELP);
                return Ok(());
            }
            _ if app.is_none() && !a.starts_with('-') => app = Some(a),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    // without an image there is only the page to serve: the user loads one there
    if app.is_none() {
        let words: Vec<&str> = commands.as_deref().unwrap_or("").split_whitespace().collect();
        if let ["serve", port] = words.as_slice() {
            let port = port.parse().map_err(|_| "bad port")?;
            return web::serve(port, &web::Images::default(), f64::INFINITY).map_err(|e| e.to_string());
        }
    }
    let app = app.ok_or("no firmware image given")?;
    let read = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let mut cpu = Cpu::new();
    let bootloader = bootloader.map(|p| read(&p)).transpose()?;
    let app = read(&app)?;
    cpu.boot(&app, bootloader.as_deref())?;
    let eeprom = eeprom.map(|p| read(&p)).transpose()?;
    if let Some(data) = &eeprom {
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
    let images = web::Images { app: Some(app), eeprom, bootloader };
    let mut session = Session { cpu, printed: 0, wall: 1e-9, trace, images };
    let result = (|| {
        if let Some(text) = commands {
            for line in text.split(';') {
                if !session.command(line)? {
                    break;
                }
            }
        } else {
            for line in std::io::stdin().lock().lines() {
                match session.command(&line.map_err(|e| e.to_string())?) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(e) if keep_going => session.print(format!("error: {e}\n").as_bytes()),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    })();
    session.rest_of_console(); // whatever was not asked for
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
