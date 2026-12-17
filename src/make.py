"""Slack. A piano's strings go slack: every struck note falls, each time faster, until it is a drum.
Every sound here is one of Patina's felt piano notes, struck at its own pitch and then let down. This script renders the piano
where it stays in tune, renders single notes and plays them with a falling speed, writes one file per part, and the songs that
mix them: the whole piece and bars 9 to 28.
The bar numbers up to `song` count eight bars that are left out in the end: from 17 on, take off 8."""
import subprocess
from pathlib import Path

import numpy as np
import pyloudnorm
import soundfile as sf
from scipy.signal import butter, resample_poly, sosfilt, sosfiltfilt

BPM, END = 160, 64                             # the last bar with drums; the last note is struck on the one after it
BEAT = 60 / BPM
BAR = 4 * BEAT
HOLES = (30, 38, 54)                           # bars with one long blow and the climbing tune, nothing else
rng = np.random.default_rng(8)
STEP = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def key(name):
    return STEP[name[0]] + (-1 if "b" in name[1:] else 0) + 12 * (int(name[-1]) + 1)


# one bar each: (beat, note)
TUNE = [[(0, "F5"), (2, "E5"), (3, "D5")], [(0, "E5"), (2, "C5")], [(0, "D5"), (2, "C5"), (3, "Bb4")], [(0, "C5"), (2, "A4")],
        [(0, "Bb4"), (2, "A4"), (3, "G4")], [(0, "A4"), (2, "C5"), (3, "F5")], [(0, "G5"), (2, "F5"), (3, "E5")], [(0, "D5")]]
TUNE = [[(b, key(n)) for b, n in bar] for bar in TUNE]
LEFT = [key(n) for n in "D3 C3 Bb2 A2 G2 F2 E2 D2".split()]
SUB = [key(n) for n in "D1 C2 Bb1 A1 G1 F1 E1 D1".split()]
CLIMB = [key(n) for n in "D1 E1 F1 A1 Bb1 C2 C2 D2".split()]            # the same chords from below, while the strings are wound up
INNER = [key(n) for n in "A3 G3 Bb3 A3 Bb3 A3 G3 A3".split()]
CHORD = [[key(n) for n in c.split()] for c in "D3 A3 F4|C3 G3 E4|Bb2 F3 D4|A2 E3 C4|G2 D3 Bb3|F2 C3 A3|G2 E3 C4|D3 A3 F4".split("|")]
D4 = key("D4")
STAY = CHORD[:3] + [[key(n) for n in "A2 E3 A3".split()]]                # under the strings that sink too far

exe = str(next(p for p in Path("../app").rglob("*") if p.is_file() and p.name.lower() == "patina").resolve())
Path("tmp").mkdir(exist_ok=True)


def patina(name, text):
    Path(f"tmp/{name}.song").write_text(text)
    r = subprocess.run([exe, "--play", f"tmp/{name}.song", "--render", f"tmp/{name}.wav", "--no-normalize"], capture_output=True, text=True)
    said = (r.stdout + r.stderr).strip()
    print(f"[{name}]", said[-600:])
    x, sr = sf.read(f"tmp/{name}.wav", always_2d=True)
    return (np.repeat(x, 2, 1) if x.shape[1] == 1 else x), sr


