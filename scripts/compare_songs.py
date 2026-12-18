#!/usr/bin/env python3
"""Do two commits play the songs the same? Needs numpy, scipy and soundfile; --part K/N shares the songs out to N machines.

    compare_songs.py test                                    check the measurement on made-up sounds, nothing else
    compare_songs.py play OLD NEW --songs known --part 0/6 --out part-0.json [--takes]
    compare_songs.py tell part-*.json                        one table; exit 1 if there is something to look at

OLD and NEW are checkouts of the two commits, each with its own renderer at OLD/bounce. Each plays the songs and patches of its
own commit, which is what a listener gets. Every song is rendered from its first beat to the end of its tail.

  same      identical to the last sample, or at most -80 dB under the song in the loudest 50 ms of the difference
  MOVES     different, and by how much
  take      with --takes: it moves, but only as far as the old commit moves from itself
  FURTHER   with --takes: it moves further than that, and where

Takes. Oscillators run freely, so a change in the engine can shift phases and nothing else, and then a song is another take of the
same sound. To tell, each side plays the song six times, the engine started up to an eighth of a second earlier each time and the
renders lined up again, from 4 s on. The twelve takes are then sorted into two sixes in all 462 ways. A song is FURTHER if sorting
them by commit separates them more than each of the other 461 ways, and by enough to matter, in one of these:

  tone, 10 s     a third octave (40 Hz to 12 kHz) that is over 1 dB louder or softer on average, over a piece of 10 s
  tone, 1 s      a third octave (100 Hz to 8 kHz) that is over 3 dB louder or softer on average, over 1 s
  loudness       over 1 dB in half a second
  clicks         one more on average, or one in four of the new takes at a place where no old take has any
or if the typical distance between an old and a new take is larger than the largest between two old ones.

Recordings that aren't in the repo: what the repo's own scripts can make without a voice model is made (the pitch lines of
nevernotbecoming and compound-eyes, kite-weather's kit, bench/take.song). For the rest a stand-in plays, the voice box singing
bench/take.song over and over. The table names those songs: they show whether something moves, not how the song sounds.
"""
import argparse, concurrent.futures as cf, glob, importlib.util, itertools, json, os, re, subprocess, sys, tempfile
import numpy as np
from scipy import signal
from scipy.io import wavfile

# The pieces that keep the sound they have
KNOWN = [f"songs/{s}.song" for s in ("last-warm-room", "nevernotbecoming", "aphelion", "claude-drive", "filament", "the-next-chapter")] + \
        [f"films/{s}/{s}.song" for s in ("bird", "grain", "ice", "thread", "water")]
STARTS = (0, 1009, 2203, 3301, 4507, 5903)  # samples
SR = 48000
THIRDS = 1000 * 2 ** (np.arange(-14, 12) / 3)
HIGH = signal.butter(4, 8000, "highpass", fs=SR, output="sos")
db = lambda power: 10 * np.log10(np.maximum(power, 1e-20))


# ---- recordings

def recordings(tree, song):
    with open(os.path.join(tree, song), encoding="utf-8") as f:
        return re.findall(r"\b(\w+)=(renders/\S+\.wav)", f.read())


def script(tree, name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), f"{tree}/scripts/{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def pitch_lines(tree, name):
    """The melody as the song's own script writes it; it needs no voice for that."""
    m = script(tree, name)
    spb = 60 / m.BPM
    if name == "compound-eyes":
        return m.build_pitch(spb, m.SLOT_BEATS * spb), m.RATE
    return m.build_pitch(spb, sum(int(round(m.parse(e)[0] * spb * m.RATE)) for e in m.SCORE)), m.RATE


