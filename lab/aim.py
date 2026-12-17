"""aim.py PICTURE X Y WIDE: lab only. The height of the note that lies in the column X of a picture of the screen, near Y.
(The screen is WIDE points wide; a picture may have two pixels for each.) A note is the only bright thing there."""
import struct
import sys
import zlib
from pathlib import Path

data, (x, y, points) = Path(sys.argv[1]).read_bytes(), map(int, sys.argv[2:5])
at, packed, palette = 8, b"", b""
while at < len(data):
    size, kind = struct.unpack(">I4s", data[at : at + 8])
    body = data[at + 8 : at + 8 + size]
    if kind == b"IHDR":
        wide, high, bits, color, _, _, woven = struct.unpack(">IIBBBBB", body)
    elif kind == b"PLTE":
        palette = body
    elif kind == b"IDAT":
        packed += body
    at += size + 12
if bits not in (8, 16) or woven or color not in (2, 3, 6):
    sys.exit(f"a picture of another kind: {bits} bits, colour {color}, woven {woven}")
scale = wide / points
deep = {2: 3, 3: 1, 6: 4}[color] * bits // 8
rows, line = zlib.decompress(packed), wide * deep
column, reach = int(x * scale), 60
last = min(high, int((y + reach) * scale))
above, bright = bytearray(line), []
for r in range(last):
    kind, row = rows[r * (line + 1)], bytearray(rows[r * (line + 1) + 1 : (r + 1) * (line + 1)])
    # (only what is left of the column and in it counts)
    for i in range((column + 1) * deep if kind else 0):
        a, b, c = row[i - deep] if i >= deep else 0, above[i], above[i - deep] if i >= deep else 0
        if kind == 1:
            row[i] = (row[i] + a) & 255
        elif kind == 2:
            row[i] = (row[i] + b) & 255
        elif kind == 3:
            row[i] = (row[i] + (a + b) // 2) & 255
        else:
            p, q, s = abs(b - c), abs(a - c), abs(a + b - 2 * c)
            row[i] = (row[i] + (a if p <= q and p <= s else b if q <= s else c)) & 255
    dot = row[column * deep : (column + 1) * deep]
    rgb = palette[3 * dot[0] : 3 * dot[0] + 3] if color == 3 else dot[:: bits // 8][:3]
    if r >= (y - reach) * scale and min(rgb) > 150:
        bright.append(r)
    above = row
if not bright:
    sys.exit(f"no note in the column {x} between {y - reach} and {y + reach}")
# (one note, not two with something between them)
if bright[-1] - bright[0] > len(bright) + 2:
    sys.exit(f"more than one bright thing: {bright}")
print(round((bright[0] + bright[-1]) / 2 / scale))
