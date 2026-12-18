"""Draws the HoyluPP icon (the layered H from the main menu) with the standard library only.

    python3 scripts/make-icon.py assets

Writes hoylu.ico (16-256 px, for the Windows programs and the installer) and
hoylu.png (256 px, the window icon).
"""
import math, os, struct, sys, zlib

# Same 64-unit drawing as app/home.rs, centered in a transparent square.
LAYERS = [(26, 173, 190), (35, 94, 211), (29, 84, 197)]
SHADOWS = [tuple(round(c * 0.84) for c in color) for color in LAYERS]
LETTER = [((-14, 15), (0, 8)), ((0, 22), (14, 15)), ((-7, 11.5), (7, 18.5))]
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]


def segment_distance(p, a, b):
    ax, ay = p[0] - a[0], p[1] - a[1]
    bx, by = b[0] - a[0], b[1] - a[1]
    t = max(0.0, min(1.0, (ax * bx + ay * by) / (bx * bx + by * by)))
    return math.hypot(ax - bx * t, ay - by * t)


def sample(x, y, weight):
    # x is relative to the vertical seam. The top diamond is centered at (0, 15).
    slope = abs(x) * 0.5
    if slope > 15 or y < slope:
        return None
    depth = y - (30 - slope)
    if depth < 0:
        if any(segment_distance((x, y), a, b) <= weight for a, b in LETTER):
            return (255, 255, 255)
        return LAYERS[0]
    layer = int(depth // 12)
    if layer >= len(LAYERS) or depth % 12 >= 8:
        return None
    return (SHADOWS if x > 0 else LAYERS)[layer]


def render(n):
    """Supersample each size separately, thickening the H for small icons."""
    scale = 64 / n
    weight = max(1.5, scale * 0.6)
    samples = 8 if n <= 48 else 4
    offsets = [(i + 0.5) / samples for i in range(samples)]
    rows = []
    for y in range(n):
        row = bytearray()
        for x in range(n):
            r = g = b = count = 0
            for dy in offsets:
                for dx in offsets:
                    color = sample((x + dx) * scale - 32, (y + dy) * scale - 1, weight)
                    if color is not None:
                        r += color[0]
                        g += color[1]
                        b += color[2]
                        count += 1
            if count:
                row.extend((round(r / count), round(g / count), round(b / count), round(255 * count / samples**2)))
            else:
                row.extend((0, 0, 0, 0))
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
