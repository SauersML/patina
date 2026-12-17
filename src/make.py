"""The Way Back: a children's tune that is the dark one when it is played backwards. At the end both go at once.

Every synth here has a knob `back`. At 0 a note is struck and dies away; at 1 it is the same note from its end to its start:
it comes out of nothing and stops on its own stroke.
"""
A, MIRROR, DROP, DARK, BARE, BOTH, LAST, STOP = 0, 32, 40, 64, 96, 112, 144, 152

SYNTHS = """
synth box                     # the rhyme: a small old keyboard, struck
  back = 0 0..1
  ring = 0.55 0.05..4
  bright = 1500 200..9000
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  one(x) = sine(x, 0.9*exp(-u/160ms)*sine(x*2)) + 0.22*sine(x*4)*exp(-u/60ms) + 0.35*tri(x*0.998)
  out = one(pitch)*exp(-u/ring) | lowpass(bright + 3000*exp(-u/45ms), 0.1)
  attack = 2ms
  release = 120ms

synth old                     # the dark tune: two old saws and a hollow one under them
  back = 0 0..1
  open = 1100 100..8000
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  raw = saw(pitch*1.0032) + saw(pitch*0.9968) + 0.8*square(pitch*0.5, 0.42)
  out = (raw | ladder(open*(0.55 + 1.5*exp(-u/170ms)), 0.25) | drive(1.8))*(0.55 + 0.45*exp(-u/500ms))
  attack = 6ms
  release = 90ms

synth floor                   # the bass
  back = 0 0..1
  open = 330 60..5000
  grit = 2.4 0.2..14
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  size = back > 0.5 ? exp(-u/330ms) : 0.7 + 0.3*exp(-u/250ms)
  raw = saw(pitch*1.002) + saw(pitch*0.998)
  out = (0.5*(raw | ladder(open*(0.7 + 2.4*exp(-u/110ms)), 0.2) | drive(grit)) + 1.1*sine(pitch))*size
  attack = 4ms
  release = 25ms

synth warm                    # one voice of the chord
  open = 750 100..6000
  out = saw(pitch*1.0025) + saw(pitch*0.9975) | lowpass(open*(0.8 + 0.3*exp(-t/400ms)), 0.05)
  attack = 60ms
  release = 180ms

synth boom                    # the kick, on the root
  back = 0 0..1
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  out = sine(pitch*(1 + 2.7*exp(-u/12ms) + 0.55*exp(-u/42ms)))*exp(-u/200ms) + 0.1*hiss()*exp(-u/3ms) | drive(1.9)
  release = 160ms

synth crack                   # the snare: a low skin, wires, a little air
  back = 0 0..1
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  long = back > 0.5 ? 1.7 : 1
  skin = sine(pitch*(1 + 0.7*exp(-u/9ms)))*exp(-u/95ms) + 0.5*sine(pitch*1.72)*exp(-u/50ms)
  wires = hiss() | bandpass(1900hz, 0.8)
  air = hiss(side) | highpass(4500hz)
  out = skin + 1.2*wires*exp(-u/(130ms*long)) + 0.35*air*exp(-u/(75ms*long)) | drive(1.6)
  release = 100ms

synth paper                   # hats: a sheet of paper
  back = 0 0..1
  long = 30 5..300
  left = t/max(p, 0.000001) - t
  u = back > 0.5 ? left : t
  out = (hiss() | bandpass(7400hz, 0.9))*exp(-u*1000/long) + 0.4*(hiss(side) | highpass(9000hz))*exp(-u*1600/long)
  release = 50ms

synth wood                    # a hollow log, tuned
  ring(at, long) = sine(pitch*at)*exp(-t/long)
  out = ring(1, 190ms) + 0.35*ring(2.01, 80ms) + 0.4*ring(4.7, 22ms) + 0.15*hiss()*exp(-t/2ms) | drive(1.4)
  release = 160ms
"""

RHYME = [[("D4", 1), ("E4", .5), ("F#4", .5), ("A4", 1), ("A4", 1)], [("B4", 1), ("A4", .5), ("F#4", .5), ("A4", 2)],
         [("B4", 1), ("A4", .5), ("F#4", .5), ("E4", 1), ("D4", 1)], [("E4", 1), ("F#4", .5), ("A4", .5), ("E4", 2)],
         [("A4", 1), ("B4", .5), ("D5", .5), ("B4", 1), ("A4", 1)], [("F#4", 1), ("A4", .5), ("F#4", .5), ("E4", 2)],
         [("D4", 1), ("E4", .5), ("F#4", .5), ("A4", 1), ("B4", 1)], [("A4", 1), ("F#4", .5), ("E4", .5), ("D4", 2)]]
FORWARD, b = [], 0.
for bar in RHYME:
    for n, d in bar: FORWARD.append((b, n, d)); b += d
