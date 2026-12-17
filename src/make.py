"""Almost the Same Note: two old synths are a little out of tune with each other, and the throb between them is the beat.

Two equal notes a few hertz apart throb as often as they are hertz apart. `turn` is how far the second synth has run ahead of
the first, in turns: each time it reaches a whole number both are in step, and that is a beat. So the score of the throb is one
line, the same for every synth here, and the kicks stand exactly where it reaches 1, 2, 3 ...
"""
import math

K = 0.1515                                  # how fast the throb finds the tempo, and loses it again
A, B, C, D, E, F, G = 0, 32, 48, 80, 112, 128, 160      # beats: tune alone, the throb finds the tempo, dark, it speaks, in tune, huge, the end
IN = [C + math.log(1 - K * n) / K for n in range(6, -1, -1)]          # where the throbs fall before C (the last one is C)
OUT = [G - math.log(1 - K * n) / K for n in range(7)]                 # and after G
END = OUT[-1]
TURN = (f"times*(b < {B} ? 0.3*noise(b*0.3) : b < {C} ? (exp({K}*(b - {C})) - 1)/{K} : b < {G} ? fract(b) : "
        f"b < {END:.4f} ? (1 - exp(-{K}*(b - {G})))/{K} : 6)")

SYNTHS = f"""
synth low                     # the bass: two saws and two sines, and how far they are out of tune is the rhythm
  times = 1 0..8
  open = 420 60..6000
  grit = 2.2 0.2..14
  turn = {TURN}
  one = saw(pitch) | ladder(open, 0.2) | drive(grit)
  two = saw(pitch, tau*turn) | ladder(open, 0.2) | drive(grit)
  out = 0.5*(one + two) + 0.8*(sine(pitch) + sine(pitch, tau*turn))
  attack = 5ms
  release = 50ms

synth toy                     # the tune: a small old keyboard and its slightly wrong twin
  times = 1 0..8
  apart = 0.5 0..1
  bright = 1300 200..9000
  turn = {TURN.replace(f'b < {B} ?', f'b < {C} ?', 1).replace(f' b < {C} ? (exp({K}*(b - {C})) - 1)/{K} :', '', 1)}
  tone(push) = 0.45*saw(pitch, push) + tri(pitch, push)
  body = env(5ms, 900ms, 0.45, 200ms)
  out = tone(0) + apart*tone(tau*turn) | lowpass(bright + 2600*exp(-t/70ms), 0.15) | drive(1.2)
  final = out*body
  release = 220ms

synth warm                    # one voice of the chord
  times = 1 0..8
  open = 850 100..6000
  turn = {TURN}
  out = (saw(pitch) + saw(pitch, tau*turn)) | lowpass(open*(0.75 + 0.25*exp(-t/300ms)), 0.1)
  attack = 45ms
  release = 160ms

synth sigh                    # a high voice, nearly a person
  mouth = exp(-((f - 620hz)/210hz)^2) + 0.45*exp(-((f - 1150hz)/170hz)^2) + 0.12*exp(-((f - 2700hz)/300hz)^2)
  out = harmonics(pitch*(1 + 0.004*sine(t*4.6)*min(t/0.6, 1)), mouth/k^0.3)
  attack = 110ms
  release = 260ms

synth boom                    # the kick, on the root of the bar
  out = sine(pitch*(1 + 2.7*exp(-t/12ms) + 0.55*exp(-t/42ms)))*exp(-t/210ms) + 0.1*hiss()*exp(-t/3ms) | drive(1.9)
  release = 200ms

synth crack                   # the snare: a low skin, wires, a little air
  skin = sine(pitch*(1 + 0.7*exp(-t/9ms)))*exp(-t/95ms) + 0.5*sine(pitch*1.72)*exp(-t/50ms)
  wires = hiss() | bandpass(1900hz, 0.8)
  air = hiss(side) | highpass(4500hz)
  out = skin + 1.2*wires*exp(-t/130ms) + 0.35*air*exp(-t/75ms) | drive(1.6)
  release = 120ms

synth paper                   # hats: a sheet of paper, short or a little longer
  long = 28 5..300
  out = (hiss() | bandpass(7600hz, 0.9))*exp(-t*1000/long) + 0.4*(hiss(side) | highpass(9000hz))*exp(-t*1600/long)
  release = 60ms

synth wood                    # a hollow log, tuned: it answers the tune
  ring(at, long) = sine(pitch*at)*exp(-t/long)
  out = ring(1, 190ms) + 0.35*ring(2.01, 80ms) + 0.4*ring(4.7, 22ms) + 0.15*hiss()*exp(-t/2ms) | drive(1.4)
  release = 160ms

synth last                    # both in tune at last
  out = (saw(pitch) + tri(pitch)) | lowpass(200hz + 1100*exp(-t/900ms), 0.05)
  shut = out*exp(-t/1.7s)
  release = 300ms
"""
# `final` and `shut` are the outputs of those two: a synth has one `out`, so it is renamed below.
SYNTHS = SYNTHS.replace("  out = tone(0)", "  sound = tone(0)").replace("  final = out*body", "  out = sound*body")
SYNTHS = SYNTHS.replace("  out = (saw(pitch) + tri(pitch)) | lowpass(200hz", "  sound = (saw(pitch) + tri(pitch)) | lowpass(200hz").replace("  shut = out*exp", "  out = sound*exp")

