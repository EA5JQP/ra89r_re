pub mod cpu;
pub mod work;

use std::sync::Mutex;

static STATE: Mutex<Option<work::Bench>> = Mutex::new(None);
static mut IMAGE: [u8; cpu::FLASH_LEN] = [0; cpu::FLASH_LEN];

// The WebAssembly interface: copy the .bin to image_ptr(), then call these.
#[no_mangle]
pub extern "C" fn image_ptr() -> *mut u8 {
    &raw mut IMAGE as *mut u8
}
#[no_mangle]
pub extern "C" fn load(len: usize) {
    // SAFETY: single-threaded; the host has finished writing the image.
    let image = unsafe { core::slice::from_raw_parts(&raw const IMAGE as *const u8, len) };
    *STATE.lock().unwrap() = Some(work::Bench::new(image));
}
/// Run workload `k` `reps` times; returns instructions executed, or -1.
#[no_mangle]
pub extern "C" fn run(k: usize, reps: u32) -> f64 {
    let mut state = STATE.lock().unwrap();
    let bench = state.as_mut().unwrap();
    let before = bench.cpu.count;
    for _ in 0..reps {
        if !bench.one(k) {
            return -1.0;
        }
    }
    (bench.cpu.count - before) as f64
}
#[no_mangle]
pub extern "C" fn count() -> usize {
    work::NAMES.len()
}
