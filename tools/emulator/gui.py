#!/usr/bin/env python3
"""The emulated radio in a window: its display, keys and LEDs.

    gui.py APP.bin [--eeprom IMAGE] [--pty /tmp/ra89r]

Click the keys (hold for a long press), or use the PC keyboard: digits, Up,
Down, Enter = F (menu), Esc = A/B (exit), # and *, Space = PTT, F1/F2 = side
keys.  The bottom row puts a simulated signal on the air.  Needs Renode and GTK 4 for Python (python3-gobject).  See
docs/ra89r_emulator.md.
"""
import argparse
import os
import subprocess
import sys
import tempfile

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

import panel  # noqa: E402
import run  # noqa: E402

SCALE = 5

# (model name, label) by row.  The labels are what is printed on the radio,
# which is not the K1 name for three of them.
SIDE_KEYS = [("PTT", "PTT"), ("SIDE1", "Side 1"), ("SIDE2", "Side 2"), ("PTT2", "PTT 2")]
KEYPAD = [
    [("MENU", "F (menu)"), ("UP", "▲"), ("DOWN", "▼"), ("EXIT", "A/B (exit)")],
    [("1", "1"), ("2", "2"), ("3", "3")],
    [("4", "4"), ("5", "5"), ("6", "6")],
    [("7", "7"), ("8", "8"), ("9", "9")],
    [("STAR", "*"), ("0", "0"), ("F", "#")],
]
PC_KEYS = {
    "Up": "UP", "Down": "DOWN", "Return": "MENU", "KP_Enter": "MENU",
    "Escape": "EXIT", "numbersign": "F", "asterisk": "STAR", "KP_Multiply": "STAR",
    "space": "PTT", "F1": "SIDE1", "F2": "SIDE2",
}
PC_KEYS.update({str(d): str(d) for d in range(10)})
PC_KEYS.update({"KP_%d" % d: str(d) for d in range(10)})


class Radio:
    """A running Renode and the two files that connect it to the window."""

    def __init__(self, tmp, args):
        self.keys = os.path.join(tmp, "keys.txt")
        self.frame_path = os.path.join(tmp, "frame.bin")
        self.log_path = os.path.join(tmp, "renode.log")
        self.held = set()
        open(self.keys, "w").close()
        commands = run.monitor_script(tmp, args.app, args.bootloader, args.eeprom,
                                      args.rf_trace)
        if args.pty:
            commands += [
                'emulation CreateUartPtyTerminal "term" "%s" false' % os.path.abspath(args.pty),
                "connector Connect sysbus.usart1 term",
            ]
        commands.append("start")
        with open(self.log_path, "w") as log:
            self.process = subprocess.Popen(
                run.renode_command(commands),
                stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT,
                start_new_session=True,    # Ctrl-C reaches us, then we stop it
            )

    def key(self, name, down):
        if down == (name in self.held):
            return                          # keyboard auto-repeat
        self.held.symmetric_difference_update([name])
        with open(self.keys, "a") as f:
            f.write("%s %s\n" % ("down" if down else "up", name))

    def signal(self, mhz=None, dbm=0, tone="none"):
        """Put a signal on the air; no frequency takes it away."""
        with open(self.keys, "a") as f:
            f.write("signal off\n" if mhz is None else "signal %s %d %s\n" % (mhz, dbm, tone))

    def release_all(self):
        for name in list(self.held):
            self.key(name, False)

    def frame(self):
        try:
            with open(self.frame_path, "rb") as f:
                data = f.read()
        except FileNotFoundError:
            return None
        return data if len(data) == panel.FRAME_BYTES else None

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


