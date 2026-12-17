"""long.py OUT PROGRAM [ROUNDS]: lab only. The song goes round nine times and nobody touches it: does the picture stay with the
sound? clap.py measures it in every round."""
import json
import os
import shutil
import sys

from clap import clap, say
from stage import Stage

OUT, PROGRAM = sys.argv[1:3]
ROUNDS = int(sys.argv[3]) if len(sys.argv) > 3 else 9
LAB = os.path.dirname(os.path.abspath(__file__))
SONG = os.path.join(OUT, "round-and-round.song")
shutil.copy(os.path.join(LAB, "hold-still.song"), SONG)
s = Stage(OUT, PROGRAM, SONG, points=tuple(map(int, os.environ.get("POINTS", "1600 900").split())))
if not s.eyes.until(lambda e: e.band("still"), 20, "the song in the window"):
    s.app.terminate()
    raise SystemExit("no song")
s.film()
s.play_from(0)
s.hand.go(s.x + 0.72 * s.w, s.y + 0.96 * s.h)
s.hand.rest(ROUNDS * 32 * 60 / s.bpm + 1)
s.space()
s.hand.rest(1)
s.cut()
with open(os.path.join(OUT, "marks.json")) as f:
    late = json.load(f)["late"]
say(clap(os.path.join(OUT, "film.mov"), OUT, int(os.environ.get("FPS", "60")), later=late))
