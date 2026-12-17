"""Render every song in src/, then draw and measure each one."""
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
import pyloudnorm
import soundfile as sf
from scipy.signal import resample_poly, spectrogram, sosfiltfilt, butter

SRC, OUT = Path("src").resolve(), Path("out").resolve()
OUT.mkdir(exist_ok=True)
BANDS = [(25, 60), (60, 120), (120, 300), (300, 1000), (1000, 4000), (4000, 16000)]


def db(x):
    return 20 * np.log10(max(float(x), 1e-7))


def patina():
    found = [p for p in Path("app").rglob("*") if p.is_file() and p.name.lower() == "patina"]
    if not found:
        sys.exit("no patina in the app's archive")
    os.chmod(found[0], 0o755)
    return str(found[0].resolve())


def clock(song, exe):
    """Beat 0 of every bar in seconds, from Patina's own event list; [] if it can't be had."""
    import json
    f = OUT / (song.stem + ".events.json")
    subprocess.run([exe, "--play", song.name, "--export-events", str(f)], cwd=SRC, capture_output=True)
    if not f.exists():
        return []
    ev = json.loads(f.read_text())
    f.unlink()
    pts = []
    for c in ev["events"]:
        if c["type"] == "clock":
            pts.append((c["beat"], c["t"], c["bpm"]))
    if not pts:
        return []
    pts.sort()
    m = re.search(r"^\s*meter\s+(\d+)/(\d+)", song.read_text(), re.M)
    per = 4.0 * int(m[1]) / int(m[2]) if m else 4.0
    bars, b = [], 0.0
    while len(bars) < 2000:
        p = [x for x in pts if x[0] <= b + 1e-9][-1] if pts[0][0] <= b + 1e-9 else pts[0]
        t = p[1] + (b - p[0]) * 60 / p[2]
        bars.append(t)
        b += per
        if t > 1200:
            break
    return bars


