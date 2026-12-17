"""load.py OUT PROGRAM SONG: lab only. The same song, changed every three seconds, filmed in several ways: how many holes are in the sound, who has how much
of the machine, and does the line still run evenly?"""
import os
import re
import shutil
import subprocess
import sys
import time
import traceback

import numpy as np

from holes import tell
from who_late import who as who_was_late
from stage import Stage

OUT, PROGRAM, SONG = sys.argv[1:4]
SECS = float(os.environ.get("SECS", "30"))
text = open(SONG, encoding="utf-8").read()
# (a take's versions.txt: every state its song has been in. They are played back one after the other, evenly spread: the same work for the machine as in
# that take, only closer together)
states = re.split(r"(?m)^======== -?[\d.]+ s\n", text)[1:]
if not states:
    assert "D5:4" in text, "no D5:4 to change"
    states = [text, text.replace("D5:4", "E5:4", 1)] * 5
WAYS = (("as-it-is", "prores", 0), ("jpeg", "jpeg", 0), ("frames-1024", "prores", 1024), ("frames-2048", "prores", 2048), ("again-2048", "prores", 2048),
        ("late-512", "prores", 0), ("late-1024", "prores", 1024), ("late-2048", "prores", 2048),
        ("late-bare-1", None, 1024), ("late-film-1", "prores", 1024), ("late-bare-2", None, 1024), ("late-film-2", "prores", 1024), ("late-film-3", "prores", 1024))
for name, codec, frames in [w for w in WAYS if not sys.argv[4:] or w[0] in sys.argv[4:]]:
    print("\n==== %s: %s, %s" % (name, codec or "NO CAMERA AT ALL", "%d samples at a time" % frames if frames else "the device's own 512"), flush=True)
    out = os.path.join(OUT, name)
    os.makedirs(out, exist_ok=True)
    for tool in ("puppet", "camera"):
        shutil.copy(os.path.join(OUT, tool), out)
    song = os.path.join(out, "hold-still.song")
    with open(song, "w", encoding="utf-8") as f:
        f.write(states[0])
    env = {"DYLD_INSERT_LIBRARIES": os.path.join(OUT, "frames.dylib"), "SOUND_FRAMES": str(frames)} if frames else {}
    if name.startswith("late"):
        env = {"DYLD_INSERT_LIBRARIES": os.path.join(OUT, "late.dylib"), "LATE_LOG": out, **({"SOUND_FRAMES": str(frames)} if frames else {})}
    s = Stage(out, PROGRAM, song, env=env)
    try:
        s.eyes.until(lambda e: e.band("hum"), 20, "the song in the window")
        if codec:
            s.film(codec=codec)
        else:
            # (the machine's own time, as the camera and the clock on every block have it)
            s.began = time.monotonic()
            s.mark("no film")
        s.play_from(0)
        begins, k, seen = time.monotonic(), 0, {}
        for state in states[1:]:
            time.sleep(SECS / (len(states) - 1))
            k += 1
            with open(song + ".new", "w", encoding="utf-8") as f:
                f.write(state)
            os.replace(song + ".new", song)
            s.mark("change %d" % k)
            for line in subprocess.run(["ps", "-Ao", "pcpu,comm", "-r"], capture_output=True, text=True).stdout.split("\n")[1:9]:
                share, who = line.split(None, 1)
                seen.setdefault(os.path.basename(who.strip()), []).append(float(share))
        time.sleep(3)
        if codec:
            s.stop_the_camera()
        else:
            s.mark("cut")
            s.late = 0.0
        s.space()
    finally:
        s.close()
    print("who has how much of one core, the middle of %d looks: %s" % (k, ", ".join(
        "%s %.0f" % (who, sorted(v)[len(v) // 2]) for who, v in sorted(seen.items(), key=lambda x: -sum(x[1]))[:8])), flush=True)
    at, now = (np.array(x, float) for x in zip(*[b for b in s.eyes.beats if b[1] is not None and b[0] > begins + 1]))
    steps = np.diff(at), np.diff(now) * 60 / s.bpm
    good = (steps[1] > -1) & (steps[1] < 0.5)
    print("the line, from one picture to the next: it goes %.1f ms too far or too short in the middle, 95 of 100 under %.1f" % (
        1000 * np.median(np.abs(steps[1] - steps[0])[good]), 1000 * np.percentile(np.abs(steps[1] - steps[0])[good], 95)))
    if codec:
        tell(os.path.join(out, "film.mov"))
    if name.startswith("late"):
        try:
            who_was_late(out, s.began)
        except Exception:
            traceback.print_exc(file=sys.stdout)
    print(re.sub(r"(?s)^.*?(the device asks[^\n]*).*$", r"\1", open(os.path.join(out, "app.txt")).read())[:200], flush=True)
    time.sleep(1)