def lay_out(old, new, songs):
    """Fill renders/ for these songs, the same files for both sides. Returns, for each song, the recordings that are stand-ins."""
    os.makedirs(f"{old}/renders", exist_ok=True)
    if not os.path.exists(f"{new}/renders"):
        os.symlink(os.path.abspath(f"{old}/renders"), f"{new}/renders")
    wanted = {}
    for tree in (old, new):
        for song in songs:
            if os.path.exists(f"{tree}/{song}"):
                wanted.setdefault(song, set()).update(recordings(tree, song))
    names = {p for v in wanted.values() for _, p in v}
    if not names:
        return {}
    subprocess.run([f"{old}/bounce", "bench/take.song", "renders/bench-take.wav", "--no-normalize"], cwd=old, check=True, capture_output=True)
    if any(p.startswith("renders/kite-kit/") for p in names):
        subprocess.run([sys.executable, "scripts/kite-weather-kit.py", "--patina", os.path.abspath(f"{old}/bounce")], cwd=old, check=True, capture_output=True)
    for name, path in (("nevernotbecoming", "renders/nevernot-pitch.wav"), ("compound-eyes", "renders/compound-eyes-pitch.wav")):
        if path in names:
            line, rate = pitch_lines(old, name)
            wavfile.write(f"{old}/{path}", rate, line.astype(np.float32))
    rate, take = wavfile.read(f"{old}/renders/bench-take.wav")
    take = take if take.ndim == 1 else take.mean(axis=1).astype(take.dtype)
    stands = {}
    for song, uses in wanted.items():
        for key, path in sorted(uses):
            if not os.path.exists(f"{old}/{path}") or path in stands.get("", ()):
                stands.setdefault(song, []).append(os.path.basename(path))
                stands.setdefault("", set()).add(path)
                seconds = 60 if key == "sample" else 330
                line = np.full(seconds * rate, 57, np.float32) if key == "pitch" else np.resize(take, seconds * rate)
                os.makedirs(os.path.dirname(f"{old}/{path}"), exist_ok=True)
                if not os.path.exists(f"{old}/{path}"):
                    wavfile.write(f"{old}/{path}", rate, line)
    stands.pop("", None)
    return stands


# ---- one render against another

def render(tree, song, wav, *more):
    r = subprocess.run([os.path.abspath(f"{tree}/bounce"), song, wav, "--no-normalize", "--threads", "1", *more], cwd=tree, capture_output=True, text=True)
    return None if r.returncode == 0 else (" ".join(r.stderr.split()) or f"exit {r.returncode}")[-300:]


def read(wav):
    rate, x = wavfile.read(wav)  # (not mapped: on a network disk an open file can't be deleted with its folder)
    assert rate == SR and x.dtype == np.float32 and x.ndim == 2, (wav, rate, x.dtype, x.shape)
    return x


def differ(x, y):
    """How two renders differ: a word (same, MOVES, LENGTH, BROKEN) and the details."""
    if len(x) != len(y):
        return "LENGTH", f"{len(x) / SR:.2f} s and {len(y) / SR:.2f} s"
    if not np.isfinite(y).all():
        return "BROKEN", "a sample that is not a number"
    if np.array_equal(x, y):
        return "same", "to the last sample"
    step = SR // 20
    parts = [(i, x[i:i + step].astype(float), y[i:i + step].astype(float)) for i in range(0, len(x), step)]
    own = np.sqrt(sum(float((a * a).sum()) for _, a, _ in parts) / x.size)
    peak = float(np.abs(x).max())
    off = np.array([(i / SR, np.sqrt(np.mean((b - a) ** 2)), np.abs(b - a).max()) for i, a, b in parts])
    level = 2 * db(np.maximum(off[:, 1], 1e-15) / max(own, 1e-15))
    k, moved = int(level.argmax()), np.flatnonzero(off[:, 2])
    said = (f"loudest 50 ms of the difference {level[k]:.1f} dB to the song, at {off[k, 0]:.2f} s; worst sample {2 * db(off[:, 2].max() / max(peak, 1e-15)):.1f} dB to the peak; "
            f"{(level > -35).sum() / 20:.2f} s above -35; from {off[moved[0], 0]:.2f} to {off[moved[-1], 0] + .05:.2f} s")
    return "same" if level[k] < -80 else "MOVES", said


# ---- takes