tracks = {}


def play(track, at, note, long, vel=1.0):
    tracks.setdefault(track, []).append((at, note, long, vel))


def up(note, octaves):
    return note[:-1] + str(int(note[-1]) + octaves)


TUNE = [[("A4", 1), ("F#4", .5), ("B4", .5), ("A4", 1), ("F#4", 1)], [("A4", 1), ("F#4", .5), ("E4", .5), ("D4", 2)],
        [("A4", 1), ("F#4", .5), ("B4", .5), ("A4", 1), ("D5", 1)], [("C#5", 1), ("B4", .5), ("C#5", .5), ("A4", 2)],
        [("B4", 1), ("G4", .5), ("B4", .5), ("D5", 1), ("B4", 1)], [("A4", 1), ("F#4", .5), ("G4", .5), ("A4", 2)],
        [("G4", 1), ("F#4", .5), ("E4", .5), ("F#4", 1), ("A4", 1)], [("E4", 1.5), ("C#4", .5), ("D4", 2)]]


def tune(at, bars=range(8), track="toy", octave=0, vel=0.85, last=None):
    for j, bar in enumerate(bars):
        b = at + 4 * j
        for i, (n, d) in enumerate(TUNE[bar]):
            long = last if last and j == len(bars) - 1 and i == len(TUNE[bar]) - 1 else d * (0.96 if d < 2 else 0.9)
            play(track, b, up(n, octave), long, vel * (1 if b % 1 == 0 else 0.86))
            b += d


GROUND = [[("B1", 3), ("A1", 1)], [("G1", 3), ("F#1", 1)], [("E1", 4)], [("F#1", 4)], [("C2", 4)], [("B1", 2), ("A1", 2)], [("G1", 4)], [("F#1", 2), ("B1", 2)]]
CHORD = [[("F#3", "A3", "D4", 4)], [("F#3", "B3", "D4", 4)], [("G3", "B3", "D4", 4)], [("F#3", "A3", "C#4", 4)], [("G3", "B3", "E4", 4)], [("F#3", "B3", "D4", 4)],
         [("G3", "B3", "D4", 4)], [("F#3", "A3", "C#4", 2), ("F#3", "B3", "D4", 2)]]
ANSWER = {1: ("D4", "B3", "G3"), 3: ("C#4", "A3", "F#3"), 5: ("F#4", "D4", "B3"), 7: ("D4", "B3", "F#3")}
HIGH = [("F#5", 4), ("G5", 4), ("G5", 4), ("E5", 4), ("E5", 4), ("D5", 4), ("B4", 4), ("C#5", 2), ("D5", 2)]
S = .3                                      # a late sixteenth (0.25 would be straight)


def ground(at, turn_to=None, vel=1.0):
    """bass and chord for eight bars; turn_to: what lies under the tune's last note"""
    for j in range(8):
        g, c = list(GROUND[j]), list(CHORD[j])
        if j == 7 and turn_to:
            g[1], c[1] = (turn_to[0], 2), (*turn_to[1], 2)
        b = at + 4 * j
        for n, d in g:
            play("low", b, n, d * .985, vel); b += d
        b = at + 4 * j
        for *v, d in c:
            for t, n in zip(("warm1", "warm2", "warm3"), v): play(t, b, n, d * .96, .8)
            b += d


