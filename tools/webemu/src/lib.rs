//! An emulator of the RA89R: the MCU, and models of what is wired to it.
pub mod chips;
pub mod commands;
pub mod cpu;
pub mod decode;
pub mod devices;
pub mod icf;
mod fpu;
pub mod periph;

/// The WebAssembly interface, used by web/worker.js.  Not in native builds:
/// the export names are unmangled and would replace libc functions.
#[cfg(target_arch = "wasm32")]
mod wasm;
