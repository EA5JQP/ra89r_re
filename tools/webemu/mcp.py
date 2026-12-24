#!/usr/bin/env python3
"""An MCP server (stdio) for the emulated radio.

    mcp.py                 runs its own emulator, no browser
    mcp.py --url URL       drives the radio open in a browser, served by
                           ra89r-emu ... -c "serve PORT"

Build first: cargo build --release (in tools/webemu).  Stdlib only.  See
docs/ra89r_emulator.md.
"""
import argparse
import base64
import itertools
import json
import os
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
EMU = os.path.join(HERE, "target", "release", "ra89r-emu")
FIRMWARE = os.path.join(REPO, "firmware", "build", "Debug", "ra89r_fw.bin")
KEYS = "PTT PTT2 SIDE1 SIDE2 MENU EXIT UP DOWN STAR F 0 1 2 3 4 5 6 7 8 9".split()


class Failed(Exception):
    """A command the emulator refused; the text says why."""


class Local:
    """Our own ra89r-emu, fed commands on its standard input."""

    def __init__(self):
        self.process = None
        self.counter = itertools.count()

    def boot(self, firmware, eeprom=None, bootloader=None):
        self.stop()
        if not os.path.exists(EMU):
            raise Failed("build the emulator first: cargo build --release in " + HERE)
        for path in (firmware, eeprom, bootloader):
            if path and not os.path.isfile(path):
                raise Failed("no such file: " + path)
        args = [EMU, firmware, "--keep-going"]
        if eeprom:
            args += ["--eeprom", eeprom]
        if bootloader:
            args += ["--bootloader", bootloader]
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.STDOUT)

    def command(self, line):
        if self.process is None:
            raise Failed("no radio is running: call boot first")
        mark = "@@end-%d" % next(self.counter)
        output = b""
        try:
            self.process.stdin.write(("%s\necho %s\n" % (line, mark)).encode())
            self.process.stdin.flush()
            while not output.endswith((mark + "\n").encode()):
                more = self.process.stdout.readline()
                if not more:
                    raise BrokenPipeError
                output += more
        except BrokenPipeError:
            self.stop()
            raise Failed("the emulator stopped: " + output.decode(errors="replace")[-500:])
        text = output[: -len(mark) - 1].decode(errors="replace").replace("\r", "")
        if text.startswith("error: "):
            raise Failed(text[7:].strip())
        return text

    def png(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "screen.png")
            self.command("png " + path)
            with open(path, "rb") as f:
                return f.read()

    def stop(self):
        if self.process:
            self.process.kill()
            self.process.wait()
            self.process = None


class Page:
    """The radio in a browser, through `serve`."""

    def __init__(self, url):
        self.url = url.rstrip("/") + "/cmd"

    def command(self, line):
        try:
            with urllib.request.urlopen(urllib.request.Request(self.url, line.encode()), timeout=90) as r:
                return r.read().decode(errors="replace").replace("\r", "")
        except urllib.error.HTTPError as e:
            raise Failed(e.read().decode(errors="replace").strip())
        except OSError as e:
            raise Failed("cannot reach ra89r-emu at %s: %s" % (self.url, e))

    def png(self):
        # the whole radio, LEDs included
        return base64.b64decode(self.command("face").split(",", 1)[-1])


def schema(required=(), **properties):
    return {"type": "object", "properties": properties, "required": list(required), "additionalProperties": False}


KEY = {"type": "string", "enum": KEYS}
TOOLS = [
    ("boot", "Start (or restart) a radio and run it for 5 seconds. Without arguments: our firmware, "
     "ra89r_fw, with an erased flash chip (no channels). Paths are files on this computer.",
     schema(firmware={"type": "string", "description": ".icf update file, or raw application image linked at 0x08004000"},
            eeprom={"type": "string", "description": "external flash dump; never written back"},
            bootloader={"type": "string"})),
    ("press_keys", "Press keys in turn, and return the screen afterwards. MENU is the radio's F key, "
     "EXIT its A/B key, F its # key.", schema(["keys"], keys={"type": "array", "items": KEY, "minItems": 1})),
    ("set_key", "Hold a key for some seconds (a long press), or just press it down or release it "
     "(for example to keep PTT held). Returns the screen.",
     schema(["key", "action"], key=KEY, action={"type": "string", "enum": ["hold", "down", "up"]},
            seconds={"type": "number", "description": "for hold, default 2"})),
    ("screen", "The radio's display as an image, and which LEDs are lit.", schema()),
    ("set_signal", "Put a signal on the air for the receivers to hear.",
     schema(["mhz"], mhz={"type": "number"}, dbm={"type": "integer", "description": "default -80"},
            tone={"type": "string", "description": "none, ctcss:88.5, dcs:023N or dcs:023I"})),
    ("clear_signal", "Take the signal off the air.", schema()),
    ("run", "Let the radio run. A browser radio runs by itself in real time anyway.",
     schema(["seconds"], seconds={"type": "number", "minimum": 0, "maximum": 60})),
    ("console", "Type on the radio's serial console (if send is given; 'h' lists its commands) and "
     "return what it printed since the last call.", schema(send={"type": "string", "maxLength": 100})),
    ("read_register", "Read a register of one of the two transceiver chips.",
     schema(["chip", "register"], chip={"type": "integer", "enum": [4829, 4815]},
            register={"type": "integer", "minimum": 0, "maximum": 127})),
]


