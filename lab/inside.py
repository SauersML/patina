"""inside.py FOLDER OUT: every file of a release, opened. What is in it, are the licences there, and which paths,
addresses and machines do the programs name? Reads only, starts nothing. Exit 1 if licences are missing or a home
folder is named that isn't the build machine's."""
import io
import os
import re
import struct
import sys
import tarfile
import zipfile

HOME = re.compile(rb"(?i)/Users/([A-Za-z0-9._-]+)|/home/([A-Za-z0-9._-]+)|[A-Z]:[\\/]+Users[\\/]+([A-Za-z0-9._~-]+)")
OTHER = re.compile(rb"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[a-z]{2,}\b|[A-Za-z0-9-]+\.(?:local|lan|internal|localdomain|home)\b"
                   rb"|/private/tmp[^\0 \"']*|/var/folders[^\0 \"']*|/scratch[^\0 \"']*|/root/[^\0 \"']*|\b(?:\d{1,3}\.){3}\d{1,3}\b")
BUILDERS = {b"runner", b"runneradmin"}
WORDS = re.compile(rb"[\x20-\x7e]{5,}")
WIDE = re.compile(rb"(?:[\x20-\x7e]\0){5,}")


def members(name, data, mode=None):
    """Every file in an archive, archives within it opened too: (name, bytes, rights)."""
    if name.endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            assert z.testzip() is None, name
            for i in z.infolist():
                if not i.is_dir():
                    yield from members(name + " > " + i.filename, z.read(i), i.external_attr >> 16 & 0o7777)
    elif name.endswith(".tar.gz"):
        with tarfile.open(fileobj=io.BytesIO(data)) as t:
            for i in t:
                if i.isfile():
                    yield from members(name + " > " + i.name, t.extractfile(i).read(), i.mode)
    else:
        yield name, data, mode


WANTED = {"app": ["egui", "epaint_default_fonts", "Patina's own letters"],
          "plugins": ["vst3", "clap-sys", "nice-plug", "nice-plug-core"],
          "plugins-macos": ["vst3", "clap-sys", "nice-plug", "nice-plug-core", "egui", "epaint_default_fonts", "Patina's own letters"],
          "AudioUnit": ["egui", "epaint_default_fonts", "Patina's own letters"]}


def thanked(archive, body):
    """Whose texts are in a packages.txt? Prints how each text of the wanted ones begins; returns what is missing."""
    listed, *blocks = re.split(r"\n={80}\n", body.decode())
    texts = list(zip(blocks[::2], blocks[1::2]))
    kind = next(k for k in ("plugins-macos", "plugins", "AudioUnit", "app") if k in archive)
    missing = []
    for name in WANTED[kind]:
        in_list = re.findall(r"(?m)^%s \d.*$" % re.escape(name), listed)
        own = [t.strip() for whose, t in texts if any(re.fullmatch(re.escape(name) + r"( \d\S*)?", w.strip()) for w in whose.split(","))]
        print("            %s: %s, %d texts" % (name, in_list or "not a package", len(own)))
        for t in own:
            who = [x.strip() for x in t.splitlines() if re.search(r"(?i)copyright", x)][:2]
            print("                %6d letters, begins %r; %s" % (len(t), t.splitlines()[0][:70], [w[:110] for w in who]))
        if not own or not (in_list or name.startswith("Patina")):
            missing.append("%s: nothing about %s" % (archive, name))
    for name in ("Steinberg", "Ubuntu", "Hack", "Noto", "Barlow", "SIL OPEN FONT LICENSE"):
        print("            the word %r: %d times" % (name, body.decode().count(name)))
    return missing


