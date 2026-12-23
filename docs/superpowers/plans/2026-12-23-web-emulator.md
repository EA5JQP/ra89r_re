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

## Command-line interface (required)

The emulator must be callable from a shell, not only clicked.  One core and one
command set, with two front ends:

```
emu CLI (native build, no browser) ----\
                                        >-- commands --> core
browser page <-- WebSocket -- local bridge <-- emu CLI
```

- **Headless:** everything `run.py` does today -- boot an image and flash file,
  send console characters, press keys, set a signal, print or save the screen,
  log RF writes, exit non-zero on failure.  This is what tests and CI use.
- **Live page:** the same commands against a radio open in the browser.  A page
  cannot accept connections, so a small local bridge (`emu serve`) serves it
  and relays; without the bridge the page still works on its own.
- **Serial:** the console is exposed as a TCP port and, on Linux, a PTY, so
  `ra89r_flash.py`-style tools, CHIRP and the CAT scripts can talk to it.
- Commands are text lines (`key MENU`, `signal 144.975 -70`, `screen`,
  `run 2.0`), so any language can drive it.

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

### Step 1 results (2026-12-23)

Measured on an i7-8565U, `ra89r_fw`, both cores with the same stand-in
peripherals (register storage plus a few ready bits).  A real PY32F403 at
48 MHz runs very roughly 35-45 million instructions per second (estimate).

| | `cortex-emu` (C, native `gcc -O3`) | `STM32-emulator` (Rust, WASM in Node 24) |
|---|---|---|
| boots to the main loop, no faults | yes | yes |
| main loop, radio time / real time | 0.41 | about 4 (skips sleep) |
| busy loop, million instructions/s | 24 | 9 |
| what it needed | nothing | a patch for external peripherals; `enable_irqs`, `tb` |

- cortex-emu steps through sleep one cycle at a time and would be slower again
  as WASM.
- The Rust core's block translator barely engaged on the test loop (13 hits),
  with or without a peripheral write; why is not known.
- **Neither meets the speed target when the firmware is busy.**  The Rust core
  is usable for `ra89r_fw` only because that sleeps most of the time.
- **Not done:** the lockstep comparison with Renode, so neither core's accuracy
  is established; the stock firmware was not tried.
- Toolchain installed for the trial: Rust 1.100.1 in `~/Apps/rust` (with
  `RUSTUP_HOME`/`CARGO_HOME` set there; no shell profile changed).

### Follow-up: the Rust core's block translator (2026-12-23)

One focused attempt to make it help; it did not.  Test loops of 6-10
instructions, in Node, per `tbDiag()`:

- Default: the driver rejects blocks averaging under 600 instructions per run
  (`tbMinRun`), so almost all time stays in the interpreter (about 9 million/s).
- `tbMinRun: 0`: about 0.3-0.4 million/s.  Each block entry returns to
  JavaScript after about one loop pass and costs roughly 10 us.
- `flat: true` (its whole-loop mode): the same 0.2-0.3 million/s on the test
  loops; the firmware's main loop was unchanged.
- Branch-free, `cbz` and counted `bne` loop forms behaved alike.

Why the blocks do not chain was not found.  The author's game demo, where 65-72
million/s is reported, was not reproduced or tried.  Do not count on this core
for busy code.

### Speed prototype of our own core (2026-12-23): passes

`tools/webemu/proto/`: a Thumb-2 interpreter in Rust (about 600 lines, decoded
instruction cache), calling six real functions of `ra89r_fw` (screen blit, bus
read and write, text, line drawing, `sprintf`).  Registers r0, all of RAM and
every peripheral write matched `cortex-emu` after each of 18 calls.  Million
instructions per second, i7-8565U, machine otherwise quiet; gate 45:

| build | range over the six functions |
|---|---|
| native | 91-109 |
| WASM, Node 24 | 83-102 |
| WASM, headless Firefox 160 | 41-62 on the first pass, 55-69 after |

The prototype and its benchmark are in history (commit `705d1cb`); step 2
replaced them.

What it leaves out: interrupts and exceptions, SysTick, FPU, the rest of the
instruction set, real peripheral models (the blit writes a peripheral every
5-6 instructions, so their cost counts) and the stock firmware.  Firefox has
the least margin.  **Decision: build our own core**, keeping this gate on each
step.

### Step 2 results (2026-12-23): passes

`tools/webemu/` now boots `ra89r_fw` as a command-line program (`ra89r-emu`,
`docs/ra89r_emulator.md`): the CPU with exceptions, SysTick and sleep, and the
C# models ported.  `test.py` passes the eleven `ra89r_fw` checks of
`test_emulator.py`, plus the bootloader, PTY and TCP ones.  With the same
inputs and timing it draws the same screens as Renode and writes the same RF
registers in the same order; only the number of the BK4815's periodic mute
refreshes (`0x49`) differs.

Speed, WebAssembly, `node bench.mjs` / `bench-browser.py` (million
instructions/s; radio time against wall time):

| phase | Node 24 | headless Firefox 160 |
|---|---|---|
| main screen, CPU 4% busy | 80-84 (41 x) | 41-64 (21-32 x) |
| WFI ignored, CPU always busy (gate 45) | 90-91 (1.9 x) | 62-75 (1.3-1.6 x) |

The always-busy phase is the firmware's own polling loops, not the stock's mix,
which step 3 will show.  The stock stops at its first FPU instruction
(`vpush`): step 3 needs the FPU.  `emu serve` and the live page belong to
step 4.

### Step 3 results (2026-12-23): passes

The stock boots on `ra89r-emu` once the FPU was added (`src/fpu.rs`; FPU
exception stacking in `cpu.rs`).  `test.py --stock` passes; the screens match
Renode's for twelve key sequences and with a signal on the air, and so do the RF
writes but for BK4815 `0x0B` (`docs/ra89r_emulator.md`).

**Speed is the open problem for step 4.**  The stock never sleeps, so real time
needs 48 million instructions/s: Node 24 gave 59-73 (1.2-1.5 x), headless
Firefox 160 42-62 (0.9-1.3 x), native 78.  Firefox on this machine has no
margin, and a slower computer or a phone would run the stock slow.  No
optimisation has been tried.

### Step 4 results (2026-12-23): passes in Firefox

`tools/webemu/web/`: the WASM build in a worker, the radio drawn on a canvas,
keys, signal, console; `ra89r-emu ... -c "serve PORT"` serves it and relays
commands (long polling rather than a WebSocket).

Speed came from counting Cortex-M4 cycles instead of one per instruction
(`src/cpu.rs`): the stock now does 23-24 million instructions per radio second
instead of 48, which is also nearer the chip.  Unpaced, the stock then ran at
about 2 x real time in Node 24 and 1.7-1.9 x in headless Firefox 160 (machine
load 3-6).  In the page both firmwares hold 1.00 x (`web_test.py`).  Renode's
screens still match; the number of periodic RF writes now differs.

Not tried: Chrome, a phone, a desktop Firefox window.  Left for step 5: the
Retevis badge on the drawing.

### Step 5 (2026-12-23): published

GitHub Pages from the `gh-pages` branch (`web/publish.sh`): neutral label,
`ra89r_fw` bundled, empty flash; visitors load anything else themselves.  The
firmware in it is the 2026-12-23 build of `develop` at `bdddbe8`.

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
