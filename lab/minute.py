"""minute.py OUT PROGRAM: lab only. What happens in the film: the minute as it is planned (version 3), as far as today's
surface can do it. Until the two agents are there, stand-ins write into the file what they may bring: the lines of their own
tracks from stage-2, 3 and 4, and nothing else. The film says that it is a rehearsal."""
import os
import re
import subprocess
import sys
import time
import traceback

from stage import ENTER, Stage

OUT, PROGRAM = sys.argv[1:3]
LAB = os.path.dirname(os.path.abspath(__file__))
SONG = os.path.join(OUT, "hold-still.song")
DRUMS = ("thud", "snap", "tick")
# The hand's notes: beat, key, beats. First ahead of the line, then behind it, for the next round
FIRST = [(16, 67, 3), (19, 72, 1), (24, 74, 4), (7, 71, 1), (8, 69, 4)]
# The note that two want: its beat, its key, where the hand wants it (an E under the E), and where the other one puts it
BOTH, C2, E1, G2 = 16, 36, 28, 43
missing = []


def has(path, words):
    """Is that in the Patina that was built? (The checkout is where this runs.)"""
    return os.path.exists(path) and words in read(path)


def players_are_real():
    """Then nobody stands in for them: they are connected from somewhere else."""
    return os.environ.get("PLAYERS") == "real"