def signed(data):
    """For every half of a Mac program: processor, oldest macOS, and who signed it."""
    if data[:4] == b"\xca\xfe\xba\xbe":
        n = struct.unpack_from(">I", data, 4)[0]
        halves = [struct.unpack_from(">5I", data, 8 + 20 * i)[2:4] for i in range(n)]
    elif data[:4] == b"\xcf\xfa\xed\xfe":
        halves = [(0, len(data))]
    else:
        return []
    told = []
    for at, size in halves:
        half = data[at:at + size]
        cpu, _, _, count = struct.unpack_from("<4I", half, 4)
        where, oldest, sign = 32, "?", "no signature"
        for _ in range(count):
            command, length = struct.unpack_from("<2I", half, where)
            if command in (0x32, 0x24):  # built for / at least
                v = struct.unpack_from("<I", half, where + (12 if command == 0x32 else 8))[0]
                oldest = "%d.%d" % (v >> 16, v >> 8 & 255)
            if command == 0x1D:
                a, _ = struct.unpack_from("<2I", half, where + 8)
                blobs = struct.unpack_from(">I", half, a + 8)[0]
                sign, by = "", 0
                for i in range(blobs):
                    b = a + struct.unpack_from(">2I", half, a + 12 + 8 * i)[1]
                    magic, long = struct.unpack_from(">2I", half, b)
                    if magic == 0xFADE0C02 and not sign:
                        sign = "ad hoc (nobody's name)" if struct.unpack_from(">I", half, b + 12)[0] & 2 else "NOT ad hoc"
                    if magic == 0xFADE0B01:
                        by = max(by, long - 8)
                sign += ", certificate: %d bytes" % by
            where += length
        told.append("%s, macOS %s or newer, signature: %s" % ({0x0100000C: "Apple Silicon", 0x01000007: "Intel"}.get(cpu, hex(cpu)), oldest, sign))
    return told


def main(folder, out):
    os.makedirs(out, exist_ok=True)
    bad, files = [], []
    for at, _, names in os.walk(folder):
        files += [os.path.join(at, n) for n in names if n.endswith((".zip", ".tar.gz"))]
    for path in sorted(files, key=os.path.basename):
        name = os.path.basename(path)
        with open(path, "rb") as f:
            data = f.read()
        print("\n=====", name, len(data), "bytes")
        words, inside = set(), []
        for full, body, mode in members(name, data):
            short = full.split(" > ", 1)[1]
            inside.append(short)
            print("%10d  %s  %s" % (len(body), "%o" % mode if mode else "-", short))
            text = body + b"\n" + b"\n".join(w.replace(b"\0", b"") for w in WIDE.findall(body))
            if "/licenses/" in "/" + short:
                if short.endswith("packages.txt"):
                    head = body.decode().split("\n=====")[0]
                    print("            %d packages, %d texts" % (len(re.findall(r"(?m)^\S+ \d[^ ]*: ", head)), body.count(b"\n" + b"=" * 80 + b"\n") // 2))
                    bad += thanked(name, body)
                homes = {m.group() for m in HOME.finditer(text)}
                if homes:
                    print("            home folders in the licence texts:", homes)
                continue
            for line in signed(body):
                print("            " + line)
            if short.endswith("Contents/CodeResources"):
                print("            A TICKET OF APPLE'S IS IN HERE (notarised)")
            words |= set(WORDS.findall(text))
            homes, other = {}, {}
            for m in HOME.finditer(text):
                homes[m.group()] = homes.get(m.group(), 0) + 1
                if next(g for g in m.groups() if g).lower() not in BUILDERS:
                    bad.append("%s names %s" % (full, m.group()))
            for m in OTHER.finditer(text):
                other[m.group()[:90]] = other.get(m.group()[:90], 0) + 1
            for k, n in sorted(homes.items()) + sorted(other.items(), key=lambda x: -x[1])[:40]:
                print("            %5d x %s" % (n, k.decode("latin-1")))
        for need in ("packages.txt", "rust-library.html"):
            if not any(x.endswith("licenses/" + need) for x in inside):
                bad.append("%s has no licenses/%s" % (name, need))
        with open(os.path.join(out, name + ".strings.txt"), "wb") as f:
            f.write(b"\n".join(sorted(words)) + b"\n")
    print("\n===== %d files" % len(files))
    for line in dict.fromkeys(bad):
        print("WRONG:", line)
    print("nothing wrong" if not bad else "%d things wrong" % len(set(bad)))
    return 1 if bad or len(files) != 7 else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