class Window(Gtk.ApplicationWindow):
    def __init__(self, app, radio):
        super().__init__(application=app, title="RA89R emulator", resizable=False)
        self.radio = radio
        self.shown = None

        self.screen = Gtk.Picture(can_shrink=False)
        self.screen.set_size_request(panel.WIDTH * SCALE, panel.HEIGHT * SCALE)
        self.status = Gtk.Label(label="starting…", xalign=0)

        side = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        for name, label in SIDE_KEYS:
            side.append(self.button(name, label))

        pad = Gtk.Grid(column_spacing=6, row_spacing=6, column_homogeneous=True,
                       halign=Gtk.Align.CENTER)
        for row, keys in enumerate(KEYPAD):
            for column, (name, label) in enumerate(keys):
                button = self.button(name, label)
                button.set_size_request(90, -1)
                pad.attach(button, column, row, 1, 1)

        right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        for widget in (self.screen, self.status, pad, self.signal_row()):
            right.append(widget)

        box = Gtk.Box(spacing=10, margin_top=12, margin_bottom=12,
                      margin_start=12, margin_end=12)
        box.append(side)
        box.append(right)
        self.set_child(box)

        keyboard = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        keyboard.connect("key-pressed", self.on_key, True)
        keyboard.connect("key-released", self.on_key_released)
        self.add_controller(keyboard)
        # a key released while the window is not focused is never reported
        self.connect("notify::is-active",
                     lambda *_: self.is_active() or radio.release_all())

        GLib.timeout_add(50, self.refresh)

    def signal_row(self):
        """The simulated signal: what the two receivers can hear."""
        self.on_air = Gtk.ToggleButton(label="Signal", focusable=False)
        self.mhz = Gtk.Entry(text="144.975", width_chars=10)
        self.dbm = Gtk.SpinButton.new_with_range(-130, 0, 1)
        self.dbm.set_value(-80)
        self.tone = Gtk.Entry(text="none", width_chars=11,
                              tooltip_text="none, ctcss:88.5, dcs:023N or dcs:023I")
        self.on_air.connect("toggled", self.send_signal)
        self.dbm.connect("value-changed", self.send_signal)
        for entry in (self.mhz, self.tone):
            entry.connect("activate", self.send_signal)    # Enter applies

        row = Gtk.Box(spacing=6, halign=Gtk.Align.CENTER)
        for widget in (self.on_air, self.mhz, Gtk.Label(label="MHz"), self.dbm,
                       Gtk.Label(label="dBm"), self.tone):
            row.append(widget)
        return row

    def send_signal(self, *_):
        self.set_focus(None)                               # keys go to the radio again
        if not self.on_air.get_active():
            self.radio.signal()
            return
        mhz, tone = self.mhz.get_text().strip(), self.tone.get_text().strip() or "none"
        try:
            float(mhz)
        except ValueError:
            self.on_air.set_active(False)
            return
        self.radio.signal(mhz, self.dbm.get_value_as_int(), "".join(tone.split()))

    def button(self, name, label):
        button = Gtk.Button(label=label, focusable=False)
        click = Gtk.GestureClick(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        click.connect("pressed", lambda *_: self.radio.key(name, True))
        click.connect("released", lambda *_: self.radio.key(name, False))
        click.connect("cancel", lambda *_: self.radio.key(name, False))
        click.connect("unpaired-release", lambda *_: self.radio.key(name, False))
        button.add_controller(click)
        return button

    def on_key(self, _controller, keyval, _code, _state, down):
        if down and isinstance(self.get_focus(), Gtk.Text):
            return False                    # typing into one of the signal fields
        name = PC_KEYS.get(Gdk.keyval_name(keyval))
        if name is None:
            return False
        self.radio.key(name, down)
        return True

    def on_key_released(self, controller, keyval, code, state):
        self.on_key(controller, keyval, code, state, False)

    def refresh(self):
        if self.radio.process.poll() is not None:
            with open(self.radio.log_path, errors="replace") as f:
                sys.stderr.write(f.read()[-4000:])
            self.status.set_label("Renode stopped; see the terminal")
            return False
        frame = self.radio.frame()
        if frame is None or frame == self.shown:
            return True
        self.shown = frame
        width, height, data = panel.rgb(frame, SCALE)
        self.screen.set_paintable(Gdk.MemoryTexture.new(
            width, height, Gdk.MemoryFormat.R8G8B8, GLib.Bytes.new(data), width * 3))
        leds = frame[-1]
        self.status.set_markup("<span foreground='%s'>●</span> TX   "
                               "<span foreground='%s'>●</span> RX"
                               % ("#e03030" if leds & 1 else "#808080",
                                  "#20b040" if leds & 2 else "#808080"))
        return True


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("app")
    ap.add_argument("--bootloader")
    ap.add_argument("--eeprom", help="external SPI NOR image (read only; default erased)")
    ap.add_argument("--pty", metavar="PATH", help="also put the console on a PTY")
    ap.add_argument("--rf-trace", metavar="FILE", help="log every RF register write")
    args = ap.parse_args()

    with tempfile.TemporaryDirectory(prefix="ra89r-emu-") as tmp:
        radio = Radio(tmp, args)
        app = Gtk.Application()
        app.connect("activate", lambda a: Window(a, radio).present())
        try:
            return app.run(None)
        except KeyboardInterrupt:
            return 0
        finally:
            radio.stop()


if __name__ == "__main__":
    sys.exit(main())
