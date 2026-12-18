"""minute.py OUT PROGRAM: lab only. What happens in the film: the minute as it is planned (version 3), as far as today's
surface can do it. Until the two agents are there, stand-ins write into the file what they may bring: the lines of their own
tracks from stage-2, 3 and 4, and nothing else. The film says that it is a rehearsal."""
import hashlib
import os
import re
import subprocess
import sys
import threading
import time
import traceback

from stage import ENTER, Gone, NoFilm, Stage

OUT, PROGRAM = sys.argv[1:3]
LAB = os.path.dirname(os.path.abspath(__file__))
SONG = os.path.join(OUT, "hold-still.song")
DRUMS = ("thud", "snap", "tick")
# The hand's notes: beat, key, beats. Three ahead of the line in the first round, two in the second, always close by
FIRST = [(16, 67, 3), (19, 72, 1), (24, 74, 4)]
THEN = [(7, 71, 1), (8, 69, 4)]
# and two at the end, while the others think about bar 8
LAST = [(21, 69, 1), (22, 71, 1)]
MEANWHILE = [(14, 72, 1), (15, 69, 1)]
# What the hand has on its track now: beat and key. The C is the song's own
mine = {4: 72}
# (and when it has put each of them there)
when = {}
# So long nothing else moves at each of the three big moments
HOLD = 2.3
# From a wish to its answer an agent needs 12 to 30 seconds (measured), and some 5 more over GitHub. So the hand says early what it
# would like, goes on with its own notes, takes the note so many seconds after its wish, and holds it for at most so many
REAL = os.environ.get("PLAYERS") == "real"  # (then nobody stands in for them)
# SHORT=1: the short film, see play_short. BAR8=no: without the second wish. MOST: so long it may be
SHORT, BAR8, MOST = os.environ.get("SHORT") == "1", os.environ.get("BAR8") != "no", float(os.environ.get("MOST", "118"))
THINKS, HOLDS = float(os.environ.get("THINKS", "13" if REAL else "0")), 40 if SHORT else 20
# So long before the film begins the two have the song
AHEAD = float(os.environ.get("AHEAD", "19" if REAL else "0"))
# With ENTER=no the hand leaves the other one's note where it is
PRESS = os.environ.get("ENTER") != "no"
# For rehearsals. SCENE=take2: the stand-in plays the bass as a real player once did, see scene.py. ANEW=no: the hand holds on to its note even if the
# bass is written anew under it, as it did then
SCENE, ANEW = os.environ.get("SCENE") == "take2" and not REAL, os.environ.get("ANEW") != "no"
# So long the last card stands, over the music that goes on
CARD = 5.2 if REAL else 3.6
# So long the hand waits for an answer to the wish for all
ANSWERS = float(os.environ.get("ANSWERS", "60" if REAL else "40"))
# The note that two want is a long one in bars 5 to 7. The hand wants it to be an E, under the E
FIVE, EIGHT, E1 = 16, 28, 28
UP = os.environ.get("PULL") == "up"  # (it asks for "higher", and does the same itself: by an octave)
missing = []
# What each of the two has saved last, by track: the hand's notes are FIRST and THEN, and the song's own C
saved = {}
versions = []


def has(path, words):
    """Is that in the Patina that was built? (The checkout is where this runs.)"""
    return os.path.exists(path) and words in read(path)


class Player:
    """Who brings the bass, or the drums. With `patina join` it has a name and a file of its own, else it writes into the song's."""

    def __init__(self, name):
        self.name, self.file, self.p = name, SONG, None
        if REAL:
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
        if REAL:
            return
        text, new = read(self.file), read(os.path.join(LAB, "stage-%d.song" % stage))
        for track in tracks:
            (a, b), (c, d) = notes_at(text, track), notes_at(new, track)
            text = text[:a] + but(new[c:d]) + text[b:]
            saved[track] = (self, words(but(new[c:d])))
        if answers:
            text = re.sub(r"(?m)^[ \t]*#\?.*\n", "", text)
        # (all at once, as an editor does)
        with open(self.file + ".new", "w", encoding="utf-8") as f:
            f.write(text)
        os.replace(self.file + ".new", self.file)


def read(name):
    with open(name, encoding="utf-8") as f:
        return f.read()


def words(notes):
    """Notes without what is only their looks, and without wishes."""
    return " ".join(re.sub(r"(?m)^[ \t]*#.*$", "", notes).split())


def remember():
    """Every state the song's file has ever been in, and when: if something gets lost, one can see where."""
    while True:
        try:
            text = read(SONG)
        except (OSError, UnicodeDecodeError):
            text = None
        if text and (not versions or versions[-1][1] != text):
            versions.append((time.monotonic(), text))
        time.sleep(0.02)


def every_note():
    """After the take: what is missing of all that the hand and the two others have saved? (What was set aside or taken back was
    so on purpose: the hand's E on the bass note is.)"""
    files = [SONG] + [player.file for player in (lark, wren) if player.file != SONG]
    for _ in range(50):
        texts = [read(name) for name in files]
        if len(set(texts)) == 1:
            break
        time.sleep(0.2)
    lost = []
    for beat, key in sorted(mine.items()):
        if not s.has("hum", beat, key):
            lost.append("the window: the hand's note on beat %s, key %d" % (beat, key))
    for name, text in zip(files, texts):
        short = os.path.basename(name)
        want = {track: (who.name, notes) for track, (who, notes) in saved.items()}
        a, b = notes_at(texts[0], "hum")
        want["hum"] = ("the hand", words(texts[0][a:b]))
        for track, (who, notes) in want.items():
            a, b = notes_at(text, track)
            if words(text[a:b]) != notes:
                lost.append("%s, track %s: %s saved\n      %s\n   and there is\n      %s" % (short, track, who, notes, words(text[a:b])))
    print("every note that was saved, in %d files%s: %s" % (
        len(files), ", all the same" if len(set(texts)) == 1 else ", NOT all the same", "yes" if not lost else "NO"), flush=True)
    for one in lost:
        print("   LOST: " + one, flush=True)
    if REAL:
        print("   (what the two agents have saved is on their own machine: it has to be compared there)", flush=True)
    return lost


