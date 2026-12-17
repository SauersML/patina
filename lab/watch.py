"""watch.py OUT: somebody's first look at the film, taken apart. OUT holds patina-film.mp4, marks.json and eyes.txt.
Writes OUT/watch/: report.txt, one strip of nine pictures for every step, full stills of the steps with words, and sound.txt (every second).
Needs ffmpeg, numpy, Pillow. Reads only; every part stands alone, so one that fails doesn't stop the others."""
import json
import os
import re
import subprocess
import sys
import traceback

import numpy as np
from PIL import Image, ImageDraw

OUT = sys.argv[1]
at = lambda n: os.path.join(OUT, n)
FILM = at("patina-film.mp4")
DIR = at("watch")
os.makedirs(DIR, exist_ok=True)
REPORT = open(os.path.join(DIR, "report.txt"), "w")


def say(*a):
    line = " ".join(str(x) for x in a)
    print(line, flush=True)
    REPORT.write(line + "\n")
    REPORT.flush()


def part(f):
    say("\n== " + f.__doc__)
    try:
        f()
    except Exception:
        say("THIS PART FAILED\n" + traceback.format_exc()[-1500:])


said = json.load(open(at("marks.json")))
began = said["began"]
START = said["marks"][0]["at"] - began + 0.3                 # as in cut.py: the film begins here
MARKS = [(m["at"] - began - START, m["what"], m["still"]) for m in said["marks"]]
FPS = 30
W, H = 320, 180
said_of = subprocess.run(["ffmpeg", "-hide_banner", "-i", FILM], capture_output=True, text=True).stderr
FW, FH = [int(v) for v in re.search(r"Video:.*?\b(\d{3,5})x(\d{3,5})\b", said_of).groups()]
STRIP = FH - int(round(FW * 9 / 16))                         # what is under the 16:9 picture: the strip with the keys
STRIP = STRIP if STRIP >= 8 else 0
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", FILM, "-an", "-vf", f"crop={FW}:{FH - STRIP}:0:0,fps={FPS},scale={W}:{H}:flags=area,format=gray", "-f", "rawvideo", "-"],
                     capture_output=True).stdout
V = np.frombuffer(raw, np.uint8)
V = V[: len(V) // (W * H) * W * H].reshape(-1, H, W).astype(np.int16)
LONG = len(V) / FPS
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", FILM, "-vn", "-ac", "2", "-ar", "48000", "-af", "aresample=async=1:first_pts=0", "-f", "f32le", "-"],
                     capture_output=True).stdout
A = np.frombuffer(raw, np.float32).reshape(-1, 2)
SR = 48000
dB = lambda v: 20 * np.log10(max(float(v), 1e-7))
say(f"the film: {FW}x{FH}, a strip of {STRIP} under the picture; {LONG:.2f} s, {len(V)} pictures at {FPS} a second; sound {len(A) / SR:.2f} s")
say("steps, in seconds of the film: " + " | ".join(f"{t:.1f} {w[:60]}" for t, w, _ in MARKS))


def near(t):
    past = [(x, w) for x, w, _ in MARKS if x <= t + 0.05]
    return f"{t - past[-1][0]:.1f} s after '{past[-1][1][:44]}'" if past else "before everything"


