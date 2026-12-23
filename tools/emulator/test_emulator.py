#!/usr/bin/env python3
"""Boot a built ra89r_fw in Renode and check console, flash, display, keys and signal.

    test_emulator.py [APP.bin] [--stock STOCK.bin]

--stock also boots a decoded stock image (tools/ra89r.py decode; not in the
repository) and checks that it takes key presses.

Needs Renode and a target build, so it is not part of firmware/tools/check_all.sh.
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile

import run

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))


def screen(app, keys, seconds=5):
    proc = subprocess.run(
        [sys.executable, os.path.join(HERE, "run.py"), app,
         "--eeprom", os.path.join(REPO, "stock_eeprom.bin"),
         "--keys", keys, "--screen", "--seconds", str(seconds)],
        capture_output=True, text=True, errors="replace", timeout=600)
    start = proc.stdout.rfind("+---", 0, proc.stdout.rfind("\n+---"))
    return proc.stdout[start:] if start >= 0 else ""


def stock_checks(image):
    before = screen(image, "", 12)
    after = screen(image, "DOWN", 12)
    return [
        ("stock: reaches a screen", before.count("\u2588") > 100),
        ("stock: takes a key press", bool(after) and after != before),
    ]


def signal_checks(app):
    """Both receivers: a signal opens the audio, and on a toned channel only
    the right tone does.  Read from the chip model, so the radio is not
    disturbed."""
    results = []
    # audio register and its "unmuted" value, per chip
    for chip, register, unmuted in ((4815, 0x49, 0x1A02), (4829, 0x47, 0x6142)):
        with tempfile.TemporaryDirectory(prefix="ra89r-emu-test-") as tmp:
            commands = run.monitor_script(
                tmp, app, eeprom=os.path.join(REPO, "stock_eeprom.bin"))
            commands.append('emulation RunFor "4"')
            if chip == 4829:     # console 9: VFO A to the other transceiver
                commands += ["sysbus.usart1 WriteChar %d" % ord("9"), 'emulation RunFor "1"']

            def heard(tone):
                if tone is None:
                    commands.append("sysbus.rfBus NoSignal")
                else:
                    commands.append('sysbus.rfBus Signal "144.975" -70 "%s"' % tone)
                commands.extend(['emulation RunFor "2"', 'echo "AUDIO"',
                                 "sysbus.rfBus GetRegister %d %d" % (chip, register)])

            heard("none")
            heard(None)
            # menu item 4 is RxCTCS; UP from OFF picks 67.0 Hz
            keys = ["MENU", "DOWN", "DOWN", "DOWN", "MENU", "UP", "MENU", "EXIT"]
            commands += ['sysbus.panel Tap "%s"' % k for k in keys]
            commands.append('emulation RunFor "4"')
            heard("ctcss:88.5")
            heard(None)
            heard("ctcss:67.0")
            heard(None)
            commands.append("quit")
            out = subprocess.run(run.renode_command(commands), capture_output=True,
                                 text=True, errors="replace", timeout=600).stdout
        # the value follows each AUDIO mark (the echoed script has it quoted)
        audio = [int(v, 16) == unmuted for v in
                 re.findall(r"^AUDIO\s+(0x[0-9A-Fa-f]+)", out, re.MULTILINE)]
        results += [
            ("BK%d: signal opens audio" % chip, audio[:2] == [True, False]),
            ("BK%d: CTCSS gates audio" % chip, audio[2:] == [False, False, True, False]),
        ]
    return results


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("app", nargs="?", default=os.path.join(
        REPO, "firmware", "build", "Debug", "ra89r_fw.bin"))
    ap.add_argument("--stock")
    args = ap.parse_args()
    app = args.app
    with tempfile.TemporaryDirectory(prefix="ra89r-emu-test-") as tmp:
        trace = os.path.join(tmp, "rf.txt")
        proc = subprocess.run(
            [sys.executable, os.path.join(HERE, "run.py"), app,
             "--eeprom", os.path.join(REPO, "stock_eeprom.bin"),
             "--seconds", "4", "--send", "i6", "--rf-trace", trace],
            capture_output=True, text=True, errors="replace", timeout=600)
        out = proc.stdout.replace("\r", "")
        writes = 0
        if os.path.exists(trace):
            with open(trace) as f:
                writes = sum(1 for _ in f)
    # MENU opens the menu, two DOWNs move to item 03: the screen must differ
    # from the boot screen and from the menu's first item.
    screens = [screen(app, keys) for keys in ("", "MENU", "MENU DOWN DOWN")]
    checks = [
        ("boots", "boot complete." in out),
        ("loads the codeplug", "radio: channel 0, 144.97500 MHz" in out),
        ("answers a console command", "reset cause power-on" in out),
        ("flash erase/program/read", "write test PASS" in out),
        ("traces RF writes", writes > 0),
        ("draws the display", screens[0].count("\u2588") > 100),
        ("keys drive the menu", len(set(screens)) == 3),
    ]
    checks += signal_checks(app)
    if args.stock:
        checks += stock_checks(args.stock)
    for name, ok in checks:
        print("%-28s %s" % (name, "ok" if ok else "FAIL"))
    if all(ok for _, ok in checks):
        return 0
    sys.stderr.write(out[-3000:] + proc.stderr[-3000:])
    return 1


if __name__ == "__main__":
    sys.exit(main())
