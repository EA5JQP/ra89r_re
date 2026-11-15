# The spectrum analyzer

The RA89R runs the K1/F4HWN **spectrum analyzer** screen, imported from the
UV-K1/K5V3 tree (fagci's `App/app/spectrum.c`/`.h`, with the F4HWN additions), on
top of this repo's RF drivers.  The one port addition is a **per-spectrum
transceiver choice** — BK4829 or BK4815 — and the receive routing that goes with
it.

Nothing here is called *verified* until it has run on the radio.

## What is imported

| file | state |
|---|---|
| `firmware/App/app/spectrum.c` `.h` | upstream (fagci), with the port deviations below |
| `firmware/App/app/keyboard_state.h` | verbatim (Armel F4HWN; a 3-field key state struct) |

Enabled by `ENABLE_SPECTRUM` and `ENABLE_FEAT_F4HWN_SPECTRUM` in
`firmware/App/k1_features.h`.  `ENABLE_FEAT_F4HWN_SPECTRUM` is the version with
the persisted settings, the interlaced sweep and listen mode.

**Launch:** the K1 application's `KEY_5` handler already calls
`APP_RunSpectrum()` under `ENABLE_SPECTRUM` (`app/main.c`; `ENABLE_NOAA`, which
would take the key first, is off), so **F+5** opens the screen.  Long-press 5
remains the scan-range arm; the two do not collide.  `APP_RunSpectrum()` is a
blocking loop (`while (isInitialized) Tick();`), so the port's `rx_service()`
does not run while it is up -- which is why the spectrum has to route the
receive path itself (below).

## Port deviations (exact)

1. `spectrum.h` keeps `#include "py32f0xx.h"`; this repo ships
   `App/py32f0xx.h`, a shim that maps it to `py32f4xx.h`.
2. `UART_ServiceCommands()` stays behind its `ENABLE_UART`/`ENABLE_USB` guard,
   which is off here.
3. A per-spectrum transceiver choice (`SpectrumSettings.chip`) and the RF calls
   that honor it (see below).
4. `BK4819_PickRXFilterPathBasedOnFrequency()` (upstream's band/LNA switch at
   the 280 MHz boundary) is replaced by `SetChipRoute()`; on this board the K1
   hook is a no-op (`driver/bk4819.c`), the lane owns the LNA pins.
5. `App/app/spectrum_rf.{c,h}` — a new, device-free module holding the chip
   policy, so it is host-testable (`tools/test_spectrum.c`).
6. A host stub `void APP_RunSpectrum(void) { }` in `tools/host/host_hw.c`, so the
   preview links (the preview does not drive the blocking screen).

The backlight call is upstream's `BACKLIGHT_Update()` (the per-tick fade step,
which this repo's `driver/backlight.c` has under the same name).  An earlier
revision swapped in `BACKLIGHT_UpdateTickless()`, which loops with 10 ms delays
until the fade ends -- a blocking fade inside `Tick()`.

## The chip choice

`SpectrumSettings.chip` is a `spectrum_chip_t` (`SPECTRUM_CHIP_4829` / `_4815`,
default `4829`), independent of the scanner's `SetScn` and of `TrVfoA`/`TrVfoB`.
It is:

- **selected** in-screen: **long-press `KEY_6`** toggles 4829 ↔ 4815 and
  restarts the sweep (the two chips' RSSI scales and noise floors differ, so the
  history and the auto trigger are rearmed).  **Short-press `KEY_6`** still
  toggles the listen bandwidth, but on *release*, the way the screen already
  handles `KEY_MENU` — otherwise every long press would also change the
  bandwidth at counter 3 and keep toggling it while held.  The value is shown in
  the spectrum frame beside the step count (`DrawNums`), as `4829` / `4815`.
- **persisted** in `Data[4]` of the spectrum's 8-byte store at EEPROM
  `0x00A148` (the F4HWN branch already saves `Data[0..3]` there; `Data[4..7]`
  were free), on EXIT like the rest of the spectrum's settings.  That address is
  inside the port's writable K1-image band (`storage_writable()`,
  `0x4000`–`0x20000`), and the stock leaves the `0xA000` sector erased
  (`stock_eeprom.bin`).  An erased or invalid byte -- including `2`, the removed
  `Both` -- decodes to `4829`.