class Server:
    def __init__(self, radio):
        self.radio = radio

    def picture(self):
        led = self.radio.command("led").strip()
        return [{"type": "image", "mimeType": "image/png", "data": base64.b64encode(self.radio.png()).decode()},
                {"type": "text", "text": "LEDs: " + led}]

    def call(self, name, args):
        """Returns the content of a tool result."""
        send = self.radio.command

        def say(text):
            return [{"type": "text", "text": text.strip() or "ok"}]

        def key(value):
            if value not in KEYS:
                raise Failed("unknown key %r" % value)
            return value

        def word(value):
            if len(str(value).split()) != 1:
                raise Failed("bad value %r" % value)
            return str(value)

        if name == "boot":
            if isinstance(self.radio, Page):
                raise Failed("the radio is the one in the browser: load or restart it there")
            self.radio.boot(args.get("firmware") or FIRMWARE, args.get("eeprom"), args.get("bootloader"))
            send("run 5")
            return say(send("uart")[-8000:])
        if name == "press_keys":
            send("key " + " ".join(key(k) for k in args["keys"]))
            return self.picture()
        if name == "set_key":
            k, action = key(args["key"]), args["action"]
            if action == "hold":
                send("down " + k)
                send("run %f" % min(float(args.get("seconds", 2)), 30))
                send("up " + k)
                send("run 0.5")
            elif action in ("down", "up"):
                send("%s %s" % (action, k))
                send("run 0.5")
            else:
                raise Failed("action is hold, down or up")
            return self.picture()
        if name == "screen":
            return self.picture()
        if name == "set_signal":
            send("signal %f %d %s" % (float(args["mhz"]), int(args.get("dbm", -80)), word(args.get("tone", "none"))))
            send("run 1")
            return say("on the air; LEDs: " + send("led").strip())
        if name == "clear_signal":
            send("signal off")
            send("run 1")
            return say("off; LEDs: " + send("led").strip())
        if name == "run":
            send("run %f" % max(0.0, min(float(args["seconds"]), 60)))
            return say("ok")
        if name == "console":
            text = args.get("send")
            if text:
                if "\n" in text or "\r" in text:
                    raise Failed("one line at a time")
                send("uart")
                send("send " + text)
                send("run 0.5")
            return say(send("uart")[-8000:])
        if name == "read_register":
            return say(send("reg %d %d" % (int(args["chip"]), int(args["register"]))))
        raise KeyError(name)

    def handle(self, method, params):
        if method == "initialize":
            return {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ra89r-emu", "version": "0.1.0"},
                    "instructions": "An emulator of the RA89R handheld radio: real firmware on a model of "
                    "the hardware, so radio behaviour is not proven by it. Call boot first, unless driving a browser radio."}
        if method == "ping":
            return {}
        if method == "tools/list":
            return {"tools": [{"name": n, "description": d, "inputSchema": s} for n, d, s in TOOLS]}
        if method == "tools/call":
            try:
                return {"content": self.call(params.get("name"), params.get("arguments") or {})}
            except (Failed, KeyError, ValueError, TypeError) as e:
                return {"content": [{"type": "text", "text": "failed: %s" % e}], "isError": True}
        raise LookupError(method)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--url", help="drive the radio served there instead of running one")
    args = ap.parse_args()
    server = Server(Page(args.url) if args.url else Local())
    for line in sys.stdin:
        try:
            message = json.loads(line)
            method, ident = message["method"], message.get("id")
        except (ValueError, KeyError, TypeError):
            continue
        if ident is None:
            continue                      # a notification
        reply = {"jsonrpc": "2.0", "id": ident}
        try:
            reply["result"] = server.handle(method, message.get("params") or {})
        except LookupError:
            reply["error"] = {"code": -32601, "message": "unknown method " + method}
        print(json.dumps(reply), flush=True)
    if isinstance(server.radio, Local):
        server.radio.stop()


if __name__ == "__main__":
    main()