BACKWARD = [(32 - at - d, n, d) for at, n, d in reversed(FORWARD)]           # the same tape from its end

tracks = {}


def play(track, at, note, long, vel=1.0): tracks.setdefault(track, []).append((at, note, long, vel))


def up(note, k): return note[:-1] + str(int(note[-1]) + k)


def rhyme(track, at, lo=0, hi=32, octave=0, vel=.85, ring=.35):
    """struck, forwards; each note rings a little into the next"""
    for t, n, d in FORWARD:
        if lo <= t < hi: play(track, at + t - lo, up(n, octave), min(d + ring, 2.6), vel * (1 if t % 1 == 0 else .85))


def turned(track, at, lo=0, hi=32, octave=0, vel=.9, ring=.35):
    """the same tape backwards: each note begins early and stops dead where it was struck"""
    for t, n, d in BACKWARD:
        if lo <= t < hi: play(track, at + t - lo - min(ring, t - lo + (.0 if t - lo else 0)), up(n, octave), d + min(ring, t - lo), vel)


def dark(track, at, lo=0, hi=32, octave=0, vel=.9):
    """the backwards tune as a tune of its own, struck"""
    for t, n, d in BACKWARD:
        if lo <= t < hi: play(track, at + t - lo, up(n, octave), d * .94, vel * (1 if t % 1 == 0 else .86))


GROUND = ["B1", "G1", "E1", "F#1", "C2", "B1", "G1", "F#1"]
CHORD = [("F#3", "B3", "D4"), ("F#3", "B3", "D4"), ("G3", "B3", "D4"), ("F#3", "A3", "E4"), ("G3", "B3", "E4"), ("F#3", "B3", "D4"), ("G3", "B3", "D4"), ("F#3", "A3", "E4")]
S = .3                                                  # a late sixteenth


def roots(j):
    """root of the bar, and what the second half stands on"""
    return {5: ("B1", "A1"), 7: ("F#1", "B1")}.get(j, (GROUND[j], GROUND[j]))


def ground(at, bars, vel=1., chord=True, after=None):
    """struck on 1 and with the kick on 3-and; on 4 the next bar's root swells backwards into its own stroke"""
    for i, j in enumerate(bars):
        b, (r, r2) = at + 4 * i, roots(j); nxt = roots(bars[i + 1])[0] if i + 1 < len(bars) else after
        if r == r2: play("floor", b, r, 2.42, vel)
        else: play("floor", b, r, 1.96, vel); play("floor", b + 2, r2, .46, .85 * vel)
        play("floor", b + 2.5, r2, .47 if nxt else 1.4, .9 * vel)
        if nxt: play("floor_back", b + 3, nxt, 1., vel)
        if chord:
            c, c2 = CHORD[j], CHORD[0] if j == 7 else CHORD[j]
            for t, n, m in zip(("warm1", "warm2", "warm3"), c, c2):
                if n == m: play(t, b, n, 3.9, .8)
                else: play(t, b, n, 1.94, .8); play(t, b + 2, m, 1.94, .8)


def drums(at, bars, size):
    for i, j in enumerate(bars):
        b = at + 4 * i
        kicks = [0, 2.5] if i % 2 == 0 else [0, 1.5 + S, 2.5]
        if size > 2 and i % 4 == 3: kicks += [3.5 + S]
        for k in kicks: play("boom", b + k, roots(j)[k >= 2], .6, 1 if k in (0, 2.5) else .75)
        for k in (1, 3): play("crack", b + k, "F#3", .4, 1)
        play("crack_back", b + 3 - .62, "F#3", .62, .8)                         # breathes in, lands on the second snare
        if size > 2: play("crack_back", b + 1 - .45, "F#3", .45, .6)
        for k in (.5, 1.5, 2.5, 3.5): play("paper", b + k, "C5", .25, .6 if k != 2.5 else .45)
        if size > 1:
            for k in (.5 + S - .0, 3.5 + S): play("paper", b + k, "C5", .2, .28)
            play("sheet_back", b + (3.5 if i % 2 else 1.5) - .5, "C5", .5, .55)
            play("crack", b + 2 + S, "F#3", .15, .15)
        if size > 1:                                                           # where the dark tune holds, the log says what the rhyme says there
            for t, n, d in FORWARD:
                if 4 * j <= t < 4 * j + 2 and j % 2 == 0: play("wood", b + t - 4 * j, up(n, -1), .4, .8 if t % 1 == 0 else .6)


