import struct
import sys
import zlib
from pathlib import Path

BOLT = [(0.58, 0.06), (0.22, 0.56), (0.47, 0.56), (0.40, 0.94), (0.80, 0.42), (0.55, 0.42), (0.64, 0.06)]


def coverage(size, scale, polygon):
    grid = size * scale
    pts = [(x * grid, y * grid) for x, y in polygon]
    rows = [bytearray(grid) for _ in range(grid)]
    for gy in range(grid):
        y = gy + 0.5
        xs = []
        for (x1, y1), (x2, y2) in zip(pts, pts[1:] + pts[:1]):
            if (y1 <= y < y2) or (y2 <= y < y1):
                xs.append(x1 + (y - y1) * (x2 - x1) / (y2 - y1))
        xs.sort()
        for a, b in zip(xs[::2], xs[1::2]):
            start, end = max(0, int(a + 0.5)), min(grid, int(b + 0.5))
            if end > start:
                rows[gy][start:end] = b"\x01" * (end - start)
    out = []
    for py in range(size):
        line = []
        block = rows[py * scale:(py + 1) * scale]
        for px in range(size):
            s = sum(sum(r[px * scale:(px + 1) * scale]) for r in block)
            line.append(s / (scale * scale))
        out.append(line)
    return out


def write_png(path, size, pixel):
    raw = bytearray()
    for y in range(size):
        raw.append(0)
        for x in range(size):
            raw.extend(pixel(x, y))
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")
    Path(path).write_bytes(png)


def rounded(x, y, size, radius):
    cx = min(max(x + 0.5, radius), size - radius)
    cy = min(max(y + 0.5, radius), size - radius)
    return (x + 0.5 - cx) ** 2 + (y + 0.5 - cy) ** 2 <= radius ** 2


def main(root):
    root = Path(root)
    tray = coverage(44, 4, BOLT)
    write_png(root / "src-tauri/icons/tray.png", 44, lambda x, y: (0, 0, 0, int(255 * tray[y][x])))
    size = 1024
    bolt = coverage(size, 2, BOLT)
    def app_pixel(x, y):
        if not rounded(x, y, size, 220):
            return (0, 0, 0, 0)
        a = bolt[y][x]
        bg, fg = (17, 24, 39), (250, 204, 21)
        return tuple(int(bg[i] * (1 - a) + fg[i] * a) for i in range(3)) + (255,)
    write_png(root / "app-icon.png", size, app_pixel)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else ".")
