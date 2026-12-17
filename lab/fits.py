"""fits.py: lab only. Does the finished film fit its sound? Over a stretch where the view stands still the playing line is looked for in every picture
at many heights, a straight line is laid through it, and that is compared with where each E begins in the sound.

    fits(film, out, start)   # second 0 of `film` is `start` after the camera began"""
import json
import os
import subprocess

import numpy as np

from clap import BEATS, RATE, attack, lines_of, sound_of

LOW = 225


def fits(film, out, start):
    with open(os.path.join(out, "marks.json")) as f:
        said = json.load(f)
    marks = [(m["what"], m["at"] - said["began"] - start) for m in said["marks"]]
    # (the short film has no such round: there it is the last stretch before the card)
    begins = next((t for what, t in marks if what.startswith("the first beat again")), None) or next(t for what, t in marks if what == "everything together")
    a, b = begins + 1, min(begins + 11.5, next(t for what, t in marks if what == "the last card") - 0.2)
    if b - a < 4:
        print("LINE AND SOUND in the finished film: the last stretch is only %.1f s long, too short to measure" % (b - a))
        return
    view = [l for l in lines_of(os.path.join(out, "eyes.txt")) if "bands" in l and l["at"] - said["began"] - start <= a][-1]
    per, left = view["beat"] * view["zoom"] * said["k"], view["field"][0] * view["zoom"] * said["k"]
    raw = subprocess.run(["ffmpeg", "-v", "error", "-ss", "%.4f" % a, "-i", film, "-t", "%.4f" % (b - a), "-an", "-vf",
                          "fps=30,crop=1600:900:0:0,format=gray,scale=1600:%d:flags=area" % LOW, "-f", "rawvideo", "-"], capture_output=True).stdout
    n = len(raw) // (1600 * LOW)
    seen = np.frombuffer(raw[: n * 1600 * LOW], np.uint8).reshape(n, LOW, 1600)
    times, zeros, good_ = a + np.arange(n) / 30, [], []
    for y in range(12, LOW - 3, 14):
        rows = seen[:, y - 1: y + 2].astype(np.float32).mean(axis=1)
        rows -= np.median(rows, axis=0)
        k = rows.argmax(axis=1)
        good = rows[np.arange(n), k] > 6
        # (the beat of the line in second 0 of the film, if it runs evenly: the same in every picture)
        zero = view["from"] + (k[good] + 0.5 - left) / per - BEATS * times[good]
        if good.sum() > 0.5 * n:
            zeros.append(np.median(zero))
            good_.append(np.mean(np.abs(zero - np.median(zero)) < 0.1))
    zero, sound, off = np.median(zeros), sound_of(film), []
    for beat in (3, 4, 5.5, 7, 8, 9.5, 11, 12, 13.5, 15, 16, 17.5, 19):
        t = (beat - zero) / BEATS
        while t < a:
            t += 32 / BEATS
        heard = attack(sound, t) if t < b else None
        if heard is not None:
            off.append(1000 * (t - heard))
    print("LINE AND SOUND in the finished film: %+.0f ms, the middle of %d notes (%+.0f to %+.0f); %d of %d heights seen, %.0f of 100 pictures on one even line" % (
        np.median(off), len(off), min(off), max(off), len(zeros), len(range(12, LOW - 3, 14)), 100 * np.median(good_)), flush=True)