# the rhyme alone; from its second half on a fifth under it
rhyme("box", A, vel=.8)
for b, n, d in ((16, "D3", 7.7), (16, "A3", 7.7), (24, "D3", 7.4), (24, "A3", 5.6)): play("warm1", b, n, d, .6)
# its last note dies away and comes back; everything runs backwards
turned("box_back", MIRROR)
# the beat falls in under it
play("boom_back", DROP - 1, "E1", 1, 1); play("floor_back", DROP - 2, "E1", 2, 1); play("crack_back", DROP - 1, "F#3", 1, .8)
ground(DROP, [2, 3, 4, 5, 6, 7], .95, after="B1"); drums(DROP, [2, 3, 4, 5, 6, 7], 1)
# the dark tune, struck
dark("old", DARK); ground(DARK, list(range(8)), after="B1"); drums(DARK, list(range(8)), 2)
# the rhyme again, note for note, over one long low B
rhyme("box", BARE, 0, 16, vel=.75)
play("deep", BARE, "B1", 15., .9)
play("floor_back", BOTH - 2, "B1", 2, 1); play("boom_back", BOTH - 1, "B1", 1, 1); play("crack_back", BOTH - 1, "F#3", 1, .9)
# both at once
dark("old", BOTH, vel=1); dark("under", BOTH, octave=-1); rhyme("top", BOTH, octave=1, vel=.95, ring=.2)
ground(BOTH, list(range(8)), 1.); drums(BOTH, list(range(8)), 3)
# the last two bars backwards, and the first note of all, turned round
turned("box_back", LAST, 24, 32, vel=1)
play("floor_back", STOP - 4, "B1", 4, 1)

LINE = {
    "box": "synth=box gain=0.5 wow=0.3 flutter=0.1 age=0.2 reverb_send=0.1",
    "box_back": "synth=box back=1 attack=0.04 release=0.005 gain=0.55 wow=0.3 flutter=0.1 age=0.2 reverb_send=0.06",
    "top": "synth=box ring=0.4 gain=0.36 pan=0.2 wow=0.2 age=0.1 reverb_send=0.08",
    "old": "synth=old gain=0.4 wow=0.3 flutter=0.08 age=0.2 reverb_send=0.07",
    "under": "synth=old open=700 gain=0.3 wow=0.2 age=0.2",
    "warm1": "synth=warm gain=0.15 pan=-0.4 wow=0.3 age=0.3 reverb_send=0.08",
    "warm2": "synth=warm gain=0.14 pan=0.4 wow=0.3 age=0.3 reverb_send=0.08",
    "warm3": "synth=warm gain=0.12 wow=0.3 age=0.3 reverb_send=0.08",
    "floor": "synth=floor gain=0.62 duck=0.3 duck_from=boom duck_release=0.09",
    "floor_back": "synth=floor back=1 attack=0.06 release=0.004 gain=0.6",
    "deep": "synth=floor open=120 grit=1 attack=0.9 release=0.3 gain=0.4",
    "boom": "synth=boom gain=1.0",
    "boom_back": "synth=boom back=1 attack=0.06 release=0.004 gain=0.6",
    "crack": "synth=crack gain=0.62 reverb_send=0.05",
    "crack_back": "synth=crack back=1 attack=0.03 release=0.004 gain=0.4",
    "paper": "synth=paper gain=0.2 pan=0.2",
    "sheet_back": "synth=paper back=1 long=150 attack=0.02 release=0.004 gain=0.16 pan=-0.3",
    "wood": "synth=wood gain=0.4 pan=-0.2 reverb_send=0.05",
}
LANES = [("old.open", f"1000 >{DARK} 900 1500:32 >{BOTH} 1500 2300:32"), ("floor.open", f"300 >{DARK} 330 >{BOTH} 420 650:32"),
         ("floor.grit", f"2.2 >{BOTH} 3.4")]

out = [f"# The Way Back. Beats: the rhyme {A}, it turns round at {MIRROR}, the beat {DROP}, the dark tune {DARK}, bare {BARE}, both {BOTH}, back {LAST}, stop {STOP}.",
       "bpm 75", "gate 1", "tail 1.5", "set reverb_wet=0", SYNTHS]
for name, line in LINE.items():
    out.append(f"track {name} {line}"); ev = sorted(tracks.get(name, []))
    for i in range(0, len(ev), 6): out.append("  " + " ".join(f">{t:.4f} {n}:{d:.3f}@{v:.2f}" for t, n, d, v in ev[i:i + 6]))
    out.append("")
for knob, lane in LANES: out += [f"automate {knob}", lane, ""]
open("way-back.song", "w").write("\n".join(out) + "\n")
print("backwards:", " ".join(f"{t:g}:{n}:{d:g}" for t, n, d in BACKWARD)); print({k: len(v) for k, v in tracks.items()})
semis = {"C": 0, "C#": 1, "D": 2, "E": 4, "F#": 6, "G": 7, "A": 9, "B": 11}
clash = [(t, n, m) for t, n, d in FORWARD for u, m, e in BACKWARD if u < t + d and t < u + e and (semis[n[:-1]] - semis[m[:-1]]) % 12 in (1, 11)]
print("half steps between the two tunes:", clash or "none")