def notes_at(text, track):
    """Where the lines under a track lie: from, to."""
    head = re.search(r"^track %s .*\n" % track, text, re.M)
    return head.end(), re.compile(r"^(?:\s*$|automate|track|synth|set)|\Z", re.M).search(text, head.end()).start()


def higher(notes):
    """The first long C2 of bar 5 as a G2: what the other one makes of the wish."""
    if os.environ.get("AROUND"):  # (and the note before it in the same save, as Lark did in the first real take)
        new = re.sub(r"\bE2:1\.5(\s+(?:\|\s*)?)C2:1\.5 C2:1\b", r"A2:1.5\1G2:1.5 C2:1", notes, count=1)
    else:
        new = re.sub(r"\bC2:1\.5 C2:1\b", "G2:1.5 C2:1", notes, count=1)
    if new == notes:
        print("THE STAND-IN finds no C2 to change", flush=True)
    return new


def wishes():
    """How many are in the song."""
    return len(re.findall(r"(?m)^[ \t]*#\?", read(SONG)))


def arrives(what, there, secs=90 if REAL else 25):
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


unread = set()


def bare(notes):
    """These lines without remarks, word by word; notes that sound together are one word."""
    lines = re.sub(r"(?m)(?:^|\s)#.*$", "", notes)
    return re.findall(r"\(|\)(?:x\d+)?|[^\s()|]+", re.sub(r"\[[^\]]*\]", lambda m: m[0].replace(" ", ","), lines))


def notes_in(notes):
    """Beat, key and length of every note in these lines, or None if they are written in a way that isn't read here. Only that is read: where a
    note begins, and how long it is. How loud, where it glides to and whatever else stands behind it may be written as one likes."""
    words_ = bare(notes)

    def some(i):
        out = []
        while i < len(words_) and not words_[i].startswith(")"):
            if words_[i] == "(":
                inner, i = some(i + 1)
                out += inner * int((words_[i][2:] if i < len(words_) else "") or 1)
            else:
                pitch, long_ = re.match(r"\[?([A-G])([#b]?)(-?\d)", words_[i]), re.search(r":(\d*\.?\d+)", words_[i])
                if not long_ or not (pitch or words_[i].startswith("R")):
                    raise ValueError(words_[i])
                key = None if not pitch else 12 * int(pitch[3]) + 12 + "C.D.EF.G.A.B".index(pitch[1]) + {"#": 1, "b": -1, "": 0}[pitch[2]]
                out.append((key, float(long_[1])))
            i += 1
        return out, i
    try:
        now, out = 0.0, []
        for key, beats in some(0)[0]:
            if key is not None:
                out.append((round(now, 3), key, beats))
            now += beats
        return out
    except ValueError as word:
        if str(word) not in unread:
            unread.add(str(word))
            print("         can't read %s in the other one's line" % word, flush=True)
    return None


def answered(before, now, beat):
    """Is the note on this beat at another height than before, or gone? (A change elsewhere in the line isn't the answer, nor is a remark, nor the same
    note a little longer; what can't be read counts as one.)"""
    a, b = notes_in(before), notes_in(now)
    if a is None or b is None:
        return before != now
    return [key for at, key, _ in a if at == beat] != [key for at, key, _ in b if at == beat]


def key_in(notes, beat):
    return next((key for at, key, _ in notes_in(notes) or [] if abs(at - beat) < 0.01), None)


def others_too(before, now, beat):
    """Has the other one changed more than the note on this beat? If that can't be read, whether more than one word is another."""
    a, b = notes_in(before), notes_in(now)
    if a is None or b is None:
        a, b = bare(before), bare(now)
        return len(a) != len(b) or sum(x != y for x, y in zip(a, b)) != 1
    return [n for n in a if n[0] != beat] != [n for n in b if n[0] != beat]


def bar_8_is_empty(eyes):
    others = [eyes.band(name) for name in ("floor", *DRUMS)]
    return not [n for band in others if band for n in band["notes"] if n[0] >= 28]


def aside():
    """The hand gets out of the picture's way, and not onto somebody's note, nor onto the upper edge of a track, where the pointer is an arrow: between
    two drums there is nothing."""
    x, zoom = 0.72 * s.w, s.eyes.layout["zoom"]
    notes = [[zoom * v for v in n[3:7]] for band in s.eyes.layout["bands"] for n in band["notes"]]
    free = lambda y: not any(a - 30 < x < c + 30 and b - 30 < y < d + 30 for a, b, c, d in notes)
    drums = sorted(zoom * band["y"] for band in map(s.eyes.band, DRUMS) if band)
    # (the upper one is thinner, so the gap's middle lies a little higher than halfway; the lower one may be out of the picture)
    between = [part for part in ((a + 0.42 * (b - a)) / s.h for a, b in zip(drums, drums[1:])) if part < 0.98]
    hand.go(s.x + x, s.y + s.h * next((part for part in (*between[:1], 0.96, 0.8, 0.77, 0.83, 0.74, 0.05) if free(part * s.h)), 0.96))


