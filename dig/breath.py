"""Where does a sung note begin, for `duck_from=vox.level`? Real voices (vocadito, 40 dry solo takes by 29 people,
CC BY 4.0, doi 10.5281/zenodo.5578807), each at the level it was recorded at, through the same smoothing as
inserts::LevelKey. Prints tables; nothing of the takes is kept or passed on.   python breath.py WORKDIR"""
import hashlib, os, re, sys, urllib.request, zipfile
import numpy as np
from scipy.io import wavfile
from scipy.signal import lfilter

W = sys.argv[1]
os.makedirs(W, exist_ok=True)
Z = f"{W}/vocadito.zip"
if not os.path.exists(Z):
    urllib.request.urlretrieve("https://zenodo.org/api/records/5578807/files/vocadito.zip/content", Z)
assert hashlib.md5(open(Z, "rb").read()).hexdigest() == "dea40fd18f14d899643c4ba221b33a46", "the download is damaged"
z = zipfile.ZipFile(Z)
names = [n for n in z.namelist() if "__MACOSX" not in n]
z.extractall(W, names)
takes, pitch = {}, {}
for n in names:
    if m := re.search(r"vocadito_(\d+)\.wav$", n):
        takes[int(m[1])] = f"{W}/{n}"
    if m := re.search(r"vocadito_(\d+)_f0\.csv$", n):
        pitch[int(m[1])] = f"{W}/{n}"
print(len(takes), "takes,", len(pitch), "with a pitch track")
if not pitch:
    print("no pitch tracks under that name; the archive has:", names[:12])
    sys.exit(1)

# a tape track: 0.8 (its own gain) times 0.7 (volts to the bus) before the key hears it, 5.0 dB under the file
TAP = 0.8 * 0.7
EVERY = 16


def level(path):
    rate, x = wavfile.read(path)
    x = x.astype(np.float64) / (1.0 if x.dtype.kind == "f" else 2.0**31 if x.dtype == np.int32 else 32768.0)
    x = (x.mean(1) if x.ndim > 1 else x) * TAP
    k = 1.0 - np.exp(-1.0 / (0.02 * rate))
    square = lfilter([k], [1.0, k - 1.0], x * x)
    return np.arange(0, len(x), EVERY) / rate, 10 * np.log10(np.maximum(square[::EVERY], 1e-12)), 10 * np.log10(np.mean(x * x))


rows, sung_all, rest_all = [], [], []
for i in sorted(set(takes) & set(pitch)):
    t, db, whole = level(takes[i])
    f = np.genfromtxt(pitch[i], delimiter=",")
    f = f[np.isfinite(f).all(1)]
    at = np.clip(np.searchsorted(f[:, 0], t), 0, len(f) - 1)
    sung = f[at, 1] > 0
    # a rest: 0.15 s and more after a sung note and 0.05 s before the next
    hop = t[1] - t[0]
    near = np.convolve(sung, np.ones(int(0.15 / hop)))[: len(sung)] > 0.5
    ahead = np.convolve(sung[::-1], np.ones(int(0.05 / hop)))[: len(sung)][::-1] > 0.5
    rest = ~near & ~ahead & (t > 0.3)
    if sung.sum() * hop < 3:
        print("take", i, "left out: under 3 s are sung")
        continue
    loud, mid, soft = np.percentile(db[sung], [95, 50, 10])
    quiet = np.percentile(db[rest], [50, 90]) if rest.sum() * hop > 0.5 else [np.nan, np.nan]
    rows.append((i, whole, loud, mid, soft, *quiet))
    sung_all.append(db[sung])
    rest_all.append(db[rest] if rest.sum() * hop > 0.5 else np.array([]))

print("\ndBFS as the key hears them; loud, middle, soft: 95, 50 and 10 % of the sung time; rests: 50 and 90 %")
print("take  whole   loud middle   soft | rest50 rest90 | loud-whole loud-soft loud-rest90")
for r in rows:
    print(f"{r[0]:4d} {r[1]:6.1f} {r[2]:6.1f} {r[3]:6.1f} {r[4]:6.1f} | {r[5]:6.1f} {r[6]:6.1f} |"
          f" {r[2] - r[1]:6.1f} {r[2] - r[4]:8.1f} {r[2] - r[6]:8.1f}")
a = np.array(rows)
for name, v in [("loud", a[:, 2]), ("middle", a[:, 3]), ("soft", a[:, 4]), ("rest, 90 %", a[:, 6]), ("loud - whole", a[:, 2] - a[:, 1]),
                ("loud - soft", a[:, 2] - a[:, 4]), ("loud - rest 90 %", a[:, 2] - a[:, 6])]:
    v = v[np.isfinite(v)]
    print(f"{name:18s} over the takes: 10 % {np.percentile(v, 10):6.1f}  middle {np.median(v):6.1f}  90 % {np.percentile(v, 90):6.1f}")



def table(title, settings):
    """settings: (name, duck_level= for each take)"""
    print(f"\n{title}\n             | depth while sung | takes  | depth in the rests")
    print("       span  |  mean     worst  | < half |  mean     worst")
    for name, full in settings:
        for span in (12, 18, 24, 30):
            depth = lambda n, db: np.clip(1 + (db[n] - full[n]) / span, 0, 1).mean()
            s = np.array([depth(n, sung_all) for n in range(len(rows))])
            q = np.array([depth(n, rest_all) for n in range(len(rows)) if len(rest_all[n])])
            print(f"{name:>6s} {span:4d}  | {s.mean():5.2f} {s.min():9.2f}  | {(s < 0.5).sum():6d} | {q.mean():5.2f} {q.max():9.2f}")


table("one duck_level= for everybody", [(str(v), [v] * len(rows)) for v in (-24, -28, -33, -36, -40, -45)])
table("duck_level= so many dB under each take's loud places", [(str(u), [r[2] - u for r in rows]) for u in (10, 14, 18)])
