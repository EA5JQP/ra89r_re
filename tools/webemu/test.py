#!/usr/bin/env python3
"""The checks of tools/emulator/test_emulator.py, run on ra89r-emu, and a few
of its own.

    test.py [APP.bin] [--stock STOCK.bin]

Build first: cargo build --release (in tools/webemu).  Needs no Renode.
"""
import argparse
import json
import os
import re
import select
import socket
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
EMU = os.path.join(HERE, "target", "release", "ra89r-emu")
EEPROM = os.path.join(REPO, "stock_eeprom.bin")


def emulate(app, commands, *options):
    proc = subprocess.run([EMU, app, "--eeprom", EEPROM, *options, "-c", "; ".join(commands)],
                          capture_output=True, timeout=120)
    if proc.returncode:
        sys.stderr.write(proc.stderr.decode(errors="replace"))
    return proc.stdout.decode("utf-8", "replace").replace("\r", "")


def screen(app, keys, seconds=5):
    out = emulate(app, ["run %d" % seconds] + (["key " + keys] if keys else []) + ["screen"])
    start = out.rfind("+---", 0, out.rfind("\n+---"))
    return out[start:out.find("\n", out.rfind("+---"))] if start >= 0 else ""


def stock_checks(image):
    before = screen(image, "", 12)
    after = screen(image, "DOWN", 12)
    return [
        ("stock: reaches a screen", before.count("\u2588") > 100),
        ("stock: takes a key press", bool(after) and after != before),
    ]


def signal_checks(app):
    """Both receivers: a signal opens the audio, and on a toned channel only
    the right tone does."""
    results = []
    for chip, register, unmuted in ((4815, "0x49", 0x1A02), (4829, "0x47", 0x6142)):
        commands = ["run 4"]
        if chip == 4829:     # console 9: VFO A to the other transceiver
            commands += ["send 9", "run 1"]

        def heard(tone):
            commands.append("signal off" if tone is None else "signal 144.975 -70 " + tone)
            commands.extend(["run 2", "reg %d %s" % (chip, register)])

        heard("none")
        heard(None)
        # menu item 4 is RxCTCS; UP from OFF picks 67.0 Hz
        commands.append("key MENU DOWN DOWN DOWN MENU UP MENU EXIT")
        commands.append("run 2")
        heard("ctcss:88.5")
        heard(None)
        heard("ctcss:67.0")
        heard(None)
        out = emulate(app, commands)
        audio = [int(v, 16) == unmuted for v in re.findall(r"^(0x[0-9A-F]{4})$", out, re.MULTILINE)]
        results += [
            ("BK%d: signal opens audio" % chip, audio[:2] == [True, False]),
            ("BK%d: CTCSS gates audio" % chip, audio[2:] == [False, False, True, False]),
        ]
    return results


def ask(stream, write):
    """Type 'i' on a live console and wait for its answer."""
    write(b"i")
    got, end = b"", time.monotonic() + 3
    while b"reset cause power-on" not in got and time.monotonic() < end:
        if select.select([stream], [], [], 0.1)[0]:
            got += os.read(stream.fileno(), 4096)
    return b"reset cause power-on" in got