The store's layout (`LoadSettings()`/`SaveSettings()`; the codecs are in
`spectrum_rf.c`):

| byte | content |
|---|---|
| `Data[0]` | step index (7:4), steps count (3:2), listen BW (1:0).  `0xFF` = **never written**: the compiled defaults are kept for `Data[0..3]` (auto trigger, NORM, 25 kHz, 64 bins).  Upstream decoded it as manual mode with the "auto" trigger -- which manual mode never calibrates, so it never listened -- and 16 bins |
| `Data[1]` | manual flag (0), auto sensitivity (2:1) |
| `Data[2]` | dbMax as `(dbMax + 130) / 5` |
| `Data[3]` | trigger level, low byte (`0xFF` with `Data[5] = 0xFF` = auto) |
| `Data[4]` | the chip (`spectrum_chip_t`) |
| `Data[5]` | trigger level, high byte `0..0x7F` (port addition, 2026-11-15).  Upstream saved the trigger as one byte: 260 came back as 4 (open on everything) and 255 as "auto", and the BK4815's ×4 scale puts carriers near 376.  A byte above `0x7F` -- erased, or a save from before -- decodes `Data[3]` alone, as before |

### Why there is no "Both"

An earlier revision had a third setting, `Both`, alternating the chip per swept
bin "for a faster sweep".  It was removed (2026-10-29) for two reasons:

- **It cannot hear.**  The chips share one set of `0x33` receive-path pins (pin 0
  the BK4829's, pin 4 the BK4815's), and the chip the pins are not set for hears
  next to nothing — radio 2026-10-28, the reason the scanner's `FAST BOTH` and
  `LISTEN` were removed (`docs/ra89r_scan.md`).  Switching the pins per bin is a
  bus write per bin and is just time-sharing.
- **It was not faster.**  `Scan()` tunes and reads one bin at a time on one bus;
  every bin was still measured once, and the BK4815 bins added the 350 µs
  settle, a discarded read and the pin write.  It also tied even bins to one
  chip and odd bins to the other, so their different floors would draw a comb.

## The receive route

`app/spectrum_rf.c` owns the pure policy: `spectrum_rf_next_chip()` (the
toggle), `spectrum_rf_normalize_rssi()` (the BK4815's 7-bit `0x44` masked and
scaled ×4 into the BK4829's 9-bit range, as the FAST scanner's BK4815 lane does)
and the `Data[4]` encode/decode.

`spectrum.c` keeps one `activeChip` (= `settings.chip`, set on entry, on the
toggle and by the reset-to-defaults long-press MENU) and routes like the
receiver (`driver/rx.c`):

- **`SetChipRoute(f)`** = `pa_set_rx_lane(activeChip == 4815)` +
  `pa_select_band(f)`.  `pa_set_rx_lane()` sets pin 4 *and clears pin 0* for the
  BK4815 lane (and the reverse for the BK4829) — with both set the BK4815 hears
  nothing (radio 2026-10-21).  `pa_select_band()` keeps `pa`'s band state and
  the BK4815's `0x75` consistent.  It runs on every full tune (`SetF`: peak,
  listen, exit), at each sweep start (`InitScan`), and when a BK4829 sweep step
  crosses a split — not per step.  Two splits apply: the BK4815 band code
  (`0x75`, which switches the shared front end for both chips; `RxSplt`,
  230 MHz by default) and the PA band pins (`PA_BAND_SPLIT`, 280 MHz).  Until
  2026-11-15 the sweep re-routed at a hard-coded 280 MHz only, so a span across
  the receive split kept the start bin's front end (~30 dB down by the
  `bk4815.c` measurements); the predicate is `spectrum_rf_route_changed()`,
  host-tested.  A BK4815 sweep writes `0x75` only when the bin's band code
  differs from the last one written.
- **A BK4815 sweep start** (`InitScan`) also idles the BK4815's T/R state
  (`0x0C = 0x0A03`, restored to its entry state on exit), runs its receive
  entry (the `0x70` restart) and waits (≤ 50 ms) for `0x44` to leave 0.  Without
  them a BK4815 that no VFO was using, or one parked by a boot/PTT with the
  BK4829 on VHF, read `0x44 = 0` on every bin (radio 2026-10-29/30).