def root(j, beat, turn_to=None):
    if turn_to and j == 7 and beat >= 2: return turn_to
    b = 0
    for n, d in GROUND[j]:
        if beat < b + d: return n
        b += d
    return "B1"


def drums(at, size, turn_to=None):
    """size 1: heavy and bare. 2: it answers. 3: everything"""
    for j in range(8):
        b = at + 4 * j
        kicks = [0, 2.5] if j % 2 == 0 else [0, 1.5 + S, 2.5]
        if size > 1: kicks = [0, .5 + S, 2.5] if j % 4 == 2 else kicks
        if size > 2: kicks = kicks + ([3.5 + S] if j % 2 else [])
        for k in kicks: play("boom", b + k, root(j, k, turn_to), .6, 1 if k in (0, 2.5) else .75)
        for k in (1, 3): play("crack", b + k, "F#3", .4, 1)
        for k in (.5, 1.5, 2.5, 3.5): play("paper", b + k, "C5", .25, .62)
        if size > 1:
            for k in (0, 1, 2, 3): play("paper", b + k, "C5", .2, .34)
            for k in (1.5 + S, 3.5 + S): play("paper", b + k, "C5", .2, .28)
            play("crack", b + 2 + S, "F#3", .15, .16)
            if j in ANSWER:
                for k, n, v in zip((2.5, 3, 3.5), ANSWER[j], (.8, .7, .9)): play("wood", b + k, up(n, -1), .4, v)
        if size > 2: play("sheet", b + (1.5 if j % 2 else 3.5), "C5", .5, .6)
    if size > 1:                             # the last bar: hits on the throbs, three in a beat and then four
        b = at + 12
        for i in range(3): play("wood", b + 2 + i / 3, "F#2", .3, .55 + .1 * i)
        for x in (b + 3, b + 19):
            for i in (1, 2, 3): play("crack", x + i / 4, "F#3", .15, .2 + .12 * i)


# A: the tune alone, two hands at most
tune(A, last=3.2, vel=.8)
for b, n, d in ((16, "D3", 7.6), (16, "A3", 7.6), (24, "D3", 3.8), (24, "G3", 3.8), (28, "D3", 1.9), (28, "A3", 1.9)): play("warm1", b, n, d, .7)

# B: two D's drift apart
play("drone", B, "D2", C - B - .02, 1)
play("drone", B, "D3", C - B - .02, .45)
for t, v in zip(IN[3:-1], (.35, .6, .85)): play("boom", t, "D2", .6, v)

# C: dark
tune(C); ground(C); drums(C, 1)
# D: it speaks
tune(D); ground(D, ("Bb1", ("F3", "Bb3", "D4"))); drums(D, 2, "Bb1")
b = D
for n, d in HIGH: play("sigh", b, n, d * .94, .7); b += d
# E: perfectly in tune, so nothing beats
tune(E, range(4), vel=.7, last=3.5)
for n in ("D3", "A3"): play("still", E, n, 15.6, .7)
play("low", E + 12, "F#1", 3.96, .8)         # the last bar: the throb is back, alone
# F: huge
tune(F, vel=.95); tune(F, track="under", octave=-1, vel=.9); ground(F, ("G1", ("G3", "B3", "D4"))); drums(F, 3, "G1")
b = F
for n, d in HIGH: play("sigh", b, n, d * .94, .9); b += d
# G: they come together
for i, (n, low, ch) in enumerate(zip(("G4", "F#4", "E4", "F#4", "E4", "C#4", "D4"), ("G1", "F#1", "E1", "B1", "G1", "A1", None),
                                     (("G3", "B3", "D4"), ("F#3", "A3", "D4"), ("G3", "B3", "D4"), ("F#3", "B3", "D4"), ("G3", "B3", "D4"), ("E3", "A3", "C#4"), None))):
    t, d = OUT[i], (OUT[i + 1] - OUT[i]) if i < 6 else 6.
    play("boom", t, low or "D2", .6, 1 - .06 * i)
    play("toy", t, n, min(d * .97, 5.), .9)
    if low:
        play("low", t, low, d * .99, 1 - .05 * i)
        for tr, v in zip(("warm1", "warm2", "warm3"), ch): play(tr, t, v, d * .97, .8 - .06 * i)
