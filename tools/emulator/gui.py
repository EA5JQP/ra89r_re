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

import face  # noqa: E402
import panel  # noqa: E402
import run  # noqa: E402

HEIGHT = 900            # starting height of the window, if the screen has room
SMALLEST = 300          # the radio can be shrunk down to this height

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
        super().__init__(application=app, title="RA89R emulator")
        self.radio = radio
        self.shown = None

        self.mouse_key = None
        self.face = Gtk.DrawingArea(hexpand=True, vexpand=True, has_tooltip=True)
        # the content size is a minimum; the starting size is set below
        self.face.set_content_width(round(face.WIDTH * SMALLEST / face.HEIGHT))
        self.face.set_content_height(SMALLEST)
        self.face.set_draw_func(self.draw)
        self.face.connect("query-tooltip", self.on_tooltip)
        click = Gtk.GestureClick()
        click.connect("pressed", self.on_press)
        click.connect("released", self.on_release)
        click.connect("cancel", self.on_release)
        click.connect("unpaired-release", self.on_release)
        self.face.add_controller(click)
        motion = Gtk.EventControllerMotion()
        motion.connect("motion", lambda _c, x, y: self.face.set_cursor_from_name(
            "pointer" if self.key_under(x, y) else None))
        self.face.add_controller(motion)
        self.status = Gtk.Label(label="starting…")

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin_top=8,
                      margin_bottom=10, margin_start=12, margin_end=12)
        for widget in (self.face, self.status, self.signal_row()):
            box.append(widget)
        self.set_child(box)
        monitors = self.get_display().get_monitors()
        screen = min((monitors.get_item(i).get_geometry().height
                      for i in range(monitors.get_n_items())), default=HEIGHT)
        # leave room for the desktop's bars and the title bar
        height = min(HEIGHT, int(screen * 0.85))
        self.set_default_size(round(face.WIDTH * height / face.HEIGHT), height)

        keyboard = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        keyboard.connect("key-pressed", self.on_key, True)
        keyboard.connect("key-released", self.on_key_released)
        self.add_controller(keyboard)
        # a key released while the window is not focused is never reported
        self.connect("notify::is-active",
                     lambda *_: self.is_active() or (radio.release_all(),
                                                     self.face.queue_draw()))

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

    def placement(self):
        """Scale and offset that centre the radio in the drawing area."""
        width, height = self.face.get_width(), self.face.get_height()
        scale = min(width / face.WIDTH, height / face.HEIGHT) or 1
        return scale, (width - face.WIDTH * scale) / 2, (height - face.HEIGHT * scale) / 2

    def key_under(self, x, y):
        scale, left, top = self.placement()
        return face.key_at((x - left) / scale, (y - top) / scale)

    def draw(self, _area, cr, _width, _height):
        scale, left, top = self.placement()
        cr.translate(left, top)
        cr.scale(scale, scale)
        face.draw(cr, self.shown, self.radio.held)

    def on_press(self, _gesture, _count, x, y):
        self.set_focus(None)
        self.mouse_key = self.key_under(x, y)
        if self.mouse_key:
            self.radio.key(self.mouse_key, True)
            self.face.queue_draw()

    def on_release(self, *_):
        if self.mouse_key:
            self.radio.key(self.mouse_key, False)
            self.mouse_key = None
            self.face.queue_draw()

    def on_tooltip(self, _widget, x, y, _keyboard, tooltip):
        name = self.key_under(x, y)
        if name is None:
            return False
        shortcuts = [k for k, v in PC_KEYS.items() if v == name and not k.startswith("KP_")]
        tooltip.set_text("%s  (%s)" % (name, ", ".join(shortcuts)) if shortcuts else name)
        return True

    def on_key(self, _controller, keyval, _code, _state, down):
        if down and isinstance(self.get_focus(), Gtk.Text):
            return False                    # typing into one of the signal fields
        name = PC_KEYS.get(Gdk.keyval_name(keyval))
        if name is None:
            return False
        self.radio.key(name, down)
        self.face.queue_draw()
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
        if self.shown is None:
            self.status.set_label("")
        self.shown = frame
        self.face.queue_draw()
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