class Player:
    """Who brings the bass, or the drums. With `patina join` it has a name and a file of its own, else it writes into the song's."""

    def __init__(self, name):
        self.file, self.p = SONG, None
        if players_are_real():
            wire = os.environ["WIRE_WORK"]
            # (what the wire says can hold addresses: it stays in its folder)
            with open(os.path.join(wire, name + ".log"), "w") as log:
                self.p = subprocess.Popen([os.path.join(wire, "window", "islandmail"), "live", "open", name, "--with", name, "--again",
                                           "--", PROGRAM, "join", SONG, "--pipe"], stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        elif TOGETHER:
            self.file = SONG[: -len("song")] + name + ".song"
            with open(os.path.join(OUT, name + ".txt"), "w") as log:
                self.p = subprocess.Popen([PROGRAM, "join", SONG, "--as", name], stdin=subprocess.DEVNULL, stdout=log,
                                          stderr=subprocess.STDOUT)
            for _ in range(100):
                if os.path.exists(self.file):
                    break
                time.sleep(0.1)
            else:
                raise SystemExit("%s has got no file" % name)

    def brings(self, stage, *tracks, but=lambda notes: notes, answers=False):
        """Save these tracks as they are in that stage, or a little different. Who answers a wish takes its line out, too."""
        if players_are_real():
            return
        text, new = read(self.file), read(os.path.join(LAB, "stage-%d.song" % stage))
        for track in tracks:
            (a, b), (c, d) = notes_at(text, track), notes_at(new, track)
            text = text[:a] + but(new[c:d]) + text[b:]
        if answers:
            text = re.sub(r"(?m)^[ \t]*#\?.*\n", "", text)
        # (all at once, as an editor does)
        with open(self.file + ".new", "w", encoding="utf-8") as f:
            f.write(text)
        os.replace(self.file + ".new", self.file)


def read(name):
    with open(name, encoding="utf-8") as f:
        return f.read()


def notes_at(text, track):
    """Where the lines under a track lie: from, to."""
    head = re.search(r"^track %s .*\n" % track, text, re.M)
    return head.end(), re.compile(r"^(?:\s*$|automate|track|#(?!\?))|\Z", re.M).search(text, head.end()).start()


def higher(notes):
    """The first long C2 of bar 5 as a G2: what the other one makes of the wish."""
    new = re.sub(r"\bC2:1\.5 C2:1\b", "G2:1.5 C2:1", notes, count=1)
    if new == notes:
        print("THE STAND-IN finds no C2 to change", flush=True)
    return new


def wishes():
    """How many are in the song."""
    return len(re.findall(r"(?m)^[ \t]*#\?", read(SONG)))


def arrives(what, there, secs=25):
    """If something doesn't come the hand goes on without it, and the log says so."""
    if s.eyes.until(there, secs, what):
        return True
    missing.append(what)
    return False


def floor():
    """The bass as the song has it now."""
    text = read(SONG)
    a, b = notes_at(text, "floor")
    return text[a:b]


def bar_8_is_empty(eyes):
    others = [eyes.band(name) for name in ("floor", *DRUMS)]
    return not [n for band in others if band for n in band["notes"] if n[0] >= 28]


def aside():
    """The hand gets out of the picture's way."""
    hand.go(s.x + 0.72 * s.w, s.y + 0.96 * s.h)


def play():
    hand.rest(2.7)  # (the title)
    s.mark("round 1: Space, from the start")
    s.play_from(0)
    hand.rest(0.3)
    s.closer("hum", 20.5, 72, 2)
    for i, (beat, key, beats) in enumerate(FIRST):
        s.new_note("hum", beat, key, beats)
        s.mark("a note on beat %s; the line is at %s" % (beat, s.eyes.beat), still=i == 1)
    hand("wheel", -3, 0.7)
    s.mark("all eight bars in the picture; the line is at %s" % s.eyes.beat)
    aside()

    s.until_beat(1)
    lark.brings(2, "floor")
    s.mark("round 2: waits for the bass")
    if arrives("the bass", lambda e: e.band("floor")):
        s.mark("the bass is there", still=True)

    s.until_beat(31)
    wren.brings(3, *DRUMS)
    s.mark("round 3: waits for the drums")
    if arrives("the drums", lambda e: all(e.band(d) for d in DRUMS)):
        s.mark("the drums are there", still=True)
    hand.rest(3)
    if s.eyes.band("floor"):
        if WISHES:
            s.wish(BOTH + 0.5, "higher", "floor", 0.9)
            s.mark("a wish at the note", still=True)
            hand.rest(0.3)
        beat, _, key = s.note("floor", BOTH)[:3]
        wanted = min((e for e in (E1, E1 + 12) if abs(e - key) >= 5), key=lambda e: abs(e - key))
        s.take("floor", beat, key)
        s.pull_by("floor", wanted - key)
        s.mark("the hand holds the note")
        before = floor()
        hand.rest(1.5)
        lark.brings(2, "floor", but=higher, answers=True)
        # (a hand can hold a note as long as it likes, but this one sounds)
        if not s.eyes.until(lambda e: floor() != before, 12, "the other one's change to the same note"):
            missing.append("both at the same note")
        s.mark("the other one has changed the same note", still=True)
        hand.rest(1.2)
        hand("up")
        hand.rest(0.5)
        s.mark("the hand has let go", still=True)
        hand.rest(2.2)
        if ENTERS:
            hand("key", ENTER)
        else:  # (the hand does it once more)
            key = s.note("floor", beat)[2]
            s.pitch("floor", beat, wanted - round(key), key, hold=0.4)
        hand.rest(0.4)
        s.mark("round 4: the hand's note is there", still=True)
        hand.rest(2.5)
        s.undo()
        hand.rest(0.6)
        s.mark("one step back: the other's note is there again", still=True)
        hand.rest(1.5)
    if WISHES:
        s.wish(30, "only the E")
        hand.rest(0.4)
        s.mark("a wish for all, at bar 8", still=True)
        hand.rest(1.5)
        aside()
    else:
        aside()
    wren.brings(4, *DRUMS)
    lark.brings(4, "floor", but=higher, answers=True)
    s.mark("waits for an empty bar 8")
    arrives("bar 8 is empty", bar_8_is_empty, 40)
    if wishes():
        missing.append("%d wishes are still there" % wishes())
    s.until_beat(29.5)
    s.mark("round 5: only the E", still=True)
    s.until_beat(1)
    s.mark("the first beat again, with everything", still=True)
    s.until_beat(3.6)
    s.space()
    hand.rest(4.0)


TOGETHER = has("src/live/join.rs", "pub fn cli") and has("src/surface.rs", "House")
WISHES = has("src/surface/say.rs", "fn heard_wishes")
ENTERS = has("src/surface/others.rs", "Enter puts")
print("this Patina: together %s, wishes %s, Enter %s" % (TOGETHER, WISHES, ENTERS), flush=True)
with open(SONG, "w", encoding="utf-8") as f:
    f.write(read(os.path.join(LAB, "hold-still.song")))
s = Stage(OUT, PROGRAM, SONG, points=tuple(map(int, os.environ.get("POINTS", "1600 900").split())),
          zoom=int(os.environ.get("ZOOM", "0")))
hand = s.hand
if not s.eyes.until(lambda e: e.band("hum"), 20, "the song in the window"):
    s.app.terminate()
    raise SystemExit("no song, no film")
lark, wren = Player("lark"), Player("wren")
hand.go(*s.place("still", 5, 60), 0.6)
s.film()
try:
    play()
except (Exception, SystemExit):
    # (what was filmed until then is worth seeing)
    traceback.print_exc(file=sys.stdout)
    missing.append("everything after that")
s.cut()
for player in (lark, wren):
    if player.p:
        player.p.terminate()
print("missing:", missing or "nothing")
print(read(SONG)[read(SONG).index("\ntrack "):])