for n, v in (("D1", 1), ("D2", .9), ("D3", .5)): play("last", END, n, 9, v)

LINE = {
    "low": "synth=low gain=0.62 duck=0.35 duck_from=boom duck_release=0.09",
    "drone": "synth=low gain=0.5 attack=1.2s",
    "toy": "synth=toy gain=0.5 wow=0.3 flutter=0.12 age=0.25 reverb_send=0.1",
    "under": "synth=toy gain=0.34 bright=900 wow=0.2 age=0.2",
    "warm1": "synth=warm times=1 gain=0.17 pan=-0.35 wow=0.2 age=0.3 reverb_send=0.08",
    "warm2": "synth=warm times=2 gain=0.15 pan=0.35 wow=0.2 age=0.3 reverb_send=0.08",
    "warm3": "synth=warm times=3 gain=0.13 pan=0 wow=0.2 age=0.3 reverb_send=0.08",
    "still": "synth=warm times=0 open=500 gain=0.17 reverb_send=0.12",
    "sigh": "synth=sigh gain=0.15 pan=0.15 wow=0.25 reverb_send=0.16",
    "boom": "synth=boom gain=1.0",
    "crack": "synth=crack gain=0.62 reverb_send=0.05",
    "paper": "synth=paper gain=0.2 pan=0.2",
    "sheet": "synth=paper long=190 gain=0.16 pan=-0.25",
    "wood": "synth=wood gain=0.42 pan=-0.2 reverb_send=0.06",
    "last": "synth=last gain=0.62",
}


def bars_of(rates, at):
    """a lane for `times`: how many throbs in each beat"""
    return " ".join(f">{at + i} {r}" for i, r in enumerate(rates))


ONE = [1, 1, 1, 1]
SPEAK = [ONE, [1, 1, 2, 2], ONE, [1, 1, 3, 4], ONE, [1, 1, 2, 2], [1, 2, 1, 2], [1, 1, 2, 4]]
HUGE = [[1, 1, 1, 2], [1, 1, 2, 2], [2, 1, 2, 1], [1, 1, 3, 4], [1, 1, 1, 2], [1, 1, 2, 2], [2, 2, 2, 2], [1, 2, 1, 1]]
times = "1 " + bars_of(sum(SPEAK, []), D) + f" >{E} 0 " + bars_of([1, 1, 2, 4], E + 12) + " " + bars_of(sum(HUGE, []), F) + f" >{G} 1"
LANES = [("low.times", times), ("toy.times", f"1 >{E} 0 >{F} 1"),
         ("low.open", f"380 >{D} 420 520:32 >{E + 12} 200 1500:4@exp >{F} 650 900:32 >{G} 700 200:15.8@exp"),
         ("drone.open", f"130 >{B} 130 1500:16@exp"), ("low.grit", f"2.2 >{F} 3.2 >{G} 2.4"),
         ("toy.bright", f"1300 >{C} 1700 >{E} 800 >{F} 2200 >{G} 1800 900:15.8")]

out = [f"# Almost the Same Note. Beats: the throb is alone from {B}, finds the tempo at {C}, speaks at {D}, is gone at {E}, back at {F}, and lets go from {G} to {END:.2f}.",
       "bpm 75", "gate 1", "tail 5", "set reverb_wet=0", SYNTHS]
for name, line in LINE.items():
    out.append(f"track {name} {line}")
    ev = sorted(tracks.get(name, []))
    for i in range(0, len(ev), 6):
        out.append("  " + " ".join(f">{t:.4f} {n}:{d:.3f}@{v:.2f}" for t, n, d, v in ev[i:i + 6]))
    out.append("")
for knob, lane in LANES:
    out += [f"automate {knob}", lane, ""]
open("almost.song", "w").write("\n".join(out) + "\n")
print("throbs in:", [round(x, 2) for x in IN], "throbs out:", [round(x, 2) for x in OUT])
print({k: len(v) for k, v in tracks.items()})
