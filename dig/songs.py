"""Which songs hit the chorus's clamp, how hard, and what they are without it.

    songs.py BIN SRC OUT song ...
"""
import ast, os, re, subprocess, sys
import numpy as np
from scipy.io import wavfile
import ears

BIN, SRC, OUT, *SONGS = sys.argv[1:]
SR = ears.SR
os.makedirs(OUT, exist_ok=True)


def render(song, wav, clamp):
    env = {k: v for k, v in os.environ.items() if k != "NOCLAMP"}
    if not clamp:
        env["NOCLAMP"] = "1"
    r = subprocess.run([BIN, song, wav, "--no-normalize"], cwd=SRC, env=env, capture_output=True, text=True, timeout=1500)
    seen = [l.split(" ", 5)[1:] for l in r.stderr.splitlines() if l.startswith("CHORUS ")]
    # (a `bounce` inside a song has a chorus of its own: the longest one is the mix)
    seen = sorted(((int(f), int(on), int(over), float(top), ast.literal_eval(s)) for f, on, over, top, s in seen), key=lambda x: x[0])
    return r.returncode, seen, r.stderr.strip().splitlines()[-1:] if r.returncode else ""


def pair(a, b, name):
    """Both at one loudness, 16 bit, peaks under -1 dBFS."""
    ma, mb = ears.whole(a), ears.whole(b)
    aim = min(-16.0, *(m["lufs"] - m["true"] - 1.0 for m in (ma, mb)))
    rng = np.random.default_rng(0)
    for x, m, side in ((a, ma, "before"), (b, mb, "after")):
        y = x * 10 ** ((aim - m["lufs"]) / 20) * 32767
        y = np.clip(np.round(y + rng.random(y.shape) - rng.random(y.shape)), -32768, 32767).astype(np.int16)
        wavfile.write(f"{OUT}/{name}-{side}.wav", SR, y)
    print(f"    {name}: before {ma['lufs']:.2f} LUFS, true peak {ma['true']:.2f}, crest {ma['crest']:.2f};  "
          f"after {mb['lufs']:.2f} LUFS, true peak {mb['true']:.2f}, crest {mb['crest']:.2f};  "
          f"difference {ears.null(a, b)} dB under the peak; files at {aim:.1f} LUFS")
    print("      bands before", " ".join(f"{v:.1f}" for v in ma["bands"]), "| after", " ".join(f"{v:.1f}" for v in mb["bands"]))


rows = []
for song in SONGS:
    name = os.path.basename(song)[:-5]
    code, seen, err = render(song, "/tmp/before.wav", True)
    if code:
        print(f"{name}: did not render {err}")
        continue
    if not seen:
        print(f"{name}: the chorus is never on")
        continue
    frames, on, over, top, per_s = seen[-1]
    print(f"{name}: chorus on {on / SR:.0f} of {frames / SR:.0f} s, {over} samples over 1.0 ({100 * over / on:.4f} %), "
          f"in {len(per_s)} different seconds, highest {20 * np.log10(max(top, 1e-9)):+.2f} dB"
          + ("".join(f"; inner bounce: {s[2]} over, {20 * np.log10(max(s[3], 1e-9)):+.2f} dB" for s in seen[:-1])), flush=True)
    if not any(s[2] for s in seen):
        continue
    code, _, err = render(song, "/tmp/after.wav", False)
    a, b = ears.load("/tmp/before.wav"), ears.load("/tmp/after.wav")
    d = np.abs(a - b).max(1)
    print(f"    samples that differ by more than -60 dBFS: {100 * (d > 1e-3).mean():.3f} %")
    counts = np.zeros(len(a) // SR + 30)
    for s, n in per_s:
        if s < len(counts):
            counts[s] = n
    if counts.any():
        start = int(np.argmax(np.convolve(counts, np.ones(16), "valid")))
        pair(a[start * SR:(start + 16) * SR], b[start * SR:(start + 16) * SR], f"{name}-{start}s")
    rows.append((over / on, over, top, name))
    sys.stdout.flush()
print("\n=== songs that hit the clamp, most of the time first")
for share, over, top, name in sorted(rows, reverse=True):
    print(f"{name} | {over} samples | {100 * share:.4f} % | {20 * np.log10(top):+.2f} dB")
