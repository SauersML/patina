"""first.py TEXT FOLDER: the first song of a page, as somebody who has only the download would play it.

FOLDER has the unpacked app and nothing of ours. The song and the line to type come out of TEXT, word for word; only
`--render` is added, because there is no sound card. TEXT without such a line (the README): the line of NOTES.
It has to play, not be silent, not clip, and every track has to be in it.
"""
import array
import math
import os
import re
import subprocess
import sys

SYSTEM = {"darwin": "Mac", "win32": "Windows", "linux": "Linux"}[sys.platform]
bad = []


def check(good, what):
    print("   %s %s" % ("ok   " if good else "WRONG", what), flush=True)
    if not good:
        bad.append(what)
    return good


def run(line, more=""):
    """Through the shell a person has: PowerShell on Windows."""
    line = line + more
    print("\n$ " + line, flush=True)
    how = ["powershell", "-NoProfile", "-Command", line + "; exit $LASTEXITCODE"] if SYSTEM == "Windows" else ["sh", "-c", line]
    done = subprocess.run(how, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, timeout=300)
    said = done.stdout.decode("utf-8", "replace")
    print("\n".join("   | " + x for x in said.splitlines()[:60]))
    check(done.returncode == 0, "ends with %d" % done.returncode)
    return said


def wav(path):
    """(rate, channels, samples) of a file in 32-bit float."""
    with open(path, "rb") as f:
        x = f.read()
    at, rate, channels, kind = 12, 0, 0, None
    while at < len(x):
        name, size = x[at:at + 4], int.from_bytes(x[at + 4:at + 8], "little")
        if name == b"fmt ":
            kind, channels = int.from_bytes(x[at + 8:at + 10], "little"), int.from_bytes(x[at + 10:at + 12], "little")
            rate, bits = int.from_bytes(x[at + 12:at + 16], "little"), int.from_bytes(x[at + 22:at + 24], "little")
            assert bits == 32 and kind in (3, 0xFFFE), (kind, bits)
        if name == b"data":
            return rate, channels, array.array("f", x[at + 8:at + 8 + size])
        at += 8 + size + (size & 1)
    raise ValueError("no sound in " + path)


def db(x):
    return 20 * math.log10(max(x, 1e-9))


def rms(x):
    return math.sqrt(sum(v * v for v in x) / max(1, len(x)))


def heard(path, beats, bpm):
    rate, channels, x = wav(path)
    peak = max(max(x), -min(x))
    step = rate * channels // 2
    parts = [db(rms(x[i:i + step])) for i in range(0, len(x) - step, step)]
    song = parts[:int(beats * 60 / bpm * 2)]
    print("   %s: %.1f s at %d Hz, peak %.2f dB, level %.1f dB" % (os.path.basename(path), len(x) / rate / channels, rate, db(peak), db(rms(x))))
    print("   each half second: " + " ".join("%.0f" % p for p in parts))
    check(len(song) >= int(beats * 60 / bpm * 2) - 1, "as long as the song: %.1f s" % (beats * 60 / bpm))
    check(min(song) > -45, "never silent while the song lasts: quietest half second %.1f dB" % min(song))
    return peak, x


def main(text, folder, notes=None):
    with open(text, encoding="utf-8") as f:
        page = f.read()
    song = re.search(r"first\.song`[^\n]*\n\n```\w*\n(.*?)```", page, re.S)[1]
    lines = page
    if notes:
        with open(notes, encoding="utf-8") as f:
            lines = f.read()
    line = re.search(r"^\| %s\b[^|]*\| `([^`]+)` \|" % SYSTEM, lines, re.M)[1]
    os.chdir(folder)
    print("%s, in %s: %s" % (SYSTEM, folder, sorted(os.listdir("."))))
    # (Windows' line endings on Windows, as its editors write them)
    with open("first.song", "w", encoding="utf-8") as f:
        f.write(song)
    print("\n".join("   > " + x for x in song.splitlines()))
    tracks = re.findall(r"^track (\w+)", song, re.M)
    bpm = float(re.search(r"^bpm (\d+)", song, re.M)[1])
    beats = int(re.search(r"^400 2400:(\d+)@exp$", song, re.M)[1])

    run(line, " --render first.wav")
    heard("first.wav", beats, bpm)
    # what the sound card would get: not brought to a level afterwards
    run(line, " --render plain.wav --no-normalize")
    peak, whole = heard("plain.wav", beats, bpm)
    check(peak < 1.0, "doesn't clip: %.2f dB at the engine's own level" % db(peak))
    for t in tracks:
        run(line, " --render without.wav --no-normalize --mute " + t)
        _, _, rest = wav("without.wav")
        n = min(len(whole), len(rest))
        part = db(rms([a - b for a, b in zip(whole[:n], rest[:n])])) - db(rms(whole))
        check(part > -20, "%s is in it: without it %.1f dB of the whole is gone" % (t, part))
    run(line.replace("--play", "listen"))
    print("\n%s" % ("ALL AS IT MUST BE" if not bad else "\n".join("WRONG: " + b for b in bad)))
    return 1 if bad else 0


sys.exit(main(*sys.argv[1:]))