def did(what):
    """What the hand has put into the song, and when: for whoever compares the files afterwards."""
    now = time.time()
    clock = time.strftime("%H:%M:%S", time.gmtime(now)) + ("%.2f" % (now % 1))[1:]
    with open(os.path.join(OUT, "hand.txt"), "a", encoding="utf-8") as f:
        f.write("%s UTC  %7.2f s of the take  line at beat %s  %s\n" % (clock, time.monotonic() - s.began, s.eyes.beat, what))


def puts(beat, key, beats):
    """A new note of the hand's."""
    s.new_note("hum", beat, key, beats)
    mine[beat], when[beat] = key, time.monotonic()
    did("a new note on hum: beat %s, key %d, %s long" % (beat, key, beats))
    s.mark("a note on beat %s; the line is at %s" % (beat, s.eyes.beat))


def big(what):
    """One of the three big moments: nothing moves but the line."""
    s.mark(what, still=1.2)
    hand.rest(HOLD)


# The one view of the short film: beats 6 to 28, with all five notes of the hand's. (On the Linux screen the window hears every click of the wheel
# twice, so there is no view between this one and the whole song)
WIDE = dict(beats=22, first=6)


def in_view(first, last, quiet):
    """Only in the short film: are these beats in the picture, and will the view stay as it is for so many beats? Then the hand doesn't touch the wheel."""
    if not SHORT:
        return False
    (a, b), now = s.seen(), s.eyes.beat
    return a <= first and last <= b and (now is None or now < b - quiet)


def play_short():
    hand.rest(2.7)  # (the title)
    s.mark("round 1: Space, from the start")
    s.play_from(0)
    hand.rest(0.3)
    # (one view for all five notes: beats 6 to 28)
    s.look("hum", 70, **WIDE)
    for note in THEN + FIRST:
        puts(*note)
    s.mark("the hand's five notes", still=True)
    lark.brings(2, "floor", **scene(0))
    s.far()
    aside()
    the_bass()
    hand.rest(1.5)
    room = drums_are_there(s.eyes)
    if room:
        make_room()
        aside()
    note = long_note()
    if note:
        # (one view for the wish, the hand's own note, the note that two want and the step back)
        note = wish_higher(note, quiet=17, **WIDE)
    if note:
        hand.rest(0.3)
        own_note_higher()
        aside()
        # (it leaves the other one as long as this view lasts, and then does it itself)
        edge = s.seen()[1]
        s.eyes.until(lambda e: not s.has("floor", *note) or (e.beat or 0) > edge - 6, 10, "an answer, or the end of this view")
        wren.brings(3, *DRUMS)
        one_note(note)
    else:
        missing.append("a note that two want")
    s.far()
    aside()
    if not room and arrives("the drums", drums_are_there):
        make_room()
        aside()
        hand.rest(1)
    s.mark("the whole song again")
    if BAR8 and WISHES:
        s.wish(30, "only the E")
        did("a wish for all at bar 8: only the E")
        hand.rest(0.4)
        s.mark("a wish for all, at bar 8", still=True)
        aside()
        wren.brings(4, *DRUMS)
        lark.brings(4, "floor", but=higher, answers=True)
        s.mark("waits for an empty bar 8")
        # (after it there are up to a round until the line is there, a bar, and the card)
        rest = MOST - (time.monotonic() - s.began) - 32 / (s.bpm / 60) - 3 - CARD
        arrives("bar 8 is empty", bar_8_is_empty, max(rest, 10))
        s.until_beat(29.5)
        s.mark("bar 8: only the E", still=True)
        s.until_beat(1)
        s.mark("the first beat again, with everything", still=True)
        s.until_beat(3.9)
    else:
        # (everything together until the line has passed the note that two wanted; the card comes with bar 8)
        s.mark("everything together", still=True)
        hand.rest(2)
        s.until_beat(28, max(MOST - CARD - (time.monotonic() - s.began), 4), slack=0.5)
    if wishes():
        missing.append("%d wishes are still there" % wishes())
    s.mark("the last card")
    hand.rest(CARD + 0.3)


