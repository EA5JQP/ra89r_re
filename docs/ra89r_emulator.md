# RA89R emulator (Renode)

`tools/emulator/` runs an unmodified application image on a model of the radio.
The firmware is the one the radio runs; the hardware around it is **our model**,
so a behaviour of that hardware seen here does not count as *verified*
(`docs/README.md`).

## Use

In a window that looks like the front of the radio, with clickable keys:

```sh
tools/emulator/gui.py firmware/build/Debug/ra89r_fw.bin --eeprom stock_eeprom.bin
```

Click a key on the drawing and hold for a long press; hovering names it and its
PC key.  The radio's F is the model's `MENU`, A/B is `EXIT` and # is `F`.  The
LED on top is green for receive and red for transmit.  PC keyboard: digits, Up,
Down, Enter = F (menu), Esc = A/B (exit), `#`, `*`, Space = PTT, F1/F2 = side
keys.  The window resizes.  `--pty` adds the console.  Needs GTK 4 for Python
and cairo (`python3-gobject`, `python3-cairo`).

The drawing (`face.py`) follows the pictures on the maker's product page; which
orange key is `PTT` and which round one is `SIDE1` is assumed, and the flush key
on the right and the knob do nothing.

The stock firmware runs too, from a decoded image (`tools/ra89r.py decode`).
It needs about 12 seconds of radio time to reach its main screen:

```sh
tools/emulator/gui.py stock.bin --eeprom stock_eeprom.bin --rf-trace rf.txt
tools/emulator/run.py stock.bin --eeprom stock_eeprom.bin --seconds 12 --keys "DOWN" --screen
tools/emulator/test_emulator.py --stock stock.bin
```

Without a window:

Needs Renode (tested: 1.17.1 portable, unpacked under `~/Apps/renode/`; or set
`RENODE=/path/to/renode`).

```sh
tools/emulator/run.py firmware/build/Debug/ra89r_fw.bin --eeprom stock_eeprom.bin
tools/emulator/run.py APP.bin --send i            # type at the console after boot
tools/emulator/run.py APP.bin --keys "MENU DOWN" --screen   # or --png FILE
tools/emulator/run.py APP.bin --rf-trace rf.txt   # every RF register write
tools/emulator/run.py APP.bin --pty /tmp/ra89r    # live console until Ctrl-C
tools/emulator/test_emulator.py                   # self-check
```

The app is placed at `0x08004000` in an erased flash and started from its vector
table.  `--eeprom` is read into memory and never written back.  With `--pty`,
the first `--seconds` run before the PTY appears.

## Without Renode: `ra89r-emu`

`tools/webemu/` is a second emulator, our own core and the same models, in Rust,
meant to run in a browser later
(`docs/superpowers/plans/2026-12-23-web-emulator.md`).  It is a command-line
program that needs neither Renode nor Python:

```sh
cd tools/webemu && cargo build --release
target/release/ra89r-emu APP.bin --eeprom ../../stock_eeprom.bin \
    -c "run 4; key MENU DOWN; signal 144.975 -70; run 2; screen"
```

Commands come from `-c` (separated by `;`) or from standard input, one per line:
`run`, `send`, `key`, `tap`, `down`/`up`, `signal`, `screen`, `png`, `uart`,
`reg`, `led`, `echo`, `serial`, `serve`, `speed`, `quit`; `--help` describes them.  The console output
not asked for with `uart` is printed at the end.  `--bootloader bootloader.bin`
starts from reset, `--rf-trace FILE` logs the RF writes, and the flash image is
never written back.  Failures (an unsupported instruction, a bad command) exit
non-zero.

`serial tcp PORT` or `serial pty PATH` (Linux) runs the radio in real time with
the console there, for other programs; add a number of seconds to stop by
itself.

`./test.py` runs the checks, `--stock STOCK.bin` adds the stock's.  The stock
boots too (single-precision FPU, without the fixed-point conversions); it never
sleeps, so it runs close to real time rather than many times faster.  Everything
below on what is modelled holds for both, except
that the CPU here is ours and TIM2/TIM4 only raise their update interrupt.

