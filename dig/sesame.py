"""A lane without a track name: the songs it changes, and those it must not.

    sesame.py DIR OUT      (DIR/before, DIR/after: trees; DIR/bounce-before, -after: programs)
"""
import os, subprocess, sys, time
import numpy as np
from scipy.io import wavfile
import ears

DIR, OUT = sys.argv[1:]
SR = ears.SR
JOBS = os.environ.get("JOBS", "8")
os.makedirs(OUT, exist_ok=True)
# seconds to cut for listening: a pair, or None (all of it)
CHANGED = {"songs/polaris.song": None, "songs/grid-runner.song": None, "songs/strobe-engine.song": (41, 71)}
SAME = ["films/grain/grain.song", "films/ice/ice.song", "films/water/water.song", "films/thread/thread.song", "films/bird/bird.song", "songs/the-carrying.song", "songs/drums-for-steve.song",
        "songs/ironwater.song", "songs/ferris-wheel.song", "songs/tide-engine.song", "songs/milkteeth.song", "songs/twelve-doors.song"]
bad = 0


def render(song):
    out = []
    for side in ("before", "after"):
        wav, t = f"{DIR}/{side}.wav", time.time()
        r = subprocess.run([f"{DIR}/bounce-{side}", song, wav, "--no-normalize", "--threads", JOBS], cwd=f"{DIR}/{side}",
                           capture_output=True, text=True, timeout=1500)
        if r.returncode:
            print(f"{song}: {side} did not render: {' '.join(r.stderr.split()[-40:])}", flush=True)
            return None
        out.append((ears.load(wav), time.time() - t))
    return out


def middle(x):
    """Where the spectrum's energy balances, Hz."""
    f = np.fft.rfftfreq(8192, 1 / SR)
    n = len(x) // 8192 * 8192
    p = (np.abs(np.fft.rfft(x[:n].sum(1).reshape(-1, 8192) * np.hanning(8192), axis=1)) ** 2).sum(0)
    return (f * p).sum() / p.sum()


print("=== songs that change")
for song, cut in CHANGED.items():
    name = os.path.basename(song)[:-5]
    got = render(song)
    if not got:
        bad = 1
        continue
    (a, ta), (b, tb) = got
    print(f"{name}: {len(a) / SR:.1f} s before, {len(b) / SR:.1f} s after; rendered in {ta:.1f} and {tb:.1f} s; "
          f"largest difference {ears.null(a, b)} dB under the peak")
    for side, x in (("before", a), ("after", b)):
        m = ears.whole(x)
        print(f"    {side:6} {m['lufs']:6.2f} LUFS, true peak {m['true']:6.2f}, crest {m['crest']:5.2f}, "
              f"middle {middle(x):5.0f} Hz, bands {' '.join(f'{v:.1f}' for v in m['bands'])}")
    lo, hi = cut or (0, 10 ** 6)
    a, b = a[lo * SR:hi * SR], b[lo * SR:hi * SR]
    ma, mb = ears.whole(a), ears.whole(b)
    aim = min(-16.0, *(m["lufs"] - m["true"] - 1.0 for m in (ma, mb)))
    rng = np.random.default_rng(0)
    for x, m, side in ((a, ma, "before"), (b, mb, "after")):
        y = x * 10 ** ((aim - m["lufs"]) / 20) * 32767
        y = np.clip(np.round(y + rng.random(y.shape) - rng.random(y.shape)), -32768, 32767).astype(np.int16)
        wavfile.write(f"{OUT}/{name}-{side}.wav", SR, y)
    print(f"    files: {lo} s to {lo + len(a) / SR:.0f} s, both at {aim:.1f} LUFS "
          f"(before moved {aim - ma['lufs']:+.2f} dB, after {aim - mb['lufs']:+.2f} dB)", flush=True)

print("=== songs that must be the same to the bit")
for song in SAME:
    got = render(song)
    if not got:
        bad = 1
        continue
    (a, _), (b, _) = got
    d = ears.null(a, b)
    bad |= d is not None
    print(f"{song}: {'the same' if d is None else f'DIFFERENT, {d} dB under the peak'}", flush=True)
sys.exit(bad)
