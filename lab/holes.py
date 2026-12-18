"""holes.py FILM ...: lab only. Where the sound of a raw film (uncompressed, as the camera took it) is exactly nothing in the middle of the music, and
for how many samples. A device that wasn't served in time leaves whole blocks of its own size empty."""
import collections
import json
import os
import subprocess
import sys

import numpy as np

RATE = 48000


def holes(film, least=48):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", film, "-f", "s32le", "-ac", "2", "-"], capture_output=True).stdout
    sound = np.frombuffer(raw[: len(raw) // 8 * 8], np.int32).reshape(-1, 2)
    quiet = np.concatenate([[0], (np.abs(sound).max(axis=1) < 512).astype(np.int8), [0]])
    edge = np.diff(quiet)
    begins, ends = np.nonzero(edge == 1)[0], np.nonzero(edge == -1)[0]
    loud = np.nonzero(quiet[1:-1] == 0)[0]
    if not len(loud):
        return []
    # (before the first note and after the last there is nothing to interrupt)
    return [(int(a), int(b - a)) for a, b in zip(begins, ends) if b - a >= least and a > loud[0] and b < loud[-1]]


def tell(film):
    found = holes(film)
    print("HOLES in the raw sound of %s: %d, together %.0f ms" % (film.split("/")[-2], len(found), sum(n for _, n in found) / RATE * 1000))
    lengths = collections.Counter(n for _, n in found)
    print("   lengths in samples, how often: " + ", ".join("%d x%d" % one for one in sorted(lengths.items())[:40]))
    marks = []
    try:
        with open(os.path.join(os.path.dirname(film), "marks.json")) as f:
            said = json.load(f)
        marks = [(m["at"] - said["began"], m["what"][:50]) for m in said["marks"]]
    except (OSError, ValueError, KeyError):
        pass
    for a, n in found[:60]:
        t = a / RATE
        last = max((m for m in marks if m[0] <= t), default=None)
        print("   %8.3f s  %5d samples = %5.1f ms   begins at %d of a block of 512   %s" % (
            t, n, n / RATE * 1000, a % 512, "%.1f s after: %s" % (t - last[0], last[1]) if last else ""))
    return len(found)


if __name__ == "__main__":
    for one in sys.argv[1:]:
        if os.path.exists(one):
            tell(one)
        else:
            print(one, "isn't there")