# --- single notes. Quiet ones on felt with long strings; for the hard ones the felt is off and the lid is open
soft = sorted({n for b in TUNE for _, n in b} | set(LEFT) | {n for c in STAY for n in c} | {D4, D4 + 12})
hard = sorted({n + 12 for b in TUNE for _, n in b} | {n for b in TUNE for _, n in b} | {D4, D4 + 12, key("A3"), key("F4"), 96, 99, 103, 108} | {n + 12 for c in CHORD for n in c})
SLOT = 6.0
notes = lambda ns, v: "R:1 " + " ".join(f"{n}:5@{v} R:1" for n in ns)
a, SR = patina("soft", f"bpm 60\ntail 1\ntrack p piano=felt pno_noise=1.4 pno_mic=0.15 pno_decay=3 gain=0.6\n{notes(soft, 0.42)}\nset reverb_wet=0\n")
b, _ = patina("hard", f"bpm 60\ntail 1\ntrack p piano pno_noise=2.5 pno_mic=0 pno_tone=1 pno_lid=1 pno_decay=1.3 gain=0.4\n{notes(hard, 0.95)}\nset reverb_wet=0\n")
NOTE = {}
for raw, ns, loud in ((a, soft, False), (b, hard, True)):
    for i, n in enumerate(ns):
        x = raw[int((1 + i * SLOT - 0.03) * SR): int((1 + i * SLOT + 5.2) * SR)]
        e = np.abs(x).max(1)
        x = x[max(0, int(np.argmax(e > 0.03 * e.max())) - int(0.001 * SR)):] / e.max()
        x[:32] *= np.linspace(0, 1, 32)[:, None]
        NOTE[n, loud] = resample_poly(x, 4, 1, axis=0)
NOTE["deep", True] = sosfiltfilt(butter(4, 400, fs=4 * SR, output="sos"), NOTE[D4, True], axis=0)      # D4 without its overtones


def fall(n, loud, semis):
    """The note n, played with a speed of `semis` semitones against its own, sample by sample."""
    x = NOTE[n, loud]
    at = np.cumsum(2.0 ** (semis / 12)) * 4
    at -= at[0]
    i = at.astype(int)
    ok = i < len(x) - 3
    f = (at - i)[ok, None]
    i = np.maximum(i[ok] + 1, 1)
    a, b, c, d = x[i - 1], x[i], x[i + 1], x[np.minimum(i + 2, len(x) - 1)]
    y = b + 0.5 * f * (c - a + f * (2 * a - 5 * b + 4 * c - d + f * (3 * (b - c) + d - a)))
    return np.concatenate([y, np.zeros((len(semis) - len(y), 2))])


def secs(t):
    return np.arange(int(round(t * SR))) / SR


def close(y, t=0.012):
    n = min(len(y), int(t * SR))
    y[-n:] *= (0.5 + 0.5 * np.cos(np.linspace(0, np.pi, n)))[:, None]
    return y


def band(x, kind, f):
    return sosfilt(butter(2, f, kind, fs=SR, output="sos"), x, axis=0)


def sing(y, much, most=26):
    """A string that rings longer: gives back `much` of what it has lost, at most `most` dB."""
    w = int(0.09 * SR)
    e = np.sqrt(np.convolve((y ** 2).mean(1), np.ones(w) / w, "same")) + 1e-6
    e = np.maximum.accumulate(e[::-1])[::-1]                         # never louder again
    return y * np.minimum((e / e.max()) ** -much, 10 ** (most / 20))[:, None]


LONG = int(((END + 7) * BAR) * SR)
PART = {}


def put(part, bar, beat, y, g=1.0, pan=0.0):
    p = PART.setdefault(part, np.zeros((LONG + 4 * SR, 2)))
    i = int(round(((bar - 1) * 4 + beat) * BEAT * SR))
    p[i:i + len(y)] += y * g * np.array([min(1, 1 - pan), min(1, 1 + pan)])


