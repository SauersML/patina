"""compare.py OLD NEW: two folders with a release's seven files each. Is it the same inside, apart from times and signatures?

For every file in every archive: the same bytes, or else how many differ and where. Programs are compared again without what
a linker writes anew each time (Mach-O: identifier, signature; Windows: times, checksum, the debug entry's identifier;
Linux: build id). Also what each archive says of its version. Ends with 1 if something else is different.
"""
import hashlib
import os
import plistlib
import re
import struct
import sys
import zlib

from inside import WORDS, members


def macho(data):
    """Its halves, without identifier and signature."""
    if data[:4] == b"\xca\xfe\xba\xbe":
        n = struct.unpack_from(">I", data, 4)[0]
        places = [struct.unpack_from(">5I", data, 8 + 20 * i)[2:4] for i in range(n)]
    else:
        places = [(0, len(data))]
    out = []
    for at, size in places:
        half = bytearray(data[at:at + size])
        count, where, end = struct.unpack_from("<I", half, 16)[0], 32, size
        for _ in range(count):
            command, length = struct.unpack_from("<2I", half, where)
            if command == 0x1B:
                half[where + 8:where + 24] = bytes(16)
            if command == 0x1D:
                end = struct.unpack_from("<I", half, where + 8)[0]
                half[where + 8:where + 16] = bytes(8)
            where += length
        out.append(bytes(half[:end]))
    return b"".join(out)


def windows(data):
    """Without times, checksum and debug entries."""
    x = bytearray(data)
    pe = struct.unpack_from("<I", x, 0x3C)[0]
    sections, extra = struct.unpack_from("<H", x, pe + 6)[0], struct.unpack_from("<H", x, pe + 20)[0]
    x[pe + 8:pe + 12] = bytes(4)
    x[pe + 24 + 64:pe + 24 + 68] = bytes(4)
    table = pe + 24 + extra

    def place(rva):
        for i in range(sections):
            size, start, raw, offset = struct.unpack_from("<4I", x, table + 40 * i + 8)
            if start <= rva < start + max(size, raw):
                return offset + rva - start
    for index in (0, 2, 6):  # exports, resources, debug: each begins with or holds a time
        rva, size = struct.unpack_from("<2I", x, pe + 24 + 112 + 8 * index)
        if not rva:
            continue
        at = place(rva)
        if index != 6:
            x[at + 4:at + 8] = bytes(4)
            continue
        for i in range(size // 28):
            entry = at + 28 * i
            length, _, offset = struct.unpack_from("<3I", x, entry + 16)
            x[entry + 4:entry + 8] = bytes(4)
            x[offset:offset + length] = bytes(length)
    return bytes(x)


def linux(data):
    """Without the build id."""
    at = data.find(b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0")
    return data if at < 0 else data[:at + 16] + bytes(20) + data[at + 36:]


def plain(data):
    if data[:4] in (b"\xca\xfe\xba\xbe", b"\xcf\xfa\xed\xfe"):
        return macho(data)
    if data[:2] == b"MZ":
        return windows(data)
    if data[:4] == b"\x7fELF":
        return linux(data)
    return data


def places(a, b):
    """Where two texts of the same length differ: (how many bytes, the first few stretches)."""
    n, found = 0, []
    for at in range(0, len(a), 4096):
        if a[at:at + 4096] != b[at:at + 4096]:
            for i in range(at, min(at + 4096, len(a))):
                if a[i] != b[i]:
                    n += 1
                    if found and i - found[-1][1] < 16:
                        found[-1][1] = i
                    else:
                        found.append([i, i])
    return n, len(found), ["%#x-%#x" % (x, y) for x, y in found[:6]]


def opened(folder, name):
    with open(os.path.join(folder, name), "rb") as f:
        return {full.split(" > ", 1)[1]: (body, mode) for full, body, mode in members(name, f.read())}


def main(old, new):
    bad = []
    names = sorted(os.listdir(old))
    if names != sorted(os.listdir(new)) or len(names) != 7:
        bad.append("other files: %s, %s" % (names, sorted(os.listdir(new))))
    for name in names:
        a, b = opened(old, name), opened(new, name)
        with open(os.path.join(new, name), "rb") as f:
            whole = hashlib.sha256(f.read()).hexdigest()
        # (what a zip's own list at its end says: to compare with a file that can only be read in parts)
        listed = sorted((n, len(d), zlib.crc32(d), m & 0o777 if m else 0) for n, (d, m) in b.items())
        print("\n===== %s\n   sha256 %s\n   list   %s" % (name, whole, hashlib.sha256(repr(listed).encode()).hexdigest()))
        if sorted(a) != sorted(b):
            bad.append("%s: other files inside: %s" % (name, sorted(set(a) ^ set(b))))
        for inner in sorted(set(a) & set(b)):
            (x, m), (y, k) = a[inner], b[inner]
            if m != k:
                bad.append("%s > %s: rights %s, now %s" % (name, inner, m, k))
            if x == y:
                print("   the same bytes            %s" % inner)
                continue
            p, q = plain(x), plain(y)
            if p == q:
                print("   only identifier, signature or time differ  %s" % inner)
                continue
            if inner.endswith("_CodeSignature/CodeResources"):
                print("   another list of sums      %s" % inner)
                continue
            lost, came = set(WORDS.findall(p)) - set(WORDS.findall(q)), set(WORDS.findall(q)) - set(WORDS.findall(p))
            print("   DIFFERENT                 %s: %d and %d bytes" % (inner, len(p), len(q)))
            if len(p) == len(q):
                print("      %d bytes in %d places: %s" % places(p, q))
            print("      words only before: %d %s\n      words only now: %d %s" % (len(lost), sorted(lost)[:8], len(came), sorted(came)[:8]))
            bad.append("%s > %s differs" % (name, inner))
        for inner, (body, _) in sorted(b.items()):
            if inner.endswith("Info.plist"):
                p = plistlib.loads(body)
                says = p.get("CFBundleShortVersionString"), p.get("CFBundleVersion")
                units = [c.get("version") for c in p.get("AudioComponents", [])]
                print("   version %s, %s %s in %s" % (says[0], says[1], ["%d.%d.%d" % (v >> 16, v >> 8 & 255, v & 255) for v in units] or "", inner))
                if says[0] != "0.1.0":
                    bad.append("%s says %s" % (inner, says[0]))
            elif body[:2] == b"MZ" or body[:4] in (b"\x7fELF", b"\xca\xfe\xba\xbe"):
                print("   '0.1.0' stands %d times in %s" % (len(re.findall(rb"(?<![\d.])0\.1\.0(?![\d.])", body)), inner))
    print()
    for x in bad:
        print("DIFFERENT:", x)
    print("the same, apart from times, identifiers and signatures" if not bad else "%d differences" % len(bad))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
