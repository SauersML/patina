"""How many sung words does a speech recogniser still find with the default room?   count.py <patina> <old patina> <old source folder> <work folder>

Voices: vocadito (Bittner et al. 2021, CC BY 4.0), the 18 English takes with their written lyrics.
Track: two of Patina's own songs, rendered by the older build from its own versions of them, so that a total
here can be held against the 902, 1034 and 1074 of 1432 words counted with that build.
Every take is heard twice, 6 and 3 dB under the track. The material, the excerpts and the way of counting are those of that count.
"""
import difflib
import hashlib
import os
import re
import subprocess
import sys
import time
import urllib.request
import zipfile

import numpy as np
from scipy.io import wavfile

import chain as C
from chain import SR, db, hp, lufs, resample_poly, un

NEW, OLD, OLD_SRC, W = (os.path.abspath(p) for p in sys.argv[1:5])
os.makedirs(W, exist_ok=True)
T0 = time.time()
LEVELS = (-6, -3)
ENG = set("the a and to you i me my in of is it that be your for on we no so all with this but not when what are was do dont im its have".split())


def say(*a):
    print(f"{time.time() - T0:5.0f}s", *a, flush=True)


def tok(s):
    return re.sub(r"[^a-z ]", " ", s.lower().replace("'", "").replace("\u2019", "")).split()


def rd(p):
    r, x = wavfile.read(p)
    return r, x.astype(np.float64) / (1 if x.dtype.kind == "f" else 2.0 ** 31 if x.dtype == np.int32 else 32768.0)