def spectra(x, window, centres):
    """Power in each third octave, one row for every half window, both channels together."""
    hann, freq = np.hanning(window)[:, None], np.fft.rfftfreq(window, 1 / SR)
    edges = [(np.searchsorted(freq, c * 2 ** (-1 / 6)), np.searchsorted(freq, c * 2 ** (1 / 6))) for c in centres]
    out = []
    for i in range(0, len(x) - window + 1, window // 2):
        p = (np.abs(np.fft.rfft(x[i:i + window].astype(float) * hann, axis=0)) ** 2).mean(axis=1) * 2 / (window * (hann ** 2).sum())
        out.append([p[a:b].sum() for a, b in edges])
    return np.array(out)


def pieces(power, n):
    """The mean of every n rows, a last piece of at least half that included."""
    return np.array([power[i:i + n].mean(axis=0) for i in range(0, max(len(power) - n // 2, 1), n)])


def clicks(x):
    """Every ms that stands 25 dB above the 50 around it, over 8 kHz. In ms."""
    high = np.abs(signal.sosfilt(HIGH, x.astype(float), axis=0)).max(axis=1)
    n, ms = len(high) // 48, 48
    e = db((high[:n * ms].reshape(n, ms) ** 2).mean(axis=1))
    around = np.median(np.lib.stride_tricks.sliding_window_view(np.pad(e, 25, mode="edge"), 51), axis=1)
    hits = np.flatnonzero((e > around + 25) & (e > -90))
    return [int(k) for i, k in enumerate(hits) if i == 0 or k - hits[i - 1] > 3]


def features(x):
    """All that is kept of one take."""
    long, short = spectra(x, 16384, THIRDS), spectra(x, 12000, THIRDS[4:-2])
    half = np.square(x[:len(x) // 24000 * 24000], dtype=float).reshape(-1, 48000).mean(axis=1)
    return {"tone, 10 s": db(pieces(long, 59)), "tone, 1 s": db(pieces(short, 8)), "loudness": db(half)[:, None], "clicks": clicks(x)}


def judge(old, new, begin=0):
    """Are these new takes, all from `begin` s on, further from the old ones than old ones are from each other? (reasons, details)"""
    n, all_ = len(old), old + new
    splits = np.array([[k in side for k in range(2 * n)] for side in itertools.combinations(range(2 * n), n) if 0 in side])
    mine = int(np.flatnonzero(splits[:, :n].all(axis=1))[0])
    others = np.arange(len(splits)) != mine
    why, info = [], []

    def separated(name, floor, quiet, where):
        """The largest |mean of one six - mean of the other| in standard errors, over all cells where it is more than the floor."""
        x = np.array([t[name] for t in all_])
        counts = x[:n].mean(axis=0) > (x[:n].mean(axis=0).max(axis=1, keepdims=True) if x.shape[2] > 1 else x[:n].mean(axis=0).max()) - quiet
        loud = db((10 ** (x[:n].mean(axis=0) / 10)).sum(axis=1))
        counts &= (loud > loud.max() - 50)[:, None]
        x = x[:, counts]
        first = splits @ x / n
        rest = x.sum(axis=0) / n - first
        spread = np.sqrt(np.maximum((x ** 2).sum(axis=0) - n * (first ** 2 + rest ** 2), 0) / (2 * n - 2) * 2 / n)
        gap = rest - first
        t = np.where(np.abs(gap) > floor, np.abs(gap) / np.maximum(spread, .05), 0)
        best = t.max(axis=1)
        cells = np.argwhere(counts)
        far = np.abs(gap[mine]).argmax()
        info.append(f"{name}: at most {gap[mine][far]:+.1f} dB on average (sorted at random up to {np.abs(gap[others]).max():.1f})")
        if best[mine] > best[others].max():
            k = int(t[mine].argmax())
            why.append(f"{name}: {gap[mine][k]:+.1f} dB {where(*cells[k])}")

    separated("tone, 10 s", 1, 50, lambda i, b: f"at {THIRDS[b]:.0f} Hz from {begin + i * 59 * 8192 / SR:.0f} s")
    separated("tone, 1 s", 3, 20, lambda i, b: f"at {THIRDS[4 + b]:.0f} Hz from {begin + i:.0f} s")
    separated("loudness", 1, 50, lambda i, b: f"at {begin + i / 2:.1f} s")
    hits = [t["clicks"] for t in all_]
    count = np.array([len(h) for h in hits], float)
    gap = (count.sum() - 2 * (splits @ count)) / n
    info.append(f"clicks: {count[:n].mean():.1f} and {count[n:].mean():.1f} a take")
    if gap[mine] >= 1 and gap[mine] > np.abs(gap[others]).max():
        why.append(f"clicks: {gap[mine]:.1f} more a take")
    near = lambda h, at: any(abs(k - at) <= 5 for k in h)
    fresh = sorted({at for h in hits[n:] for at in h if sum(near(g, at) for g in hits[n:]) >= 4 and not any(near(g, at) for g in hits[:n])})
    fresh = [k for i, k in enumerate(fresh) if i == 0 or k - fresh[i - 1] > 5]
    if fresh:
        why.append("clicks: new at " + ", ".join(f"{begin + k / 1000:.3f} s" for k in fresh[:6]))
    x = np.array([t["tone, 1 s"] for t in all_])
    top = x[:n].mean(axis=0)
    counts = top > top.max(axis=1, keepdims=True) - 20
    apart = lambda a, b: float(np.sqrt(np.mean((x[a] - x[b])[counts] ** 2)))
    own = [apart(a, b) for a, b in itertools.combinations(range(n), 2)]
    cross = [apart(a, b) for a in range(n) for b in range(n, 2 * n) if b - n != a]
    info.insert(0, f"typical distance old to old {np.median(own):.2f} dB (up to {max(own):.2f}), old to new {np.median(cross):.2f}")
    if np.median(cross) > max(own):
        why.insert(0, f"distance: {np.median(cross):.2f} dB, two old takes at most {max(own):.2f}")
    return why, info


def takes(old, new, song, seconds, folder, pool):
    begin = 4 if seconds > 12 else 1
    def one(side, tree, start):
        wav = f"{folder}/{side}-{start}.wav"
        bad = render(tree, song, wav, "--range", f"{begin}s..", "--preroll", repr((round((begin - .5) * SR) + start) / SR))
        if bad:
            raise RuntimeError(f"{song}, {side}, start {start}: {bad}")
        f = features(read(wav))
        os.remove(wav)
        return f
    jobs = [[pool.submit(one, side, tree, s) for s in STARTS] for side, tree in (("old", old), ("new", new))]
    a, b = ([j.result() for j in side] for side in jobs)
    why, info = judge(a, b, begin)
    return why, [f"six takes a side, from {begin} s to the end"] + info


# ---- the check of the measurement itself

def made_up(rng, change=None):
    """30 s of two notes of detuned saws with free phases: every call is another take of the same sound."""
    t = np.arange(30 * SR) / SR
    x = np.zeros((len(t), 2))
    for f in (110, 164.8):
        for cents in (-6, 5):
            g = f * 2 ** (cents / 1200)
            phase = rng.uniform(0, 1, 2)
            for c in range(2):
                x[:, c] += .05 * signal.sawtooth(2 * np.pi * (g * t + phase[c]))
    x = signal.sosfilt(signal.butter(6, 5000, fs=SR, output="sos"), x, axis=0) + 1e-4 * rng.standard_normal(x.shape)
    if change:
        change(x)
    return x.astype(np.float32)


def test():
    rng = np.random.default_rng(5)

    def band(a, b, f, gain):
        sos = signal.butter(2, (f / 1.2, f * 1.2), "bandpass", fs=SR, output="sos")
        def change(x):
            x[a * SR:b * SR] += (10 ** (gain / 20) - 1) * signal.sosfiltfilt(sos, x, axis=0)[a * SR:b * SR]
        return change

    def softer(x):
        x[12 * SR:13 * SR] *= 10 ** (-4 / 20)

    def click(x):
        x[17 * SR:17 * SR + 3] += .3

    old = [features(made_up(rng)) for _ in range(6)]
    for name, change, word in (("another six takes", None, None), ("2 dB more at 1 kHz from 10 to 20 s", band(10, 20, 1000, 2), "tone, 10 s"),
                               ("7 dB more at 2.5 kHz from 15 to 17 s", band(15, 17, 2500, 7), "tone, 1 s"), ("4 dB softer from 12 to 13 s", softer, "loudness"), ("a click at 17 s", click, "clicks")):
        why, info = judge(old, [features(made_up(rng, change)) for _ in range(6)])
        print(f"self-test, {name}: {'; '.join(why) or 'only another take'}\n    {'; '.join(info)}", flush=True)
        assert (not why) if word is None else any(w.startswith(word) for w in why), name
    x = made_up(rng)
    y = x.copy()
    assert differ(x, y)[0] == "same" and differ(x, y[:-1])[0] == "LENGTH"
    y[SR:SR + 2400] += 1e-6
    assert differ(x, y)[0] == "same" and "from 1.00 to 1.05 s" in differ(x, y)[1], differ(x, y)
    y[SR:SR + 2400] += .01
    assert differ(x, y)[0] == "MOVES", differ(x, y)
    y[5] = np.nan
    assert differ(x, y)[0] == "BROKEN"
    print("self-test: fine", flush=True)


# ---- the commands

def everything(tree):
    said = subprocess.run(["git", "ls-files", "*.song"], cwd=tree, check=True, capture_output=True, text=True).stdout.split()
    return set(said)


def play(a):
    test()
    has = [everything(a.old), everything(a.new)]
    songs = KNOWN if a.songs == "known" else sorted(has[0] | has[1])
    k, n = map(int, a.part.split("/"))
    mine = songs[k::n]
    stands = lay_out(a.old, a.new, mine)
    rows, cpus = [], len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count() or 4

    def pair(song):
        row = {"song": song, "stands": stands.get(song, []), "word": "", "said": "", "more": []}
        if not (song in has[0] and song in has[1]):
            row.update(word="NEW" if song in has[1] else "GONE", said="only in the new commit" if song in has[1] else "only in the old commit")
            return row
        row["edited"] = open(f"{a.old}/{song}", "rb").read() != open(f"{a.new}/{song}", "rb").read()
        with tempfile.TemporaryDirectory(dir=a.tmp) as folder:
            wavs = [f"{folder}/{s}.wav" for s in ("old", "new")]
            bad = [render(t, song, w) for t, w in zip((a.old, a.new), wavs)]
            if bad[0] or bad[1]:
                row.update(word="BROKEN" if not bad[0] else "PLAYS NOW" if not bad[1] else "SILENT", said=bad[1] or bad[0])
                return row
            x, y = map(read, wavs)
            row["seconds"] = len(x) / SR
            row["word"], row["said"] = differ(x, y)
        return row

    with cf.ThreadPoolExecutor(cpus) as pool:
        for row in pool.map(pair, mine):
            rows.append(row)
            print(f"{row['word']:9s} {row['song']}  {row['said']}", flush=True)
        for row in rows:
            if a.takes and row["word"] == "MOVES":
                with tempfile.TemporaryDirectory(dir=a.tmp) as folder:
                    why, row["more"] = takes(a.old, a.new, row["song"], row["seconds"], folder, pool)
                row["word"] = "FURTHER" if why else "take"
                row["said"] = ("; ".join(why) + ". " if why else "") + row["said"]
                print(f"{row['word']:9s} {row['song']}  {row['said']}\n          " + "\n          ".join(row["more"]), flush=True)
    with open(a.out, "w") as f:
        json.dump({"of": len(songs), "rows": rows}, f)


def tell(files):
    parts = [json.load(open(f)) for f in files]
    rows = sorted((r for p in parts for r in p["rows"]), key=lambda r: (r["word"] in ("same", "take"), r["word"], r["song"]))
    of = parts[0]["of"] if parts else 0
    good = [r for r in rows if r["word"] in ("same", "take", "NEW", "SILENT", "PLAYS NOW")]
    exact = sum(r["said"] == "to the last sample" for r in rows)
    count = lambda word: sum(r["word"] == word for r in rows)
    lines = [f"**{len(rows)} of {of} songs compared: {exact} the same to the last sample, {count('same') - exact} under -80 dB, {count('take')} only another take, {len(rows) - len(good)} to look at.** Measured; nobody has listened.", "",
             "| song | | how far apart | recordings that are stand-ins |", "|---|---|---|---|"]
    for r in rows:
        said = r["said"] + (" (the song's own file was edited)" if r.get("edited") else "") + "".join(f"<br>{m}" for m in r["more"])
        lines.append(f"| {r['song'].removesuffix('.song')} | {r['word']} | {said.replace('|', '/')} | {', '.join(r['stands'])} |")
    text = "\n".join(lines)
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write(text + "\n")
    if not parts or len(rows) != of:
        sys.exit("STOP: a part is missing, so this isn't an answer yet")
    sys.exit(1 if len(good) < len(rows) else 0)


if __name__ == "__main__":
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = top.add_subparsers(dest="do", required=True)
    sub.add_parser("test")
    p = sub.add_parser("play")
    p.add_argument("old")
    p.add_argument("new")
    p.add_argument("--songs", choices=("known", "all"), default="known")
    p.add_argument("--part", default="0/1", help="K/N: every Nth song, beginning with the Kth")
    p.add_argument("--takes", action="store_true")
    p.add_argument("--out", default="part.json")
    p.add_argument("--tmp", default=None)
    t = sub.add_parser("tell")
    t.add_argument("files", nargs="+")
    a = top.parse_args()
    test() if a.do == "test" else play(a) if a.do == "play" else tell(a.files)
