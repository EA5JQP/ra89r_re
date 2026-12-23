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

import panel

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


def monitor_script(tmp, app, bootloader=None, eeprom=None, rf_trace=None):
    """Renode commands that build the machine, with its files under tmp.

    The console goes to tmp/uart.log, the panel to tmp/frame.bin, and keys are
    read from tmp/keys.txt.
    """
    with open(app, "rb") as f:
        data = f.read()
    boot = None
    if bootloader:
        with open(bootloader, "rb") as f:
            boot = f.read()
    image = os.path.join(tmp, "flash.bin")
    with open(image, "wb") as f:
        f.write(flash_image(data, boot))
    commands = [
        "$image=@" + image,
        "$uartlog=@" + os.path.join(tmp, "uart.log"),
        "include @" + os.path.join(HERE, "ra89r.resc"),
        "sysbus.panel Connect @%s @%s"
        % (os.path.join(tmp, "keys.txt"), os.path.join(tmp, "frame.bin")),
    ]
    if eeprom:
        commands.append("sysbus.spiFlash Load @" + os.path.abspath(eeprom))
    if rf_trace:
        commands.append("sysbus.rfBus TraceTo @" + os.path.abspath(rf_trace))
    return commands


def renode_command(commands):
    return [find_renode(), "--disable-xwt", "--console", "--plain", "-e", "; ".join(commands)]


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
    ap.add_argument(
        "--keys", default="", metavar="NAMES",
        help='press these keys in turn after --send, e.g. "MENU DOWN EXIT"',
    )
    ap.add_argument("--screen", action="store_true", help="print the display at the end")
    ap.add_argument("--png", metavar="FILE", help="save the display at the end")
    ap.add_argument(
        "--signal", metavar="MHZ,DBM[,TONE]",
        help="a signal on the air after --seconds; TONE is ctcss:88.5 or dcs:023N",
    )
    ap.add_argument("--rf-trace", metavar="FILE", help="log every RF register write")
    ap.add_argument("--log", help="keep Renode's own log in this file")
    args = ap.parse_args()
    unknown = [k for k in args.keys.split() if k not in panel.KEYS]
    if unknown:
        ap.error("unknown key %s; keys are %s" % (" ".join(unknown), " ".join(panel.KEYS)))

    with tempfile.TemporaryDirectory(prefix="ra89r-emu-") as tmp:
        commands = monitor_script(tmp, args.app, args.bootloader, args.eeprom, args.rf_trace)
        commands.append('emulation RunFor "%f"' % args.seconds)
        if args.signal:
            parts = args.signal.split(",") + ["none"]
            commands += ['sysbus.rfBus Signal "%s" %d "%s"' % (parts[0], int(parts[1]), parts[2]),
                         'emulation RunFor "2"']
        # One character every 100 ms: slow enough that the firmware takes each
        # as typed, not as part of a CAT burst.
        for char in args.send:
            commands += ["sysbus.usart1 WriteChar 0x%02X" % ord(char), 'emulation RunFor "0.1"']
        if args.keys:
            # queued in the panel, which presses and releases them in order
            commands += ['sysbus.panel Tap "%s"' % key for key in args.keys.split()]
            commands.append('emulation RunFor "%f"' % (0.5 + 0.4 * len(args.keys.split())))
        if args.pty:
            commands += [
                'emulation CreateUartPtyTerminal "term" "%s" false' % os.path.abspath(args.pty),
                "connector Connect sysbus.usart1 term",
                "start",
            ]
            print("console on %s (115200); Ctrl-C stops" % args.pty, flush=True)
            try:
                subprocess.run(renode_command(commands))
            except KeyboardInterrupt:
                pass
            return 0
        commands += ["cpu PC", "quit"]
        proc = subprocess.run(
            renode_command(commands), capture_output=True, text=True, errors="replace"
        )
        if args.log:
            with open(args.log, "w") as f:
                f.write(proc.stdout + proc.stderr)
        uart = ""
        if os.path.exists(os.path.join(tmp, "uart.log")):
            with open(os.path.join(tmp, "uart.log"), "rb") as f:
                uart = f.read().decode("latin-1")
        sys.stdout.write(uart)
        if proc.returncode != 0 or not os.path.exists(os.path.join(tmp, "frame.bin")):
            sys.stderr.write(proc.stdout[-4000:] + proc.stderr[-4000:])
            return 1
        if args.screen or args.png:
            with open(os.path.join(tmp, "frame.bin"), "rb") as f:
                frame = f.read()
            if args.screen:
                print(panel.ascii_art(frame))
            if args.png:
                with open(args.png, "wb") as f:
                    f.write(panel.png(frame))
    return 0


if __name__ == "__main__":
    sys.exit(main())
