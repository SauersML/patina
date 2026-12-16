"""Real single notes for measuring only (University of Iowa MIS, "any projects, without restrictions").
Keeps 6 s of mono 44.1 kHz per note as .npy; the originals are not kept."""
import warnings; warnings.filterwarnings("ignore")
import aifc, io, os, subprocess, sys
import numpy as np
from scipy.signal import resample_poly
HERE = os.path.dirname(os.path.abspath(__file__)) + "/real"
BASE = "https://theremin.music.uiowa.edu/sound%20files/MIS/Piano_Other/"
FLAT = "C Db D Eb E F Gb G Ab A Bb B".split()
def get(url):
    r = subprocess.run(["curl", "-sSfL", "--retry", "3", "-A", "note-measurer/1.0", url], capture_output=True)
    if r.returncode: print("no", url, r.stderr.decode()[:200], flush=True); return None
    return r.stdout
def pcm(b):
    f = aifc.open(io.BytesIO(b)); n, ch, w, sr = f.getnframes(), f.getnchannels(), f.getsampwidth(), f.getframerate()
    d = np.frombuffer(f.readframes(n), np.uint8).reshape(-1, w)
    x = sum(d[:, i].astype(np.int64) << (8 * (w - 1 - i)) for i in range(w))
    x = np.where(x >= 1 << (8 * w - 1), x - (1 << (8 * w)), x) / float(1 << (8 * w - 1))
    x = x.reshape(-1, ch).mean(1)
    return (x if sr == 44100 else resample_poly(x, 147, 320) if sr == 96000 else resample_poly(x, 44100, sr)), sr
def onset(x):
    e = np.sqrt(np.convolve(x * x, np.ones(256) / 256, "same")); return max(0, int(np.argmax(e > 0.05 * e.max())) - 441)
def save(name, x):
    y = np.zeros(6 * 44100, np.float32); x = x[:len(y)]; y[:len(x)] = x; np.save(f"{HERE}/{name}.npy", y)
for m in range(36, 77):
    out = f"piano-mf-{m}"
    if os.path.exists(f"{HERE}/{out}.npy"): continue
    b = get(f"{BASE}piano/Piano.mf.{FLAT[m % 12]}{m // 12 - 1}.aiff")
    if b:
        x, sr = pcm(b); save(out, x[onset(x):])
print("piano done", flush=True)
for s, r, lo in [("E","E2B2",40),("E","C3B3",48),("A","A2B2",45),("A","C3B3",48),("A","C4E4",60),("D","D3B3",50),("D","C4Ab4",60),("G","G3B3",55),("G","C4B4",60),("B","B3",59),("B","C4B4",60),("B","C5Gb5",72),("_E","E4B4",64),("_E","C5B5",72)]:
    if os.path.exists(f"{HERE}/guitar-raw-{s}-{lo}.npy"): continue
    b = get(f"{BASE}guitar/Guitar.mf.sul{s}.{r}.mono.aif")
    if b:
        x, sr = pcm(b); np.save(f"{HERE}/guitar-raw-{s}-{lo}.npy", x.astype(np.float32)); print(s, r, sr, len(x) / 44100, flush=True)
