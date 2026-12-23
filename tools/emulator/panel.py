"""The host side of the emulated front panel (frame and key files).  Stdlib only.

See PY32_FrontPanel in ra89r_peripherals.cs.
"""
import struct
import zlib

WIDTH, HEIGHT = 128, 64
FRAME_BYTES = WIDTH * HEIGHT // 8 + 1       # pages, then the LED byte
KEYS = ("PTT", "PTT2", "SIDE1", "SIDE2", "MENU", "EXIT", "UP", "DOWN", "F", "STAR",
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9")


def pixels(frame):
    """64 rows of 128 booleans."""
    return [[bool(frame[(y // 8) * WIDTH + x] >> (y % 8) & 1) for x in range(WIDTH)]
            for y in range(HEIGHT)]


def ascii_art(frame):
    """Two pixel rows per text line."""
    rows = pixels(frame)
    glyph = {(False, False): " ", (True, False): "▀",
             (False, True): "▄", (True, True): "█"}
    lines = ["".join(glyph[pair] for pair in zip(rows[y], rows[y + 1]))
             for y in range(0, HEIGHT, 2)]
    edge = "+" + "-" * WIDTH + "+"
    return "\n".join([edge] + ["|" + line + "|" for line in lines] + [edge])


def rgb(frame, scale):
    """The panel as packed RGB, scaled up: (width, height, bytes)."""
    on, off = bytes((20, 30, 20)), bytes((255, 170, 60))
    out = bytearray()
    for row in pixels(frame):
        line = b"".join((on if p else off) * scale for p in row)
        out += line * scale
    return WIDTH * scale, HEIGHT * scale, bytes(out)


def png(frame, scale=4):
    width, height, data = rgb(frame, scale)

    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body)))

    raw = b"".join(b"\0" + data[y * width * 3:(y + 1) * width * 3] for y in range(height))
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