def look(name, wav, bars, log):
    x, sr = sf.read(wav, always_2d=True)
    if x.shape[1] == 1:
        x = np.repeat(x, 2, 1)
    n = len(x)
    mono = x.mean(1)
    dur = n / sr
    lines = [f"{name}: {dur:.2f} s"]
    lines.append(f"loudness {pyloudnorm.Meter(sr).integrated_loudness(x):.1f} LUFS, true peak "
                 f"{db(np.abs(resample_poly(x, 4, 1, axis=0)).max()):.2f} dB, "
                 f"mono minus stereo {db(np.sqrt((mono**2).mean())) - db(np.sqrt((x**2).mean())):.1f} dB")
    grid = [t for t in bars if t < dur - 0.02] or list(np.arange(0, dur, 2.0))
    what = "bar" if bars else "2 s"
    filt = [sosfiltfilt(butter(4, [a, b], "band", fs=sr, output="sos"), mono) for a, b in BANDS]
    lines.append(f"{what:>5} {'at s':>7} {'all':>6} " + " ".join(f"{a}-{b}".rjust(10) for a, b in BANDS))
    for i, t in enumerate(grid):
        a, b = int(t * sr), int((grid[i + 1] if i + 1 < len(grid) else dur) * sr)
        if b - a < 64:
            continue
        cells = " ".join(f"{db(np.sqrt((f[a:b]**2).mean())):10.1f}" for f in filt)
        lines.append(f"{i + 1:5d} {t:7.2f} {db(np.sqrt((x[a:b]**2).mean())):6.1f} {cells}")
    # A click: one sample's bend far above the bends around it, where little else is going on up there.
    bend = np.abs(np.diff(mono, 2))
    w = max(1, int(0.004 * sr))
    around = np.sqrt(np.convolve(bend**2, np.ones(w) / w, "same")) + 1e-5
    hot = np.flatnonzero((bend > 9 * around) & (bend > 0.02))
    keep = [h for i, h in enumerate(hot) if i == 0 or h - hot[i - 1] > 0.02 * sr]
    lines.append(f"possible clicks: {len(keep)}" + (" at " + " ".join(f"{h / sr:.3f}" for h in keep[:20]) if keep else ""))
    lines.append(f"full scale: {int((np.abs(x) > 0.999).sum())} samples")
    lines += ["", "Patina said:", log.strip()[-6000:]]
    (OUT / f"{name}.look.txt").write_text("\n".join(lines) + "\n")

    fig, ax = plt.subplots(3, 1, figsize=(min(60, max(16, dur / 2.5)), 13), sharex=True,
                           gridspec_kw={"height_ratios": [1, 3, 1.2]})
    k = max(1, n // 6000)
    m = n // k * k
    env = mono[:m].reshape(-1, k)
    tt = np.arange(m // k) * k / sr
    ax[0].fill_between(tt, env.min(1), env.max(1), lw=0)
    ax[0].set_ylim(-1, 1)
    f, t, S = spectrogram(mono, sr, nperseg=8192, noverlap=8192 - max(256, int(sr * dur / 5000)))
    S = 10 * np.log10(S + 1e-12)
    keep_f = (f >= 25) & (f <= 18000)
    ax[1].pcolormesh(t, f[keep_f], S[keep_f], vmin=S.max() - 85, vmax=S.max(), cmap="magma", shading="auto", rasterized=True)
    ax[1].set_yscale("log")
    hop = int(0.05 * sr)
    for (a, b), y in zip(BANDS, filt):
        r = np.sqrt(np.add.reduceat(y**2, np.arange(0, n, hop)) / hop)
        ax[2].plot(np.arange(len(r)) * hop / sr, 20 * np.log10(r + 1e-6), label=f"{a}-{b}", lw=0.8)
    ax[2].set_ylim(-70, 0)
    ax[2].legend(loc="lower left", ncol=6, fontsize=8)
    for a in ax:
        for i, b in enumerate(grid):
            if i % 4 == 0:
                a.axvline(b, color="gray", lw=0.4)
    for i, b in enumerate(grid):
        if i % 4 == 0:
            ax[0].text(b, 1.02, str(i + 1), fontsize=8)
    ax[2].set_xlim(0, dur)
    fig.tight_layout()
    fig.savefig(OUT / f"{name}.png", dpi=60)
    plt.close(fig)


def main():
    exe = patina()
    if (SRC / "make.py").exists():
        r = subprocess.run([sys.executable, "make.py"], cwd=SRC, capture_output=True, text=True)
        (OUT / "make.txt").write_text(r.stdout[-20000:] + r.stderr[-20000:])
        if r.returncode:
            print(r.stdout[-3000:], r.stderr[-3000:])
            sys.exit("make.py failed")
    songs = sorted(SRC.glob("*.song"))
    if not songs:
        sys.exit("no .song in src/")
    bad = 0
    for s in songs:
        wav = OUT / (s.stem + ".wav")
        args = s.with_suffix(".args")                   # e.g. --range m17..m33 --lufs -12
        more = shlex.split(args.read_text()) if args.exists() else []
        r = subprocess.run([exe, "--play", s.name, "--render", str(wav), *more], cwd=SRC, capture_output=True, text=True)
        log = r.stdout + r.stderr
        if s.with_suffix(".stems").exists():            # an empty file: the level of every track
            t = subprocess.run([exe, "--play", s.name, "--render-stems", str(OUT.parent / "stems" / s.stem)],
                               cwd=SRC, capture_output=True, text=True)
            log += "\nTRACKS\n" + t.stdout + t.stderr
        if r.returncode or not wav.exists():
            bad += 1
            (OUT / f"{s.stem}.failed.txt").write_text(log[-20000:])
            print(s.name, "FAILED\n", log[-3000:])
            continue
        try:
            look(s.stem, wav, [] if "--range" in more else clock(s, exe), log)
        except Exception as e:                      # the sound counts more than its picture
            (OUT / f"{s.stem}.look.txt").write_text(f"look failed: {e!r}\n\n{log}")
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(wav), "-c:a", "flac", "-sample_fmt", "s32",
                        str(OUT / (s.stem + ".flac"))], check=True)
        wav.unlink()
        print(s.name, "ok")
    sys.exit(1 if bad else 0)


main()