def tiles():
    d = np.abs(np.diff(V, axis=0))
    return d, d.reshape(len(d), 9, H // 9, 16, W // 16).mean(axis=(2, 4))


D, TILE = tiles()
WHOLE = D.mean(axis=(1, 2))


def movement():
    """does the picture jump, flicker or stop?"""
    share = (TILE > 1.2).mean(axis=(1, 2))
    big = share > 0.5
    i, runs = 0, []
    while i < len(big):
        if big[i]:
            j = i
            while j + 1 < len(big) and big[j + 1: j + 5].any():
                j += 1
            runs.append((i, j)); i = j + 1
        else:
            i += 1
    say("the whole picture moves (camera, fades):", " | ".join(f"{a / FPS:.1f} to {(b + 1) / FPS:.1f}" for a, b in runs))
    say("jumps (one picture far more different than its neighbours):")
    n = 0
    for k in range(3, len(WHOLE) - 3):
        around = np.median(np.r_[WHOLE[k - 3:k], WHOLE[k + 1:k + 4]])
        if WHOLE[k] > 4 and WHOLE[k] > 4 * around + 1:
            say(f"  {(k + 1) / FPS:.2f} s: {WHOLE[k]:.1f} against {around:.1f}, {near((k + 1) / FPS)}"); n += 1
    say("  none" if not n else f"  {n} in all")
    say("flicker (a picture that differs from both neighbours, which are alike):")
    back = np.abs(V[2:] - V[:-2]).reshape(-1, 9, H // 9, 16, W // 16).mean(axis=(2, 4))
    hits = [(k, int(((TILE[k] > 5) & (TILE[k + 1] > 5) & (back[k] < 0.25 * np.minimum(TILE[k], TILE[k + 1]))).sum())) for k in range(len(back))]
    hits = [(k, c) for k, c in hits if c >= 2]
    say("  none" if not hits else "  " + " | ".join(f"{(k + 1) / FPS:.2f} s in {c} of 144 fields" for k, c in hits[:25]))
    say("no new picture for longer than 0.12 s while the song plays:")
    dead = WHOLE < 0.004
    i, out = 0, []
    while i < len(dead):
        j = i
        while j < len(dead) and dead[j]:
            j += 1
        if (j - i) / FPS > 0.12:
            out.append(f"{i / FPS:.2f} to {j / FPS:.2f}")
        i = max(j, i + 1)
    say("  " + (" | ".join(out) or "none"))


def waiting():
    """how long does nothing happen but the line moving?"""
    cols = (TILE > 0.8).any(axis=1).sum(axis=1)
    quiet = cols <= 4
    sm = np.convolve(quiet, np.ones(9) / 9, "same") > 0.6
    i, out = 0, []
    while i < len(sm):
        j = i
        while j < len(sm) and sm[j]:
            j += 1
        if (j - i) / FPS > 2:
            out.append((i / FPS, j / FPS))
        i = max(j, i + 1)
    for a, b in out:
        say(f"  {a:.1f} to {b:.1f} ({b - a:.1f} s), {near(a)}")
    say(f"  together {sum(b - a for a, b in out):.0f} of {LONG:.0f} s")


def where():
    """where does something change, second by second? (columns 0-15 from the left, rows 0-8 from the top; two far apart = the eye has to choose)"""
    for s in range(int(LONG)):
        t = TILE[s * FPS:(s + 1) * FPS].max(axis=0)
        ys, xs = np.nonzero(t > 6)
        if not len(xs):
            continue
        groups = []
        for x in sorted(set(xs)):
            if groups and x - groups[-1][-1] <= 1:
                groups[-1].append(x)
            else:
                groups.append([x])
        if len(groups) >= 2 and len(xs) < 100:
            say(f"  {s:3d} s: " + ", ".join(f"columns {g[0]}-{g[-1]} rows {min(ys[np.isin(xs, g)])}-{max(ys[np.isin(xs, g)])}" for g in groups))


high = lambda wide: int(round(wide * FH / FW / 2)) * 2


def frame_at(t, crop, wide, h):
    o = subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{min(max(t, 0), LONG - 0.05):.3f}", "-i", FILM, "-frames:v", "1", "-vf", f"{crop}scale={wide}:{h}:flags=lanczos", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
    return Image.frombytes("RGB", (wide, h), o)


def keys():
    """the strip under the picture: when is something in it, for how long, and can it be read when it's small?"""
    if not STRIP:
        say("  there is no strip"); return
    w, h = 400, max(4, int(round(STRIP / 8)) * 2)
    crop = f"crop={FW}:{STRIP}:0:{FH - STRIP},"
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", FILM, "-an", "-vf", f"{crop}fps={FPS},scale={w}:{h}:flags=area,format=gray", "-f", "rawvideo", "-"], capture_output=True).stdout
    K = np.frombuffer(raw, np.uint8)
    K = K[: len(K) // (w * h) * w * h].reshape(-1, h, w).astype(np.int16)
    light = K.max(axis=(1, 2)) - np.median(K, axis=(1, 2))
    lit = light > 30
    shows, i = [], 0
    while i < len(lit):
        j = i
        while j < len(lit) and lit[j]:
            j += 1
        if j - i >= 3:
            shows.append((i, j))
        i = max(j, i + 1)
    say(f"  something is in it {len(shows)} times, {sum(b - a for a, b in shows) / FPS:.0f} of {LONG:.0f} s; its ground is {np.median(K):.0f} of 255 bright")
    parts = []
    for a, b in shows:                                       # a new word without a pause in between counts as well
        ch = np.flatnonzero(np.abs(np.diff(K[a:b], axis=0)).max(axis=(1, 2)) > 30)
        edges = [a] + [a + 1 + int(c) for q, c in enumerate(ch) if c > 8 and (q == 0 or c - ch[q - 1] > 8)] + [b]
        parts += [(x, y) for x, y in zip(edges, edges[1:]) if y - x >= 3]
    for a, b in parts[:60]:
        m = K[(a + b) // 2]; xs = np.flatnonzero(m.max(axis=0) > np.median(m) + 30)
        say(f"  {a / FPS:.2f} to {b / FPS:.2f} ({(b - a) / FPS:.2f} s), {near(a / FPS)}" + (f", from {xs[0] / w * 100:.0f} to {xs[-1] / w * 100:.0f} % of the width" if len(xs) else ""))
    show = parts[:24]
    if not show:
        return
    big, small = int(round(STRIP / 2)) * 2, max(2, int(round(STRIP * 390 / FW / 2)) * 2)
    sheet = Image.new("RGB", (1600, len(show) * (int(round(big * 1600 / FW / 2)) * 2 + 4)), (90, 90, 90))
    phone = Image.new("RGB", (390, len(show) * (small + 4)), (90, 90, 90))
    bh = int(round(big * 1600 / FW / 2)) * 2
    for q, (a, b) in enumerate(show):
        t = (a + b) / 2 / FPS
        sheet.paste(frame_at(t, crop, 1600, bh), (0, q * (bh + 4)))
        phone.paste(frame_at(t, crop, 390, small), (0, q * (small + 4)))
    sheet.save(os.path.join(DIR, "keys.png")); phone.save(os.path.join(DIR, "keys-phone.png"))


def pictures():
    """strips and stills"""
    def frame(t, wide):
        t = min(max(t, 0), LONG - 0.05)
        h = high(wide)
        o = subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{t:.3f}", "-i", FILM, "-frames:v", "1", "-vf", f"scale={wide}:{h}:flags=lanczos", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
        return Image.frombytes("RGB", (wide, h), o)
    for k, (t, w, still) in enumerate(MARKS):
        wide = 640
        tall = high(wide) + 6
        sheet = Image.new("RGB", (3 * wide + 12, 3 * tall), (0, 0, 0))
        for i in range(9):
            u = t - 0.35 + 0.35 * i
            im = frame(u, wide)
            ImageDraw.Draw(im).text((6, 4), f"{u:.2f}", fill=(255, 255, 255))
            sheet.paste(im, ((i % 3) * (wide + 6), (i // 3) * tall))
        name = re.sub(r"[^a-z0-9]+", "-", w.lower())[:38]
        sheet.save(os.path.join(DIR, f"strip-{k:02d}-{name}.jpg"), quality=72)
        if still:
            soon = 0.25 if still is True else still
            frame(t + soon, 1600).save(os.path.join(DIR, f"full-{k:02d}-{name}.jpg"), quality=88)
    # a phone held upright shows the film 390 points wide; three pixels a point, so this is what the eye gets at one point = one pixel
    steps = [(t + (0.25 if s is True else s), w) for t, w, s in MARKS if s]
    sheet = Image.new("RGB", (3 * 396, ((len(steps) + 2) // 3) * (high(390) + 6)), (0, 0, 0))
    for i, (t, w) in enumerate(steps):
        sheet.paste(frame(t, 390), ((i % 3) * 396, (i // 3) * (high(390) + 6)))
    sheet.save(os.path.join(DIR, "phone.png"))
    say("  written")


def cut(x, lo, hi):
    n = len(x)
    F = np.fft.rfft(x, 2 * n)
    f = np.fft.rfftfreq(2 * n, 1 / SR)
    g = 1 / (1 + (lo / np.maximum(f, 1)) ** 8) if lo else np.ones(len(f))
    if hi:
        g = g / (1 + (f / hi) ** 8)
    return np.fft.irfft(F * g)[:n]


def holes(A):
    """Places where the sound is gone for 2 ms or more between its first and its last note: dropouts, not rests."""
    step = SR // 2000
    top = np.abs(A).max(1)
    n = len(top) // step
    quiet = top[:n * step].reshape(n, step).max(1) < 3e-4
    loud = np.flatnonzero(~quiet)
    if not len(loud):
        return say("  HOLES: no sound at all")
    e = np.flatnonzero(np.diff(np.r_[0, quiet[loud[0]:loud[-1] + 1].astype(int), 0]))
    H = [((a + loud[0]) / 2000, (b - a) / 2) for a, b in zip(e[::2], e[1::2]) if b - a >= 4 and (a + loud[0]) / 2000 < len(A) / SR - 0.3]        # (the last 0.3 s fade out)
    places = sum(1 for i, h in enumerate(H) if i == 0 or h[0] - H[i - 1][0] > 0.5)
    say(f"  HOLES in the sound (2 ms or more): {len(H)} in {places} places, together {sum(h[1] for h in H):.0f} ms, longest {max([h[1] for h in H], default=0):.0f} ms")
    for t, ms in H:
        say(f"    {t:.3f} s: {ms:.1f} ms, {near(t)}")


def sound():
    """the sound: peaks, loudness, low end, clicks"""
    m = A.mean(1).astype(float)
    e = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", FILM, "-vn", "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True).stderr
    say("  " + " ".join(e[e.rfind("Summary:"):].split()))
    short = {int(float(t)): float(v) for t, v in re.findall(r"t:\s*([\d.]+).*?S:\s*(-?[\d.]+)", e)}
    low, mid, high = cut(m, 30, 120), cut(m, 200, 3000), cut(m, 5000, 0)
    with open(os.path.join(DIR, "sound.txt"), "w") as f:
        f.write("second  peak   rms  30-120  200-3000  over 5000  loudness over 3 s\n")
        for s in range(int(len(m) / SR)):
            a, b = s * SR, (s + 1) * SR
            r = lambda x: dB(np.sqrt((x[a:b] ** 2).mean()))
            f.write(f"{s:5d} {dB(np.abs(A[a:b]).max()):6.1f} {r(m):6.1f} {r(low):7.1f} {r(mid):8.1f} {r(high):9.1f} {short.get(s + 1, -99):9.1f}\n")
    say(f"  samples at or over full scale: {(np.abs(A) >= 0.999).sum()}; loudest at {np.abs(A).max(1).argmax() / SR:.2f} s, {dB(np.abs(A).max()):.2f} dB")
    d = np.abs(np.diff(m, 2))
    w = int(0.004 * SR)
    around = np.sqrt(np.convolve(d ** 2, np.ones(w) / w, "same")) + 1e-5
    h = np.flatnonzero((d > 9 * around) & (d > 0.01))
    h = [v for i, v in enumerate(h) if i == 0 or v - h[i - 1] > 900]
    say(f"  possible clicks: {len(h)}", " ".join(f"{v / SR:.3f}" for v in h[:20]))
    holes(A)
    q = np.sqrt(np.add.reduceat(m ** 2, np.arange(0, len(m), SR // 50)) / (SR // 50))
    i, gaps = 0, []
    while i < len(q):
        j = i
        while j < len(q) and q[j] < 1e-3:
            j += 1
        if j - i >= 5:
            gaps.append(f"{i / 50:.2f} to {j / 50:.2f}")
        i = max(j, i + 1)
    say("  silence (under -60 dB, over 0.1 s):", " | ".join(gaps) or "none")


HZ = lambda k: 440 * 2 ** ((k - 69) / 12)
EYES = []
try:
    import gzip
    for line in open(at("eyes.txt")) if os.path.exists(at("eyes.txt")) else gzip.open(at("eyes.txt.gz"), "rt"):
        if line.endswith("\n"):
            EYES.append(json.loads(line))
except Exception as e:
    say("eyes.txt:", e)


def notes():
    """does each note sound when the line reaches it?"""
    m = A.mean(1).astype(float)
    now, seen, bands, born = None, [], {}, {}
    first = True
    for x in EYES:
        t = x["at"] - began - START
        if "bands" in x:
            fresh = {b["name"]: {(round(n[0], 3), n[2]) for n in b["notes"]} for b in x["bands"]}
            for name, ns in fresh.items():
                for n in ns - bands.get(name, set()):
                    born[(name,) + n] = t if not first else -99
            bands, first = fresh, False
        p = x.get("now")
        if p is not None:
            if now is not None and 0 <= p - now[1] < 1.5 and t > now[0]:
                for name, ns in bands.items():
                    for b, k in ns:
                        if now[1] < b <= p or (b == 0 and now[1] == 0):
                            seen.append((now[0] + (t - now[0]) * (b - now[1]) / max(p - now[1], 1e-6), name, b, k))
            elif now is not None and p < now[1] - 4:
                for name, ns in bands.items():
                    for b, k in ns:
                        if b <= p:
                            seen.append((t - (p - b) * 60 / 112, name, b, k))
            now = (t, p)
    say(f"  {len(seen)} times the line goes over a note")
    F = {"tick": (7000, 0), "snap": (1200, 2600), "thud": (30, 90)}
    table = {}
    cache = {}
    for t, name, b, k in seen:
        if t < 0.3 or t > LONG - 0.6:
            continue
        lo, hi = F.get(name, (HZ(k) * 2 ** (-1 / 24), HZ(k) * 2 ** (1 / 24)))
        if name == "floor":
            lo, hi = HZ(k) * 2 * 2 ** (-1 / 24), HZ(k) * 2 * 2 ** (1 / 24)     # the kick sits on its lowest tone, so its octave
        i = int((t - 0.35) * SR)
        x = m[i:i + int(0.75 * SR)]
        if (lo, hi) not in cache:
            cache[(lo, hi)] = 1
        n = len(x)
        G = np.fft.rfft(x, 2 * n); f = np.fft.rfftfreq(2 * n, 1 / SR)
        y = np.fft.irfft(G * ((f > lo) & (f < (hi or 24000))))[:n]
        env = np.sqrt(np.convolve(y ** 2, np.ones(480) / 480, "same"))
        before = env[int(0.25 * SR):int(0.33 * SR)].mean(); after = env[int(0.35 * SR):int(0.50 * SR)].max()
        table.setdefault(name, []).append((t, b, k, dB(after) - dB(before), dB(after), t - born.get((name, b, k), -99)))
    for name, r in table.items():
        up = [q for q in r if q[3] > 3]
        say(f"  {name}: {len(r)} times, louder by over 3 dB at its own pitch in {len(up)}; the others: " + ", ".join(f"{q[0]:.1f} s (beat {q[1]:g}, {q[3]:+.0f} dB, {q[4]:.0f})" for q in r if q[3] <= 3)[:700])
        new = {}
        for q in r:
            if q[5] < 60 and (q[1], q[2]) not in new:
                new[(q[1], q[2])] = q
        if new:
            say("     new in the film, first time the line comes to them: " + ", ".join(f"beat {b:g} key {k}: {q[0]:.1f} s ({q[5]:.1f} s after it appeared, {q[3]:+.0f} dB)" for (b, k), q in list(new.items())[:16]))


part(movement)
part(waiting)
part(where)
part(keys)
part(sound)
part(notes)
part(pictures)
REPORT.close()
