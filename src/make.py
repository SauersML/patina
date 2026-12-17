"""Lockstep. The hum of a room full of amps is the beat. It halves, and halves again, and the blow that should be the last note stays.
This script writes lockstep.song. The room throbs exactly on the grid: `apart` and `pull` are worked out from the formula in
lockstep.patch, and the rendered amps are measured afterwards to see whether each thud is where it belongs."""
import subprocess
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import butter, sosfiltfilt

BPM = 132
BEAT = 60 / BPM
HANG, LOCK, END = 56.6, 64, 132.5                    # in beats: the last single thud is over, the wall, the cut

# --- the room. How far it is pulled, and how many thuds there are to a beat
PULL = [(0, 0.0), (32, 0.38), (48, 0.55), (56, 0.62)]
RATE = [(0, 32, 2.0), (32, 48, 1.0), (48, 60, 0.5)]
EARLY = 0.0                                          # seconds; set from the simulation below


def smooth(x, t, dt):
    y, a = np.empty_like(x), 1 - np.exp(-dt / t)
    y[0] = x[0]
    for i in range(1, len(x)):
        y[i] = y[i - 1] + a * (x[i] - y[i - 1])
    return y


def step(a, b, x):
    x = np.clip((x - a) / (b - a), 0, 1)
    return x * x * (3 - 2 * x)


def lanes(early):
    """pull and apart at every eighth of a beat, so that the outer amps meet the others `early` seconds before each point of the grid."""
    b = np.arange(0, HANG + 0.001, 0.125)
    x = np.interp(b, *zip(*PULL))
    fine = np.linspace(0, HANG + 1, 20001)
    count = np.interp(fine, [0, 32, 48, 60], [0, 64, 80, 86])
    want = 2 * np.pi * np.interp(b + early / BEAT, fine, count) - np.arccos(1 - 1.2 * x)
    want[0] = 0
    return b, x, np.clip(np.gradient(want, b * BEAT) / (2 * np.pi * (1 - 1.2 * x)), 0.3, 8)


def thuds(b, x, apart):
    """What the patch does with these lanes: when the wall is half there, on its way up."""
    dt = 0.001
    t = np.arange(0, HANG * BEAT, dt)
    x, apart = np.interp(t / BEAT, b, x), np.interp(t / BEAT, b, apart)
    slip = 1 - 1.2 * x
    hold = np.sqrt(1 - slip ** 2)
    turn = 2 * np.pi * np.cumsum(apart * slip) * dt
    far = smooth(slip * np.cos(turn) / (1 + hold * np.sin(turn)), 0.004, dt)
    one = smooth(step(0.64, 0.94, 0.6 + 0.4 * far), 0.02, dt)
    up = np.flatnonzero((one[1:] >= 0.4) & (one[:-1] < 0.4))
    return t[up] / BEAT


GRID = np.array([*range(33, 48), *range(48, 57, 2)], float)
for _ in range(6):
    hits = thuds(*lanes(EARLY))
    off = np.array([hits[np.argmin(np.abs(hits - g))] - g for g in GRID]) * BEAT
    EARLY += float(np.median(off))
B, X, APART = lanes(EARLY)
print(f"thuds {EARLY * 1000:.1f} ms early; worked out, ms off the grid:", " ".join(f"{o * 1000:.0f}" for o in off))
print(f"apart from {APART.min():.2f} to {APART.max():.2f} Hz")
pull = " ".join([f"{X[0]:.4f}"] + [f"{v:.4f}:0.125" for v in X[1:]]) + f" 0.7:0.4 >{LOCK - 0.05} 0.7 1:0.04"
apart = " ".join([f"{APART[0]:.4f}"] + [f"{v:.4f}:0.125" for v in APART[1:]]) + " 0.3:0.3 >64 2.5"

# --- the tune: up high on the guitar, two octaves down on the wall
HEAD = ["E:1.5 G:1.5 B:1", "A#:3.5 R:0.5", "E:1.5 G:1.5 A:1", "F#:3.5 R:0.5", "E:1.5 G:1.5 D:1", "C:2 B:2", "A:1.5 G:1.5 F:1", "E:3.5 R:0.5"]


def at(octave, bar):
    """One bar of the tune; its D and C are the ones above the B."""
    out = []
    for n in bar.split():
        name, long = n.split(":")
        out.append(n if name == "R" else f"{name}{octave + (name[0] in 'CD')}:{long}")
    return " ".join(out)


