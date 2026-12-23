#!/usr/bin/env python3
"""The page in headless Firefox, driven through `serve`'s POST /cmd.

    web_test.py [APP.bin] [--shot FILE.png]

Build both first: cargo build --release, and the same with
--target wasm32-unknown-unknown --lib.  Needs firefox.
"""
import argparse
import base64
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

from test import EEPROM, EMU, REPO
from test import screen as native_screen


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("app", nargs="?", default=os.path.join(REPO, "firmware", "build", "Debug", "ra89r_fw.bin"))
    ap.add_argument("--stock", action="store_true", help="APP is the stock: no console to ask")
    ap.add_argument("--shot", help="save a picture of the radio in the page")
    args = ap.parse_args()

    server = subprocess.Popen([EMU, args.app, "--eeprom", EEPROM, "-c", "serve 0 600"],
                              stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    url = server.stderr.readline().split()[-1]

    def cmd(line, headers={}):
        request = urllib.request.Request(url + "cmd", line.encode(), headers)
        try:
            with urllib.request.urlopen(request, timeout=90) as r:
                return r.status, r.read().decode()
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode()

    def screen():
        return cmd("screen")[1].strip()

    def native(keys):
        return native_screen(args.app, keys, 6).strip()

    checks = []
    with tempfile.TemporaryDirectory() as profile:
        browser = subprocess.Popen(["firefox", "--headless", "--no-remote", "--profile", profile, url],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(8)
            checks.append(("page shows the radio", screen() == native("")))
            cmd("key MENU DOWN DOWN")
            checks.append(("keys by command", screen() == native("MENU DOWN DOWN")))
            cmd("key EXIT")
            time.sleep(1)
            # the middle of the F key, then of the down rocker
            cmd("click 219 1096")
            cmd("click 366 1130")
            time.sleep(2)
            checks.append(("keys by clicking", screen() == native("MENU DOWN DOWN EXIT MENU DOWN")))
            if not args.stock:
                cmd("uart")
                cmd("send i")
                checks.append(("console", "reset cause power-on" in cmd("uart")[1]))
            cmd("signal 144.975 -70")
            time.sleep(1)
            checks.append(("signal opens audio", cmd("reg 4815 0x49")[1].strip() == "0x1A02"))
            # hold * (long press: scan) against a short press of it
            cmd("click 224 1428 0.1")
            time.sleep(1)
            short = screen()
            cmd("key STAR EXIT")
            cmd("click 224 1428 2")
            time.sleep(1)
            checks.append(("long press by holding", screen() != short))
            cmd("key EXIT EXIT")
            checks.append(("bad command refused", cmd("nonsense")[0] == 400))
            checks.append(("other sites refused", cmd("screen", {"Origin": "http://example.com"})[0] == 403))
            time.sleep(5)      # by itself, with no commands in the way
            speed = cmd("speed")[1]
            checks.append(("keeps up (%s)" % speed, speed[:1].isdigit() and float(speed.split()[0]) > 0.95))
            if args.shot:
                data = cmd("face")[1].split(",", 1)[-1]
                with open(args.shot, "wb") as f:
                    f.write(base64.b64decode(data))
        finally:
            browser.terminate()
            browser.wait(20)
            server.terminate()
            server.wait(10)
    for name, ok in checks:
        print("%-36s %s" % (name, "ok" if ok else "FAIL"))
    return 0 if all(ok for _, ok in checks) else 1


if __name__ == "__main__":
    sys.exit(main())