def play():
    hand.rest(2.7)  # (the title)
    s.mark("round 1: Space, from the start")
    s.play_from(0)
    hand.rest(0.3)
    s.look("hum", 70, first=14.3)
    for note in FIRST:
        puts(*note)
    # (the bass comes as soon as the hand has begun, so that one sees early that there are several. A real player needs some 38
    # seconds from the song to its first save; if it isn't there yet, the hand doesn't wait for it but goes on with its own notes)
    s.mark("the hand's three notes", still=True)
    lark.brings(2, "floor")
    s.far()
    aside()
    early = s.eyes.until(lambda e: e.band("floor"), 5 if REAL else 25, "the bass, right after the hand's first notes")
    if early:
        the_bass()
        hand.rest(3.5)
    s.look("hum", 70, first=3.2, quiet=11)
    for note in THEN:
        puts(*note)
    for beat, key in mine.items():
        if not s.has("hum", beat, key):
            raise NoFilm("the hand's note on beat %s (key %d) is gone again" % (beat, key))
    s.far()
    aside()
    if not early:
        s.mark("the whole song; waits for the bass")
        the_bass()
        hand.rest(3.5)

    wren.brings(3, *DRUMS)
    s.mark("waits for the drums")
    room = s.eyes.until(drums_are_there, 10 if REAL else 25, "the drums, before the hand goes on")
    if room:
        make_room()
        hand.rest(1.8)
    note = long_note()
    if note and WISHES:
        note = wish_higher(note)
        wished = time.monotonic()
        hand.rest(0.3)
        s.far()
        own_note_higher()
        s.far()
        aside()
        if not room and s.eyes.until(drums_are_there, max(wished + THINKS - time.monotonic(), 0.1), "the drums, after the wish"):
            room = True
            make_room()
        s.eyes.until(lambda e: not s.has("floor", *note), max(wished + THINKS - time.monotonic(), 0.1), "an answer, so soon")
    if note:
        one_note(note)
    if not room:
        s.far()
        aside()
        if arrives("the drums", drums_are_there):
            make_room()
            hand.rest(2.5)

    s.far()
    s.mark("the whole song again")
    if WISHES:
        s.wish(30, "only the E")
        did("a wish for all at bar 8: only the E")
        hand.rest(0.4)
        s.mark("a wish for all, at bar 8", still=True)
        hand.rest(1.5)
        # (at a new round the view goes back to the beginning: the two notes have to be in before)
        aside()
        s.look("hum", 70, first=14.3, quiet=12)
        for note in LAST:
            puts(*note)
        s.mark("two more of its own", still=True)
        aside()
        s.eyes.until(lambda e: bar_8_is_empty(e) or 23.4 < e.beat < 28, 20, "the line at the hand's two notes")
        s.far()
    aside()
    wren.brings(4, *DRUMS)
    lark.brings(4, "floor", but=higher, answers=True)
    s.mark("waits for an empty bar 8")
    if REAL and not s.eyes.until(bar_8_is_empty, 14, "an empty bar 8, so soon"):
        # (somebody who waits for others goes on with something of their own; but not if the bar gets empty before the hand even sets out)
        s.eyes.until(lambda e: bar_8_is_empty(e) or (e.beat or 0) < 9, 20, "room for two more notes, or an empty bar 8")
        if bar_8_is_empty(s.eyes):
            print("         bar 8 is empty before the hand has set out", flush=True)
        else:
            s.look("hum", 70, first=8, quiet=12)
            for note in MEANWHILE:
                puts(*note)
            s.mark("two more, while it waits", still=True)
            s.far()
            aside()
    arrives("bar 8 is empty", bar_8_is_empty, ANSWERS)
    if wishes():
        missing.append("%d wishes are still there" % wishes())
    s.until_beat(29.5)
    s.mark("bar 8: only the E", still=True)
    s.until_beat(1)
    s.mark("the first beat again, with everything", still=True)
    # (a full round of that picture, once more the E alone, one bar; then the last card, and the music goes on under it)
    s.until_beat(29.5)
    s.mark("bar 8 once more: only the E", still=True)
    s.until_beat(3.9)
    s.mark("the last card")
    hand.rest(CARD + 0.3)


def own_note_higher():
    """While somebody thinks about its wish the hand goes on with its own: its A at beat 8 becomes a C."""
    beat, key = THEN[1][:2]
    if any(k % 12 == 11 for k in sounding("floor", beat, beat + THEN[1][2])):
        # (a C over a B would be wrong)
        print("         there is a B under the hand's A on beat %s: it stays an A" % beat, flush=True)
        return
    if not in_view(beat - 1, beat + 4, 5):
        s.look("hum", key, first=6, quiet=7)
    s.pitch("hum", beat, 3, key)
    s.eyes.until(lambda e: s.has("hum", beat, key + 3), 1.5, "the hand's own note, higher")
    mine[beat] = round(s.note("hum", beat)[2])
    did("pulled its own note on hum, beat %s, from key %d to %d" % (beat, key, mine[beat]))
    s.mark("goes on with its own", still=True)
    if mine[beat] != key + 3:
        raise NoFilm("the hand's own note on beat %s is key %s, not %s" % (beat, mine[beat], key + 3))
    pulled = time.monotonic()
    hand.rest(0.6)
    s.heard = dict(beat=beat, was=key, now=key + 3, written=when.get(beat), pulled=pulled, first=len(s.eyes.beats))


def passed(beat, first, long_=2.5):
    """When has the line come to this beat, among the pictures from the `first` on, and gone on for so many beats more?"""
    out, begins, before = [], None, None
    for at, now in s.eyes.beats[first:]:
        if now is None:  # (it is stopped)
            begins = before = None
            continue
        if before is not None and before < beat <= now:
            begins = at
        elif now < beat:
            begins = None
        if begins is not None and now >= beat + long_:
            out.append(begins)
            begins = None
        before = now
    return out


def higher_note_was_heard():
    """One step back shows nothing if nobody has heard what it takes back. So the line has to have passed the hand's own higher note once."""
    heard = lambda: passed(s.heard["beat"], s.heard["first"])
    if not heard():
        aside()
    if s.eyes.until(lambda e: heard(), 25, "the line past beat %s: the hand's own higher note" % s.heard["beat"]):
        s.mark("its own higher note was heard %d times, first %.1f s ago" % (len(heard()), time.monotonic() - heard()[0]))
    else:
        missing.append("the hand's own higher note, heard before the step back")


