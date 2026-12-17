"""Writes sketch.song (30 s, with the moment in it) and whole.song. One break, one tune, one knob: how long a drum rings."""
from pathlib import Path

N = {n: i for i, n in enumerate("C C# D D# E F F# G G# A A# B".split())}
S = 0.25                                                      # a sixteenth, in beats
NAMES = list(N)


def up(note, k):
    m = N[note[:-1]] + 12 * int(note[-1]) + k
    return f"{NAMES[m % 12]}{m // 12}"


# The tune: sixteenth, note. The drum it is played on goes with the place: 0 block, 4 snare, 7 rim, 10 tom, 12 snare.
PLACES = (0, 4, 7, 10, 12)
TUNE = ["A4 C#5 B4 A4 F#4", "G#4 D5 C#5 B4 G#4", "A4 E5 D5 C#5 A4", "A4 F#5 E5 D#5 A4",
        "A4 G#5 F#5 E5 A4", "A4 A5 G#5 F#5 C#5", "G#4 G#5 F#5 F5 C#5", "D5 B4 G#4 F4 -"]
DRUM = {0: "block", 4: "snare", 7: "rim", 10: "tom", 12: "snare"}
LOUD = {0: 0.72, 4: 1.0, 7: 0.62, 10: 0.7, 12: 0.92}
ROOT = "F#1 F1 E1 D#1 D1 C#1 C#1 C#1".split()
OTHER = "C#2 B1 A1 A1 A1 F#1 G#1 G#1".split()                 # the bass's second note
CHORD = ["F#3 A3 C#4 F#4", "F3 G#3 B3 D4", "E3 A3 C#4 E4", "F#3 A3 C#4 D#4",
         "F#3 A3 C#4 E4", "F#3 A3 C#4 F#4", "G#3 B3 C#4 F#4", "G#3 B3 D4 F4"]
# Ghost notes: sixteenth, which note of the chord, how loud
GHOST = [[(3, 1, .35), (5, 2, .25), (6, 3, .45), (8, 0, .3), (9, 2, .5), (11, 1, .3), (14, 3, .35), (15, 2, .5)],
         [(2, 0, .3), (3, 2, .4), (6, 1, .45), (8, 3, .3), (9, 1, .5), (13, 2, .3), (14, 3, .45), (15, 1, .4)]]
ROLL = {3: [(13 + k / 2, 3 - (k % 2), .22 + .07 * k) for k in range(6)],                       # thirty-seconds into bar 5
        5: [(12 + k * 2 / 3, (0, 1, 2, 3, 2, 3)[k], .25 + .06 * k) for k in range(6)]}         # a sextuplet into bar 7


class Song:
    def __init__(self):
        self.ev = {}
        self.lanes = {}

    def note(self, track, beat, note, length, vel, to=None):
        self.ev.setdefault(track, []).append((round(beat, 4), note, max(0.05, round(length, 4)), round(min(1, vel), 3), to))

    def lane(self, knob, *points):
        """points: (beat, value) or (beat, value, shape): from the last value to this one, arriving at that beat; '=' jumps"""
        self.lanes[knob] = points

    def text(self):
        out = []
        for t in TRACKS:
            if t[0] not in self.ev:
                continue
            out.append(f"track {t[0]} {t[1]}")
            out += [f">{b} {n}:{d}{'>' + to if to else ''}@{v}" for b, n, d, v, to in sorted(self.ev[t[0]], key=lambda e: e[0])]
            out.append("")
        for k, pts in self.lanes.items():
            if "." in k and k.split(".")[0] not in self.ev and k.split(".")[0] != "singers":
                continue
            row, at = [f"{pts[0][1]}"], pts[0][0]
            for p in pts[1:]:
                shape = p[2] if len(p) > 2 else "lin"
                row.append(f">{p[0]} {p[1]}" if shape == "=" else f"{p[1]}:{round(p[0] - at, 4)}@{shape}")
                at = p[0]
            out += [f"automate {k}", " ".join(row), ""]
        return "\n".join(out)


TRACKS = [("block", "synth=skin wood=0.75 dust=0.12 tight=7ms gain=0.8 pan=-0.12"),
          ("snare", "synth=skin wood=0.1 dust=1.3 tight=8ms gain=0.95"),
          ("rim", "synth=skin wood=1 dust=0.25 tight=4ms gain=0.75 pan=0.2"),
          ("tom", "synth=skin wood=0 dust=0.15 tight=14ms gain=0.8 pan=0.1"),
          ("voice", "synth=skin open=1 wood=0 dust=0 tight=8ms gain=0.8 reverb_send=0.22"),
          ("under", "synth=skin open=1 wood=0 dust=0 tight=8ms gain=0.5 reverb_send=0.15"),
          ("ghosts", "synth=skin wood=0.4 dust=0.35 tight=5ms gain=0.6 stereo=1.5"),
          ("hats", "synth=tin gain=0.32 pan=-0.25"),
          ("low", "synth=low gain=1 dist=0.12 mono_below=140")]


def tune(song, bar, i, speed=1, tracks=DRUM, last=None, scale=1.0):
    """bar i of the tune from beat bar*4, at speed 1 or half as fast (2); each note lasts until the next"""
    notes = TUNE[i].split()
    if last:
        notes[-1] = last
    for j, (p, n) in enumerate(zip(PLACES, notes)):
        if n == "-":
            continue
        end = PLACES[j + 1] if j < 4 else 16
        t = tracks[p] if isinstance(tracks, dict) else tracks
        song.note(t, bar * 4 + p * S * speed, n, (end - p) * S * speed, LOUD[p] * scale)


