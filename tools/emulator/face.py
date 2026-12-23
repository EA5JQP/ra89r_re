"""The front of the radio, drawn with cairo, and where its keys are.

Drawn after the RA89R's product pictures; nothing here is copied from them.
Coordinates are "face units": the radio is WIDTH x HEIGHT of them.
"""
import math

import cairo

import panel

WIDTH, HEIGHT = 710, 1545
SCREEN = (167, 735, 400, 200)           # x, y, w, h of the lit pixels (2:1)

BLUE = (0.11, 0.15, 0.36)
PIXEL = (0.66, 0.85, 1.0)
ORANGE = (0.95, 0.60, 0.10)
WHITE = (0.93, 0.93, 0.93)

# name -> (x, y, w, h).  The names are the model's (panel.KEYS): the radio's F
# is MENU, A/B is EXIT, # is F.  Which orange key is PTT and which round one is
# SIDE1 is assumed (upper first).
KEYS = {
    "PTT": (8, 390, 62, 200),
    "PTT2": (8, 615, 62, 200),
    "SIDE1": (16, 850, 52, 100),
    "SIDE2": (16, 965, 52, 100),
    "MENU": (162, 1030, 114, 133),
    "UP": (294, 1030, 144, 65),
    "DOWN": (294, 1098, 144, 65),
    "EXIT": (460, 1030, 112, 133),
}
for _row, _names in enumerate((("1", "2", "3"), ("4", "5", "6"),
                               ("7", "8", "9"), ("STAR", "0", "F"))):
    for _column, _name in enumerate(_names):
        KEYS[_name] = (162 + 143 * _column, 1175 + 74 * _row, 124, 63)

# what is printed on the number keys: (large, small)
PRINT = {
    "1": ("1", "SCAN"), "2": ("2", "STE"), "3": ("3", "VOX"),
    "4": ("4", "PWR"), "5": ("5", "SQL"), "6": ("6", "DW"),
    "7": ("7", "LED"), "8": ("8", "LIGHT"), "9": ("9", "BEEP"),
    "STAR": ("*", "LOCK"), "0": ("0", "CH"), "F": ("#", "RADIO"),
}


def key_at(x, y):
    for name, (left, top, width, height) in KEYS.items():
        if left <= x < left + width and top <= y < top + height:
            return name
    return None


def _round(cr, x, y, w, h, r):
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 1.5 * math.pi)
    cr.close_path()


def _box(cr, x, y, w, h, r, fill, edge=None, line=4):
    _round(cr, x, y, w, h, r)
    cr.set_source_rgb(*fill)
    cr.fill_preserve()
    if edge:
        cr.set_source_rgb(*edge)
        cr.set_line_width(line)
        cr.stroke()
    cr.new_path()


def _text(cr, x, y, text, size, colour=WHITE, centre=False):
    cr.select_font_face("sans-serif", cairo.FontSlant.NORMAL, cairo.FontWeight.BOLD)
    cr.set_font_size(size)
    if centre:
        x -= cr.text_extents(text).x_advance / 2
    cr.move_to(x, y)
    cr.set_source_rgb(*colour)
    cr.show_text(text)
    return x + cr.text_extents(text).x_advance


def _body(cr):
    # antenna (cut off by the top of the picture), its collar, the knob
    _box(cr, 120, -20, 110, 240, 14, (0.13, 0.13, 0.14), (0.04, 0.04, 0.04))
    _box(cr, 112, 40, 126, 30, 6, (0.18, 0.18, 0.19))
    _box(cr, 102, 180, 144, 40, 8, (0.10, 0.10, 0.11))
    _box(cr, 462, 82, 156, 112, 16, (0.12, 0.12, 0.13), (0.03, 0.03, 0.03))
    for i in range(8):
        _box(cr, 472 + 18 * i, 92, 8, 90, 3, (0.20, 0.20, 0.21))
    _box(cr, 455, 188, 170, 30, 8, (0.08, 0.08, 0.09))
    _box(cr, 275, 168, 170, 44, 12, (0.10, 0.10, 0.11), (0.22, 0.22, 0.23))
    # case
    _box(cr, 52, 205, 620, 1325, 46, (0.135, 0.14, 0.15), (0.04, 0.04, 0.045), 6)
    _box(cr, 98, 215, 528, 1300, 36, (0.155, 0.16, 0.17))
    # the flush side key on the right (not wired: the model has no such key)
    _box(cr, 662, 430, 30, 330, 10, (0.09, 0.09, 0.10))


def _badge(cr):
    _box(cr, 155, 238, 422, 66, 22, (0.11, 0.11, 0.12), (0.26, 0.26, 0.27), 3)
    x = _text(cr, 216, 290, "RETE", 56)
    cr.set_source_rgb(0.93, 0.80, 0.20)          # the tick that is the V
    cr.set_line_width(11)
    cr.move_to(x + 2, 262)
    cr.line_to(x + 18, 286)
    cr.line_to(x + 52, 250)
    cr.stroke()
    _text(cr, x + 42, 290, "IS", 56)


def _speaker(cr):
    _box(cr, 128, 325, 470, 340, 24, (0.125, 0.13, 0.14))
    for y in (362, 456, 552):
        cr.move_to(152, y)
        cr.line_to(572, y)
        cr.line_to(572, y + 36)
        cr.line_to(542, y + 70)
        cr.line_to(182, y + 70)
        cr.line_to(152, y + 40)
        cr.close_path()
        cr.set_source_rgb(0.08, 0.08, 0.09)
        cr.fill_preserve()
        cr.set_source_rgb(0.03, 0.03, 0.03)
        cr.set_line_width(12)
        cr.stroke()
    cr.arc(186, 588, 7, 0, 2 * math.pi)
    cr.set_source_rgb(0.45, 0.45, 0.46)
    cr.fill()
    _text(cr, 201, 598, "MIC", 27, (0.45, 0.45, 0.46))


