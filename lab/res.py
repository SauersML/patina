"""res.py PICTURE.PNG OUT.RES [one]: a Windows resource file with the picture as the program's icon, without a resource compiler.
Microsoft's linker takes a .res like an object file. The small sizes are plain bitmaps, 256 is a PNG.
With `one` only the PNG goes in, byte for byte as it is."""
import io
import struct
import sys

from PIL import Image

ONE = sys.argv[3:] == ["one"]
SIZES = [256] if ONE else [16, 20, 24, 32, 40, 48, 64, 256]


def image(picture, size):
    small = picture.resize((size, size), Image.LANCZOS)
    if size == 256:
        out = io.BytesIO()
        small.save(out, "PNG", optimize=True)
        return out.getvalue()
    pixels = small.transpose(Image.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA")
    # (twice the height: the picture, then a mask that nobody looks at when there is alpha)
    mask = bytes((size + 31) // 32 * 4 * size)
    return struct.pack("<IiiHHIIiiII", 40, size, 2 * size, 1, 32, 0, len(pixels) + len(mask), 0, 0, 0, 0) + pixels + mask


def resource(kind, name, data):
    head = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, 0x1010, 0x0409, 0, 0)
    return head + data + bytes(-len(data) % 4)


picture = Image.open(sys.argv[1]).convert("RGBA")
assert picture.width == picture.height, picture.size
images = [image(picture, size) for size in SIZES]
if ONE:
    assert picture.width == 256
    with open(sys.argv[1], "rb") as f:
        images = [f.read()]
group = struct.pack("<HHH", 0, 1, len(SIZES))
for i, (size, data) in enumerate(zip(SIZES, images)):
    group += struct.pack("<BBBBHHIH", size % 256, size % 256, 0, 0, 1, 32, len(data), i + 1)
out = struct.pack("<IIHHHHIHHII", 0, 32, 0xFFFF, 0, 0xFFFF, 0, 0, 0, 0, 0, 0)
for i, data in enumerate(images):
    out += resource(3, i + 1, data)
out += resource(14, 1, group)
with open(sys.argv[2], "wb") as f:
    f.write(out)
print("%s: %d bytes, from %d x %d" % (sys.argv[2], len(out), picture.width, picture.height))
