"""first.py OUT PROGRAM: lab only. What happens in the film. This is the first rehearsal's: today's surface, and somebody who
writes into the file stands in for the two agents. The real minute takes their place here, the rest stays."""
import os
import sys
import threading
import time

from stage import Stage

OUT, PROGRAM = sys.argv[1:3]
SONG = os.path.join(OUT, "eight-bars.song")
FIRST = """bpm 112
section ONE 0..16
section TWO 16..32

automate reverb_wet
0.22

track keys patch=pulsechord gain=0.7 reverb_send=0.35
A4:1 R:31
"""
BASS = """
track bass patch=heartbass gain=0.9
(A2:1.5 A2:0.5 R:1 E2:1)x2 (F2:1.5 F2:0.5 R:1 C3:1)x2
(A2:1.5 A2:0.5 R:1 E2:1)x2 (G2:1.5 G2:0.5 R:1 D3:1)x2
"""
DRUMS = """
track beat kit=909 vel=0.8
(BD=x...x...x...x... SD=....x.......x... CH=x.x.x.x.x.x.x.xx)x8
"""


def write(change):
    """As an editor saves: all at once."""
    with open(SONG, encoding="utf-8") as f:
        text = f.read()
    new = change(text)
    if new == text:
        print("NOTHING CHANGED by a stand-in", flush=True)
    with open(SONG + ".new", "w", encoding="utf-8") as f:
        f.write(new)
    os.replace(SONG + ".new", SONG)


with open(SONG, "w", encoding="utf-8") as f:
    f.write(FIRST)
s = Stage(OUT, PROGRAM, SONG, points=tuple(map(int, os.environ.get("POINTS", "1600 900").split())),
          zoom=int(os.environ.get("ZOOM", "0")))
hand = s.hand
s.eyes.until(lambda e: e.band("keys"), 20, "the first track")
hand.go(s.x + 0.62 * s.w, s.y + 0.7 * s.h, 0.6)
s.film()
hand.rest(3.0)  # (the title)

s.mark("the hand goes closer")
s.closer("keys", 3, 69, 2)
for beat, key, beats in [(2, 72, 1), (4, 76, 2), (7, 74, 1), (8, 72, 1.5), (12, 71, 2)]:
    s.new_note("keys", beat, key, beats)
    s.mark("a new note on beat %s" % beat, still=beat == 4)
s.play_from(0)
s.mark("the song plays")
s.until_beat(3)
s.mark("somebody writes a bass")
write(lambda text: text + BASS)
s.eyes.until(lambda e: e.band("bass"), 5, "the bass")
s.mark("the bass is there", still=True)
s.until_beat(9)
s.mark("somebody writes drums")
write(lambda text: text + DRUMS)
s.eyes.until(lambda e: e.band("beat"), 5, "the drums")
s.mark("the drums are there", still=True)
hand.rest(0.8)
s.mark("the hand pulls a note of the bass")
s.pitch("bass", 19, 3)
s.mark("the bass note is let go", still=True)
hand.rest(1.6)
s.mark("somebody changes another one")
write(lambda text: text.replace("D3:1", "B2:1"))
hand.rest(1.4)
s.mark("one step back")
s.undo()
hand.rest(1.6)
s.mark("only one's own is gone", still=True)
if s.eyes.beat is not None:
    s.space()
hand.rest(0.4)
s.mark("the whole song")
hand("wheel", -4, 0.9)
hand.rest(0.8)
s.play_from(0)
s.mark("from the start")
s.until_beat(16)
s.mark("in the middle of it", still=True)
s.until_beat(31.5)
hand.rest(3.0)
s.cut()
with open(SONG, encoding="utf-8") as f:
    print(f.read())
