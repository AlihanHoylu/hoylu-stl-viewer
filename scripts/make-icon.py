"""Draws the Hoylu icon (the cube on the blue tile from the main menu) with the standard library only.

    python3 scripts/make-icon.py assets

Writes hoylu.ico (16-256 px, for the Windows programs and the installer) and
hoylu.png (256 px, the window icon).
"""
import math, os, struct, sys, zlib

TOP, BOTTOM = (82, 146, 250), (48, 108, 228)
CUBE = [(0.5, 0.08), (0.88, 0.29), (0.88, 0.71), (0.5, 0.92), (0.12, 0.71), (0.12, 0.29)]
INNER = [((0.12, 0.29), (0.5, 0.5)), ((0.5, 0.5), (0.88, 0.29)), ((0.5, 0.5), (0.5, 0.92))]
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]


def segment_distance(p, a, b):
    ax, ay = p[0] - a[0], p[1] - a[1]
    bx, by = b[0] - a[0], b[1] - a[1]
    t = max(0.0, min(1.0, (ax * bx + ay * by) / (bx * bx + by * by)))
    return math.hypot(ax - bx * t, ay - by * t)


def render(n):
    """RGBA rows, straight alpha. Edges are anti-aliased from signed distances."""
    margin = 0 if n <= 32 else n * 0.03
    side = n - 2 * margin
    radius = side * 0.22
    # Small icons get a larger, bolder cube so it still reads at 16 px.
    cube = side * (0.66 if n <= 24 else 0.6)
    width = max(1.5, cube / 9.0)
    origin = (n - cube) / 2.0
    point = lambda u: (origin + u[0] * cube, origin + u[1] * cube)
    segments = [(point(CUBE[i]), point(CUBE[(i + 1) % len(CUBE)])) for i in range(len(CUBE))]
    segments += [(point(a), point(b)) for a, b in INNER]

    rows = []
    half = side / 2.0
    for y in range(n):
        row = bytearray()
        for x in range(n):
            p = (x + 0.5, y + 0.5)
            qx = abs(p[0] - n / 2.0) - (half - radius)
            qy = abs(p[1] - n / 2.0) - (half - radius)
            tile = math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - radius
            alpha = max(0.0, min(1.0, 0.5 - tile))
            line = min(segment_distance(p, a, b) for a, b in segments) - width / 2.0
            white = max(0.0, min(1.0, 0.5 - line))
            t = p[1] / n
            bg = [TOP[i] + (BOTTOM[i] - TOP[i]) * t for i in range(3)]
            rgb = [round(c + (255 - c) * white) for c in bg]
            row += bytes(rgb + [round(alpha * 255)])
        rows.append(bytes(row))
    return rows


def png(n, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + r for r in rows)
    header = struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def dib(n, rows):
    """Classic 32-bit icon image: BGRA bottom-up, then an all-zero AND mask (alpha decides)."""
    header = struct.pack("<IiiHHIIiiII", 40, n, 2 * n, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(bytes(r[i + j] for i in range(0, len(r), 4) for j in (2, 1, 0, 3)) for r in reversed(rows))
    mask = b"\0" * (((n + 31) // 32) * 4 * n)
    return header + pixels + mask


def main(out):
    os.makedirs(out, exist_ok=True)
    images = []
    for n in SIZES:
        rows = render(n)
        # 256 px is stored as PNG, as Windows expects; smaller sizes as plain bitmaps.
        images.append((n, png(n, rows) if n == 256 else dib(n, rows)))
        if n == 256:
            with open(os.path.join(out, "hoylu.png"), "wb") as f:
                f.write(png(n, rows))
    offset = 6 + 16 * len(images)
    ico = struct.pack("<HHH", 0, 1, len(images))
    for n, data in images:
        ico += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    ico += b"".join(data for _, data in images)
    with open(os.path.join(out, "hoylu.ico"), "wb") as f:
        f.write(ico)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "assets")
