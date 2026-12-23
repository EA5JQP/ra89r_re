# RA89R documentation index

The write-ups for the Retevis RA89R / RA89G reverse engineering and for the
custom firmware.  Each hardware feature has its own file, holding the protocol
or register semantics, the evidence for every hardware claim, and — importantly
— what has already been ruled out and how, so a dead end is not re-derived.

Start with [`ra89r_findings.md`](ra89r_findings.md) if you are new here: it is the
cross-cutting write-up (hardware identification, address map, RF/band data, UI
strings, open points).  Return to it also for the **address drift** note — older
notes and quoted addresses use a shifted coordinate system.

| document | what it covers |
|---|---|
| [`ra89r_findings.md`](ra89r_findings.md) | hardware identification, flash/RAM address map, RF and band data, UI strings, open points. Addresses are for the **current** decode |
| [`ra89r_bootloader.md`](ra89r_bootloader.md) | the stock bootloader's flashing protocol, the frame format, the record validator, baud rates, and the `0x0805FFF0` update-mode request |
| [`ra89r_codeplug.md`](ra89r_codeplug.md) | the *contents* of the external flash's first 16 KB: 21-byte channel records, the two channel bitmaps, tone encoding, band ranges, the 32-byte settings block, calibration |
| [`ra89r_calibration.md`](ra89r_calibration.md) | the factory RF calibration window at `0x3000`: the stock's own address table, the pages, how the stock reads it into the RF chips, and why it must be preserved |
| [`ra89r_eeprom.md`](ra89r_eeprom.md) | the external SPI NOR flash ("EEPROM"): part and pins, SPI command set, what is actually on the chip, the write-validation test |
| [`ra89r_lcd.md`](ra89r_lcd.md) | the 128x64 panel: pin map, init sequence, addressing, fonts, port notes |
| [`ra89r_keypad.md`](ra89r_keypad.md) | the 20-button key matrix / ADC decode and the F4HWN `KEY_Code_e` mapping |
| [`ra89r_pins.md`](ra89r_pins.md) | the board-wide MCU pin inventory: every GPIO line the stock uses, the free lines (`PC0`–`PC12`, `PD2`, GPIOE), the helper/descriptor model, package caveats |
| [`ra89r_led.md`](ra89r_led.md) | the status LED (`PA13` red / `PA14` green, active high) and the backlight (`PA5`), including the pin searches that came up empty |
| [`ra89r_battery.md`](ra89r_battery.md) | the battery sense (ADC channel 9 / `PB1`), and the record of the earlier "companion gauge" dead end — that bus is the BK1080, see below |
| [`ra89r_bk1080.md`](ra89r_bk1080.md) | the BK1080 FM receiver on `PC14`/`PB2`: the I2C framing, the register map, the init block, the tune, the RSSI/seek path, and the imported K1 FM feature (`app/fm.c`, `ui/fmradio.c`) on branch `driver/fm` |
| [`ra89r_beeper.md`](ra89r_beeper.md) | the beeper: TIM4 plus a tone generator, its pin is `PA4` (`DAC_OUT1`) |
| [`ra89r_bk4829.md`](ra89r_bk4829.md) | the RF transceiver on chip select `PB8`: identity (`0x4829`), boot sequence, differences from the UV-K1/K5V3 driver |
| [`ra89r_bk4815.md`](ra89r_bk4815.md) | the second transceiver, on `PB13`: identity (`0x4816`), its differently framed register access, boot sequence, 18-register table, the datasheet register map, the `0x71`/`0x72` frequency word, and its role as the > 134 MHz receive path |
| [`ra89r_rfpath.md`](ra89r_rfpath.md) | the RF path the two share: the bit-banged bus, boot bring-up order, what powers the RF section, the transmit chain |
| [`ra89r_rffeatures.md`](ra89r_rffeatures.md) | the stock's feature routines above the part: AF, AGC, the CTCSS/CDCSS/DTMF/scramble/VOX group, sleep/idle/mode-restore, by register |
| [`ra89r_noisereduction.md`](ra89r_noisereduction.md) | the noise reduction ("denoise"): the CPS's Noise Cancellation side-key, the compander (`0x28`) and the noise/SNR detectors (`0x63`/`0x65`) |
| [`ra89r_bluetooth.md`](ra89r_bluetooth.md) | the Jieli Bluetooth audio module: USART3 on `PB10`/`PB11` (AF2, 115200), the AT command set, the `+IM_*` response parser, the "BT Switch" and its **PD0 module-reset** line, what the stock uses it for, and the partly-decoded binary `RDTP` path |
| [`ra89r_bt_debug.md`](ra89r_bt_debug.md) | the Bluetooth debug channel: `!` lines on the radio console (status, live trace of module lines with their parser event, raw AT send, inject, restart) and `tools/ra89r_bt.py` (`ptt-test` verdicts, `shell`, `sniff`) with its console test double; the stock's headset-PTT path |
| [`ra89r_squelch.md`](ra89r_squelch.md) | the receive squelch: the K1 chip comparator (`0x4D`/`0x4E`/`0x4F`/`0x78`, `REG_0C<1>`), why the chip does not gate the AF on this board, and the hybrid chip-decision + MCU-mute implementation |
| [`ra89r_port.md`](ra89r_port.md) | the K1/F4HWN port itself: what the RA89R side provides, the fixes and missing modules, the board facts to re-point, and the order to do it in |
| [`ra89r_scan.md`](ra89r_scan.md) | the scanner (`SetScn` NORMAL / FAST on either chip): the scan's receive route, the BK4829 probe settle and plain-write retune, the radio traces; and why `FAST BOTH` / `LISTEN` were removed (the shared receive-path pins) |
| [`ra89r_spectrum.md`](ra89r_spectrum.md) | the imported K1/F4HWN spectrum screen and its per-spectrum transceiver choice (BK4829 / BK4815): the deviations, the chip policy, the receive route it shares with `driver/pa.c`/`rx.c`, and what is radio-gated |
| [`ra89r_cat.md`](ra89r_cat.md) | FT-817 CAT on the USB-C serial port (USART1), the feature view: why Look4Sat, the parser/actions, `ENABLE_CAT`, the stand-in script, and what is open |
| [`ra89r_carserial.md`](ra89r_carserial.md) | the FT-817 CAT **wire protocol** on the USB-C port: the 5-byte frames, BCD frequency and tone encoding, mode bytes, ACK/reply semantics, auto-detect rules, the interrupt-driven receive, and the on-radio validation transcript |
| [`ra89r_chirp.md`](ra89r_chirp.md) | CHIRP / webchirp programming of `ra89r_fw`: the K5/K1 serial protocol on USART1 (`App/k5prog.c`), the F4HWN v6.2.0 virtual EEPROM and where each region really lives (`App/k1_view.c`), the settings pack/unpack and blob v6, the channel-record move to `0x12000` (RKT3), the RA89R webchirp driver/patch and the PTY end-to-end check |
| [`ra89r_airband.md`](ra89r_airband.md) | airband (AM) reception: the band rule in `radio.c`, the K1's AM register sequence, the 108-137 range and 25 kHz step, and the `U` automation key |
| [`ra89r_rx_sensitivity.md`](ra89r_rx_sensitivity.md) | receive sensitivity at 2 m, port vs stock: the tinySA + speaker-SINAD bench, 12 dB SINAD ~-116/-117 dBm on both port chips and the stock, the stock's noise muting, the laptop-charger noise on 2 m, the receive-entry calibrations and Auto chip choice |
| [`ra89r_ctcss.md`](ra89r_ctcss.md) | tone squelch (CTCSS/DCS): why the port's audio gate ignored the tone, the BK4829-lane fix, the BK4815 lane and TX tone still open, the bench gate |
| [`ra89r_fullduplex.md`](ra89r_fullduplex.md) | the full-duplex investigation: why two transceivers behind one band-switched front end cannot receive and transmit at once, and why a cross-band repeater can |
| [`ra89r_jlink.md`](ra89r_jlink.md) | SWD / J-Link debugging via the `jlink-mcp` MCP server: what an `.icf` really is (XOR records the bootloader decrypts to `0x08004000`), the `PY32F403xD` custom device and its bootloader-safety guard, the SVD, the host/MCP setup, and the `PA13`/`PA14` SWD-pad caveat |
| [`ra89r_rf_harness.md`](ra89r_rf_harness.md) | `tools/rf_harness.py`: driving a tinySA generator in step with the console's `S`/`F`/`B`/`Q` so RSSI becomes an off/on pair; the CAT tuning path, the two output stages' coverage, and what is verified vs still open |
| [`ra89r_cat_tinysa_test.md`](ra89r_cat_tinysa_test.md) | `tools/cat_rf_test.py`: the carrier off/on/off triplet over **CAT** (`SM`, `STATUS`) with the generator driven through the **tinySA MCP**; the bench wiring and safety, the offline `--sim`/`--mcp-selftest`, and the result table to fill on the radio |
| [`ra89r_emulator.md`](ra89r_emulator.md) | `tools/emulator/`: running the application image in Renode -- what is modelled, what is not, and how far it gets |
| [`firmware.md`](firmware.md) | the custom firmware project: layout, build, the console, and what is verified on the radio vs. still open |

## Conventions

* `ra89r_<feature>.md` is where a feature's own detail lives — including its
  dead ends.  `ra89r_findings.md` stays the cross-cutting write-up.
* Addresses are from the **current** decode unless the file says otherwise; see
  "Address drift" in `ra89r_findings.md`.
* Hardware claims come from the radio, not from static analysis alone.  A
  behaviour is only called *verified* once it was observed on the device; a
  register sequence read out of the disassembly is *located*, not validated.

## Related

* [`../tools/FLASHING.md`](../tools/FLASHING.md) — how to flash the radio.
* [`../tools/BUILDING.md`](../tools/BUILDING.md) — how to build the firmware and
  the host tools.
* [`../AGENTS.md`](../AGENTS.md) — repository layout, the branch workflow, and
  the contracts that are easy to get wrong.