def material():
    z = W + "/vocadito.zip"
    for wait in (0, 30, 120):
        time.sleep(wait)
        try:
            urllib.request.urlretrieve("https://zenodo.org/api/records/5578807/files/vocadito.zip/content", z)
            break
        except OSError as e:
            say("download:", e)
    assert hashlib.md5(open(z, "rb").read()).hexdigest() == "dea40fd18f14d899643c4ba221b33a46", "the download is damaged"
    f = zipfile.ZipFile(z)
    names = [q for q in f.namelist() if "__MACOSX" not in q]
    f.extractall(W, names)
    audio, text = {}, {}
    for q in names:
        m, k = re.search(r"vocadito_(\d+)\.wav$", q), re.search(r"vocadito_(\d+)_lyrics\.txt$", q)
        if m:
            audio[int(m[1])] = W + "/" + q
        if k:
            text[int(k[1])] = open(W + "/" + q, encoding="utf8", errors="replace").read()
    takes = []
    for i in sorted(audio):
        w = tok(text.get(i, ""))
        if len(w) >= 8 and sum(q in ENG for q in w) / len(w) > 0.2:
            r, x = rd(audio[i])
            x = x.mean(1) if x.ndim > 1 else x
            g = np.gcd(SR, r)
            x = hp(resample_poly(x, SR // g, r // g), 70, 2)
            takes.append(dict(id=i, x=C.fades(x * un(-20 - lufs(x)), 0.01, 0.05), words=w))
    say(len(audio), "takes,", len(takes), "in English,", sum(len(q["words"]) for q in takes), "words")
    return takes


def bounce(program, song, tag, cwd):
    r = subprocess.run([program, "--play", song, "--render", f"{W}/{tag}.wav", "--no-normalize"], cwd=cwd, capture_output=True, text=True)
    lines = [l for l in (r.stdout + r.stderr).splitlines() if re.search("room|warn|error|unknown|clamp", l, re.I)]
    say(f"  {tag}:", r.returncode, *lines[:4])
    assert r.returncode == 0, r.stderr[-500:]
    q, x = rd(f"{W}/{tag}.wav")
    assert q == SR
    return x


def patina(tag, setting):
    open(f"{W}/{tag}.song", "w").write("bpm 140\ntail 3\n" + (f"set {setting}\n" if setting else "") + "track v vocal=dry.wav at=0 \n")
    return bounce(NEW, f"{tag}.song", tag, W)


L = material()
t, parts = 1.0, [np.zeros(SR)]
for q in L:
    q["a"] = int(round(t * SR))
    q["b"] = q["a"] + len(q["x"])
    parts += [q["x"], np.zeros(4 * SR)]
    t = (q["b"] + 4 * SR) / SR
DRY = np.concatenate(parts)
n = len(DRY)
wavfile.write(W + "/dry.wav", SR, DRY.astype(np.float32))
beds = [bounce(OLD, f"songs/{s}.song", "bed_" + s, OLD_SRC) for s in ("strobe-engine", "pressure-lines")]


def backing(seed):
    """an excerpt under every take, about as loud as the song is as a whole"""
    rng, bed = np.random.default_rng(seed), np.zeros((n, 2))
    for i, q in enumerate(L):
        y, m = beds[i % 2], q["b"] - q["a"]
        y = np.concatenate([y] * (1 + (m + SR) // len(y)))
        full, best = lufs(beds[i % 2]), None
        for _ in range(12):
            o = int(rng.integers(0, len(y) - m))
            best = min(best or (9e9, 0), (abs(lufs(y[o:o + m]) - full - 1.0), o))
        z = y[best[1]:best[1] + m]
        bed[q["a"]:q["b"]] = np.stack([C.fades(z[:, c], 0.02, 0.1) for c in (0, 1)], 1) * un(-20 - lufs(z))
    return bed


def fit(x):
    x = x if x.ndim > 1 else np.stack([x, x], 1)
    return np.pad(x[:n], ((0, max(0, n - len(x))), (0, 0)))


def rest(x):
    """what is left after the best copy of the dry voice is taken out, dB against that copy"""
    k, y = np.abs(DRY) > 0, x.mean(1)
    g = (y @ DRY) / (DRY @ DRY)
    return float(db(np.sqrt(np.mean((y - g * DRY)[k] ** 2))) - db(np.sqrt(np.mean((g * DRY)[k] ** 2))))


VOICES = {
    "dry": fit(DRY),
    "no room": fit(patina("none", "reverb_wet=0")),
    "default room": fit(patina("default", "")),
    "full room": fit(patina("full", "reverb_wet=0.3")),
}
for k, x in VOICES.items():
    say(f"{k:13} differs from the dry voice by {rest(x):6.1f} dB")
fifth = fit(patina("fifth", "reverb_wet=0.06"))
say(f"the default against reverb_wet=0.06 written out: largest difference {np.abs(VOICES['default room'] - fifth).max():.6f} at a peak of {np.abs(fifth).max():.3f}")

from faster_whisper import WhisperModel

for wait in (0, 60, 200, 400):
    time.sleep(wait)
    try:
        MODEL = WhisperModel("small.en", device="cpu", compute_type="int8", cpu_threads=os.cpu_count())
        break
    except Exception as e:
        say("model:", type(e).__name__, str(e)[:200])


def hear(y):
    z = resample_poly(np.pad(y.mean(1), (int(0.3 * SR), int(0.7 * SR))), 1, 3)
    z = (z / max(1.0, np.abs(z).max())).astype(np.float32)
    g, _ = MODEL.transcribe(z, language="en", beam_size=2, temperature=0.0, condition_on_previous_text=False, without_timestamps=True, max_new_tokens=140)
    return tok(" ".join(q.text for q in g))


def score(x, bed, level):
    found = []
    for q in L:
        s = slice(q["a"], q["b"] + int(0.3 * SR))
        heard = hear(x[s] * un(-20 + level - lufs(x[q["a"]:q["b"]])) + bed[s])
        found.append(sum(m.size for m in difflib.SequenceMatcher(None, q["words"], heard, False).get_matching_blocks()))
    return np.array(found)


draw = np.random.default_rng(1)
both = {k: 0 for k in VOICES}
for seed, name in ((7, "FIRST, the excerpts of the earlier count"), (8, "SECOND, other excerpts of the same two songs")):
    say(name)
    bed, found = backing(seed), {}
    for k, x in VOICES.items():
        a, b = (score(x, bed, level) for level in LEVELS)
        found[k] = a + b
        both[k] = both[k] + found[k]
        say(f"{k:13} {a.sum():4} + {b.sum():4} = {found[k].sum():5} of {2 * sum(len(q['words']) for q in L)}")
    if seed == 8:
        say("BOTH TOGETHER, of", 4 * sum(len(q["words"]) for q in L))
        found = both
        for k in VOICES:
            say(f"{k:13} {found[k].sum():5}")
    for a, b in (("default room", "no room"), ("default room", "full room"), ("full room", "no room"), ("no room", "dry")):
        d = found[a] - found[b]
        lo, hi = np.percentile([d[draw.integers(0, len(d), len(d))].sum() for _ in range(4000)], [2.5, 97.5])
        say(f"  {a} against {b}: {d.sum():+d} words [{lo:+.0f}, {hi:+.0f}]")
say("done")