def smooth(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


def sung(b, beats, glide=0.32):
    """The tune's pitch in bar b (0 to 7) at these beats: it stands, and sinks or rises into the next note just before the beat."""
    out = np.full(len(beats), float(TUNE[b][0][1]))
    for (_, m), (q, n) in zip(TUNE[b], TUNE[b][1:]):
        out += (n - m) * smooth((beats - q + glide) / glide)
    return out


# --- the piano that stays in tune: 1 to 8 whole, 9 to 20 only the held D and its neighbour, 41 to 44, and over the drums from 59
EARLY = {(4, 2): (0.5, 1.3), (8, 0): (1.4, 3.5)}      # two notes that give way already: after how many beats, by how many semitones
hands = {"right": [], "left": [], "held": []}
for bar in [*range(1, 21), *range(41, 45), *range(57, END + 1)]:
    b = (bar - 1) % 8 if bar < 41 else (bar - 41 + 4) % 8 if bar < 49 else (bar - 49) % 8
    big, at = bar >= 57, (bar - 1) * 4
    late = 2 if bar >= 57 else 0                                     # from 57 on it answers the machine: the same tune two bars later and an octave higher
    if (bar <= 8 or bar >= 41) and b >= late:
        for (q, n), e in zip(TUNE[b - late], [q for q, _ in TUNE[b - late]][1:] + [4]):
            if (bar, q) in EARLY:
                continue
            v = (0.9 if big else 0.46) + (0.06 if q == 0 else -0.03) + rng.uniform(-0.02, 0.02) + (0.05 if b in (5, 6) else 0)
            hands["right"].append(f">{at + q} " + (f"[{n + 12} {n + 24}]:{e - q}@{min(v, 1):.2f}" if big else f"{n}:{e - q}@{v:.2f}"))
    if bar <= 8 or 41 <= bar <= 44:
        hands["left"].append(f">{at} {LEFT[b]}:4@{0.4 + rng.uniform(-0.03, 0.03):.2f}")
    if bar <= 20:
        for e in range(8):
            v = (0.25 if e % 2 == 0 else 0.19) + (0.03 if e == 0 else 0) + rng.uniform(-0.02, 0.02)
            hands["held"].append(f">{at + e / 2} {D4 if e % 2 == 0 else INNER[b]}:0.5@{v:.2f}")
score = "\n".join(" ".join(h) for h in hands.values())
x, _ = patina("piano", f"bpm {BPM}\ntail 6\ntrack p piano=felt pno_noise=1.2 pno_mic=0.3 pno_decay=1.6 gain=0.6\n{score}\nautomate p.pno_pedal\n0 (0 R:0.3 1 R:3.7)x{END}\nset reverb_wet=0\n")
PART["piano"] = np.zeros((LONG + 4 * SR, 2))
PART["piano"][:min(len(x), len(PART["piano"]))] = x[:len(PART["piano"])]
meter = pyloudnorm.Meter(SR)


def level(x, lufs, lo, hi):
    """Bars lo to hi (from 0) of this part at this loudness, with a short fade at their end."""
    i, j = int(lo * BAR * SR), int(hi * BAR * SR)
    g = 10 ** ((lufs - meter.integrated_loudness(x[i:j])) / 20)
    x[i:j] *= g
    x[j - 1200:j] *= np.linspace(1, 0, 1200)[:, None]
    return g


for lo, hi, lufs in ((0, 8, -22), (8, 20, -29), (40, 44, -25), (56, END, -17.5)):
    level(PART["piano"], lufs, lo, hi)
PART["piano"][int(20 * BAR * SR):int(40 * BAR * SR)] = 0
PART["piano"][int(44 * BAR * SR):int(48 * BAR * SR)] = 0
PART["piano"][int(END * BAR * SR):] = 0

for (bar, q), (after, deep) in EARLY.items():
    n, t = dict(TUNE[bar - 1])[q], secs((4 - q) * BEAT)
    put("sag", bar, q, close(sing(fall(n, False, -deep * np.clip((t / BEAT - after) / (4 - q - after), 0, 1) ** 1.5), 0.55), 0.05), 0.5, 0.08)
# --- 17 to 20: one blow a bar. The tune's string sinks, further every time, and the others stay; the last one is the D of the sixteen blows
t = secs(BAR)
q = t / BEAT
for b, (after, deep) in enumerate(((2.6, 4), (2.1, 9), (1.5, 17), (0.9, 31))):
    far = deep * np.clip((q - after) / (4 - after), 0, 1) ** 2
    n, line = (D4, 0) if b == 3 else (TUNE[b][0][1], sung(b, q) - TUNE[b][0][1])
    put("sag", 17 + b, 0, close(sing(fall(n, False, line - far), 0.55), 0.05), 0.9, 0.08)
    for n, side in zip(STAY[b], (0, -0.3, 0.3)):
        put("stay", 17 + b, 0, close(fall(n, False, 0 * t), 0.05), 1.0, side)

# --- the one key that never sank. Sixteen blows on the beat; only the fall gets shorter
FASTEST, SLOWEST, DOWN, DEEP = 0.0135, 1.3, 36, 1.5


def tau(w):
    """How long a string takes to fall, from a sigh (0) to a kick (1)."""
    return SLOWEST * (FASTEST / SLOWEST) ** w ** 0.9


def blow(s, w, long):
    t = np.arange(len(s)) / SR
    y = (1 - w) * fall(D4, False, s) + w * fall(D4, True, s)
    g = 1 + 5 * w ** 1.5
    return close(np.tanh(g * y * 0.9) / np.tanh(g * 0.9) * np.exp(-t / long)[:, None], 0.01)


def bite(y, much):
    """The edge a blow gets when it is driven hard, above 250 Hz: 9 dB under the blow itself at most."""
    m = band(band(np.tanh(8 * y), "high", 250), "low", 2500)
    return m * much * 10 ** (-9 / 20) * np.sqrt((y ** 2).mean() / (m ** 2).mean())


t = secs(BEAT)
for i in range(16):
    w = i / 15
    y, g = blow(-DOWN * (1 - np.exp(-t / tau(w))), w, 1.2 - 0.75 * w), 0.3 + 0.7 * w ** 1.2
    put("one", 21 + i // 4, i % 4, y, g)
    put("bite", 21 + i // 4, i % 4, bite(y, w ** 0.7), g)
# --- 45 to 48: the same string wound up again: it still falls fast, but lands higher each time
for i, n in enumerate([26, 26, 29, 33, 38, 41, 45, 48, 50, 53, 57, 60, 62, 64, 65, 67]):
    y, g = blow((n - D4) * (1 - np.exp(-t / 0.02)), 1.0, 0.6), 0.35 + 0.5 * (i / 15) ** 1.5
    put("one", 45 + i // 4, i % 4, y, g)
    put("bite", 45 + i // 4, i % 4, bite(y, max(0, 1 - i / 8)), g)


# --- the machine
def bottom(down, v):
    """The one key, driven, with more of the lowest tone it has."""
    y, deep = np.tanh(4.6 * fall(D4, True, down) * v) / np.tanh(4.6), fall("deep", True, down)
    return 0.85 * y + DEEP * max(0, (y * deep).sum() / (deep ** 2).sum()) * deep


def kick(root, beats, v, to=None, slide=0.6):
    """The same blow as the last of the sixteen, landing on the bass note; it may sink on into the next one."""
    t = secs(max(beats - 0.2, 0.15) * BEAT)                         # a little air before the next one
    land = np.full(len(t), float(root))
    if to is not None:
        land += (to - root) * smooth((t / BEAT - beats + slide) / (slide - 0.1))
    down = (land - D4) * (1 - np.exp(-t / FASTEST))
    knock = band(fall(D4 + 12, True, -5 * (1 - np.exp(-t / 0.004))), "high", 1500) * np.exp(-t / 0.007)[:, None]
    y = bottom(down, v) + 0.9 * v * knock
    y = y.mean(1, keepdims=True).repeat(2, 1)
    return close(y * (0.24 + 0.76 * np.exp(-t / 0.22))[:, None] * np.exp(-t / 1.1)[:, None], 0.03)


def snare(v, long=0.09, down=-9, tau=0.018):
    """Three middle strings let down by a sixth, so loose that they rattle on the wood."""
    t = secs(0.05 + 3.4 * long)
    body = sum(fall(n, True, down * (1 - np.exp(-t / tau))) for n in (key("A3"), D4, key("F4"))) / 2.2
    near = np.abs(band(body, "low", 700))
    near = near / (near.max() + 1e-9)
    hiss = band(band(rng.standard_normal((len(t), 2)), "high", 1500), "low", 12000)
    rattle = hiss * (0.25 + 0.75 * near ** 0.7) * (np.exp(-t / long) + 1.5 * np.exp(-t / 0.005))[:, None]
    y = 0.9 * body * np.exp(-t / 0.075)[:, None] + 0.62 * rattle
    return close(np.tanh(2.8 * v ** 0.5 * y) / np.tanh(2.8) * v, 0.02)


def tick(v, long=0.014):
    """The shortest strings, which have no dampers: struck and gone, never twice at the same pitch."""
    t = secs(0.02 + 5 * long)
    up = rng.uniform(7, 15)
    y = sum(fall(n, True, up - 4 * (1 - np.exp(-t / 0.01)) + rng.uniform(-1, 1)) * g for n, g in ((99, 0.5), (103, 0.6), (108, 0.7)))
    y = band(y + 0.30 * rng.standard_normal(y.shape), "high", 6000)
    return close(y * np.exp(-t / long)[:, None] * v, 0.004)


def strike(p, t, much):
    """A string of the tune at the pitch p, and its hammer."""
    n = min((k for k, h in NOTE if h and k != "deep"), key=lambda k: abs(k - p[0]))
    y = sing(fall(n, True, p - n), much)
    return np.tanh(1.5 * y) / np.tanh(1.5) + 0.5 * band(fall(n, True, -7 * (1 - np.exp(-t / 0.004))), "high", 1800) * np.exp(-t / 0.012)[:, None]


# kicks and snares, a bar each, a sixteenth to a sign, 9 is full. The snare is on 2 and 4 in every bar with a beat
A = """9.....6...8..... ....9.......9...
9..6......8..... ....9.......9..3
9.....6...8...5. ....9..2....9...
9..6......8..... ....9.......9..6
9.....6...8..... ....9..2....9...
9..6......8..... ....9.......9..3
9..6..7...8..... ....9..2....9..3
9..8..8...8...9. ....9.......9..."""
B = """9.....7...6...5. ....9..2....9...
9..6..7...8...5. ....9..2....9..3
9.....7..58..... ....9..22...9..2
9..7......8..... ....9..3....9..4
9..6..7...8...5. ....9..22...9..3
9..6..7..7.6.... ....9..2....9.3.
9..6..7..58...6. ....9..3..2.9.3.
9..8..8...8...9. ....9..3....9..."""
C = """9..6..7..68...6. ....9..22..29..3
9..7..6...8..6.. ....9..3.2.29.3.
9..6..8..68...7. ....9.22...29..4
9..7..7......... ....9..3....9...
9..6..7..68...6. ....9..23..29..3
9..7..6..68..6.. ....9..3.2.29.43
9..7..8..78..67. ....9.33.2.29.34
9..8..8...8...9. ....9..3....9..."""
D = """9............... ....9.......9...
9............... ....9.......9..2
9............... ....9.......9...
9............... ....9.......9.3.
9............... ....9..2....9..2
9............... ................
9..6..7..58...6. ....9..3..2.9.3.
9..8..8...8...9. ....9..3....9..."""
DRUMS = {25: A, 33: B, 49: D, 57: C}
DOWN5, UP5 = ([key(n) for n in s.split()] for s in ("D5 C5 A4 F4 E4", "D4 F4 A4 C5 E5"))
RUNS = {32: DOWN5, 40: DOWN5, 56: UP5, 64: DOWN5}               # a bar that leads on in steps: tune and bass together, a note to each kick
# rolls at the end of a phrase: bar, first sixteenth, sixteenths, blows
ROLLS = [(28, 12, 4, 6), (32, 10, 6, 12), (36, 12, 4, 8), (40, 8, 8, 24), (56, 8, 8, 16), (60, 8, 8, 24), (64, 8, 8, 32)]
DUCK = np.ones(LONG + 4 * SR)


def dip(bar, step, deep, back):
    i = int(round(((bar - 1) * 4 + step / 4) * BEAT * SR))
    t = np.arange(min(len(DUCK) - i, int(back * 6 * SR))) / SR
    DUCK[i:i + len(t)] = np.minimum(DUCK[i:i + len(t)], 1 - deep * np.exp(-t / back) * np.minimum(1, t / 0.002 + 0.3))


for start, text in DRUMS.items():
    for b, line in enumerate(text.split("\n")):
        bar, c = start + b, b % 4
        ks, ss = ([(i, int(q) / 9) for i, q in enumerate(row) if q != "."] for row in line.split())
        roll = [r for r in ROLLS if r[0] == bar]
        cut, hole, run = roll[0][1] if roll else 16, bar in HOLES, RUNS.get(bar)
        ground, wide = CLIMB if start == 49 else SUB, 49 <= bar <= 53      # wide: one string is tune and bass, the drums stay plain
        ks, ss = [k for k in ks if run or k[0] < cut], [s for s in ss if s[0] < cut or s[1] == 1]      # the snare on 4 stays inside a roll
        if hole:
            ks, ss = [(0, 1.0)], []
        for j, (s, v) in enumerate(ks):
            end, last = (ks[j + 1][0], False) if j + 1 < len(ks) else (16, True)
            nxt, root = ground[(b + 1) % 8], run[j] - (24 if run[0] < run[-1] else 36) if run else ground[b]
            if bar in (33, 34):                                     # the sixteen blows backwards, on a string beside the kick: the last one is a piano note again
                w, t = max(0, 1 - (bar - 33 + s / 16) / 2 / (30 / 32)), secs((end - s) / 4 * BEAT)
                y = fall(D4, True, -24 * w * (1 - np.exp(-t / tau(w))))
                y = y + (1.5 if bar == 33 else 0.7) * band(y, "high", 900)
                put("back", bar, s / 4, close(np.tanh((1.5 + 2 * w) * y) / np.tanh(1.5 + 2 * w), 0.01))
            if bar == 34 and s >= 10:                               # the last two blows are the string alone
                continue
            if wide or bar == 34:                                   # short: the bass is on a string of its own, or makes room for one
                put("kick", bar, s / 4, kick(root, min(0.6, (end - s) / 4), v))
            else:
                put("kick", bar, s / 4, kick(root, (end - s) / 4, v, nxt if last and end - s >= 4 and (nxt < ground[b] or start == 49) else None, 2.5 if hole else 0.8), 0.65 if hole else 1.0)
            dip(bar, s, (0.25 if run else 0.6) * v, 0.07)
        for s, v in ss:
            put("snare", bar, s / 4, snare(v, 0.09 if v > 0.5 else 0.05), 1.0, 0.0 if v > 0.8 else (0.25 if s % 2 else -0.25))
            if v > 0.5:
                dip(bar, s, 0.45 * v, 0.05)
        for _, s, long, n in roll:
            for j in range(n):
                if any(abs(s + j * long / n - q) < 0.3 for q, v in ss if v == 1):
                    continue
                w = j / (n - 1)
                put("snare", bar, s / 4 + j * long / 4 / n, snare(0.3 + 0.6 * w, 0.028 + 0.02 * w, -4 - 5 * w), 0.9, 0.35 * np.sin(j * 1.9) * (1 - w))
        busy = start >= 33
        for s in range(2, 16, 4) if wide else range(0 if hole else 16):
            ring = s % 8 == 6 or start == 57 and s % 4 == 2          # in the last part they ring on every offbeat
            v = (1.6 if start == 57 and ring else 0.8 if s % 4 == 2 else 0.42 if s % 2 == 0 else 0.22 if busy else 0.14) * rng.uniform(0.85, 1.1)
            if (s, c) in ((7, 1), (15, 2), (11, 3)):
                for j in range(3):                                  # three in the time of one
                    put("tick", bar, s / 4 + j / 12, tick(0.5 - 0.1 * j), 1, 0.3 - 0.3 * j)
            elif s not in (0, 8):
                put("tick", bar, s / 4, np.tanh(tick(v, (0.055 if start == 57 else 0.035) if ring else 0.012)), 1, 0.35 * (-1) ** (s // 2))
        for (s, _), (e, _), n in zip(ks, ks[1:] + [(16, 0)], run or []):
            t = secs((e - s) / 4 * BEAT)
            for up, g in ((0, 1.0), (12, 0.5)):
                put("tune", bar, s / 4, close(strike(n + up + 0 * t, t, 0.6) * (0.4 + 0.6 * np.exp(-t / 0.2))[:, None], 0.006), g)
        # the tune, each note struck once: it stands and slides into the next one
        for (q, _), e in [] if run else [(TUNE[b][0], 4)] if hole else zip(TUNE[b], [q for q, _ in TUNE[b]][1:] + [4]):
            t = secs((e - q) * BEAT)
            if wide or bar == 55:                                   # or it sings, then drops onto the bass: sooner and faster every time, until it is a drum
                n, x = dict(TUNE[b])[q], ((bar - 49) * 4 + q) / 28
                gone = np.maximum(0, t - 0.45 * (1 - x) * (e - q) * BEAT)
                y = sing(fall(n, True, (ground[b] - n) * (1 - np.exp(-(gone / (0.09 - 0.07 * x)) ** 1.6))), 0.7)
                g = 2 + 2.6 * x
                put("both", bar, q, close(np.tanh(g * y) / np.tanh(g), 0.02))
                continue
            y = strike(sung(b, q + t / BEAT, 0.9 if hole else 0.18), t, 0.75 if hole else 0.6)
            put("tune", bar, q, close(y * ((0.75 + 0.25 * np.exp(-t / 0.22)) if hole else (0.55 + 0.45 * np.exp(-t / 0.3)))[:, None], 0.006))
        if (33 <= bar <= 40 or bar >= 57) and not hole:              # all the strings at once, and all of them sink into the next bar
            t = secs(BAR)
            for j, (n, m) in enumerate(zip(CHORD[b], CHORD[(b + 1) % 8])):
                s = -12 * (1 - np.exp(-t / 0.03)) + np.clip(m - n, -4, 4) * smooth((t / BEAT - 3.4) / 0.6) * (not run)
                for side, c_ in ((-1, 0.07), (1, -0.07)):
                    y = sing(fall(n + 12, True, s + c_), 0.7)
                    put("bed", bar, 0, close(np.tanh(2.2 * y), 0.03), (0.8, 1, 1)[j], side * 0.85)

for p, much in (("tune", 1), ("bed", 1), ("piano", 0.6)):
    PART[p] *= 1 - much * (1 - DUCK[:, None])
PART["tune"] = band(PART["tune"], "high", 120)
PART["back"] = band(band(PART["back"], "high", 150), "high", 150)
PART["bed"] = band(band(PART["bed"], "high", 420), "low", 9000)

# --- the last note: two strings of one key. One is let go, down through the whole keyboard, the other one holds the D until the damper falls
t = secs(3 * BAR)
y = sing(fall(D4 + 12, False, -60 * np.clip(t / 3.4, 0, 1) ** 1.8), 0.85, 40)
w = np.clip(t / 2.6, 0, 1)[:, None]
y = (1 - w) * y / np.abs(y).max() + w * np.tanh(3 * y / np.abs(y).max())
put("last", END + 1, 0, close(y * np.exp(-np.maximum(0, t - 2.6) / 0.35)[:, None], 0.4))
put("hold", END + 1, 0, close(sing(fall(D4 + 12, False, 0 * t) + 0.6 * fall(D4, False, 0 * t), 0.5), 0.15))

# --- how loud each part is while it plays, in LUFS, and out
LOUD = {"sag": -21, "stay": -22, "kick": -12.5, "snare": -14.5, "tick": -23.5, "tune": -15.5, "bed": -20, "last": -17, "hold": -20}
WAS = {"sag": -9.6, "kick": -9.7, "snare": -9.1, "tick": -20.5, "tune": -8.1, "bed": -5.3}                 # measured once, so that a changed bar doesn't move all the others
for lo, hi, lufs in ((20, 24, -19.5), (44, 48, -16)):
    PART["bite"][int(lo * BAR * SR):int(hi * BAR * SR)] *= level(PART["one"], lufs, lo, hi)
level(PART["both"], -14.5, 48, 56)
level(PART["back"], -12, 32, 34)
PART["back"][int(33 * BAR * SR):] *= 10 ** (-2.5 / 20)               # alone at the end, it needs less
for name, x in PART.items():
    on = np.flatnonzero(np.abs(x).max(1) > 1e-4)
    was = WAS.get(name) or meter.integrated_loudness(x[on[0]:on[-1]])
    x *= 10 ** ((LOUD.get(name, was) - was) / 20)
    x = x[:LONG]
    a, z, n = int(8 * BAR * SR), int(16 * BAR * SR), int(0.01 * SR)      # bars 9 to 16 are left out: the tune once, then it sinks too far
    turn = np.linspace(0, 1, n)[:, None]
    x[z:z + n] = x[z:z + n] * turn + x[a:a + n] * (1 - turn)
    PART[name] = x = np.concatenate([x[:a], x[z:]])
    print(f"{name}: {on[0] / SR:.2f} to {on[-1] / SR:.2f} s, was {was:.1f} LUFS, now {LOUD.get(name, was):.1f}, peak {np.abs(x).max():.2f}")
    sf.write(f"{name}.wav", x.astype("float32"), SR, subtype="FLOAT")

STRIP = {"both": "mono_below=300", "tune": "ott=0.25", "bed": "ott=0.5 gain=0.7 stereo=1.3", "snare": "eq_mid=4 eq_mid_freq=2600", "kick": "mono_below=2000"}
SEND = {"bite": 0.12, "piano": 0.3, "sag": 0.4, "stay": 0.3, "snare": 0.06, "tune": 0.1, "both": 0.12, "back": 0.25, "bed": 0.15, "last": 0.35, "hold": 0.35}


def song(first, last, tail):
    beats, out = (last - first + 1) * 4, [f"bpm {BPM}", f"tail {tail}", ""]
    for name, x in PART.items():
        if np.abs(x[int((first - 1) * BAR * SR):int(last * BAR * SR)]).max() < 1e-4:
            continue
        room = f" reverb_send={SEND[name]}" if name in SEND else ""
        out += [f"track {name} sample={name}.wav root=C4 mode=oneshot start={(first - 1) * BAR:.4f} {STRIP.get(name, '')}{room}", f"C4:{beats}@1"]
        if name == "one":
            a, z = (13 - first) * 4, (37 - first) * 4
            out += ["automate one.reverb_send        # the room goes as the note becomes a drum", f"0.45 >{a} 0.45 0:14@smooth" + (f" >{z} 0.1 0.4:15" if z < beats else "")]
        if name == "tune":
            holes = [(h - 8 - first) * 4 for h in HOLES if first <= h - 8 <= last]
            out += ["automate tune.gain", "0.8" + "".join(f" >{h} 0.28 0.5:4 >{h + 4} 0.8" for h in holes)]
        out += [""]
    return "\n".join(out + ["set reverb_wet=0", "set limit=-11.68 limit_ceiling=-1.32", ""])


Path("slack.song").write_text(song(1, END - 5, 1))
Path("slack-9-to-28.song").write_text(song(9, 28, 0.5))
Path("second.song").write_text(song(41, 56, 0.5))
for name in ("slack-9-to-28.song", "second.song"):
    r = subprocess.run([exe, "listen", name, "--all"], capture_output=True, text=True, timeout=400)
    print(name, (r.stdout + r.stderr)[-9000:])
Path("second.song").unlink()
