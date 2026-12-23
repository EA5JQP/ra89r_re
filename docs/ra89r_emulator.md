# RA89R emulator (Renode)

`tools/emulator/` runs an unmodified application image on a model of the radio.
It checks the firmware against **our model**, so nothing seen here counts as
*verified* (`docs/README.md`).

## Use

In a window, with clickable keys:

```sh
tools/emulator/gui.py firmware/build/Debug/ra89r_fw.bin --eeprom stock_eeprom.bin
```

Hold a button for a long press.  PC keyboard: digits, Up, Down, Enter = F
(menu), Esc = A/B (exit), `#`, `*`, Space = PTT, F1/F2 = side keys.  `--pty` adds
the console.  Needs GTK 4 for Python (`python3-gobject`).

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

## What is modelled

| part | model |
|---|---|
| CPU, NVIC, SysTick, USART1/3 | Renode's own |
| RCC | every oscillator/PLL ready at once; SWS follows SW |
| GPIO A-E | mode, ODR/BSRR/BRR, IDR; pins wired to the chip models |
| ADC1 | calibration bits self-clear |
| DMA1 | channel 1 only: idle keypad levels and a battery reading |
| ST7565 | page/column writes, display on/off, inverse; contrast ignored |
| keys | the ADC ladder levels from `driver/keypad.c`'s windows, PTT2 on PB9 |
| LEDs | PA13 red, PA14 green |
| SPI NOR (PY25Q16) | read, program, sector erase, ids; never busy |
| BK4829 / BK4815 | register files: read back the last write, 0 until then |
| TIM1/4/7, DAC, SYSCFG, FLASH regs | storage only (no PWM, tone or backlight) |

Not modelled: the backlight, sound, BK1080, Bluetooth module, internal flash
programming, and anything RF or analog.  RSSI and squelch registers read 0
unless set with `sysbus.rfBus SetRegister 4829 0x67 <value>` in the monitor.

Key changes reach the radio at least 200 ms (radio time) apart, so that a quick
click survives the firmware's debounce and its key beep, which blocks the main
loop.  Tapping faster than that queues up.

## State

2026-12-23: milestones 1 and 2.  `ra89r_fw` (`develop` at `bdddbe8`) boots to
`boot complete`, loads the codeplug, draws the K1 GUI, follows key presses
through the menu, lights the TX LED while PTT or PTT2 is held, answers console
commands and passes its own flash write test.  The bootloader and the stock
firmware have not been tried.

The `d` console command dumps the bring-up screen buffer, not the K1 GUI's, so
it prints a blank screen; use `--screen`.
