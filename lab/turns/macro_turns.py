"""macro_turns.py (macro-magpie): is a preset's first macro worth turning?

python3 macro_turns.py BOUNCE REPO KIT OUT     KIT holds NAME.patch, NAME.phrase.song and rim.py; numpy + scipy

Each phrase with the macro at 0, 1/4, 1/2, 3/4 and 1, and once with one slow turn over the phrase. The table says for
each quarter of the way how far the sound moves:
  change  how much of the ear's picture (loudness by ear band) is another one, in %, both brought to the same loudness,
          so that getting louder alone is 0
  phon    how much louder it gets
Then, on held notes with the macro at 1: what is not a partial, in dB against the whole note (aliasing; the vibrato and
the effects are off for that). WAVs stay in OUT for the ears.
"""
import json
import pathlib
import re
import shutil
import subprocess
import sys

import numpy as np

bounce, repo, kit, out = (pathlib.Path(p).resolve() for p in sys.argv[1:5])
sys.path[:0] = [str(kit), str(pathlib.Path(__file__).resolve().parent)]
import ears
import rim

SR = ears.SR
STOPS = [0, 0.25, 0.5, 0.75, 1]
HELD = {"can-opener": ["C4", "C5", "E5", "A5", "C6"], "growler": ["C1", "C2", "C3"]}
# What sounds an octave below the note (a sub, an oscillator at -12) has its partials between the note's own
LOWEST = {"growler": 0.5}
out.mkdir(parents=True, exist_ok=True)


def render(name, text):
    song, wav = out / f"{name}.song", out / f"{name}.wav"
    song.write_text(text)
    done = subprocess.run([bounce, song, wav, "--no-normalize"], cwd=repo, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{name} doesn't render: {done.stderr[-600:]}")
    return ears.load(str(wav)), [l for l in done.stderr.splitlines() if "warn" in l.lower()]


def picture(x):
    """Loudness by ear band, the mean over the windows in which something plays; and the loudness in phon."""
    n = SR // 5
    cuts = [x[i:i + n] for i in range(0, len(x) - n + 1, n)]
    level = np.array([ears.db((c ** 2).mean()) for c in cuts])
    bands = np.array([rim.specific(*rim.power(c, SR)) for c, l in zip(cuts, level) if l > level.max() - 25])
    phon = np.mean([rim.loud(*rim.power(c, SR))[0] for c, l in zip(cuts, level) if l > level.max() - 25])
    return bands.mean(0), float(phon)


def change(a, b):
    return float(50 * np.abs(a / a.sum() - b / b.sum()).sum())


def not_a_partial(x, f0):
    """dB of what lies more than 12 Hz (or a fifth of the note's own, if that is less) from every partial, in the second half of a held note, against all of it."""
    f, p = rim.power(x[SR // 2:SR // 2 + SR], SR)
    near = np.abs(f - f0 * np.maximum(np.round(f / f0), 1)) < min(12, f0 / 5)
    heard = (f > 30) & (f < 16000)
    return float(ears.db(p[heard & ~near].sum() / p[heard].sum()))


def strongest(x, f0):
    """The eight strongest lines, as multiples of the note."""
    f, p = rim.power(x[SR // 2:SR // 2 + SR], SR)
    top = [i for i in range(1, len(p) - 1) if p[i - 1] < p[i] >= p[i + 1] and f[i] > 12]
    return [f"{f[i] / f0:.2f} ({ears.db(p[i] / p.max()):.0f})" for i in sorted(top, key=lambda i: -p[i])[:8]]


def hz(note):
    letter = "C.D.EF.G.A.B".index(note[0])
    return 440 * 2 ** ((letter + 12 * (int(note[-1]) + 1) - 69) / 12)


table, rows = {}, []
for patch in sorted(kit.glob("*.patch")):
    name = patch.stem
    text = patch.read_text()
    macro = re.search(r"^macro (\w+)", text, re.M).group(1)
    shutil.copy(patch, repo / "patches" / patch.name)
    phrase = (kit / f"{name}.phrase.song").read_text().rstrip()
    beats = sum(float(d) for d in re.findall(r"[A-G][#b]?\d:([\d.]+)", phrase))
    r = {"macro": macro, "stops": []}
    seen = []
    r["clips"] = []
    for at in STOPS:
        x, warned = render(f"{name}-{int(100 * at)}", f"{phrase}\nautomate it.{macro}\n{at}\n")
        bands, phon = picture(x)
        lufs, _ = ears.loudness(x)
        seen.append(bands)
        r["clips"].append(float(np.abs(x).max()))
        r["stops"].append({"at": at, "lufs": lufs, "phon": phon, "peak": float(np.abs(x).max()), "warned": warned})
    r["change"] = [change(a, b) for a, b in zip(seen, seen[1:])]
    r["all"] = change(seen[0], seen[-1])
    render(f"{name}-turn", f"{phrase}\nautomate it.{macro}\n0 1:{beats:g}\n")
    if name in HELD:
        plain = f"{name}-plain"
        (repo / "patches" / f"{plain}.patch").write_text(text + "\nlfo_pitch 0\n")
        r["not_a_partial"] = {}
        for note in HELD[name]:
            for at in (0, 1):
                x, _ = render(f"{plain}-{note}-{at}", f"bpm 60\ntrack it patch={plain} vel=0.8\n{note}:2\nautomate it.{macro}\n{at}\n")
                r["not_a_partial"][f"{note} at {at}"] = not_a_partial(x, hz(note) * LOWEST.get(name, 1))
                r.setdefault("strongest", {})[f"{note} at {at}"] = strongest(x, hz(note))
    table[name] = r
    phons = [s["phon"] for s in r["stops"]]
    rows.append(f"| {name} | {macro} | {r['stops'][0]['lufs']:.1f} | {r['stops'][-1]['lufs']:.1f} | "
                + " | ".join(f"{c:.0f} % {b - a:+.1f}" for c, a, b in zip(r["change"], phons, phons[1:]))
                + f" | {r['all']:.0f} % {phons[-1] - phons[0]:+.1f} |")
(out / "turns.json").write_text(json.dumps(table, indent=1))
head = "| preset | macro | LUFS at 0 | LUFS at 1 | 0 to 1/4 | to 1/2 | to 3/4 | to 1 | all the way |\n|---|---|---|---|---|---|---|---|---|"
said = "\n".join([head, *rows, "", "change of the ear's picture at equal loudness, and phon"])
for name, r in table.items():
    for where, level in r.get("not_a_partial", {}).items():
        said += f"\n{name} {where}: what is no partial is at {level:.0f} dB; strongest: {', '.join(r["strongest"][where])}"
said += "".join(f"\n{name}: peaks {' '.join(f'{c:.2f}' for c in r['clips'])}" for name, r in table.items())
(out / "turns.md").write_text(said + "\n")
print(said)
