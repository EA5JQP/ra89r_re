//! An emulator of the RA89R: the MCU, and models of what is wired to it.
pub mod chips;
pub mod cpu;
pub mod decode;
pub mod devices;
mod fpu;
pub mod periph;

/// The WebAssembly interface.  So far only what the speed check needs: copy
/// the files to the pointers, load, and run.  Not in native builds: the export
/// names are unmangled and would replace libc functions such as send().
#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::sync::Mutex;

    use crate::cpu::{Cpu, FLASH_LEN};
    use crate::devices::EEPROM_LEN;
    use crate::periph::CYCLES_PER_US;

    static CPU: Mutex<Option<Cpu>> = Mutex::new(None);
    static mut APP: [u8; FLASH_LEN] = [0; FLASH_LEN];
    static mut EEPROM: [u8; EEPROM_LEN] = [0xFF; EEPROM_LEN];

    #[no_mangle]
    pub extern "C" fn app_ptr() -> *mut u8 {
        &raw mut APP as *mut u8
    }
    #[no_mangle]
    pub extern "C" fn eeprom_ptr() -> *mut u8 {
        &raw mut EEPROM as *mut u8
    }
    /// Returns 0 when the image was accepted.
    #[no_mangle]
    pub extern "C" fn load(app_len: usize) -> u32 {
        // SAFETY: single-threaded; the host has finished writing both buffers.
        let (app, eeprom) = unsafe {
            (core::slice::from_raw_parts(&raw const APP as *const u8, app_len.min(FLASH_LEN)),
             core::slice::from_raw_parts(&raw const EEPROM as *const u8, EEPROM_LEN))
        };
        let mut cpu = Cpu::new();
        if cpu.boot(app, None).is_err() {
            return 1;
        }
        cpu.io.flash.memory.copy_from_slice(eeprom);
        *CPU.lock().unwrap() = Some(cpu);
        0
    }
    fn with<T>(f: impl FnOnce(&mut Cpu) -> T) -> T {
        f(CPU.lock().unwrap().as_mut().expect("load first"))
    }
    /// Advance the radio; returns the instructions executed, or -1 on a fault.
    #[no_mangle]
    pub extern "C" fn run(microseconds: u32) -> f64 {
        with(|c| {
            let (now, slept) = (c.now, c.slept);
            c.run(now + microseconds as u64 * CYCLES_PER_US);
            if c.fault.is_some() { -1.0 } else { ((c.now - now) - (c.slept - slept)) as f64 }
        })
    }
    /// Stop sleeping in WFI, so that the CPU spins: a busy load to measure.
    #[no_mangle]
    pub extern "C" fn spin() {
        with(|c| c.never_sleep = true)
    }
    /// Queue a key press, by its index in devices::KEYS.
    #[no_mangle]
    pub extern "C" fn tap(index: usize) {
        with(|c| {
            let name = crate::devices::KEYS[index].0;
            c.io.panel.queue(true, name);
            c.io.panel.queue(false, name);
        })
    }
}
