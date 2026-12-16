"""What the engine's last stage (a tanh at the plain rate) adds to real songs: songs.py BOUNCE OUT [CPUS] [NAME...]

BOUNCE is built with that stage taken out (nostage.py), so a render holds what goes into it. The 30 seconds of a song that
push it hardest go through the tanh twice: as the engine does it, and at 16 times the rate with clean filters. The
difference below 20 kHz is what has folded, nothing else. How far it sticks out of what the music masks: the ruler of
lab/surf/map.py (Terhardt 1979, Schroeder et al. 1979), here for every tenth of a second. A render is deleted once read.
"""
import json, os, struct, subprocess, sys
os.environ.setdefault("OMP_NUM_THREADS", "1")
from concurrent.futures import ProcessPoolExecutor
import numpy as np

RATE, BLOCK, EDGE, SEC = 48000, 65536, 8768, 48000        # a second in the middle of each block, the edges faded
FRAME, HOP = 4800, 2400
LOUD, OVER = 30, 16


def db(p):
    return 10 * np.log10(np.maximum(p, 1e-30))


class Ruler:
    """map.py's threshold for spectra with bins `width` Hz apart, many at once."""

    def __init__(self, width):
        self.F = np.arange(int(20000 / width)) * width
        z = 13 * np.arctan(0.00076 * self.F) + 3.5 * np.arctan((self.F / 7500) ** 2)
        band = (z * 4).astype(int)
        self.to_bands = (band[:, None] == np.arange(band[-1] + 1)[None, :]).astype(float)
        self.centre = np.arange(band[-1] + 1) / 4 + 0.125
        self.fc = np.interp(self.centre, z, self.F)
        k = self.fc / 1000
        self.quietest = 3.64 * k ** -0.8 - 6.5 * np.exp(-0.6 * (k - 3.3) ** 2) + 1e-3 * k ** 4

    def threshold(self, p, to_spl):
        level = db(p @ self.to_bands) + to_spl
        dz = self.centre[:, None] - self.centre[None, :]
        up = 24 + 230 / self.fc[None, None, :] - 0.2 * level[:, None, :]
        drop = np.where(dz[None] < 0, -27 * dz[None], np.maximum(up, 5) * dz[None])
        t = level[:, None, :] - drop - 14.5 - self.centre[None, None, :]
        return db((10 ** (t / 10)).sum(2) + 10 ** (self.quietest / 10))

    def over(self, wrong, right, to_spl):
        """For each spectrum: how far the worst band of `wrong` sticks out of what `right` masks, dB, and where."""
        wrong = np.where(self.F >= 30, wrong, 0.0)
        out = db(wrong @ self.to_bands) + to_spl - self.threshold(right, to_spl)
        at = out.argmax(1)
        return out[np.arange(len(out)), at], self.fc[at]


RULER = Ruler(RATE / FRAME)
FADE = np.ones(BLOCK)
FADE[:4096] = 0.5 - 0.5 * np.cos(np.pi * np.arange(4096) / 4096)
FADE[-4096:] = FADE[:4096][::-1]
WINDOW = np.blackman(FRAME + 1)[:FRAME]


