"""wheel_songs.py CPUS WORKDIR: every song on WORKDIR/old and WORKDIR/new, each with its own build and its own song files.
Exactly five songs may differ. WORKDIR/keep gets both whole renders of those that do. Exit code 0 only if it is those five."""
import array, concurrent.futures as cf, glob, math, os, re, shutil, struct, subprocess, sys, tempfile
cpus, work = int(sys.argv[1]), os.path.abspath(sys.argv[2])
EXPECTED = {f"songs/{n}.song" for n in ("ferris-wheel", "grid-runner", "polaris", "strobe-engine", "tide-engine")}
STEP = 4800  # 2,400 frames, 50 ms at 48 kHz
trees = {t: (f"{work}/{t}", f"{work}/target-{t}/release/examples/bounce") for t in ("old", "new")}
keep = f"{work}/keep"
os.makedirs(keep, exist_ok=True)


def songs(tree):
    return {os.path.relpath(f, tree) for g in ("songs/*.song", "films/*/*.song", "bench/*.song") for f in glob.glob(f"{tree}/{g}")}


files = sorted(songs(trees["old"][0]) | songs(trees["new"][0]))

# Recordings that aren't in the repo get stand-ins: they show whether a song moves, not how it sounds
N = 48000 * 60
tone = array.array("f", [0.4 * math.sin(i * .0288) * (0.6 + 0.4 * math.sin(i * .0004)) + 0.15 * math.sin(i * .0863) for i in range(N)]).tobytes()
flat = array.array("f", [57.0] * N).tobytes()
stand = set()
peaks = {}
for tree, exe in trees.values():
    os.makedirs(f"{tree}/renders", exist_ok=True)
    subprocess.run([trees["old"][1], "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True, cwd=tree)
    for f in files:
        if not os.path.exists(f"{tree}/{f}"):
            continue
        for k, p in re.findall(r"\b(\w+)=(\S+\.wav)", open(f"{tree}/{f}", encoding="utf-8").read()):
            places = {os.path.join(tree, p), os.path.join(tree, os.path.dirname(f), p)}
            if not any(map(os.path.exists, places)):
                stand.add(f)
                d = flat if k == "pitch" else tone
                head = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, 48000, 192000, 4, 32) + b"data" + struct.pack("<I", len(d))
                for q in places:
                    os.makedirs(os.path.dirname(q), exist_ok=True)
                    with open(q, "wb") as w:
                        w.write(head + d)


def play(which, f, wav):
    """(peak dBFS, LUFS), or why it doesn't play."""
    tree, exe = trees[which]
    if not os.path.exists(f"{tree}/{f}"):
        return "no such song here"
    r = subprocess.run([exe, f, wav, "--no-normalize", "--threads", "1"], capture_output=True, text=True, errors="replace", cwd=tree)
    if r.returncode or not os.path.exists(wav):
        said = [l for l in r.stderr.splitlines() if l and not l.startswith("warning")]
        return " ".join(said[:2])[:160] or f"exit {r.returncode}"
    m = re.search(r"peak (\S+) dBFS.* (\S+) LUFS", r.stdout)
    return (float(m[1]), float(m[2])) if m else "it says neither peak nor loudness"


def differ(a, b):
    """dB to the louder render's level: the loudest 50 ms of the difference, where, and its average. None: the same to the bit."""
    raw = [open(p, "rb").read()[44:] for p in (a, b)]
    x, y = (array.array("f", r) for r in raw)
    if not all(map(math.isfinite, y)):
        return "not a number"
    if raw[0] == raw[1]:
        return None
    note = "" if len(x) == len(y) else f", length {len(x) / 96000:.2f} to {len(y) / 96000:.2f} s"
    n = max(len(x), len(y))
    x.extend([0.0] * (n - len(x)))
    y.extend([0.0] * (n - len(y)))
    level = math.sqrt(max(sum(v * v for v in x), sum(v * v for v in y)) / n) or 1e-30
    loud = at = total = 0.0
    for i in range(0, n, STEP):
        p, q = x[i:i + STEP], y[i:i + STEP]
        e = sum((u - v) ** 2 for u, v in zip(p, q))
        total += e
        if math.sqrt(e / len(p)) > loud:
            loud, at = math.sqrt(e / len(p)), i / 96000
    db = lambda v: 20 * math.log10(max(v, 1e-30) / level)
    return f"loudest 50 ms {db(loud):.1f} dB at {at:.2f} s, average {db(math.sqrt(total / n)):.1f} dB{note}"


def kaiser(x):
    s = t = 1.0
    for k in range(1, 40):
        t *= (x / 2 / k) ** 2
        s += t
    return s


# The points a quarter, a half and three quarters of the way between two samples, as in src/mastering.rs
TAPS = 24
BETWEEN = []
for q in range(1, 4):
    at = [k - (TAPS / 2 - 1) - q / 4 for k in range(TAPS)]
    taps = [math.sin(math.pi * x) / x * kaiser(6 * math.sqrt(max(0.0, 1 - (x / (TAPS / 2)) ** 2))) for x in at]
    BETWEEN.append([t / sum(taps) for t in taps])


def true_peak(wav):
    """(dBFS of the highest sample, dBTP at four times the rate, its second), looked for wherever a sample comes within 6 dB of the highest."""
    x = array.array("f", open(wav, "rb").read()[44:])
    top = max(max(x), -min(x)) if x else 0.0
    if top == 0.0:
        return -999.0, -999.0, 0.0
    best, where = top, 0.0
    for side in (0, 1):
        y = array.array("f", [0.0] * TAPS) + x[side::2] + array.array("f", [0.0] * TAPS)
        for i, v in enumerate(y):
            if abs(v) < top / 2:
                continue
            for j in (i - 1, i):  # the gaps before and after this sample
                a = j - TAPS // 2 + 1
                if a < 0 or a + TAPS > len(y):
                    continue
                near = y[a:a + TAPS]
                for taps in BETWEEN:
                    p = abs(sum(s * t for s, t in zip(near, taps)))
                    if p > best:
                        best, where = p, (j - TAPS) / 48000
    return 20 * math.log10(top), 20 * math.log10(best), where


def listened(which, f):
    """What the engine's own listener says: true peak, how much the output stage takes at most, which stage it is."""
    tree, exe = trees[which]
    r = subprocess.run([os.path.join(os.path.dirname(exe), "listen"), f, "--json"], capture_output=True, text=True, errors="replace", cwd=tree)
    m = re.search(r'"true_peak": (\S+),.*?"stage": "(\w+)",.*?"taken_db": (\S+),', r.stdout, re.S)
    return (float(m[1]), float(m[3]), m[2]) if m else None


def song(f):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        wav = {t: f"{tmp}/{t}.wav" for t in trees}
        said = {t: play(t, f, wav[t]) for t in trees}
        if any(isinstance(s, str) for s in said.values()):
            return f, said, "did not play"
        d = differ(wav["old"], wav["new"])
        if d is not None:
            for t in trees:
                peaks[(f, t)] = (true_peak(wav[t]), listened(t, f))
            name = f.replace("/", "-")[:-len(".song")]
            shutil.move(wav["old"], f"{keep}/{name}-before.wav")
            shutil.move(wav["new"], f"{keep}/{name}-after.wav")
        return f, said, d


with cf.ThreadPoolExecutor(cpus) as pool:
    results = list(pool.map(song, files))
bad = 0
moved = {f for f, _, d in results if d is not None and d != "did not play"}
same = [f for f, _, d in results if d is None]
print(f"\n=== {len(files)} songs, {len(stand)} with stand-ins for recordings: {len(same)} the same to the bit, {len(moved)} differ")
for f, said, d in results:
    if d is None:
        continue
    if d == "did not play":
        ends = {t: s if isinstance(s, str) else "plays" for t, s in said.items()}
        both = isinstance(said["old"], str) and isinstance(said["new"], str)
        print(f"{f}: DID NOT PLAY, old: {ends['old']} | new: {ends['new']}{' (on both, so not ours)' if both else ''}")
        bad += not both or f in EXPECTED
        continue
    (p0, l0), (p1, l1) = said["old"], said["new"]
    level = lambda v: "silent" if v <= -60 else f"{v:.1f}"
    print(f"{f}{' (stand-ins)' if f in stand else ''}: {level(l0)} to {level(l1)} LUFS, peak {p0:.1f} to {p1:.1f} dBFS, {d}")
print("\n=== true peaks, whole songs at the engine's own gain: by the WAV | by `listen`, and what the output stage takes at most")
for f in sorted(moved):
    for t in ("old", "new"):
        (sample, tp, where), said = peaks[(f, t)]
        line = "silent" if tp <= -60 else f"{tp:+.2f} dBTP at {where:.2f} s (highest sample {sample:+.2f} dBFS)"
        if said is None:
            bad += 1
        print(f"{f} {t}: {line} | {'DID NOT RUN' if said is None else f'{said[0]:+.2f} dBTP, {said[2]} takes {said[1]:.2f} dB'}")
        if t == "new":
            # (the output stage is a tanh: 0 dB ahead of it is 20 log10(tanh 1) = -2.37 dB behind it)
            fits = max(tp, said[0] if said else tp) <= 20 * math.log10(math.tanh(1))
            before = peaks[(f, "old")][1]
            no_more = said is not None and before is not None and said[1] <= before[1]
            print(f"    {'FITS' if fits or no_more else 'TOO LOUD'}: {'under' if fits else 'over'} 0 dB ahead of the output stage, which takes {'no more' if no_more else 'more'} than before")
if moved != EXPECTED:
    bad += 1
    print(f"NOT AS EXPECTED: too many {sorted(moved - EXPECTED)}, missing {sorted(EXPECTED - moved)}")
print(f"songs: {'as expected' if not bad else 'NOT AS EXPECTED'}")
sys.exit(1 if bad else 0)
