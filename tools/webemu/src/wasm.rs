//! Plain exports, no bindings generator: the host copies bytes into buffers
//! here and reads results from `output`.
use std::sync::Mutex;

use crate::commands;
use crate::cpu::{Cpu, FLASH_LEN};
use crate::devices::{EEPROM_LEN, FRAME_LEN, KEYS};
use crate::periph::CYCLES_PER_US;

struct Radio {
    cpu: Option<Cpu>,
    printed: usize, // console bytes handed over by the "uart" command
    taken: usize,   // and by console()
    output: Vec<u8>,
}

static RADIO: Mutex<Radio> = Mutex::new(Radio { cpu: None, printed: 0, taken: 0, output: Vec::new() });
// an .icf is hex text, a bit over twice the size of the image in it
const APP_LEN: usize = 3 * FLASH_LEN;
static mut APP: [u8; APP_LEN] = [0; APP_LEN];
static mut BOOTLOADER: [u8; 0x4000] = [0; 0x4000];
// zero, not erased: a 2 MB block of 0xFF would be stored in the .wasm file
static mut EEPROM: [u8; EEPROM_LEN] = [0; EEPROM_LEN];
static mut INPUT: [u8; 256] = [0; 256];
static mut FRAME: [u8; FRAME_LEN] = [0; FRAME_LEN];

#[no_mangle]
pub extern "C" fn app_ptr() -> *mut u8 {
    &raw mut APP as *mut u8
}
#[no_mangle]
pub extern "C" fn bootloader_ptr() -> *mut u8 {
    &raw mut BOOTLOADER as *mut u8
}
#[no_mangle]
pub extern "C" fn eeprom_ptr() -> *mut u8 {
    &raw mut EEPROM as *mut u8
}
#[no_mangle]
pub extern "C" fn input_ptr() -> *mut u8 {
    &raw mut INPUT as *mut u8
}

/// Load what was copied into the buffers and reset.  Returns 0 when accepted;
/// otherwise the output says why.
#[no_mangle]
pub extern "C" fn load(app_len: usize, bootloader_len: usize, eeprom_len: usize) -> u32 {
    // SAFETY: single-threaded; the host has finished writing the buffers.
    let (app, bootloader, eeprom) = unsafe {
        (core::slice::from_raw_parts(&raw const APP as *const u8, app_len.min(APP_LEN)),
         core::slice::from_raw_parts(&raw const BOOTLOADER as *const u8, bootloader_len.min(0x4000)),
         core::slice::from_raw_parts(&raw const EEPROM as *const u8, eeprom_len.min(EEPROM_LEN)))
    };
    let mut cpu = Cpu::new();
    if let Err(e) = cpu.boot(app, (!bootloader.is_empty()).then_some(bootloader)) {
        RADIO.lock().unwrap().output = e.into_bytes();
        return 1;
    }
    cpu.io.flash.memory[..eeprom.len()].copy_from_slice(eeprom); // the rest stays erased
    let mut radio = RADIO.lock().unwrap();
    *radio = Radio { cpu: Some(cpu), printed: 0, taken: 0, output: Vec::new() };
    0
}

fn with<T>(f: impl FnOnce(&mut Radio, &mut Cpu) -> T) -> T {
    let mut radio = RADIO.lock().unwrap();
    let mut cpu = radio.cpu.take().expect("load first");
    let result = f(&mut radio, &mut cpu);
    radio.cpu = Some(cpu);
    result
}

/// Advance the radio; returns the instructions executed, or -1 on a fault.
#[no_mangle]
pub extern "C" fn run(microseconds: u32) -> f64 {
    with(|_, c| {
        let before = c.executed;
        c.run(c.now + microseconds as u64 * CYCLES_PER_US);
        if c.fault.is_some() { -1.0 } else { (c.executed - before) as f64 }
    })
}

/// Stop sleeping in WFI, so that the CPU spins: a busy load to measure.
#[no_mangle]
pub extern "C" fn spin() {
    with(|_, c| c.never_sleep = true)
}

/// Hold or release a key, by its index in devices::KEYS; one past them is PTT2.
#[no_mangle]
pub extern "C" fn key(index: usize, down: u32) {
    with(|_, c| c.io.panel.queue(down != 0, KEYS.get(index).map_or("PTT2", |k| k.0)))
}

/// A character typed on the console.
#[no_mangle]
pub extern "C" fn receive(byte: u8) {
    with(|_, c| c.io.receive(0, byte))
}

/// The 1025-byte frame: the panel and the LEDs.
#[no_mangle]
pub extern "C" fn frame() -> *const u8 {
    with(|_, c| {
        // SAFETY: single-threaded.
        unsafe { *(&raw mut FRAME) = c.io.panel.frame() };
    });
    &raw const FRAME as *const u8
}

/// Carry out the command of `len` bytes in the input buffer; its text is in
/// the output.  Returns 0 if it worked.
#[no_mangle]
pub extern "C" fn command(len: usize) -> u32 {
    with(|radio, c| {
        // SAFETY: single-threaded.
        let line = unsafe { core::slice::from_raw_parts(&raw const INPUT as *const u8, len.min(256)) };
        let line = String::from_utf8_lossy(line);
        let mut out = Vec::new();
        let result = match commands::command(c, &mut radio.printed, &line, &mut out) {
            Ok(true) => Ok(()),
            Ok(false) if line.trim() == "help" => {
                out.extend(commands::HELP.bytes());
                Ok(())
            }
            Ok(false) => Err(format!("bad command: {line}")),
            Err(e) => Err(e),
        };
        let code = result.is_err() as u32;
        if let Err(e) = result {
            out.extend(e.bytes());
        }
        radio.output = out;
        code
    })
}

/// Put the console output not yet taken in the output.
#[no_mangle]
pub extern "C" fn console() {
    with(|radio, c| {
        radio.output = c.io.console[radio.taken..].to_vec();
        radio.taken = c.io.console.len();
    })
}

/// What stopped the CPU, if anything.
#[no_mangle]
pub extern "C" fn fault() {
    with(|radio, c| radio.output = c.fault.clone().unwrap_or_default().into_bytes())
}

#[no_mangle]
pub extern "C" fn output_ptr() -> *const u8 {
    RADIO.lock().unwrap().output.as_ptr()
}
#[no_mangle]
pub extern "C" fn output_len() -> usize {
    RADIO.lock().unwrap().output.len()
}