def grid(rows, key):
    """Bars of sixteen signs: 1 to 9 is how hard, . is nothing."""
    out = []
    for bar, row in rows:
        row = row.replace(" ", "")
        assert len(row) == 16, (bar, row)
        out += [f">{(bar - 1) * 4 + i / 4:g} {key}:0.25@{int(c) / 9:.2f}" for i, c in enumerate(row) if c != "."]
    return "\n".join(out)


def roll(bar, first, beats, n, key, lo, hi, falls):
    """n blows in so many beats, louder from lo to hi, each lower than the last by the same step."""
    return "\n".join(f">{(bar - 1) * 4 + first + j * beats / n:.4f} {key - falls * j / (n - 1):.2f}:{beats / n:.4f}@{lo + (hi - lo) * j / (n - 1):.2f}" for j in range(n))


guitar = [" | ".join(at(4, b) for b in HEAD), " | ".join(at(4, b) for b in HEAD[:6]), "A4:1.5 G4:1.5 F4:5", ">104 " + at(4, HEAD[0]), ">112 " + at(4, HEAD[2]), ">120 " + at(4, HEAD[4])]
wall = ["E1:72", " | ".join(at(1, b) for b in HEAD), ">108 " + at(1, HEAD[1]), ">116 " + at(1, HEAD[3]), ">124 " + at(1, HEAD[5]) + " | " + at(1, HEAD[6]) + " | E1:0.5"]

RIFF, TALK = "9.....8.....9...", "9..............."
kick = grid([(17, TALK), (18, "........8..7...."), (19, RIFF), (20, "9.........7....."), (21, RIFF), (22, "9.....7........."), (23, RIFF), (24, "9.....5.9.....5."),
             (25, RIFF), (26, "9..7..7........."), (28, "9.........7..7.."), (30, "9.....7...7....."), (32, "9..6....9..6...."), (33, RIFF), (34, TALK)], "E1")
snare = grid([(9, "....5.......5..."), (10, "....5.......5..2"), (11, "....6.......6..."), (12, "....6..2....6.33"), (13, "....8.......8..3"), (14, "....8..3.2..9.45"), (15, "....9..........."),
              (18, "....9.......9.35"), (19, "....9.......9..."), (20, "....9..3.4..9.6."), (21, "....9.......9..3"), (22, "....9..5..5....."), (23, "....9.......9..."), (24, "....9..3....9..3"),
              (25, "....9.......9..."), (26, "....9..........."), (27, "....7.......7..."), (28, "....9..4..4.9.6."), (29, "....7.......7..2"), (30, "....9..3.6..9..."), (31, "....7.......7.35"),
              (32, "....9.......9..4"), (33, "....9.......9...")], "A3")
snare += "\n" + "\n".join([roll(22, 3, 1, 6, 57, 0.4, 0.8, 5), roll(26, 1.5, 2.5, 20, 60, 0.35, 0.95, 17), roll(33, 3.5, 0.5, 4, 57, 0.5, 0.9, 7)])
EVEN, BUSY = "..5...5...5...5.", "2.7.2.7.2.7.2.73"
tick = grid([(2, "..............4."), (4, "............3.53")] + [(b, "..5...5...5..35.") for b in (5, 6, 7, 8)] + [(b, "..6.2.6...6.2.63") for b in (9, 10, 11, 12)]
            + [(13, BUSY), (14, BUSY), (15, "2.7.2.7........."), (18, BUSY)] + [(b, BUSY) for b in range(19, 27)] + [(27, EVEN), (28, BUSY), (29, EVEN), (30, BUSY), (31, EVEN), (32, BUSY), (33, BUSY)], "C6")

