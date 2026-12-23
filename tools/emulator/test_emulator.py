#!/usr/bin/env python3
"""Boot a built ra89r_fw in Renode and check console, flash, display and keys.

    test_emulator.py [APP.bin]

Needs Renode and a target build, so it is not part of firmware/tools/check_all.sh.
"""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))


def screen(app, keys):
    proc = subprocess.run(
        [sys.executable, os.path.join(HERE, "run.py"), app,
         "--eeprom", os.path.join(REPO, "stock_eeprom.bin"),
         "--keys", keys, "--screen"],
        capture_output=True, text=True, errors="replace", timeout=600)
    start = proc.stdout.rfind("\n+---", 0, proc.stdout.rfind("\n+---"))
    return proc.stdout[start:] if start >= 0 else ""


def main():
    app = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        REPO, "firmware", "build", "Debug", "ra89r_fw.bin")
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
    for name, ok in checks:
        print("%-28s %s" % (name, "ok" if ok else "FAIL"))
    if all(ok for _, ok in checks):
        return 0
    sys.stderr.write(out[-3000:] + proc.stderr[-3000:])
    return 1


if __name__ == "__main__":
    sys.exit(main())
