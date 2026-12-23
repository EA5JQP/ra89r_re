#!/usr/bin/env python3
"""Boot a built ra89r_fw in Renode and check console, flash, display and keys.

    test_emulator.py [APP.bin] [--stock STOCK.bin]

--stock also boots a decoded stock image (tools/ra89r.py decode; not in the
repository) and checks that it takes key presses.

Needs Renode and a target build, so it is not part of firmware/tools/check_all.sh.
"""
import argparse
import os
import subprocess
import sys
import tempfile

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