It counts Cortex-M4 cycles, roughly: 1 per instruction, 2 for a load or a taken
branch, 1+N for N registers, 6 for a divide (Renode: 1 per instruction).  This
is an estimate, not timed on the radio.

## In a browser

The radio as a web page: the drawing with clickable keys (the same PC keys as
`gui.py`), the signal, and the console.

```sh
cd tools/webemu && web/build.sh && cargo build --release
target/release/ra89r-emu APP.bin --eeprom ../../stock_eeprom.bin -c "serve 8000"
# open http://127.0.0.1:8000/
```

`serve` loads those images into the page and relays commands to it, so scripts
can drive the radio that is on screen; the answer is what the command printed:

```sh
curl -d 'key MENU DOWN' http://127.0.0.1:8000/cmd
curl -d 'screen' http://127.0.0.1:8000/cmd
```

The commands are the ones above except `png`, `serial`, `speed` and `quit`;
`speed` answers with the last second's, `face` returns a picture of the page's
radio as a data URL, and `click X Y` presses the drawing there.  One page at a
time.  `serve` listens on 127.0.0.1 only and refuses other web sites' requests;
any local program can use it.

Without `serve`, `web/` (after `web/build.sh`) is a static site: put it on any
web server and choose the images in the page.  They stay in the browser.  The
flash image is not saved.

The public copy is at <https://ea5jqp.github.io/ra89r_re/>, on the `gh-pages`
branch.  It starts `ra89r_fw` with an empty flash chip and types 145.500 and
433.500 into the two VFOs.  To update it, build the firmware, run
`tools/webemu/web/publish.sh OUT firmware/build/Debug/ra89r_fw.bin` and push
`OUT` to that branch.  The stock firmware, the bootloader and flash dumps are
never part of it, and the drawing carries no maker's badge.

`./web_test.py` checks the page in headless Firefox; `--stock` with the stock
image.  Chrome, Windows and phones have not been tried.

### One difference from Renode: what the stock writes to BK4815 `0x0B`

The stock's routine at `0x080069CA` hands the register *value* to a function
that takes a *pointer* (located in the disassembly, not verified on the radio),
so what reaches the chip is whatever memory holds at that address -- the last
time, address `0`, the flash alias, where the bootloader is.  `ra89r-emu` writes
those bytes (`0x9031` with `--bootloader`, `0xFFFF` without); Renode writes
`0x0000` there either way, although its monitor reads the bootloader at `0`.
Why was not found.  Every other RF write of a 12 s boot is the same.

## `.icf` files

Wherever a firmware image is taken (`ra89r-emu`, the page, the MCP `boot`), an
`.icf` update file works too (`src/icf.rs`; `tools/ra89r.py` is the authority on
the format).  The public page ships no maker's firmware: visitors bring their
own.

## MCP server

`tools/webemu/mcp.py` (stdlib only) lets an MCP client, such as an agent, drive
the radio.  Build the emulator, then register it, for example:

```sh
claude mcp add ra89r-emu -- python3 /path/to/ra89r_re/tools/webemu/mcp.py
```

It runs its own headless emulator.  With `--url http://127.0.0.1:8000/` it
drives the radio open in a browser instead (`serve`, above).  Tools: `boot`,
`press_keys`, `set_key`, `screen`, `set_signal`, `clear_signal`, `run`,
`console`, `read_register`.  `boot` reads whatever files the client names.

## The signal model

One signal can be on the air: a frequency, a level and optionally a CTCSS tone
or DCS code.  In the window it is the bottom row (Enter applies a field).
Elsewhere:

```sh
tools/emulator/run.py APP.bin --signal 144.975,-70,ctcss:88.5 --screen
# Renode monitor: sysbus.rfBus Signal "144.975" -70 "dcs:023N"
#                 sysbus.rfBus NoSignal
```