def from_the_bar_before(beat):
    """Space twice: the song from the bar before this beat, so that the note there is heard two seconds later. Gives the number of the first picture."""
    start = max(beat // 4 * 4 - 4, 0)
    # (when the line gets to the picture's right edge the view goes along with it, and then another bar is under the pointer: so not just before that)
    s.calm(3)
    s.still_view()
    if not s.seen()[0] <= start or not beat + 3 <= s.seen()[1]:
        s.far()
    f, layout = s.eyes.layout["field"], s.eyes.layout
    hand.go(*s.there(f[0] + (start + 0.3 - layout["from"]) * layout["beat"], f[3] - 60))
    hand.rest(0.15)
    first = len(s.eyes.beats)
    s.space()
    s.eyes.until(lambda e: e.beat is None, 1, "the song stopped")
    s.space()
    # (for one picture the window may still show the line somewhere else, at beat 0.56 in one rehearsal: the bar counts, not that picture)
    s.eyes.until(lambda e: e.beat is not None and start - 0.1 <= e.beat < start + 1, 1.5, "the song plays again, from beat %s" % start)
    began = s.eyes.beat
    s.mark("plays from beat %s" % began)
    if began is None or not start - 0.1 <= began < start + 1:
        missing.append("the song from the bar before the note: it began at beat %s and not %s" % (began, start))
    return first


def comes_by(beat, first, key, what):
    """Does the line come to the bass note on this beat, and is it this key at that moment? (Somebody may just have changed it.)"""
    there = set()

    def by(eyes):
        if eyes.beat is not None and beat - 0.1 <= eyes.beat <= beat + 0.5:
            there.add((bass_note(beat) or [None] * 3)[2])
        return passed(beat, first)
    if not s.eyes.until(by, 12, "the line past beat %s: %s" % (beat, what)):
        missing.append(what)
    elif there != {key}:
        missing.append("%s: when the line came, key %s was there and not %s" % (what, " and ".join(map(str, there)) or "none", key))
    else:
        return True
    return False


# So many beats before the note the hand takes its own back: enough for the sound to follow (it did within one beat), and short enough that hardly
# anybody writes something else there in between
JUST_BEFORE = 1.5


def enter_and_one_step_back(beat, theirs, wanted):
    """The other one was first. Enter puts the hand's note there all the same, and one hears it; one step back, and one hears the other one's again."""
    n, let_go = s.note("floor", beat), time.monotonic()
    if not s.eyes.layout.get("enter", True):
        # (the window says that the hand's note has no place there any more)
        did("no Enter: for the window there is nothing to put in on beat %s" % beat)
        missing.append("a place for the hand's note, so no Enter")
        return only_one_step_back()
    hand("key", ENTER)
    there = s.eyes.until(lambda e: s.has("floor", beat, wanted), 2, "the hand's note after Enter")
    did("Enter, for the floor's note on beat %s: is it key %s now? %s" % (beat, wanted, there))
    if not there:
        missing.append("the hand's note after Enter")
        return only_one_step_back()
    s.heard = dict(track="floor", beat=beat, was=theirs, now=wanted, long=n[1] - n[0], written=let_go, pulled=time.monotonic(), first=len(s.eyes.beats))
    s.mark("Enter: the hand's note is in the song", still=0.4)
    hand.rest(0.6)
    if comes_by(beat, from_the_bar_before(beat), wanted, "the hand's higher note, heard before the step back"):
        s.mark("the hand's higher note was heard")
    first = from_the_bar_before(beat)
    s.eyes.until(lambda e: beat - JUST_BEFORE <= (e.beat or 0) < beat, 6, "the line just before the note")
    own = s.has("floor", beat, wanted)
    s.heard["undone"] = time.monotonic()
    s.undo()
    back = s.eyes.until(lambda e: s.has("floor", beat, theirs), 6, "the other one's note after the step back")
    did("Ctrl-Z, for that note: does the other one's key %s stand there again? %s" % (theirs, back))
    if not back and not own:
        missing.append("one step back: the other one had changed the hand's note before it")
    elif not back:
        missing.append("THE OTHER ONE'S NOTE AFTER CTRL-Z: key %s is there and not %s. That is a fault in Patina" % (s.note("floor", beat)[2], theirs))
    s.mark("BIG 3: one step back, and the other one's note stands there again", still=0.8)
    if comes_by(beat, first, theirs, "the other one's note, heard again after the step back"):
        s.mark("the other one's note was heard again")
    aside()


def sounding(track, begins, ends):
    """The keys of a track that sound between these beats."""
    band = s.eyes.band(track)
    return [n[2] for n in band["notes"] if n[0] < ends - 0.01 and n[1] > begins + 0.01] if band else []


def fits_its_melody(key, beat):
    """No semitone, minor ninth or major seventh to what the hand has on its own track at the same time; and no D# under the song's E."""
    n = bass_note(beat)
    return key % 12 != 3 and all((key - k) % 12 not in (1, 11) for k in sounding("hum", beat, n[1] if n else beat + 4))


# (higher than C4 it wouldn't be a bass any more, it would lie among the melody)
C4 = 60


def higher_than(key, beat):
    """An octave higher; or, if that rubs, the nearest of the melody's notes that doesn't."""
    near = sorted(range(key + 7, key + 18), key=lambda k: (abs(k - key - 12), -k))
    return next((k for k in near if fits_its_melody(k, beat) and (k == key + 12 or k % 12 in (0, 2, 4, 7, 9, 11))), key + 12)


def clear_of(theirs, wanted, beat):
    """The hand's note, if the other one's has come within seven semitones of it: one octave more, or the highest that fits up to C4."""
    if wanted + 12 <= C4:
        return wanted + 12
    return next((k for k in range(C4, max(theirs + 7, wanted), -1) if fits_its_melody(k, beat) and k % 12 in (0, 2, 4, 7, 9, 11)), wanted)


def only_one_step_back():
    """The two didn't meet: the other one was quicker. One step back is then the hand's own last change, and everything else stays."""
    beat, key = THEN[1][:2]
    if not s.heard:
        missing.append("one step back: the hand has changed nothing of its own")
        return
    higher_note_was_heard()
    # (it takes some four beats until one has seen it, and before that the view mustn't turn the page)
    # (wide enough for the bass note that the other one has changed: one sees that it stays)
    if not in_view(beat - 1, 26, 9):
        if SHORT:
            s.far()
        s.look("hum", key, quiet=9, **(WIDE if SHORT else dict(beats=22, first=6)))
    s.heard["undone"] = time.monotonic()
    s.undo()
    if s.eyes.until(lambda e: s.has("hum", beat, key), 6, "one step back"):
        mine[beat] = key
    else:
        missing.append("one step back")
    did("Cmd-Z, for the hand's own note on beat %s: it is key %s again" % (beat, mine[beat]))
    big("BIG 3: one step back, only the hand's own")


def the_bass():
    if arrives("the bass", lambda e: e.band("floor")):
        s.mark("the bass is there", still=0.8)
    elif REAL:
        raise NoFilm("nobody has brought a bass: is the other side in the song at all?")


def drums_are_there(eyes):
    return all(eyes.band(d) for d in DRUMS)


def make_room():
    """The picture makes room for new tracks when the hand turns the wheel: a little closer, and back out."""
    s.mark("the drums are there")
    hand.rest(0.7)
    hand("wheel", 1, 0.15)
    hand("wheel", -3, 0.3)
    s.still_view()
    if s.eyes.band("thud")["y"] > s.eyes.layout["field"][3] - 20:
        print("         THE LOWEST DRUM isn't in the picture", flush=True)
    s.mark("the whole song has room", still=0.8)


def long_note():
    """The longest bass note that begins between beats 16 and 26, the first of them if there are several: beat and key. Where it is
    decides who plays the bass; the hand goes there."""
    band = s.eyes.band("floor")
    notes = [n for n in band["notes"] if FIVE <= n[0] <= 26] if band else []
    if not notes:
        missing.append("a bass note in bars 5 to 7")
        return None
    longest = max(n[1] - n[0] for n in notes)
    beat, _, key = next(n for n in notes if n[1] - n[0] > longest - 0.01)[:3]
    print("         the note that two may want: beat %s, key %s, %.2f long" % (beat, key, longest), flush=True)
    return beat, key


def bass_note(beat):
    """The bass note that begins on this beat, as the window shows it now, or None."""
    band = s.eyes.band("floor")
    return next((n for n in band["notes"] if abs(n[0] - beat) < 0.01), None) if band else None


def still_wished():
    """Whoever does a wish takes its line out of the song. As long as it stands there a change to the bass isn't the answer."""
    return bool(re.search(r"(?m)^[ \t]*#\?.*note higher", read(SONG)))


def wish_higher(note, beats=14.5, first=17.5, quiet=9):
    """Gives the note as it was at the moment of the wish: until then the other one may have written its bass anew."""
    for _ in range(3):
        beat, key = note
        s.look("floor", key, beats=beats, first=min(beat - 5, first), quiet=quiet)
        now = bass_note(beat)
        if now:
            break
        print("         the note on beat %s is gone; another one" % beat, flush=True)
        s.far()
        note = long_note()
        if not note:
            return None
    if now and now[2] != key:
        print("         the note on beat %s is key %s by now, not %s" % (beat, now[2], key), flush=True)
    # (it means this one note and says so, in words that are as clear in the song's text as in the picture)
    words = "only the first note higher" if beat % 4 == 0 else "only the longest note higher"
    s.wish(beat + 0.5, words, "floor", 2.2)
    did("a wish at the floor's note on beat %s: %s" % (beat, words))
    s.mark("a wish at the note", still=True)
    now = bass_note(beat) if still_wished() else now
    return beat, now[2] if now else key


def scene(n):
    """In a rehearsal of that scene: the bass as the real player wrote it the n-th time."""
    if not SCENE:
        return {}
    from scene import TAKE_2
    return dict(but=lambda _: TAKE_2[n][1])


def plays_the_scene(taken):
    """The stand-in writes the bass anew and then answers the wish, as long after the hand has taken the note as it was then."""
    from scene import TAKE_2, TAKEN
    for n in (1, 2):
        time.sleep(max(taken + TAKE_2[n][0] - TAKEN - time.monotonic(), 0))
        lark.brings(2, "floor", **scene(n), answers=n == 2)
        print("         the stand-in has written version %d of the bass" % (n + 1), flush=True)


def takes_it_anew(beat, key, wanted):
    """The other one has written its bass anew under the hand, with this note as high as before. In the new words the hand's change would have no
    place any more, and Enter could do nothing. So the hand puts the note down and takes it up once more."""
    s.pull_by("floor", key - wanted)
    hand.rest(0.2)
    hand("up")
    hand.rest(0.3)
    s.take("floor", beat, key)
    s.pull_by("floor", wanted - key)
    did("puts the floor's note on beat %s down and takes it anew: the other one has written its bass anew" % beat)
    s.mark("the hand takes the note anew", still=True)


def one_note(note):
    """Everything about the one note that two want, and all of it from close by."""
    beat, was = note
    now = [n for n in s.eyes.band("floor")["notes"] if abs(n[0] - beat) < 0.01]
    if not now:
        missing.append("the bass note on beat %s, before the hand could take it" % beat)
        return
    key = now[0][2]
    stands = WISHES and still_wished()
    if key != was and not stands:
        # (that is an answer too, but nobody was in anybody's way)
        missing.append("both at the same note: the answer was there before the hand took it")
        return only_one_step_back()
    if WISHES and not stands:
        # (the other one has written its whole line anew, and the wish went with it)
        print("         the wish is gone, but the note is as high as before: the hand takes it all the same", flush=True)
    # (a wider view than for writing: the hand may have to hold the note for a while, and so the line is in the picture most of the time)
    if not in_view(beat - 1, beat + 2, 2):
        if SHORT:
            s.far()
        s.look("floor", key, quiet=8, **(WIDE if SHORT else dict(beats=22, first=min(beat - 9, 9.5))))
    now = bass_note(beat)
    if now and now[2] != key and still_wished():
        key = now[2]
    wanted = min((e for e in (E1, E1 + 12) if abs(e - key) >= 5), key=lambda e: abs(e - key))
    if UP:
        wanted = higher_than(key, beat)
    before = floor()
    try:
        s.take("floor", beat, key)
    except Gone as what:
        print("         the answer came while the hand was on its way: %s" % what, flush=True)
        missing.append("both at the same note: the answer was there before the hand took it")
        if not SHORT:
            s.far()
        return only_one_step_back()
    s.pull_by("floor", wanted - key)
    s.mark("the hand holds the note", still=True)
    hand.rest(1.5)
    if SCENE:
        threading.Thread(target=plays_the_scene, args=(time.monotonic() - 1.5,), daemon=True).start()
    else:
        lark.brings(2, "floor", but=higher, answers=True)
    # (a hand can hold a note as long as it likes, but this one sounds)
    held, anew = [before], [False]

    def answer(_):
        """The answer: the note is at another height. What else is written anew in the bass isn't one, but from then on that is the bass."""
        now = floor()
        if answered(before, now, beat):
            return True
        if now != held[0]:
            print("         the bass is another one while the hand holds the note, but the note is as high as before", flush=True)
            held[0], anew[0] = now, SHORT and ANEW
        return anew[0]
    end = time.monotonic() + HOLDS
    while True:
        came = s.eyes.until(answer, max(end - time.monotonic(), 0.1), "the other one's change to the bass")
        if not (came and anew[0]):
            break
        anew[0] = False
        # (not while the view is about to turn the page; and if the answer comes in the meantime, the hand keeps the note)
        s.calm(2.5)
        if answered(before, floor(), beat):
            break
        try:
            takes_it_anew(beat, key, wanted)
        except Gone as what:
            print("         the answer came while the hand took the note anew: %s" % what, flush=True)
            missing.append("both at the same note: the answer was there while the hand took it anew")
            s.far()
            return only_one_step_back()
    if came:
        # (the window shows what the hand holds, so what the other one has written is read from the song)
        theirs = key_in(floor(), beat)
        print("         the other one's note is key %s, the hand holds %s" % (theirs, wanted), flush=True)
        if UP and theirs is not None and abs(theirs - wanted) <= 7:
            # (the two would lie on top of each other, or the hand's on the words over the other one's)
            more = clear_of(theirs, wanted, beat)
            if more != wanted:
                s.pull_by("floor", more - wanted)
                wanted = more
        big("BIG 1: the other one has changed the bass while the hand holds the note")
        # (the held note is heard once more, and then the hand lets go: a beat later there is still time until the picture's edge)
        # (in the short film one hears it after Enter)
        if not SHORT and 0 < beat + 1 - (s.eyes.beat or 0) < 7:
            s.until_beat(beat + 1, 5)
        if (SHORT or not PRESS) and others_too(held[0], floor(), beat):
            # (Patina doesn't find the place of the hand's note again if the notes around it have changed in the same save, and
            # would draw it, and all that follows, in the wrong place. So the hand puts it back where it was)
            missing.append("the words that the other one was first: it changed more than this note, so the hand gave way")
            s.calm(HOLD + 2.7)
            s.pull_by("floor", key - wanted)
            hand.rest(0.2)
            hand("up")
            did("gives way: puts the floor's note on beat %s back to key %s and lets go; the other one has changed more than this note" % (beat, key))
            # (the pointer rests where the wish was: there Patina says who has done it)
            s.mark("the hand gives way", still=0.8)
            hand.rest(3)
            aside()
            if not SHORT:
                s.far()
            return only_one_step_back()
    else:
        missing.append("both at the same note")
    # (as long as there is something to read here, the view stands still)
    alone = any(m.startswith("both at") for m in missing)
    if SHORT and alone:
        # (nobody has answered: the hand lets go just before the line is there, so that its note is heard)
        s.until_beat(beat - 0.7, secs=18, slack=0.3)
    else:
        s.calm((HOLD if (SHORT or not PRESS) and not alone else 3 * HOLD) + 1.5)
    hand("up")
    did("let go of the floor's note on beat %s: it was key %s, and the hand wants %s" % (beat, key, wanted))
    # (out of the way at once: what Patina says stands exactly where the hand was)
    hand.rest(0.1)
    aside()
    is_ = s.note("floor", beat)[2]
    s.mark("the hand has let go: the note was %s, the hand wanted %s, now it is %s" % (key, wanted, is_))
    if is_ in (key, wanted) and not any(m.startswith("both at") for m in missing):
        # (the other one has changed something else in the bass, and the hand's note went in)
        missing.append("both at the same note")
    if is_ == wanted:
        s.mark("the hand's note is in the song at once", still=0.6)
        hand.rest(HOLD)
    else:
        big("BIG 2: the hand has let go, and its note waits beside it")
        if not PRESS:
            did("no Enter: the other one was first, and its note stays")
            if not SHORT:
                s.far()
            return only_one_step_back()
        if SHORT:
            return enter_and_one_step_back(beat, is_, wanted)
        if ENTERS:
            hand("key", ENTER)
        else:  # (the hand does it once more)
            key = s.note("floor", beat)[2]
            s.pitch("floor", beat, wanted - round(key), key, hold=0.4)
    if not s.eyes.until(lambda e: s.has("floor", beat, wanted), 2, "the hand's note"):
        missing.append("the hand's note after Enter")
    did("%s: is it key %s now? %s" % ("the note went in at once, no Enter" if is_ == wanted else "Enter, for that note", wanted,
                                      s.has("floor", beat, wanted)))
    s.mark("the hand's note is there" if s.has("floor", beat, wanted) else "THE HAND'S NOTE ISN'T THERE", still=0.6)
    if SHORT:
        s.until_beat(beat + 2.5, secs=18, slack=4)
    else:
        hand.rest(1.4)
    s.undo()
    if not s.eyes.until(lambda e: not s.has("floor", beat, wanted), 6, "one step back"):
        missing.append("one step back")
        # (if the other one had written the very same note, the hand's last change is the one on its own track)
        if THEN[1][0] in mine and s.has("hum", *THEN[1][:2]):
            mine[THEN[1][0]] = THEN[1][1]
    did("Cmd-Z, for that note: is it still key %s? %s" % (wanted, s.has("floor", beat, wanted)))
    big("BIG 3: one step back, and what was there before the hand is there again")


TOGETHER = has("src/live/join.rs", "pub fn cli") and has("src/surface.rs", "House")
WISHES = has("src/surface/say.rs", "fn heard_wishes")
ENTERS = has("src/surface/others.rs", "Enter puts")
print("this Patina: together %s, wishes %s, Enter %s" % (TOGETHER, WISHES, ENTERS), flush=True)
with open(SONG, "w", encoding="utf-8") as f:
    f.write(read(os.path.join(LAB, "hold-still.song")))
s = Stage(OUT, PROGRAM, SONG, points=tuple(map(int, os.environ.get("POINTS", "1600 900").split())),
          zoom=int(os.environ.get("ZOOM", "0")), env={"DYLD_INSERT_LIBRARIES": os.environ["FRAMES_DYLIB"], "SOUND_FRAMES": "1024", "LATE_LOG": OUT}
          if os.environ.get("FRAMES_DYLIB") else {"LD_PRELOAD": os.environ["LATE_SO"], "LATE_LOG": OUT} if os.environ.get("LATE_SO") else None)
hand, s.heard = s.hand, None
if not s.eyes.until(lambda e: e.band("hum"), 20, "the song in the window"):
    s.app.terminate()
    raise SystemExit("no song, no film")
lark, wren = Player("lark"), Player("wren")
there_since = time.monotonic()
try:
    s.learn_the_wheel()
except NoFilm as why:
    s.app.terminate()
    raise SystemExit("NO FILM: %s" % why)
hand.go(s.there(*s.eyes.layout["field"][:2])[0] + 130, s.y + s.h - 100, 0.6)
threading.Thread(target=remember, daemon=True).start()
# (a real player begins to think when the song comes to it, and needs some 30 seconds: the camera starts when half of that is over, so
# that its name is in the picture early)
time.sleep(max(there_since + AHEAD - time.monotonic(), 0))
s.film()
if REAL:  # (the last card says it)
    s.ahead = s.began - there_since
    print("the two have had the song for %.1f s when the film begins" % s.ahead, flush=True)
stopped = None
try:
    play_short() if SHORT else play()
except NoFilm as why:
    stopped = why
except (Exception, SystemExit):
    # (what was filmed until then is worth seeing)
    traceback.print_exc(file=sys.stdout)
    missing.append("everything after that")
s.card = CARD
s.stop_the_camera()
if not stopped and "everything after that" not in missing:
    s.space()
if REAL:  # (what somebody has saved at the very end needs a few seconds to get here)
    time.sleep(8)
    print("the window's song in the end: sha256 %s" % hashlib.sha256(read(SONG).encode()).hexdigest(), flush=True)
lost = every_note()
if lost and not stopped:
    stopped = NoFilm("%d times something that was saved isn't there" % len(lost))
with open(os.path.join(OUT, "versions.txt"), "w", encoding="utf-8") as f:
    for at, text in versions:
        f.write("======== %.3f s\n%s\n" % (at - (s.began or at), text))
if s.heard:  # (heard.py looks for it in the recorded sound)
    s.heard["passed"] = passed(s.heard["beat"], 0)
s.close()
for player in (lark, wren):
    if player.p:
        player.p.terminate()
print("missing:", missing or "nothing")
print(read(SONG)[read(SONG).index("\ntrack "):])
if stopped:
    # (nobody cuts a film from this, but one wants to see what it looked like)
    os.rename(os.path.join(OUT, "film.mov"), os.path.join(OUT, "stopped.mov"))
    raise SystemExit("NO FILM: %s" % stopped)