SONG = f"""# Lockstep. The hum of a room full of amps is the beat. It halves, and halves again, and the blow that should be the last note stays.
#
#   bars  1-8    somebody plays a tune into the hum, which throbs in eighths
#   bars  9-14   the room throbs in quarters, then in halves; tune and drums keep their time
#   bars 15-16   one thud; the tune lacks its last note
#   bar  17      that note is the wall
#   bars 19-26   the wall plays the tune
#   bars 27-34   guitar and wall in turn, and the last note is only a thud

bpm {BPM}
gate 1
tail 0.05
set reverb_wet=0 reverb_decay=0.8 reverb_lowcut=180
set limit=-12 limit_ceiling=-1.32

synth pickup                  # an electric guitar, clean, through a small loudspeaker
  shake = 1 + 0.0025*sine(4.6hz)*smoothstep(0.5, 1.2, t)
  tone  = harmonics(pitch*shake, sin(0.72*k)/k^0.7*exp(-t*(0.35 + 0.22*k)))
  twin  = harmonics(pitch*shake*1.0025, sin(0.72*k)/k^0.9*exp(-t*(0.5 + 0.3*k)))
  pick  = hiss()*exp(-t/3ms) | bandpass(2.6khz, 1.5)
  amp   = drive(tone + 0.6*twin + 0.35*pick, 2.5) | highpass(160hz) | lowpass(3.8khz, 0.2)
  out   = amp | lowpass(5khz)
  release = 90ms

synth cone                    # the thud of a loudspeaker
  fall = pitch*(1 + 5*exp(-t/9ms) + 1.2*exp(-t/45ms))
  out  = drive(sine(fall)*exp(-t/150ms), 3) + 0.35*(hiss()*exp(-t/5ms) | bandpass(3khz, 0.7))
  release = 60ms

synth tank                    # a kicked spring reverb
  skin  = sine(pitch*(1 + 0.9*exp(-t/9ms)))*exp(-t/60ms)
  coils = hiss(side)*exp(-t/80ms) | highpass(1.4khz) | lowpass(9khz)
  boing = sine(1.9khz*(1 - 0.5*smoothstep(0, 1, t/70ms)))*exp(-t/45ms)
  out   = drive(skin + 0.9*coils + 0.22*boing, 2.5)
  release = 60ms

synth crackle                 # the plug of a cable
  out = (hiss(side)*exp(-t/6ms) + 0.5*hiss()*exp(-t/25ms)*(rand(1) > 0.6 ? 1 : 0)) | highpass(5khz)
  release = 20ms

track amps synth=lockstep by=0 reverb_send=0.12 duck=0.35 duck_from=kick duck_release=0.06
{wall[0]}
>72 {wall[1]}
{chr(10).join(wall[2:])}
automate amps.pull
{pull}
automate amps.apart
{apart}
automate amps.gain
0.7 1:32 1.3:16 1.5:8 >57 1.5 0.8:3 >63.9 0.8 2.4:0.1

track gtr synth=pickup gain=0.8 spring_send=0.25 reverb_send=0.12
{guitar[0]}
{guitar[1]}
{guitar[2]}
{chr(10).join(guitar[3:])}

track kick synth=cone gain=1.1
{kick}

track snare synth=tank gain=0.7 spring_send=0.12
{snare}

track tick synth=crackle gain=0.25 pan=0.15
{tick}

bus mix
automate mix.gain
1 >{END - 0.03} 1 0:0.03
"""
Path("lockstep.song").write_text(SONG)
Path("lockstep.args").write_text("--no-normalize\n")

# --- is it so? The amps alone, measured where only the wall is loud
exe = str(next(p for p in Path("../app").rglob("*") if p.is_file() and p.name.lower() == "patina").resolve())
r = subprocess.run([exe, "--play", "lockstep.song", "--render", "amps.wav", "--no-normalize", "--solo", "amps"], capture_output=True, text=True)
print((r.stdout + r.stderr)[-1500:])
y, sr = sf.read("amps.wav", always_2d=True)
Path("amps.wav").unlink()
e = np.abs(sosfiltfilt(butter(2, (800, 2500), "band", fs=sr, output="sos"), y.mean(1)))
e = sosfiltfilt(butter(1, 40, fs=sr, output="sos"), e)
for what, places in (("quarters", range(33, 48)), ("halves", range(48, 57, 2)), ("the wall", [LOCK])):
    found = []
    for g in places:
        i, j = int((g - 0.3) * BEAT * sr), int((g + 0.35) * BEAT * sr)
        part = e[i:j]
        top = int(np.argmax(part))
        under = np.flatnonzero(part[:top + 1] < part[top] / 2)
        found.append(f"{((i + (under[-1] if len(under) else 0)) / sr - g * BEAT) * 1000:.0f} ({20 * np.log10(part[top] / max(part.min(), 1e-9)):.0f} dB)")
    print(f"{what}, ms off the grid:", " ".join(found))
r = subprocess.run([exe, "listen", "lockstep.song", "--all"], capture_output=True, text=True, timeout=400)
print((r.stdout + r.stderr)[-9000:])
