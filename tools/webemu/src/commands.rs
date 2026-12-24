//! The text commands, shared by the command-line program and the web page.
//! What needs the host (files, sockets, clocks) is added by each of them.
use crate::cpu::Cpu;
use crate::devices::{is_key, FRAME_LEN};
use crate::periph::CYCLES_PER_US;

pub const HELP: &str = "run SECONDS            advance the radio's time
send TEXT              type TEXT on the console, 0.1 s a character
key NAME...            press keys in turn, running as long as it takes
tap NAME...            only queue the presses; they happen during the next run
down NAME / up NAME    hold or release a key
signal MHZ DBM [TONE]  put a signal on the air (ctcss:88.5, dcs:023N)
signal off
screen                 print the display
uart                   print the console output not yet printed
reg CHIP REGISTER      a transceiver register, e.g. reg 4829 0x47
led                    which LEDs are lit: red is transmit, green receive
echo TEXT              print TEXT";

pub fn run(cpu: &mut Cpu, seconds: f64) -> Result<(), String> {
    cpu.run(cpu.now + (seconds * 1e6) as u64 * CYCLES_PER_US);
    match &cpu.fault {
        Some(f) => Err(f.clone()),
        None => Ok(()),
    }
}

/// Carry out one line, adding what it prints to `out`.  `printed` is how much
/// of the console output has been shown.  Ok(false): not one of these commands.
pub fn command(cpu: &mut Cpu, printed: &mut usize, line: &str, out: &mut Vec<u8>) -> Result<bool, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let bad = || format!("bad command: {line}");
    let number = |w: &str| w.parse::<f64>().map_err(|_| bad());
    let known = |names: &[&str]| match names.iter().find(|n| !is_key(n)) {
        Some(n) => Err(format!("unknown key {n}")),
        None => Ok(()),
    };
    let queue = |cpu: &mut Cpu, names: &[&str]| {
        for name in names {
            cpu.io.panel.queue(true, name);
            cpu.io.panel.queue(false, name);
        }
    };
    match words.as_slice() {
        [] => {}
        ["run", s] => run(cpu, number(s)?)?,
        ["send", ..] => {
            let text = line.trim_start().strip_prefix("send").unwrap_or("").trim_start_matches(' ');
            for byte in text.bytes() {
                cpu.io.receive(0, byte);
                run(cpu, 0.1)?;
            }
        }
        ["key", names @ ..] if !names.is_empty() => {
            known(names)?;
            queue(cpu, names);
            while cpu.io.panel.keys_pending() {
                run(cpu, 0.02)?;
            }
            run(cpu, 0.2)?;
        }
        ["tap", names @ ..] => {
            known(names)?;
            queue(cpu, names);
        }
        [way @ ("down" | "up"), name] => {
            known(&[name])?;
            cpu.io.panel.queue(*way == "down", name);
            run(cpu, 0.05)?;
        }
        ["signal", "off"] => cpu.io.rf.no_signal(),
        ["signal", mhz, dbm, rest @ ..] => {
            let tone = rest.first().copied().unwrap_or("none");
            cpu.io.rf.set_signal(number(mhz)?, number(dbm)? as i32, tone)?;
        }
        ["screen"] => {
            out.extend(ascii_art(&cpu.io.panel.frame()).into_bytes());
            out.push(b'\n');
        }
        ["led"] => out.extend(match (cpu.io.panel.red, cpu.io.panel.green) {
            (false, false) => "off\n",
            (true, false) => "red\n",
            (false, true) => "green\n",
            (true, true) => "red green\n",
        }.bytes()),
        ["echo", words @ ..] => out.extend(format!("{}\n", words.join(" ")).into_bytes()),
        ["uart"] => {
            out.extend(&cpu.io.console[*printed..]);
            *printed = cpu.io.console.len();
        }
        ["reg", chip, register] => {
            let chip = match *chip { "4829" => 0, "4815" => 1, _ => return Err(bad()) };
            let digits = register.trim_start_matches("0x");
            let radix = if digits.len() < register.len() { 16 } else { 10 };
            let register = usize::from_str_radix(digits, radix).map_err(|_| bad())?;
            out.extend(format!("0x{:04X}\n", cpu.io.rf.get(chip, register & 0x7F)).into_bytes());
        }
        _ => return Ok(false),
    }
    Ok(true)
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
