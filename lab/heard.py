"""heard.py OUT: lab only. Is the hand's own higher note really in the recorded sound before the step back takes it away again? minute.py says when
the line came to it; this listens there: how loud is the higher note against the one it was before?"""
import json
import os
import subprocess
import sys

import numpy as np

RATE = 48000
OUT = sys.argv[1]
with open(os.path.join(OUT, "marks.json")) as f:
    said = json.load(f)
heard = said.get("heard")
if not heard or not heard.get("passed"):
    raise SystemExit("heard: the line has never passed the hand's own higher note")
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", os.path.join(OUT, "film.mov"), "-vn", "-ac", "1", "-ar", str(RATE), "-f", "f32le", "-"],
                     capture_output=True, check=True).stdout
sound = np.frombuffer(raw, np.float32)


def loud(piece, key):
    """The strength of a key's own tone in a piece of sound, a third of a semitone to either side."""
    hz, near = 440 * 2 ** ((key - 69) / 12), 2 ** (1 / 36)
    power = np.abs(np.fft.rfft(piece * np.hanning(len(piece)))) ** 2
    f = np.fft.rfftfreq(len(piece), 1 / RATE)
    return power[(f > hz / near) & (f < hz * near)].sum() + 1e-12


track, secs = heard.get("track", "hum"), max(0.3, min(1.0, heard.get("long", 4) * 60 / 112 - 0.2))
print("%s, the note on beat %s: key %s, then the hand's %s, then one step back" % (track, heard["beat"], heard["was"], heard["now"]))
undone = heard.get("undone")
found = {"before": [], "higher": [], "after": []}
for at in heard["passed"]:
    if heard.get("written") and at < heard["written"]:
        continue
    part = "before" if at < heard["pulled"] else "higher" if undone is None or at < undone else "after"
    # (the sound's file begins `late` seconds after the picture's)
    a = int((at - said["began"] - said.get("late", 0.0) + 0.15) * RATE)
    piece = sound[max(a, 0):a + int(secs * RATE)]
    if a < 0 or len(piece) < 0.25 * RATE:
        continue
    ratio = 10 * np.log10(loud(piece, heard["now"]) / loud(piece, heard["was"]))
    found[part].append(ratio)
    print("  %6.1f s, %s: the higher one is %+.0f dB against the lower one" % (at - said["began"], part, ratio))
others = found["before"] + found["after"]
clear = [r for r in found["higher"] if r > (max(others) + 6 if others else 3)]
if undone is None:
    print("heard: this take has no step back for that note")
elif clear:
    print("heard: YES, %d times before the step back" % len(clear))
elif found["higher"] and min(found["higher"]) > 3 and found["after"] and max(found["after"]) > max(found["higher"]) - 6:
    print("heard: THE SAME NOTE before and after the step back, so there is nothing to compare it with")
else:
    print("heard: NO, the higher note isn't clearly in the sound before the step back")
if track == "floor" and undone is not None:
    again = [r for r in found["after"] if found["higher"] and r < min(found["higher"]) - 6]
    print("heard: the other one's note after the step back: %s" % ("YES, %d times" % len(again) if again else "NO"))