def _screen(cr, frame):
    x, y, w, h = SCREEN
    _box(cr, x - 30, y - 45, w + 60, h + 90, 28, (0.07, 0.07, 0.08), (0.22, 0.22, 0.23))
    _box(cr, x - 8, y - 20, w + 16, h + 40, 6, BLUE)
    if frame is None:
        return
    # scaled up first, so that the last (fractional) scaling stays even
    rows = panel.pixels(frame)
    scale = 4
    lit = bytes(int(c * 255) for c in reversed(PIXEL)) + b"\xff"       # BGRA
    dark = bytes(int(c * 255) for c in reversed(BLUE)) + b"\xff"
    data = bytearray()
    for row in rows:
        line = b"".join((lit if pixel else dark) * scale for pixel in row)
        data += line * scale
    surface = cairo.ImageSurface.create_for_data(
        data, cairo.Format.ARGB32, panel.WIDTH * scale, panel.HEIGHT * scale,
        panel.WIDTH * scale * 4)
    cr.save()
    cr.translate(x, y)
    cr.scale(w / (panel.WIDTH * scale), h / (panel.HEIGHT * scale))
    cr.set_source_surface(surface, 0, 0)
    cr.get_source().set_filter(cairo.Filter.GOOD)
    cr.paint()
    cr.restore()


def _indicator(cr, leds):
    """The LED on top: red for transmit, green for receive."""
    colour = (1.0, 0.16, 0.12) if leds & 1 else (0.15, 0.95, 0.30) if leds & 2 else None
    if colour:
        glow = cairo.RadialGradient(360, 188, 4, 360, 188, 90)
        glow.add_color_stop_rgba(0, *colour, 0.9)
        glow.add_color_stop_rgba(1, *colour, 0)
        cr.set_source(glow)
        cr.arc(360, 188, 90, 0, 2 * math.pi)
        cr.fill()
    _box(cr, 330, 178, 60, 20, 10, colour or (0.20, 0.07, 0.07), (0.02, 0.02, 0.02), 3)


def _keys(cr, held):
    def cap(name, radius, fill, down_fill, edge=(0.02, 0.02, 0.02)):
        x, y, w, h = KEYS[name]
        down = name in held
        _box(cr, x, y, w, h, radius, down_fill if down else fill, edge, 6)
        return x, y + (3 if down else 0), w, h

    face, pressed = (0.115, 0.12, 0.13), (0.30, 0.31, 0.34)
    for name, label in (("PTT", "PTT"), ("PTT2", "PTT2")):
        x, y, w, h = cap(name, 24, ORANGE, (1.0, 0.80, 0.40))
        cr.save()
        cr.translate(x + w / 2 + 11, y + h / 2)
        cr.rotate(-math.pi / 2)
        _text(cr, 0, 0, label, 30, (0.55, 0.33, 0.02), centre=True)
        cr.restore()
    for name in ("SIDE1", "SIDE2"):             # round, the upper with a pip
        x, y, w, h = cap(name, 26, face, pressed, (0.01, 0.01, 0.01))
        cr.arc(x + w / 2, y + h / 2, 17, 0, 2 * math.pi)
        cr.set_source_rgb(*(pressed if name in held else (0.07, 0.07, 0.08)))
        cr.fill()
        if name == "SIDE1":
            cr.arc(x + w / 2, y + h / 2, 4, 0, 2 * math.pi)
            cr.set_source_rgb(0.4, 0.4, 0.42)
            cr.fill()
    # the groove that runs from F through the rocker to A/B
    cr.set_source_rgb(0.02, 0.02, 0.02)
    cr.set_line_width(5)
    cr.move_to(240, 1097)
    cr.line_to(495, 1097)
    cr.stroke()
    x, y, w, h = cap("MENU", 24, face, pressed)
    _text(cr, x + 48, y + 87, "F", 52, (0.62, 0.90, 0.40), centre=True)
    x, y, w, h = cap("EXIT", 24, face, pressed)
    _text(cr, x + w / 2 + 4, y + 87, "A/B", 45, (0.95, 0.35, 0.28), centre=True)
    for name, offset in (("UP", 22), ("DOWN", 38)):
        x, y, w, h = cap(name, 18, face, pressed)
        _box(cr, x + w / 2 - 33, y + offset, 66, 10, 4, WHITE)
    for name, (large, small) in PRINT.items():
        x, y, w, h = cap(name, 24, face, pressed)
        end = _text(cr, x + 16, y + (56 if large == "*" else 47), large, 46)
        _text(cr, end + 8, y + 42, small, 20 if len(small) > 4 else 23)


def draw(cr, frame, held=()):
    """Draw the radio.  frame is the panel model's (None: nothing yet)."""
    _body(cr)
    _badge(cr)
    _speaker(cr)
    _screen(cr, frame)
    _indicator(cr, frame[-1] if frame else 0)
    _keys(cr, held)


def png(path, frame, held=(), scale=0.6):
    surface = cairo.ImageSurface(cairo.Format.ARGB32, round(WIDTH * scale),
                                 round(HEIGHT * scale))
    cr = cairo.Context(surface)
    cr.scale(scale, scale)
    draw(cr, frame, held)
    surface.write_to_png(path)
