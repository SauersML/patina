"""One made-up song, all the way: python run.py BOUNCE OUT N"""
import json
import math
import subprocess
import sys
import time
from pathlib import Path

import torch

import atoms
import ear
import hear
import score
import songs


def rebuilt(about, notes):
    """The notes as a song file again. A beat is a second for now."""
    text = ["bpm 60", "gate 1", "tail 3", about["head"]]
    back = {v: k for k, v in atoms.GM.items()}
    for t, track in about["tracks"].items():
        text.append(track["line"])
        drums = t == hear.DRUMS
        for n in sorted((n for n in notes if n.track == t), key=lambda n: n.at):
            vel = min(1.0, max(0.05, (0.9 if drums else 0.75) * math.sqrt(n.gain)))
            text.append(f">{n.at / ear.FPS:.3f} {back[n.pitch] if drums else n.pitch}:{n.held:.2f}@{vel:.2f}")
    return "\n".join(text) + "\n"


def as_notes(notes):
    return [(n.track, n.pitch, n.at / ear.FPS, n.at / ear.FPS + n.held, n.gain) for n in notes]


def main(exe, out, n):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    text, about = songs.song(n)
    song, wav, events = out / f"m{n}.song", out / f"m{n}.wav", out / f"m{n}.events.json"
    song.write_text(text)
    print(about["bpm"], about["sounds"], about["head"], flush=True)
    print(atoms.bounce(exe, song, wav), flush=True)
    subprocess.run([exe, str(song), "--export-events", str(events)], check=True)
    true = score.truth(events)
    clock = time.time()
    words, quiet = atoms.all_of(exe, about, out)
    print(f"{len(words)} atoms in {time.time() - clock:.0f} s", flush=True)
    y = ear.power(ear.load(wav))
    vocabulary = hear.Vocabulary(words)

    # the true notes, at their best strengths: what the search should at least reach
    p = hear.Picture(y, quiet)
    known = hear.Search(p, vocabulary)
    for t, pitch, a, b, vel in true:
        w, sure = vocabulary.shape(t, pitch, 0.2 if t == hear.DRUMS else b - a)
        p.add(hear.Note(t, pitch, round(a * ear.FPS), b - a, (vel / 0.75) ** 2, w, sure))
    empty = hear.Picture(y, quiet).total()
    known.levels()
    for _ in range(3):
        for note in p.notes:
            p.put(note, -1)
            _, note.gain = known.fit(note.w, note.sure, note.at, note.track, note.gain)
            p.put(note)
    ideal = hear.value(p, known)
    dear = sum(1 for note in list(p.notes) if (p.put(note, -1), known.fit(note.w, note.sure, note.at, note.track, note.gain)[0], p.put(note))[1] <= 0)
    print(f"true notes: {len(p.notes)}, worth {ideal - empty:.0f}, {dear} of them not worth their cost", flush=True)

    clock = time.time()
    p = hear.Picture(y, quiet)
    search = hear.Search(p, vocabulary, lambda s: print(f"{time.time() - clock:5.0f} s  {s}", flush=True))
    notes = search.run()
    got = hear.value(p, search)
    print(f"found notes: {len(notes)}, worth {got - empty:.0f}: the search is {'stuck' if got < ideal else 'past the truth'} by {abs(got - ideal):.0f}")
    result = score.report(true, as_notes(notes))
    again = out / f"m{n}.again.song"
    again.write_text(rebuilt(about, notes))
    atoms.bounce(exe, again, out / f"m{n}.again.wav")
    result["far, dB"] = round(score.far(y, ear.power(ear.load(out / f"m{n}.again.wav"))), 2)
    result.update(n=n, sounds=about["sounds"], ideal=round(ideal - empty), got=round(got - empty), seconds=round(time.time() - clock))
    (out / f"m{n}.result.json").write_text(json.dumps(result, indent=1))
    (out / f"m{n}.found.json").write_text(json.dumps(as_notes(notes)))
    (out / f"m{n}.true.json").write_text(json.dumps(true))
    print(json.dumps(result, indent=1))


if __name__ == "__main__":
    torch.set_grad_enabled(False)
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]))