def around(song, bar, i, k, hole=True, home=False):
    """ghosts, hats and low drum for one bar of chord i; k counts bars, so that two patterns take turns"""
    b = bar * 4
    ch = CHORD[i].split()
    stop = 12 if hole else 8 if home else 16
    pat = [g for g in GHOST[k % 2] if not (i in ROLL and k % 2 == i % 2 and g[0] >= 12)] + (ROLL.get(i, []) if k % 2 == i % 2 else [])
    for s, c, v in pat:
        if s < stop:
            n = "F4" if i == 6 and s >= 10 and ch[c] == "F#4" else ch[c]
            song.note("ghosts", b + s * S, n, min(4, 16 - s) * S if s == int(s) else 0.4 * S * 2, v)
    for s in range(0, stop, 2):
        song.note("hats", b + s * S, up(ch[(s // 2) % 3 + 1], 24), S * 2, .55 if s % 4 == 2 else .33)
    r, r2, o = ROOT[i], up(ROOT[i], 12), OTHER[i]
    nxt = up(ROOT[(i + 1) % 8], 12)
    if home:                                                  # the only time it comes home
        hits = [(0, r, 1, None), (4, "F1", 1, None), (8, "F#1", 1, None)]
    elif hole:
        hits = [(0, r, 1, None), (2, r, .55, None), (6, r2, .55, None), (10, "F1", 1, None)]
    elif k % 2 == 0:
        hits = [(0, r, 1, None), (2, r, .6, None), (10, r, .9, None), (11, r2, .45, None), (13, r2, .55, None), (14, o, .65, None), (15, r2, .75, nxt)]
    else:
        hits = [(0, r, 1, None), (2, r, .55, None), (6, r2, .6, None), (10, r, .9, None), (13, o, .55, None), (15, r2, .7, nxt)]
    for j, (s, n, v, to) in enumerate(hits):
        end = hits[j + 1][0] if j + 1 < len(hits) else (16 if not hole else 12)
        song.note("low", b + s * S, n, (end - s) * S, v, to)


def break_(song, bar, bars=range(8)):
    for k, i in enumerate(bars):
        tune(song, bar + k, i)
        around(song, bar + k, i, i, hole=(i == 7))


def half(song, bar, chords=range(8), drums=True, home=False, under=False):
    """the tune half as fast in the voice, two bars a chord; and the drums go on at full speed, dry, on the same harmony"""
    for c, i in enumerate(chords):
        b = bar + 2 * c
        last = "F#4" if home and i == 7 else None
        tune(song, b, i, 2, "voice", last)
        if under:
            for j, (p, n) in enumerate(zip(PLACES, (TUNE[i].split()[:-1] + [last or TUNE[i].split()[-1]]))):
                if n != "-":
                    song.note("under", b * 4 + p * S * 2, up(n, -12), ((PLACES[j + 1] if j < 4 else 16) - p) * S * 2, LOUD[p] * .8)
        if not drums:
            continue
        for h in (0, 1):
            end = i == 7 and h == 1
            if not end:
                tune(song, b + h, i, last="B4" if i == 7 else None)
            around(song, b + h, i, h, hole=end and not home, home=end and home)


SKINS = ("block", "snare", "rim", "tom")


def opening(song, *points):
    for t in SKINS:
        song.lane(f"{t}.open", *points)
        song.lane(f"{t}.reverb_send", *[(p[0], round(0.02 + 0.16 * p[1] ** 2, 3), *p[2:]) for p in points])
    song.lane("ghosts.open", *[(p[0], round(p[1] * .88, 3), *p[2:]) for p in points])
    song.lane("hats.open", *points)


def b(bar):                                                   # bars are counted from 1 here
    return (bar - 1) * 4


HEAD = Path("synths.txt").read_text()


def write(name, song, bars, limit):
    (Path(f"{name}.song")).write_text(HEAD.replace("LIMIT", str(limit)).replace("TAIL", "0.3") + "\n" + song.text())
    print(name, bars, "bars", round(bars * 4 * 60 / 166, 1), "s;", sum(len(v) for v in song.ev.values()), "notes")


# The sketch: it opens within eight bars, eight bars wide open, and the last four are dry again
s = Song()
break_(s, 0)
break_(s, 8)
break_(s, 16, range(4, 8))
opening(s, (0, 0), (b(3), 0), (b(8), .8), (b(9), 1), (b(17), 1), (b(17) + 1, 0))
s.lane("low.open", (0, 0), (b(3), 0), (b(9), 1), (b(17), 1), (b(17) + 1, 0))
s.lane("low.acid", (0, 0), (b(6), 0), (b(9), .75), (b(16), 1), (b(17), 1), (b(17) + 1, 0))
write("sketch", s, 20, -14)

# The whole piece
w = Song()
for x in (0, 8, 16, 24):
    break_(w, x)
half(w, 32, range(4), drums=False)
half(w, 40)
half(w, 56, home=True, under=True)
break_(w, 72)
break_(w, 80)
opening(w, (0, 0), (b(9), 0), (b(17), .42), (b(24), .88), (b(25), 1), (b(33), 1), (b(41), .18, "="), (b(57), .18), (b(69), .5), (b(73), .5), (b(73), 1, "="),
        (b(80), 0), (b(88), 0))
w.lane("low.open", (0, 0), (b(9), 0), (b(17), .5), (b(25), 1), (b(73), 1), (b(79), 0), (b(88), 0))
w.lane("low.acid", (0, 0), (b(17), 0), (b(25), .7), (b(33), .9), (b(41), .5, "="), (b(57), .85), (b(72), 1), (b(73), .7), (b(77), 0), (b(88), 0))
write("whole", w, 88, -14)
