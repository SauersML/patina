"""Slack. A piano's strings go slack: every struck note falls, each time faster, until it is a drum.
Every sound here is one of Patina's felt piano notes, struck at its own pitch and then let down. This script renders the piano
where it stays in tune, renders single notes and plays them with a falling speed, writes one file per part, and the songs that
mix them: the whole piece and bars 17 to 36."""
import subprocess
from pathlib import Path

import numpy as np
import pyloudnorm
import soundfile as sf
from scipy.signal import butter, resample_poly, sosfilt

BPM, END = 160, 64                             # the last bar with drums; the last note is struck on the one after it
BEAT = 60 / BPM
BAR = 4 * BEAT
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
soft = sorted({n for b in TUNE for _, n in b} | set(LEFT) | {D4, D4 + 12})
hard = sorted({n + 12 for b in TUNE for _, n in b} | {n for b in TUNE for _, n in b} | {D4, D4 + 12, key("A3"), key("F4"), 96, 99, 103, 108} | {n + 12 for n in INNER} | {n + 24 for n in INNER} | {D4 + 24} | {n + 12 for c in CHORD for n in c})
WANT = [(n, 0.42) for n in soft] + [(n, 0.95) for n in hard]
SLOT, OFF = 6.0, len(soft) * 6.0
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


# --- the piano that stays in tune: 1 to 8 whole, 9 to 20 only the held D and its neighbour, 41 to 44, and over the drums from 49
hands = {"right": [], "left": [], "held": []}
for bar in [*range(1, 21), *range(41, 45), *range(49, END + 1)]:
    b = (bar - 1) % 8 if bar < 41 else (bar - 41 + 4) % 8 if bar < 49 else (bar - 49) % 8
    big, at = bar >= 49, (bar - 1) * 4
    late = 2 if bar >= 57 else 0                                     # from 57 on it answers the machine: the same tune two bars later, a third above
    if (bar <= 8 or bar >= 41) and b >= late:
        for (q, n), e in zip(TUNE[b - late], [q for q, _ in TUNE[b - late]][1:] + [4]):
            v = (0.9 if big else 0.46) + (0.06 if q == 0 else -0.03) + rng.uniform(-0.02, 0.02) + (0.05 if b in (5, 6) else 0)
            hands["right"].append(f">{at + q} " + (f"[{n} {n + 12}]:{e - q}@{min(v, 1):.2f}" if big else f"{n}:{e - q}@{v:.2f}"))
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
    x[i:j] *= 10 ** ((lufs - meter.integrated_loudness(x[i:j])) / 20)
    x[j - 1200:j] *= np.linspace(1, 0, 1200)[:, None]


for lo, hi, lufs in ((0, 8, -22), (8, 20, -29), (40, 44, -25), (48, END, -19)):
    level(PART["piano"], lufs, lo, hi)
PART["piano"][int(20 * BAR * SR):int(40 * BAR * SR)] = 0
PART["piano"][int(44 * BAR * SR):int(48 * BAR * SR)] = 0
PART["piano"][int(END * BAR * SR):] = 0

# --- 9 to 20: one blow a bar, the string sinks through the tune; from 17 on it sinks too far
for bar in range(9, 21):
    b, over = (bar - 9) % 8, bar - 17
    t = secs(BAR)
    q = t / BEAT
    far = np.zeros(len(t)) if over < 0 else [4, 9, 17, 31][over] * np.clip((q - [2.6, 2.1, 1.5, 0.9][over]) / (4 - [2.6, 2.1, 1.5, 0.9][over]), 0, 1) ** 2
    n = TUNE[b][0][1]
    y = sing(fall(n, False, sung(b, q) - n - far), 0.55)
    put("sag", bar, 0, close(y, 0.05), 0.9, 0.08)
    if over >= 0:
        put("low", bar, 0, close(fall(LEFT[b], False, -far * 0.8), 0.04), 1.0, -0.05)
    elif bar % 2:                                                    # one blow for two bars: the bass sinks into the next one
        t2 = secs(2 * BAR)
        put("low", bar, 0, close(sing(fall(LEFT[b], False, (LEFT[b + 1] - LEFT[b]) * smooth((t2 / BEAT - 3.3) / 0.7)), 0.4), 0.06), 1.0, -0.05)

# --- the one key that never sank. Sixteen blows on the beat; only the fall gets shorter
FASTEST, SLOWEST, DOWN = 0.0135, 1.3, 36


