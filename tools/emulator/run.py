#!/usr/bin/env python3
"""Run an RA89R firmware image in Renode.

    run.py APP.bin [--bootloader bootloader.bin] [--seconds 5]

APP.bin is the raw application linked at 0x08004000.  Prints what the firmware
sent on USART1.  Stdlib only.  See docs/ra89r_emulator.md.
"""
import argparse
import glob
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
FLASH_SIZE = 0x60000
APP_OFFSET = 0x4000


def find_renode():
    found = os.environ.get("RENODE")
    if found:
        return found
    hits = sorted(glob.glob(os.path.expanduser("~/Apps/renode/*/renode")))
    return hits[-1] if hits else "renode"


def flash_image(app, bootloader=None):
    """A whole erased flash (0xFF) with the images placed in it."""
    image = bytearray(b"\xff" * FLASH_SIZE)
    if len(app) > FLASH_SIZE - APP_OFFSET:
        sys.exit("application does not fit in flash")
    if bootloader is not None:
        if len(bootloader) > APP_OFFSET:
            sys.exit("bootloader is larger than 16K")
        image[: len(bootloader)] = bootloader
    image[APP_OFFSET : APP_OFFSET + len(app)] = app
    return bytes(image)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("app")
    ap.add_argument("--bootloader")
    ap.add_argument("--eeprom", help="external SPI NOR image (read only; default erased)")
    ap.add_argument("--seconds", type=float, default=5.0, help="virtual time to run")
    ap.add_argument(
        "--send", default="", help="console characters to type after --seconds"
    )
    ap.add_argument(
        "--pty", metavar="PATH",
        help="run until interrupted with the console on a PTY linked at PATH",
    )
    ap.add_argument("--rf-trace", metavar="FILE", help="log every RF register write")
    ap.add_argument("--log", help="keep Renode's own log in this file")
    args = ap.parse_args()

    with open(args.app, "rb") as f:
        app = f.read()
    boot = None
    if args.bootloader:
        with open(args.bootloader, "rb") as f:
            boot = f.read()

    with tempfile.TemporaryDirectory(prefix="ra89r-emu-") as tmp:
        image = os.path.join(tmp, "flash.bin")
        uartlog = os.path.join(tmp, "uart.log")
        with open(image, "wb") as f:
            f.write(flash_image(app, boot))
        eeprom = []
        if args.eeprom:
            eeprom = ["sysbus.spiFlash Load @" + os.path.abspath(args.eeprom)]
        if args.rf_trace:
            eeprom.append("sysbus.rfBus TraceTo @" + os.path.abspath(args.rf_trace))
        script = "; ".join(
            [
                "$image=@" + image,
                "$uartlog=@" + uartlog,
                "include @" + os.path.join(HERE, "ra89r.resc"),
            ]
            + eeprom
            + [
                'emulation RunFor "%f"' % args.seconds,
            ]
        )
        # One character every 100 ms: slow enough that the firmware takes each
        # as typed, not as part of a CAT burst.
        for char in args.send:
            script += '; sysbus.usart1 WriteChar 0x%02X; emulation RunFor "0.1"' % ord(char)
        if args.pty:
            script += (
                '; emulation CreateUartPtyTerminal "term" "%s" false'
                "; connector Connect sysbus.usart1 term; start" % os.path.abspath(args.pty)
            )
            print("console on %s (115200); Ctrl-C stops" % args.pty, flush=True)
            try:
                subprocess.run(
                    [find_renode(), "--disable-xwt", "--console", "--plain", "-e", script]
                )
            except KeyboardInterrupt:
                pass
            return 0
        script += "; quit"
        proc = subprocess.run(
            [find_renode(), "--disable-xwt", "--console", "--plain", "-e", script],
            capture_output=True,
            text=True,
            errors="replace",
        )
        if args.log:
            with open(args.log, "w") as f:
                f.write(proc.stdout + proc.stderr)
        uart = ""
        if os.path.exists(uartlog):
            with open(uartlog, "rb") as f:
                uart = f.read().decode("latin-1")
        sys.stdout.write(uart)
        if proc.returncode != 0 or not uart:
            sys.stderr.write(proc.stdout[-4000:] + proc.stderr[-4000:])
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