def serial_checks(app, tmp):
    results = []
    link = os.path.join(tmp, "console")
    for kind, at in (("pty", link), ("tcp", "0")):
        proc = subprocess.Popen([EMU, app, "--eeprom", EEPROM, "-c", "run 4; serial %s %s 6" % (kind, at)],
                                stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        where = proc.stderr.readline().split()
        try:
            if kind == "pty":
                with open(link, "r+b", buffering=0) as f:
                    ok = ask(f, f.write)
            else:
                with socket.create_connection(("127.0.0.1", int(where[-1])), 3) as s:
                    ok = ask(s, s.sendall)
        except (OSError, IndexError, ValueError):
            ok = False
        proc.communicate(timeout=30)
        results.append(("console on a %s" % kind.upper(), ok))
    return results


def boot_check(app):
    loader = os.path.join(REPO, "bootloader.bin")
    out = emulate(app, ["run 6"], "--bootloader", loader)
    return [("starts through the bootloader", "boot complete." in out)]


def mcp_checks(app):
    """mcp.py, spoken to as a client would."""
    calls = [("boot", {"firmware": app, "eeprom": EEPROM}), ("press_keys", {"keys": ["MENU"]}),
             ("press_keys", {"keys": ["NOPE"]}), ("set_key", {"key": "PTT", "action": "down"}),
             ("set_key", {"key": "PTT", "action": "up"}), ("set_signal", {"mhz": 144.975, "dbm": -70}),
             ("read_register", {"chip": 4815, "register": 0x49}), ("console", {"send": "i"})]
    messages = [{"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}},
                {"jsonrpc": "2.0", "method": "notifications/initialized"}]
    messages += [{"jsonrpc": "2.0", "id": n + 1, "method": "tools/call", "params": {"name": c, "arguments": a}}
                 for n, (c, a) in enumerate(calls)]
    proc = subprocess.run([sys.executable, os.path.join(HERE, "mcp.py")], capture_output=True, text=True,
                          input="".join(json.dumps(m) + "\n" for m in messages), timeout=120)
    replies = {r["id"]: r.get("result", {}) for r in map(json.loads, proc.stdout.splitlines())}

    def content(n, kind="text"):
        return "".join(c.get("text" if kind == "text" else "data", "")
                       for c in replies.get(n, {}).get("content", []) if c["type"] == kind)

    return [
        ("MCP: boots", "boot complete." in content(1)),
        ("MCP: keys return a picture", content(2, "image").startswith("iVBOR")),
        ("MCP: bad key refused", replies.get(3, {}).get("isError") is True),
        ("MCP: PTT lights the TX LED", "red" in content(4) and "red" not in content(5)),
        ("MCP: signal and register", content(7) == "0x1A02"),
        ("MCP: console", "reset cause power-on" in content(8)),
    ]


def icf_check(app):
    """The same image wrapped as an .icf boots the same."""
    with tempfile.TemporaryDirectory(prefix="ra89r-emu-test-") as tmp:
        packed = os.path.join(tmp, "app.icf")
        subprocess.run([sys.executable, os.path.join(REPO, "tools", "ra89r.py"), "mkicf", app, packed,
                        "--base", "0x08004000"], check=True, capture_output=True)
        return [("boots from an .icf", "boot complete." in emulate(packed, ["run 4"]))]


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("app", nargs="?", default=os.path.join(
        REPO, "firmware", "build", "Debug", "ra89r_fw.bin"))
    ap.add_argument("--stock")
    args = ap.parse_args()
    with tempfile.TemporaryDirectory(prefix="ra89r-emu-test-") as tmp:
        trace = os.path.join(tmp, "rf.txt")
        out = emulate(args.app, ["run 4", "send i6", "run 1"], "--rf-trace", trace)
        with open(trace) as f:
            writes = sum(1 for _ in f)
    screens = [screen(args.app, keys) for keys in ("", "MENU", "MENU DOWN DOWN")]
    checks = [
        ("boots", "boot complete." in out),
        ("loads the codeplug", "radio: channel 0, 144.97500 MHz" in out),
        ("answers a console command", "reset cause power-on" in out),
        ("flash erase/program/read", "write test PASS" in out),
        ("traces RF writes", writes > 0),
        ("draws the display", screens[0].count("\u2588") > 100),
        ("keys drive the menu", len(set(screens)) == 3),
    ]
    checks += signal_checks(args.app)
    checks += boot_check(args.app)
    checks += icf_check(args.app)
    checks += mcp_checks(args.app)
    with tempfile.TemporaryDirectory(prefix="ra89r-emu-test-") as tmp:
        checks += serial_checks(args.app, tmp)
    if args.stock:
        checks += stock_checks(args.stock)
    for name, ok in checks:
        print("%-28s %s" % (name, "ok" if ok else "FAIL"))
    return 0 if all(ok for _, ok in checks) else 1


if __name__ == "__main__":
    sys.exit(main())
