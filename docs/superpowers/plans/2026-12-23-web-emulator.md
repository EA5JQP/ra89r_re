# RA89R emulator in a web browser -- plan (2026-12-23)

Status: proposal.  Nothing here is built.

## Goal

A static web page showing the radio front (as `tools/emulator/face.py` draws
it) that runs `ra89r_fw` or the stock V49 **binary**, entirely in the browser:
no install, no server, Linux, Windows, macOS and tablets alike.

Done means: both firmwares boot, the screen, keys, LEDs and signal controls
behave as in the Renode emulator, and it runs at real-time speed.

Not goals: audio, Bluetooth, transmit RF, cycle-accurate timing.

## Options

| | runs the stock | work | main drawback |
|---|---|---|---|
| A. Compile our C sources to WASM (as `preview_k1` does on a PC) | no | small | not the real binary; drivers are stubbed |
| B. A Cortex-M4 interpreter in WASM plus our peripheral models | yes | large | we own the CPU accuracy |
| C. Keep Renode on a server, browser as a remote screen | yes | medium | needs a server per user; not WebAssembly |

**Proposed: B.**  A cannot run the stock, C needs hosting.  No WebAssembly
build of Renode turned up in a search, and porting it (.NET plus its own C
translation core) is not attempted here.

## Design

```
page (main thread)          Web Worker
  face, keys, signal  <-->  WASM: CPU + peripherals + chip models
  file pickers              (runs in slices, posts the frame every 20 ms)
```

- **CPU:** Thumb-2, exceptions/NVIC, and single-precision FPU.  `ra89r_fw`
  showed no FPU instructions in its disassembly; the stock has up to 84
  matches in a linear one (some may be data), so it needs at least a subset.
- **Peripherals inside WASM, not JavaScript.**  The buses are bit-banged, so
  almost every step is a GPIO access; a WASM-to-JS call on each would be slow.
- **Port from** `ra89r_peripherals.cs` and `ra89r_rf.cs` (about 1200 lines):
  RCC, GPIO, ADC, DMA, SPI, SPI flash, UARTs, timers, panel, keys, both
  transceivers.  SysTick and NVIC come with the CPU.
- **Speed:** the part runs at 48 MHz, so aim for 50 million instructions per
  second or better; sleep loops can be skipped ahead.
- **Files:** the user picks the firmware and flash image in the page; they stay
  in the browser.  Flash writes go to browser storage.

## CPU core: decide by trial (step 1)

| candidate | for | against (from their READMEs, not tried) |
|---|---|---|
| `danish9661/STM32-emulator` (Rust, MIT) | claims VFPv4-SP and about 230 MIPS | young, claims unverified, peripherals are STM32F407's |
| `Jozo132/cortex-emu` (C99, MIT) | portable C, honest coverage tables, register callbacks | says instruction and FPU coverage are partial |
| our own | exactly what we need | the most work, every bug is ours |

What makes this testable: **Renode is the reference.**  Run the same binary in
both, log the register state per instruction (or per exception) and stop at the
first difference.  A candidate is accepted when both firmwares match to the
main screen and it reaches the speed target.  If neither does, write our own
core against the same harness.

## Steps, each with its gate

1. **Spike.**  Load flash, run each candidate with stub peripherals.
   Gate: a chosen core, a lockstep match up to the first peripheral access, and
   a measured speed in Chrome and Firefox.
2. **`ra89r_fw` boots natively.**  Same core and models built as a PC program.
   Gate: the existing checks in `test_emulator.py` pass against it.
3. **Stock boots.**  Gate: the stock checks pass.
4. **Browser.**  WASM build, worker, face on a canvas, keys, signal controls.
   Gate: both firmwares usable at real-time speed.
5. **Publish** as a static site (GitHub Pages).

Code goes in `tools/webemu/`.  Needs a toolchain not installed here: Emscripten
(C) or Rust with `wasm-pack`, depending on step 1.

## Decisions for the owner

- **Replace Renode or keep both?**  Two sets of peripheral models will drift.
  Proposed: keep Renode until step 3 passes, then drop it, since the native
  build serves the scripts and tests (and runs on Windows too).
- **Publish or keep private?**  A public page must not ship the stock firmware
  (not ours to distribute) or `stock_eeprom.bin` (one radio's codeplug and
  calibration).  Visitors would load their own; `ra89r_fw` can be bundled with
  a blank or synthetic flash image.  The drawing also imitates the Retevis
  badge, which is better replaced by a neutral label on a public page.

## Risks

- A wrong instruction shows up as a strange firmware fault; the lockstep
  harness is the defence, and it only covers paths actually run.
- Interpreter speed on phones may fall short of real time.
- A pass here says nothing about the radio: it stays emulator evidence.
