"""Made-up songs for Patina, whose true notes are known.

    python songs.py OUT_DIR [N]

Each has drums, a bass, chords and a tune on sounds from patches/. The songs whose number is
even are for building the thing, the odd ones only for the final count: they have other sounds.
"""
import json
import random
import sys
from pathlib import Path

SOUNDS = {  # (for building, for counting)
    "bass": (["sunbass", "heartbass", "warmcore", "rawbass"], ["deepsine", "nc-bass", "tessera-bass", "aerial-bass"]),
    "chords": (["pulsechord", "sunpads", "feltkeys", "clavier"], ["wurly", "softpad", "nc-keys", "dreampad"]),
    "lead": (["sunlead", "nostalgia-lead", "whistle", "mallet"], ["glasslead", "nc-lead", "sunbell", "storylead"]),
}
RANGE = {"bass": (28, 55), "chords": (45, 84), "lead": (57, 93)}
MAJOR, MINOR = [0, 2, 4, 5, 7, 9, 11], [0, 2, 3, 5, 7, 8, 10]
WAYS = [[0, 4, 5, 3], [5, 3, 0, 4], [0, 5, 3, 4], [1, 4, 0, 5], [0, 3, 5, 4], [3, 4, 2, 5]]
BASS = [[(0, 1.5), (2, 1), (3, .5), (3.5, .5)], [(i / 2, .5) for i in range(8)], [(0, 3), (3, 1)],
        [(0, .75), (.75, .75), (1.5, .5), (2.5, .5), (3, 1)], [(0, .25), (.5, .5), (1.25, .5), (2, .25), (2.75, .75)]]
COMP = [[(0, 4)], [(0, 2), (2, 2)], [(.5, .5), (1.5, .5), (2.5, .5), (3.5, .5)], [(0, 1.5), (1.5, 1.5), (3, 1)], [(0, .75), (1.5, .5), (2.75, .5)]]
BEAT = [
    {"BD": "x...x...x...x...", "SD": "....x.......x...", "CH": "..x...x...x...x."},
    {"BD": "x.....x.x.......", "SD": "....x..5....x...", "CH": "x5x5x5x5x5x5x5x5"},
    {"BD": "x..x....x.x.....", "CP": "....x.......x...", "CH": "x.x.x.x.x.x.x...", "OH": "..............x."},
    {"BD": "x.x.......xx....", "SD": "....x..3.3..x...", "CH": "x.x.x.x.x.x.x.x.", "RS": "...........5...."},
]


def song(n):
    r = random.Random(1000 + n)
    side = n % 2
    key, mode = r.randrange(12), r.choice([MAJOR, MINOR])
    bpm = r.choice([84, 92, 100, 108, 118, 126, 138])
    bars = 12
    sound = {k: r.choice(v[side]) for k, v in SOUNDS.items()}

    def pitch(degree, low):
        p = key + 12 * (degree // 7) + mode[degree % 7]
        while p < low:
            p += 12
        while p >= low + 12:
            p -= 12
        return p

    ways = [r.choice(WAYS), r.choice(WAYS)]
    chords = [ways[0][b % 4] if b < 8 else ways[1][b % 4] for b in range(bars)]
    parts = {k: [] for k in SOUNDS}
    rhythm, comp = r.sample(BASS, 2), r.sample(COMP, 2)
    for b, d in enumerate(chords):
        root = pitch(d, 29)
        for i, (at, long) in enumerate(rhythm[b // 8]):
            p = root + (r.choice([0, 0, 12, 7]) if i else 0)
            parts["bass"].append((4 * b + at, long, p, r.uniform(.6, .95)))
        third, fifth, seventh = pitch(d + 2, 55), pitch(d + 4, 58), pitch(d + 6, 62)
        voices = sorted({pitch(d, 48), third, fifth} | ({seventh} if r.random() < .5 else set()))
        for at, long in comp[b // 8]:
            v = r.uniform(.45, .75)
            parts["chords"] += [(4 * b + at, long, p, v) for p in voices]
    # the tune: steps and small leaps in the scale, at rest now and then
    scale = [p for p in range(62, 87) if (p - key) % 12 in mode]
    at, i = 4.0, len(scale) // 2
    motif = [(r.choice([-3, -2, -1, -1, 1, 1, 2, 3, 0]), r.choice([.5, .5, .5, 1, 1, 1.5, .25]), r.random() < .15) for _ in range(9)]
    while at < 4 * bars - 2:
        for step, long, rest in motif if r.random() < .6 else [(r.choice([-2, -1, 1, 2, 4, -4]), r.choice([.5, 1, 2]), False) for _ in range(5)]:
            if at + long > 4 * bars - 1:
                at = 4 * bars
                break
            i = min(max(i + step, 0), len(scale) - 1)
            if not rest:
                parts["lead"].append((at, long, scale[i], r.uniform(.55, .95)))
            at += long
    beat = r.choice(BEAT)
    text = [f"# Made up for echo-lynx, number {n}", f"bpm {bpm}", "gate 0.9", "tail 3",
            f"set reverb_wet={r.uniform(.05, .35):.2f} reverb_decay={r.uniform(.4, .75):.2f} tape_drive={r.uniform(0, .25):.2f} chorus_mode=0"]
    gains = {"bass": r.uniform(.7, 1.1), "chords": r.uniform(.4, .7), "lead": r.uniform(.5, .9)}
    tracks = {}
    for k in SOUNDS:
        line = f"track {k} patch={sound[k]} gain={gains[k]:.2f}"
        tracks[k] = {"line": line, "low": RANGE[k][0], "high": RANGE[k][1]}
        text.append(line)
        # as many passes over the track as notes overlap
        for at, long, p, v in parts[k]:
            text.append(f">{at:g} {p}:{long:g}@{v:.2f}")
    line = "track beat kit=909"
    tracks["beat"] = {"line": line, "drums": sorted(beat)}
    text.append(line)
    for d, row in beat.items():
        for b in range(bars):
            for s, c in enumerate(row):
                if c != "." and not (b == bars - 1 and s >= 8):
                    v = .9 if c == "x" else int(c) / 9
                    text.append(f">{4 * b + s / 4:g} {d}:0.25@{min(1, v * r.uniform(.9, 1.1)):.2f}")
    return "\n".join(text) + "\n", {"n": n, "bpm": bpm, "head": text[4], "tracks": tracks, "sounds": sound}


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for n in range(int(sys.argv[2]) if len(sys.argv) > 2 else 8):
        text, about = song(n)
        (out / f"m{n}.song").write_text(text)
        (out / f"m{n}.json").write_text(json.dumps(about, indent=1))
        print(n, about["bpm"], about["sounds"], about["head"])
