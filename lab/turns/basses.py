"""basses.py BOUNCE REPO KIT OUT: Growler's phrase as it stands, and the same phrase on the other basses: how loud is each?"""
import pathlib
import subprocess
import sys

import numpy as np

bounce, repo, kit, out = (pathlib.Path(p).resolve() for p in sys.argv[1:5])
sys.path.insert(0, str(kit))
import ears

BASSES = "growler fathom rawbass gritlow nc-bass sunbass mutter heartbass acidline depthcharge aerial-bass tessera-bass".split()
out.mkdir(parents=True, exist_ok=True)
phrase = (kit / "growler.phrase.song").read_text()
rows = []
for name in BASSES:
    song, wav = out / f"bass-{name}.song", out / f"bass-{name}.wav"
    song.write_text(phrase.replace("patch=growler", f"patch={name}"))
    done = subprocess.run([bounce, song, wav, "--no-normalize"], cwd=repo, capture_output=True, text=True)
    if done.returncode:
        print(f"{name} doesn't render: {done.stderr[-300:]}")
        continue
    x = ears.load(str(wav))
    rows.append((ears.loudness(x)[0], name, 20 * np.log10(np.abs(x).max())))
rows.sort(reverse=True)
said = "\n".join(["| patch | LUFS | peak dB |", "|---|---|---|", *(f"| {n} | {l:.1f} | {p:.1f} |" for l, n, p in rows)])
said += f"\nthe middle one: {np.median([l for l, n, _ in rows if n != 'growler']):.1f} LUFS without Growler"
(out / "basses.md").write_text(said + "\n")
print(said)
