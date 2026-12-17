"""clap.py OUT: lab only. The E of the song is the film's clapper: when is the playing line at the note's left edge in the
picture, and when does the note begin in the sound? Both are measured in the film itself. eyes.txt only says where to look.

    rounds = clap(film, out, FPS, start, later)   # second 0 of `film` is `start` after the camera began; its sound belongs `later`
    say(rounds)                                    # returns the middle of all, in seconds: picture minus sound"""
import json
import os
import re
import subprocess
import sys

import numpy as np

RATE = 48000
HOP = 48  # a millisecond
BEATS = 112 / 60  # a second
# From here on the E is glass, which begins too softly to say when
WOOD = 20


def lines_of(path):
    with open(path) as f:
        for line in f:
            if line.endswith("\n"):
                yield json.loads(line)


def sound_of(film):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", film, "-ac", "1", "-ar", str(RATE), "-af", "aresample=async=1:first_pts=0",
                          "-f", "f32le", "-"], capture_output=True).stdout
    return np.frombuffer(raw, np.float32)


def about(film):
    """What ffmpeg says about a film: a line for each stream."""
    said = subprocess.run(["ffmpeg", "-hide_banner", "-i", film], capture_output=True, text=True).stderr
    return [line.strip() for line in said.split("\n") if "Stream #" in line or "Duration:" in line]


def size_of(film):
    video = next(line for line in about(film) if "Video:" in line)
    return tuple(map(int, re.search(r"\b(\d{3,5})x(\d{3,5})\b", video).groups()))


def strip(film, t, secs, fps, top, wide):
    """A few rows of the picture over its whole width, `fps` times a second from t on: [picture, x], how bright."""
    high = 6
    out = subprocess.run(["ffmpeg", "-v", "error", "-ss", "%.4f" % t, "-i", film, "-t", "%.4f" % secs, "-an", "-vf",
                          "fps=%d:start_time=0,crop=%d:%d:0:%d:exact=1,format=gray" % (fps, wide, high, top), "-f", "rawvideo", "-"],
                         capture_output=True).stdout
    n = len(out) // (wide * high)
    return np.frombuffer(out[: n * wide * high], np.uint8).reshape(n, high, wide).astype(float).mean(axis=1)


def empty_row(layout, scale):
    """Where no note lies near: the line alone is seen there."""
    f = layout["field"]
    taken = [(n[4] - 16, n[6] + 16) for band in layout["bands"] for n in band["notes"]]
    high = f[3] - f[1]
    for share in (0.3, 0.35, 0.4, 0.25, 0.5, 0.6, 0.65, 0.7, 0.75):
        y = f[1] + share * high
        if all(not a < y < b for a, b in taken):
            return int(y * scale)
    return None


def line_in_picture(film, t, x0, speed, at, fps, top, wide):
    """When the line is at x0, going `speed` pixels a second. It is looked for in every picture of the next half second."""
    begin = t - 0.1
    seen = strip(film, begin, 0.65, fps, top, wide)
    if len(seen) < 0.4 * fps:
        return None
    moves = seen - np.median(seen, axis=0)
    times = []
    for i, row in enumerate(moves):
        now = begin + i / fps
        x = x0 + speed * (now - t)
        a, b = int(max(x - 90 * at, 0)), int(min(x + 90 * at, wide))
        if now < t + 0.05 or b - a < 20:
            continue
        part = np.clip(row[a:b], 0, None)
        k = int(np.argmax(part))
        if part[k] < 12:
            continue
        near = slice(max(k - 3, 0), k + 4)
        x = a + np.average(np.arange(len(part))[near], weights=part[near]) + 0.5
        times.append(now - (x - x0) / speed)
    return float(np.median(times)) if len(times) >= 0.15 * fps else None