A chip hears it when tuned within 7.5 kHz.  What it then reads:

| | BK4829 | BK4815 |
|---|---|---|
| RSSI | `0x67` = (dBm + 160) x 2, floor 100 VHF / 58 UHF | `0x44<6:0>` = dBm + 126, floor 12 |
| noise | `0x65`, `0x63` fall as the level rises | `0x43` falls; SNR `0x44<13:8>` = dBm + 120 |
| squelch | `0x0C<1>` by the RSSI marks in `0x78`; interrupts in `0x02` | the firmware decides from the above |
| CTCSS | `0x68` measured tone; interrupt when within 3 Hz of `0x07` | `0x74` flags when within 1 Hz of `0x5B` |
| DCS | interrupt when the word in `0x08` matches, either polarity | `0x74` flags from `0x5F`/`0x60`; polarity in `0x5E<2>` |

The levels are straight lines through the few figures in `docs/`, **not
measurements**: do not read sensitivity or squelch thresholds off them.  There
is one signal, no interference, image, adjacent-channel leakage, shared front
end, modulation or audio; AM is treated like FM; the chips' frequency and tone
*scan* registers never find anything.

## What is modelled

| part | model |
|---|---|
| CPU, NVIC, SysTick, USART1/3 | Renode's own (USART1-3) |
| RCC | every oscillator, PLL, LSE and LSI ready at once; SWS follows SW |
| GPIO A-E | mode, ODR/BSRR/BRR, IDR; pins wired to the chip models |
| ADC1 | calibration bits self-clear |
| DMA1 | the keypad's ADC scan on whichever channel reads it, and memory-to-USART sends with their interrupt |
| ST7565 | page/column writes, display on/off, inverse; contrast ignored |
| keys | the ADC ladder levels from `driver/keypad.c`'s windows, PTT2 on PB9 |
| LEDs | PA13 red, PA14 green |
| SPI NOR (PY25Q16) | read, fast read, program, sector erase, ids; never busy |
| SPI1 | polled transfers to that flash (the stock; our firmware bit-bangs it) |
| BK4829 / BK4815 | read back the last write, 0 until then; id in `0x00`; status registers follow the signal model |
| TIM2, TIM4 | Renode's STM32 timer (the stock's interrupts) |
| TIM1/7, DAC, SYSCFG, PWR, EXTI, FLASH regs | storage only (no PWM, tone or backlight) |

Not modelled: the backlight, sound, BK1080, Bluetooth module, internal flash
programming, and anything analog.

Key changes reach the radio at least 200 ms (radio time) apart, so that a quick
click survives the firmware's debounce and its key beep, which blocks the main
loop.  Tapping faster than that queues up.

## State

2026-12-23: milestones 1, 2 and 5.  `ra89r_fw` (`develop` at `bdddbe8`) boots to
`boot complete`, loads the codeplug, draws the K1 GUI, follows key presses
through the menu, lights the TX LED while PTT or PTT2 is held, answers console
commands and passes its own flash write test.  The bootloader has not been
tried.

The `d` console command dumps the bring-up screen buffer, not the K1 GUI's, so
it prints a blank screen; use `--screen`.

With the signal model, `ra89r_fw` opens its squelch on either chip, gates audio
by CTCSS and DCS, and its range scan stops on the signal; the stock shows BUSY
and signal bars.  The stock's tone squelch has not been tried.

The stock image (RA89R V49) shows its splash and main screen, moves the VFO on
`DOWN`, prints its calibration debug lines on USART1 and programs both RF chips.
Its menus and PTT, and the window with the stock, have not been tried.  What it
needed beyond our firmware, as seen in the emulator (not on the radio):

- it halts on `4829 Error` unless the BK4829's register `0x00` reads as its id;
- it drives the SPI flash with SPI1 and fast read (`0x0B`);
- its splash waits on the TIM2 interrupt, and its serial output on the DMA's;
- it reads a few addresses below `0x08000000` (the boot alias of flash).