| operation | BK4829 | BK4815 |
|---|---|---|
| sweep tune (`SetFScan`) | `BK4819_SetFrequency` + `REG_30` (upstream) | the FAST scanner's BK4815 probe: `bk4815_set_frequency` + `bk4815_set_band` |
| full tune (`SetF`) | `BK4819_SetFrequency` + route + `REG_30` | `bk4815_set_frequency` + `bk4815_receive_entry` (bandwidth from the listen BW) + the BK4829 tuned to the same channel + route |
| RSSI | the FAST scanner's settled read, `CHFRSCANNER_ReadRssiSettled()` | `Read4815Settled()`: the value after the meter's 2nd update (≤ 24 ms), normalized |
| filter BW (`0x43`) | written per step | skipped (the BK4815 keeps its receive entry's spacing) |
| listen AF | `0x30` bit 9 + `0x47` bit 8 (upstream); the BK4815's `0x49` closed | `bk4815_set_af` (`0x49`) **and** the BK4829's `0x30` bit 9 + `0x47` muted |
| modulation (`KEY_0`) | FM / AM / USB (upstream) | FM only: forced on entry and on the toggle, `KEY_0` ignored |
| listen BW (short `6`) | 25 / 12.5 / 6.25k | 25 / 12.5 (a saved `6.25k` is clamped to 12.5) |
| STILL `LNAs/LNA/PGA` menu (`REG_13`) | upstream | absent (it edits the BK4829) |

Every listen on/off writes **both** chips' AF (`ToggleAFBit()`): the chip that
is not listening is closed.  Before 2026-11-15 only the active chip's was
written, so a BK4815 `0x49` left open -- by the reset-to-defaults long MENU
from a BK4815 listen (it changed the chip before closing the listen), or by a
BK4815-lane VFO with its squelch open on entry -- mixed noise into every later
BK4829 listen.  The entry also switches the audio amplifier off and resets its
`audioState`: that static survived the previous session and the entry's
`ToggleRX(true)` is a no-op, so a second entry with the squelch open kept the
amplifier on through the sweep.

**The RSSI reads are the measured part.**

- *BK4829:* the K1's glitch wait + one `0x67` read put noise peaks (75–83) over
  the auto trigger (71): every half-sweep stopped on noise, listen opened and
  closed, no full sweep completed, and the peak label kept resetting to 0 (radio
  2026-10-29).  `0x67` climbs after the `REG_30` restart; the FAST scanner's
  plateau mean (radio 2026-10-27, `app/chFrScanner.c`) gives noise 56–64
  against a trigger of 72.
- *BK4815:* `0x44` is a sample-and-hold updating about every 8 ms, and the first
  update after a retune still carries the old frequency — one sample per ms
  after a jump: `0 0 0 0 0 20 ×8 10 ×8 13 …` (radio 2026-10-30).  350 µs, or a
  plateau of back-to-back reads (all the same held value), read earlier bins: a
  carrier peaked up to ±400 kHz off with the sweep direction, and the first bins
  after each sweep's jump back to the left edge opened listen on the held level.
  Waiting for two updates costs ~23 ms a bin: a 64-bin round trip takes ~3 s on
  the BK4815 against ~1 s on the BK4829.

The listen AF follows what `develop` measured on 2026-10-30
(`docs/ra89r_bk4815.md`, top note): the BK4815 is heard through its own
output once its `0x0C` is `0x0203`, so a BK4815 listen writes that word on the
sweep (re)start, opens the BK4815's `0x49` and keeps the BK4829's `0x47`
muted -- on a BK4815 lane the BK4829 does not hear the carrier and its AF only
adds noise.  The BK4829 is still tuned to the listen channel (the old mirror),
which no longer matters.

The BK4829's receive registers are backed up and restored on entry/exit
(`BackupRegisters`/`RestoreRegisters`); on exit the BK4829 is retuned, and
`rf_dual_reapply()` makes `rx_service()` re-apply both lanes and the VFO's own
receive-path pins.

## Radio results

| check | result |
|---|---|
| F+5 opens the screen, EXIT returns | ✔ (2026-10-29/30) |
| BK4829, PMR2 from a second radio / tinySA | peak on **446.01875**, RSSI 185–213 against noise 56–64, trigger 72; listen held for the carrier, sweep resumed after |
| BK4829 listen audio | PMR2 **audible** (2026-10-29) |
| BK4815, tinySA -60 dBm on 446.01875 | peak on **446.01875** (bin 31, RSSI 376 scaled) against noise 88–96, trigger 104; one listen per carrier-on, no false opens (2026-10-30, after the driver's `0x75` bit-10 fix) |
| long-press 6 toggles the chip, label updates | ✔ |
| BK4815 listen audio, tinySA FM tone on 446.01875 | **tone heard** (2026-10-30, after `0x0C = 0x0203` and the BK4829 AF muted; before, only noise) |
| short-press 6 on the BK4829 | bandwidth audibly changes (2026-10-30) |
| the chip choice survives a power cycle | ✔ (2026-10-30) |
| short-press 6 on the BK4815 | bandwidth audibly changes (2026-10-30).  The BK4815's only bandwidth control is the 25 / 12.5 kHz spacing bit (`0x01` bit 15) of its receive entry, so 6 toggles wide / narrow there and reruns the entry at once; before, it changed the label only |

The BK4815 result depends on two driver fixes found on this branch's bench and
kept on `driver/bk4815-tuning` (`docs/ra89r_bk4815.md`, top notes): `0x75` bit
10 = 1 (the part had received f − 275 kHz) and the `0x0C` un-park.

The `spec:` console trace (key, peak, listen, half-sweep and per-second sweep
lines, the BK4815 step response on a tune to a peak and a register dump per
listen-on) is **off by default** since 2026-11-15: it is a blocking
`uart_printf` on the USART1 that CAT and CHIRP share.  Build with
`-DSPECTRUM_TRACE=1` for bench work.  `SPECTRUM_DumpAudioRegs()` itself stays
in, because the console's `&` uses it.

## Display and keypad timing

The K1 counts `Render()` every 20 ticks and blits one LCD page per tick,
assuming ~1 ms ticks.  A tick here is a settled RSSI read (~8 ms on the
BK4829, ~23 ms on the BK4815), which gave a redraw every 0.2–0.5 s and
~170 ms to paint a BK4815 frame.  Since 2026-11-15 `Render()` runs every
100 ms from `systick_millis()` (a `redrawScreen` request after 20 ms at the
earliest); while sweeping the whole frame is blitted after a render, while
listening the one-page-per-tick blit stays (it spreads the LCD traffic so the
receive audio stays quiet).

`RelaunchScan()` locks the keypad until the half-sweep ends; upstream
unlocked it on the 500 ms slice only above 128 bins, so EXIT was dead for up
to ~3 s after an UP/DOWN on a 128-bin BK4815 sweep.  The 500 ms slice now
unlocks it whatever the step count.

A backward half-sweep ends at bin 0 (upstream `i <= 1` measured bin 0 once
per two round trips).

## Open / radio-gated

- **The 2026-11-15 review fixes are not yet run on the radio** (branch
  `driver/spectrum-fixes`; the plan's checks: a BK4829 span across 230 MHz,
  clean BK4829 listen after a BK4815 one and a long MENU, a silent sweep on a
  second entry, the erased store, a manual trigger above 255 across a power
  cycle, EXIT within ~0.5 s on a 128-bin BK4815 sweep, the BK4815 FM-only
  controls, smooth display and no tick in listen audio, and the 446.01875
  regression on both chips).
- **dBm figures are uncalibrated**: both chips use the K1's
  `dBmCorrTable[gRxVfo->Band]` and one formula.
- **A BK4829 span across the split sees two noise floors** (~100 vs ~55); the
  auto trigger follows the lower one.

- **VHF on either chip is not measured** (the tinySA was on its high-output
  connector).  The BK4815 below 134 MHz is unproven.
- **One unexplained BK4815 open** at 445.69375 (RSSI 120, −325 kHz from the
  carrier) around a generator switch, once in a 90 s run.