def attack(sound, t):
    """When a sound begins near t: where its bright part rises most above the ten milliseconds before."""
    # (a sixteenth is 134 ms: the tick before the note must not be taken for it)
    begin = t - 0.09
    a = int(begin * RATE)
    part = np.diff(sound[max(a, 0): max(a, 0) + int(0.22 * RATE)], 2)
    n = len(part) // HOP
    if a < 0 or n < 200:
        return None
    loud = np.sqrt(np.mean(part[: n * HOP].reshape(n, HOP) ** 2, axis=1)) + 1e-6
    sums = np.concatenate([[0.0], np.cumsum(loud)])
    k = np.arange(12, n - 6)
    ahead, behind = (sums[k + 4] - sums[k]) / 4, (sums[k] - sums[k - 10]) / 10
    rise = np.log(ahead / behind)
    best = int(np.argmax(rise))
    if rise[best] < 0.7:
        return None
    k = k[best]
    over = np.nonzero(loud[k: k + 6] > behind[best] + 0.3 * (loud[k: k + 6].max() - behind[best]))[0]
    return (a + (k + over[0]) * HOP) / RATE


def clap(film, out, fps, start=0.0, later=0.0, track="still"):
    """[(round, beat, picture minus sound)] for every note of the track that begins in the picture while the view stands still."""
    with open(os.path.join(out, "marks.json")) as f:
        said = json.load(f)
    zero = said["began"] + start
    layouts, beats = [], []
    for one in lines_of(os.path.join(out, "eyes.txt")):
        (layouts if "bands" in one else beats).append(one)
    wide = size_of(film)[0]
    sound = sound_of(film)
    length = len(sound) / RATE
    where = lambda l: (l["from"], l["beat"], l["zoom"], l["field"])
    found, round_, which = [], 1, 0
    for before, after in zip(beats, beats[1:]):
        if before["now"] is None or after["now"] is None or after["at"] - before["at"] > 0.2:
            continue
        begins = after["now"] < before["now"] - 4
        round_ += begins
        while which + 1 < len(layouts) and layouts[which + 1]["at"] <= after["at"]:
            which += 1
        now = layouts[which]
        band = next((b for b in now["bands"] if track in b["name"].replace(":", " ").split()), None)
        a, b = (-1.0 if begins else before["now"]), after["now"]
        note = next((n for n in band["notes"] if a < n[0] <= b and n[0] < WOOD), None) if band else None
        soon = [l for l in layouts[max(which - 1, 0): which + 40] if before["at"] - 0.05 < l["at"] < after["at"] + 0.6]
        if note is None or any(where(l) != where(now) for l in soon):
            continue
        speed = (after["now"] - (0.0 if begins else before["now"])) / max(after["at"] - before["at"], 1e-6)
        t = after["at"] - (after["now"] - note[0]) / (BEATS if begins or not 1 < speed < 3 else speed) - zero
        scale = said["k"] * now["zoom"]
        x0 = scale * (now["field"][0] + (note[0] - now["from"]) * now["beat"])
        if not 0 < x0 < wide - 60 * scale or not 0.4 < t < length - 1:
            continue
        top = empty_row(now, scale)
        if top is None:
            continue
        top -= int(said.get("top", 0) * said["k"])
        seen = line_in_picture(film, t, x0, scale * now["beat"] * BEATS, scale, fps, top, wide)
        heard = attack(sound, t - later)
        if seen is None or heard is None:
            continue
        found.append((round_, note[0], seen - heard - later))
    return found


def say(found):
    """A line for each round, and whether it grows."""
    if not found:
        print("THE CLAPPER: no note could be measured")
        return None
    for r in sorted({f[0] for f in found}):
        offs = [1000 * f[2] for f in found if f[0] == r]
        first = next(f for f in found if f[0] == r)
        print("   round %d: the line is at the E of beat %.2f %+4.0f ms after it is heard; all %2d of the round: %+4.0f ms (%+.0f to %+.0f)" % (
            r, first[1], 1000 * first[2], len(offs), np.median(offs), min(offs), max(offs)))
    all_ = np.array([(f[0] + f[1] / 32, 1000 * f[2]) for f in found])
    middle = float(np.median(all_[:, 1]))
    grows = float(np.polyfit(all_[:, 0], all_[:, 1], 1)[0]) if len(found) > 5 and np.ptp(all_[:, 0]) > 1 else 0.0
    print("THE CLAPPER: %+.0f ms, the middle of %d notes; it moves by %+.1f ms a round" % (middle, len(found), grows))
    return middle / 1000


if __name__ == "__main__":
    OUT = sys.argv[1]
    with open(os.path.join(OUT, "marks.json")) as f:
        LATE = json.load(f).get("late", 0.0)
    say(clap(os.path.join(OUT, "film.mov"), OUT, int(os.environ.get("FPS", "60")), later=LATE))