def blow(s, w, long):
    t = np.arange(len(s)) / SR
    y = (1 - w) * fall(D4, False, s) + w * fall(D4, True, s)
    g = 1 + 5 * w ** 1.5
    return close(np.tanh(g * y * 0.9) / np.tanh(g * 0.9) * np.exp(-t / long)[:, None], 0.01)


t = secs(BEAT)
for i in range(16):
    w = i / 15
    tau = SLOWEST * (FASTEST / SLOWEST) ** w ** 0.9
    put("one", 21 + i // 4, i % 4, blow(-DOWN * (1 - np.exp(-t / tau)), w, 1.2 - 0.75 * w), 0.3 + 0.7 * w ** 1.2)
# --- 45 to 48: the same string wound up again: it still falls fast, but lands higher each time
for i, n in enumerate([26, 26, 29, 33, 38, 41, 45, 48, 50, 53, 57, 60, 62, 64, 65, 67]):
    put("one", 45 + i // 4, i % 4, blow((n - D4) * (1 - np.exp(-t / 0.02)), 1.0, 0.6), 0.35 + 0.5 * (i / 15) ** 1.5)


# --- the machine
def kick(root, beats, v, to=None, slide=0.6):
    """The same blow as the last of the sixteen, landing on the bass note; it may sink on into the next one."""
    t = secs(max(beats - 0.2, 0.15) * BEAT)                         # a little air before the next one
    land = np.full(len(t), float(root))
    if to is not None:
        land += (to - root) * smooth((t / BEAT - beats + slide) / (slide - 0.1))
    y = fall(D4, True, (land - D4) * (1 - np.exp(-t / FASTEST)))
    knock = band(fall(D4 + 12, True, -5 * (1 - np.exp(-t / 0.004))), "high", 1500) * np.exp(-t / 0.007)[:, None]
    y = np.tanh(4.6 * y * v) / np.tanh(4.6) + 0.9 * v * knock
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


def loose(n, beats, v, tau, long):
    """A string an octave above, let down onto n."""
    t = secs(beats * BEAT)
    y = fall(n + 12, True, -12 * (1 - np.exp(-t / tau)))
    return close(np.tanh(2 * y) * np.exp(-t / long)[:, None] * v, 0.008)


# kicks and snares, a bar each, a sixteenth to a sign, 9 is full
A = """9.....7....6.... ........9.....2.
9..6......8..... ........9....2.3
9.....7....6..5. .....2..9.......
9..6..7......... ........9...5.36
9.....7....6.... ........9.....2.
9..6......8..... ....2...9....2.3
9..6..8....7.... ........9..3....
9.....7...5..... ........9......."""
B = """9.....7..5.6.... ....3...9..2..2.
9..6..5...8..5.. ..2.....9....3.4
9.....7....6..7. ....3..29..2....
9..6..7..5...... ....3...9..3....
9.....7..5.6.... ....8..2....9..2
9..7..6...8..5.. ....8..2.3..9..4
9..6..8..7.6.... ....8..3....9.5.
9..7..7..7...... ....8..3........"""
C = """9.....7..6...... ....9..2.2..9..2
9..6..7...8..... ....9..3..2.9.3.
9..7......7..6.. ....9..2.2..9..4
9..6..7..6...... ....9..3........
9.....7..6....5. ....9..2.2..9..2
9..7..6...8..... ....9..3..2.9.4.
9..6..8..7...6.. ....9.33.2..9..3
9..7..7..7..7... ....9..3........"""
DRUMS = {25: A, 33: B, 49: C, 57: C}
HOLES, LEAN = (30, 38, 54), {32: -1, 40: -1, 56: 1, 64: -1}      # a bar without drums while the tune climbs; a bar in which everything sinks (or is wound up) an octave
# rolls at the end of a phrase: bar, first sixteenth, sixteenths, blows. The strings fall further with every blow
ROLLS = [(28, 12, 4, 6), (32, 10, 6, 12), (36, 12, 4, 8), (40, 8, 8, 24), (52, 8, 8, 12), (56, 8, 8, 16), (60, 8, 8, 24), (64, 8, 8, 32)]
BLOWS = [[0, 3, 6, 8, 12, 14], [0, 3, 6, 8, 11, 14], [0, 3, 6, 8, 12, 14], [0, 3, 6, 8, 10, 12]]      # where the tune's string is struck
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
        cut, hole, lean = roll[0][1] if roll else 16, bar in HOLES, LEAN.get(bar, 0)
        ground = CLIMB if start == 49 else SUB
        ks, ss = [k for k in ks if k[0] < max(cut, 1)], [s for s in ss if s[0] < cut]
        if hole:
            ks, ss = [(0, 1.0)], []
        for j, (s, v) in enumerate(ks):
            end, last = (ks[j + 1][0], False) if j + 1 < len(ks) else (16, True)
            nxt = ground[(b + 1) % 8]
            if lean:                                                # from D2 down to D1 (or up to D3) over the whole bar, blow after blow
                put("kick", bar, s / 4, kick(38 + 12 * lean * smooth((s / 4 - 0.5) / 3), (end - s) / 4, v, 38 + 12 * lean * smooth((end / 4 - 0.5) / 3), max(0.2, (end - s) / 4)))
            else:
                put("kick", bar, s / 4, kick(ground[b], (end - s) / 4, v, nxt if last and (nxt < ground[b] or start == 49) else None, 2.5 if hole else 0.8))
            dip(bar, s, 0.6 * v, 0.07)
        for s, v in ss:
            put("snare", bar, s / 4, snare(v, 0.09 if v > 0.5 else 0.05), 1.0, 0.0 if v > 0.8 else (0.25 if s % 2 else -0.25))
            if v > 0.5:
                dip(bar, s, 0.45 * v, 0.05)
        for _, s, long, n in roll:
            for j in range(n):
                w = j / (n - 1)
                put("snare", bar, s / 4 + j * long / 4 / n, snare(0.3 + 0.6 * w, 0.028 + 0.02 * w, -4 - 26 * w, 0.02 + 0.03 * w), 0.9, 0.35 * np.sin(j * 1.9) * (1 - w))
        busy = start >= 33
        for s in range(0 if not hole else 13, 16):
            v = (0.8 if s % 4 == 2 else 0.42 if s % 2 == 0 else 0.22 if busy else 0.14) * rng.uniform(0.85, 1.1)
            if (s, c) in ((7, 1), (15, 2), (11, 3)):
                for j in range(3):                                  # three in the time of one
                    put("tick", bar, s / 4 + j / 12, tick(0.5 - 0.1 * j), 1, 0.3 - 0.3 * j)
            elif s not in (0, 8):
                put("tick", bar, s / 4, tick(v, 0.035 if s % 8 == 6 else 0.012), 1, 0.35 * (-1) ** (s // 2))
        # the tune: as long as on the piano, but its string is struck again in the rhythm of the drums
        hits = [0] if hole else BLOWS[c]
        for j, s in enumerate(hits):
            end = hits[j + 1] if j + 1 < len(hits) else 16
            t = secs((end - s) / 4 * BEAT)
            p = sung(b, s / 4 + t / BEAT, 0.9 if hole else 0.18) + 12 * lean * smooth((s / 4 + t / BEAT - 1.5) / 2.5)
            n = int(round(p[0])) + 12
            n = n if (n, True) in NOTE else min((k for k, h in NOTE if h), key=lambda k: abs(k - n))
            y = sing(fall(n, True, p - n + (n - p[0]) * np.exp(-t / 0.011)), 0.75 if hole else 0.4)
            on_tune = any(abs(s / 4 - q) < 0.01 for q, _ in TUNE[b])
            y = 0.75 * np.tanh(4.0 * y) / np.tanh(4.0) + 0.25 * np.sin(2.6 * np.pi * np.clip(y, -1, 1))       # driven, and a little folded
            y = y + 0.8 * (band(fall(n, True, -7 * (1 - np.exp(-t / 0.004))), "high", 1800) * np.exp(-t / 0.012)[:, None])      # the hammer
            put("tune", bar, s / 4, close(y * ((0.75 + 0.25 * np.exp(-t / 0.22)) if hole else (0.4 + 0.6 * np.exp(-t / 0.22)))[:, None], 0.006), 1.0 if on_tune else 0.62)
        for s in range(16):                                         # the held D and its neighbour, twice as fast as on the piano
            if hole and s % 4:
                continue
            n = D4 if s % 2 == 0 else INNER[b]
            put("pulse", bar, s / 4, loose(n + 12, 0.25, 0.9 if s % 4 == 0 else 0.55, 0.006, 0.05 + 0.04 * (start > 30)), 1.0, 0.45 * (-1) ** s)
        if busy:                                                    # all the strings at once, and all of them sink into the next bar
            t = secs(BAR)
            for j, (n, m) in enumerate(zip(CHORD[b], CHORD[(b + 1) % 8])):
                s = -12 * (1 - np.exp(-t / 0.03)) + np.clip(m - n, -4, 4) * smooth((t / BEAT - 3.4) / 0.6) * (not lean) + 12 * lean * smooth((t / BEAT - 1.5) / 2.5)
                for side, c_ in ((-1, 0.07), (1, -0.07)):
                    y = sing(fall(n + 12, True, s + c_), 0.7)
                    put("bed", bar, 0, close(np.tanh(2.2 * y), 0.03), (1.0 if start < 40 else 1.5) * (0.8, 1, 1)[j], side * 0.85)

for p, much in (("tune", 1), ("pulse", 1), ("bed", 1), ("piano", 0.6)):
    PART[p] *= 1 - much * (1 - DUCK[:, None])
PART["tune"] = band(PART["tune"], "high", 180)
PART["bed"] = band(band(PART["bed"], "high", 420), "low", 9000)

# --- the last note: struck once and let go, down through the whole keyboard until it is too low to be one
t = secs(8.6)
s = -64 * np.clip(t / 8.2, 0, 1) ** 1.45
y = sing(fall(D4 + 12, False, s), 0.85, 40)
w = np.clip(t / 6, 0, 1)[:, None]
y = (1 - w) * y / np.abs(y).max() + w * np.tanh(3 * y / np.abs(y).max())
put("last", END + 1, 0, close(y * np.exp(-np.maximum(0, t - 5.5) / 1.3)[:, None], 0.4))

# --- how loud each part is while it plays, in LUFS, and out
LOUD = {"sag": -21, "low": -23, "kick": -12.5, "snare": -14.5, "tick": -23.5, "tune": -15.5, "pulse": -24, "bed": -20, "last": -17}
level(PART["one"], -18, 20, 24)
level(PART["one"], -16, 44, 48)
for name, x in PART.items():
    on = np.flatnonzero(np.abs(x).max(1) > 1e-4)
    was = meter.integrated_loudness(x[on[0]:on[-1]])
    x *= 10 ** ((LOUD.get(name, was) - was) / 20)
    x = x[:LONG]
    print(f"{name}: {on[0] / SR:.2f} to {on[-1] / SR:.2f} s, was {was:.1f} LUFS, now {LOUD.get(name, was):.1f}, peak {np.abs(x).max():.2f}")
    sf.write(f"{name}.wav", x.astype("float32"), SR, subtype="FLOAT")

STRIP = {"tune": "ott=0.45 gain=0.8", "bed": "ott=0.5 gain=0.7 stereo=1.3", "snare": "eq_mid=4 eq_mid_freq=2600", "kick": "mono_below=2000"}
SEND = {"piano": 0.3, "sag": 0.4, "low": 0.25, "snare": 0.06, "tune": 0.1, "pulse": 0.15, "bed": 0.15, "last": 0.35}


def song(first, last, tail):
    beats, out = (last - first + 1) * 4, [f"bpm {BPM}", f"tail {tail}", ""]
    for name in PART:
        room = f" reverb_send={SEND[name]}" if name in SEND else ""
        out += [f"track {name} sample={name}.wav root=C4 mode=oneshot start={(first - 1) * BAR:.4f} {STRIP.get(name, '')}{room}", f"C4:{beats}@1"]
        if name == "one":
            a, z = (21 - first) * 4, (45 - first) * 4
            out += ["automate one.reverb_send        # the room goes as the note becomes a drum", f"0.45 >{a} 0.45 0:14@smooth" + (f" >{z} 0.1 0.4:15" if z < beats else "")]
        out += [""]
    return "\n".join(out + ["set reverb_wet=0", "set limit=-12 limit_ceiling=-1", ""])


Path("slack.song").write_text(song(1, END + 6, 1))
Path("slack-17-to-36.song").write_text(song(17, 36, 0.5))
r = subprocess.run([exe, "listen", "slack-17-to-36.song", "--all"], capture_output=True, text=True, timeout=400)
print((r.stdout + r.stderr)[-9000:])
