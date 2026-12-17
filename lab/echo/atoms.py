"""What Patina can play: every single note of every sound, played by the engine and heard by ear.py."""
import subprocess
from pathlib import Path

import numpy as np
import torch

import ear

PRE = 8  # frames an atom begins before its note: the windows see it coming
HELD = [0.1, 0.2, 0.4, 0.8, 1.6, 3.2]
TAIL = 1.6
DRUMS = ["BD", "SD", "RS", "CP", "CH", "OH", "LT", "MT", "HT", "CR", "RD"]
GM = {"BD": 36, "SD": 38, "RS": 37, "CP": 39, "CH": 42, "OH": 46, "LT": 43, "MT": 47, "HT": 50, "CR": 49, "RD": 51}


def bounce(exe, song, wav, *more):
    run = subprocess.run([exe, str(song), str(wav), "--no-normalize", *more], capture_output=True, text=True)
    if run.returncode:
        raise SystemExit(f"{song}: {run.stderr[-2000:]}")
    return run.stdout + run.stderr


class Atom:
    __slots__ = ("track", "pitch", "held", "w", "sure")

    def __init__(self, track, pitch, held, w, sure):
        self.track, self.pitch, self.held, self.w, self.sure = track, pitch, held, w, sure


def play(exe, name, track, head, where, plays=2, vel=0.75):
    """Every note of one track of a song, `plays` times, each time at another moment of the oscillators."""
    drums = "drums" in track
    keys = track["drums"] if drums else range(track["low"], track["high"] + 1)
    helds = [0.2] if drums else HELD
    slots, at = [], 0.4
    text = ["bpm 60", "gate 1", "tail 2", head, track["line"]]
    for _ in range(plays):
        for key in keys:
            for held in helds:
                text.append(f">{at:.2f} {key}:{held:g}@{0.9 if drums else vel}")
                slots.append((key, held, round(at * ear.FPS)))
                at += round((held + TAIL + (0.6 if drums else 0)) * 25) / 25 + 0.2
    song, wav = where / f"atoms-{name}.song", where / f"atoms-{name}.wav"
    song.write_text("\n".join(text) + "\n")
    said = bounce(exe, song, wav)
    print(name, [l for l in said.splitlines() if "realtime" in l or "warning" in l][:3], flush=True)
    p = ear.power(ear.load(wav))
    wav.unlink()
    quiet = p[:, 2:10].mean(1)
    found = {}
    for key, held, start in slots:
        n = PRE + round((held + TAIL + (0.6 if drums else 0)) * ear.FPS)
        found.setdefault((key, held), []).append(p[:, start - PRE:start - PRE + n])
    atoms = []
    for (key, held), takes in found.items():
        n = min(t.shape[1] for t in takes)
        takes = torch.stack([t[:, :n] for t in takes])
        w = takes.mean(0)
        # how much two playings of the same note differ, in each view: that much isn't the note's fault
        differ = ((takes[0] - takes[-1]) ** 2 / 2 * (w > w.max() * 1e-4)).numpy()
        both = (w**2 * (w > w.max() * 1e-4)).numpy()
        sure = np.ones(ear.F, np.float32)
        for v in range(len(ear.VIEWS)):
            rows = ear.VIEW == v
            sure[rows] = 1 - min(1.0, differ[rows].sum() / max(both[rows].sum(), 1e-20))
        # until nothing is left of it
        loud = w.amax(0)
        last = int(torch.nonzero(loud > loud.max() * 1e-5).max()) + 1
        atoms.append(Atom(name, GM.get(key, key), held, w[:, :max(last, PRE + 4)].clone(), torch.from_numpy(sure)))
    return atoms, quiet


def all_of(exe, about, where):
    where = Path(where)
    atoms, quiet = [], None
    for name, track in about["tracks"].items():
        some, q = play(exe, name, track, about["head"], where)
        atoms += some
        quiet = q if quiet is None else torch.maximum(quiet, q)
    return atoms, quiet