def clean_tanh(x, over):
    """tanh of what the samples stand for, without anything folding: `over` times the rate, and back."""
    n = len(x)
    wide = np.zeros((n * over // 2 + 1, x.shape[1]), complex)
    wide[:n // 2] = np.fft.rfft(x, axis=0)[:n // 2]
    y = np.tanh(np.fft.irfft(wide, n * over, axis=0) * over)
    back = np.fft.rfft(y, axis=0)[:n // 2 + 1] / over
    return np.fft.irfft(back, n, axis=0)


def spectra(x):
    """Every tenth of a second of the block's second in the middle, both channels, power per bin."""
    f = np.stack([x[EDGE + i * HOP:EDGE + i * HOP + FRAME] for i in range((SEC - FRAME) // HOP + 1)])
    s = np.abs(np.fft.rfft(f * WINDOW[None, :, None], axis=1)) ** 2 / (WINDOW ** 2).sum() / FRAME * 2
    return s.sum(2)[:, :len(RULER.F)]


def analyse(x, many=LOUD):
    """x: what goes into the stage, (samples, 2) at 48 kHz."""
    whole = max(1, len(x) // SEC)
    x = np.concatenate([np.zeros((EDGE, 2)), x.astype(float), np.zeros((SEC + EDGE, 2))])
    # (the cubic term of the tanh is what folds first: its power goes with the sixth)
    push = np.array([(x[EDGE + s * SEC:EDGE + (s + 1) * SEC] ** 6).sum() for s in range(whole)])
    order = np.argsort(push)[::-1][:many]
    wrong, right, taken, power = [], [], 0.0, 0.0
    for s in order:
        b = x[s * SEC:s * SEC + BLOCK] * FADE[:, None]
        today, clean = np.tanh(b), clean_tanh(b, OVER)
        wrong.append(spectra(today - clean)); right.append(spectra(clean))
        taken += ((b - today) ** 2).sum(); power += (b ** 2).sum()
    # how good the yardstick is: 16 times against 32 times, the hardest second
    b = x[order[0] * SEC:order[0] * SEC + BLOCK] * FADE[:, None]
    clean = clean_tanh(b, OVER)
    each = len(wrong[0])
    wrong, right = np.concatenate(wrong), np.concatenate(right)
    row = {"peak": float(np.abs(x).max()), "taken_db": float(db(taken) - db(power)), "seconds": len(order)}
    for spl in (75, 85):
        to_spl = spl - db(right.sum(1).mean())
        o, at = RULER.over(wrong, right, to_spl)
        i = int(o.argmax())
        row[str(spl)] = {"worst": float(o[i]), "hz": float(at[i]), "second": float(order[i // each] + (i % each) * HOP / RATE),
                         "over0": float((o > 0).mean()), "over3": float((o > 3).mean())}
        if spl == 75:
            floor, _ = RULER.over(spectra(clean - clean_tanh(b, 2 * OVER)), spectra(clean), to_spl)
            row["yardstick"] = float(floor.max())
    return row


def read(path):
    raw = open(path, "rb").read()
    kind, channels, rate = struct.unpack("<HHI", raw[20:28])
    assert raw[:4] == b"RIFF" and raw[36:40] == b"data" and (kind, channels, rate) == (3, 2, RATE), (path, kind, channels, rate)
    return np.frombuffer(raw[44:], "<f4").reshape(-1, 2)


def one(job):
    bounce, song, out = job
    name = os.path.basename(song)[:-5]
    wav = os.path.join(out, name + ".wav")
    r = subprocess.run([bounce, song, wav, "--threads", "1", "--no-normalize"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        if r.returncode:
            return {"song": name, "failed": r.stdout.decode(errors="replace").strip().splitlines()[-1:]}
        return {"song": name} | analyse(read(wav))
    except Exception as e:
        return {"song": name, "failed": [repr(e)]}
    finally:
        if os.path.exists(wav):
            os.remove(wav)


def line(r):
    a, b = r["75"], r["85"]
    return (f"{r['song'][:26]:26} {r['peak']:6.2f} {r['taken_db']:7.1f} {a['worst']:+7.1f} {a['hz']:7.0f} {a['second']:7.1f} "
            f"{100 * a['over0']:6.1f} {100 * a['over3']:6.1f}   {b['worst']:+7.1f} {100 * b['over0']:6.1f}   {r['yardstick']:+7.1f}")


HEAD = ("                             peak   taken    dB over      at   second   % of the 30 s    played at 85 dB   yardstick\n"
        "song                      into it      dB   the mask      Hz            over 0  over 3   worst  over 0    16 vs 32")

if __name__ == "__main__":
    bounce, out = sys.argv[1:3]
    cpus = int(sys.argv[3]) if len(sys.argv) > 3 else 4
    names = sys.argv[4:]
    songs = sorted(f"songs/{f}" for f in os.listdir("songs") if f.endswith(".song") and (not names or f[:-5] in names))
    os.makedirs(out, exist_ok=True)
    with ProcessPoolExecutor(cpus) as pool:
        rows = list(pool.map(one, [(bounce, s, out) for s in songs]))
    json.dump(rows, open(f"{out}/songs.json", "w"))
    good = sorted((r for r in rows if "failed" not in r), key=lambda r: -r["taken_db"])
    print(HEAD)
    print("-- the ten the stage takes most from"); [print(line(r)) for r in good[:10]]
    print("-- all others"); [print(line(r)) for r in good[10:]]
    print("-- did not render:", "; ".join(f"{r['song']} {r['failed']}" for r in rows if "failed" in r) or "none")
    print(len(good), "songs measured. Over 3 dB:", ", ".join(r["song"] for r in good if r["75"]["worst"] > 3) or "none")
