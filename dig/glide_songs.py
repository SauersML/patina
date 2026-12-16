"""glide_songs.py CPUS WORKDIR: every song on WORKDIR/old and WORKDIR/new, each with its own build and its own song files.
Which songs change, by how much, and for how many notes the glide starts elsewhere. WORKDIR/keep gets the 8 s around the
largest change, before and after. Exit code 0 only if every song that changes has a note whose glide starts elsewhere."""
import array, concurrent.futures as cf, glob, json, math, os, re, struct, subprocess, sys, tempfile
cpus, work = int(sys.argv[1]), os.path.abspath(sys.argv[2])
STEP = 4800  # 2,400 frames, 50 ms at 48 kHz
FULL = -2.37  # dBFS in the file: 0 dB ahead of the output stage's tanh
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
    """((peak dBFS, LUFS), {(sample, channel, note): the semitone its glide starts from}), or why it doesn't play."""
    tree, exe = trees[which]
    if not os.path.exists(f"{tree}/{f}"):
        return "no such song here"
    r = subprocess.run([exe, f, wav, "--no-normalize", "--threads", "1"], capture_output=True, text=True, errors="replace", cwd=tree)
    if r.returncode or not os.path.exists(wav):
        said = [l for l in r.stderr.splitlines() if l and not l.startswith(("warning", "ON ", "OFF ", "GLIDE ", "LAND "))]
        return " ".join(said[:2])[:160] or f"exit {r.returncode}"
    starts = {(int(a), int(c), int(n)): float(s) for a, c, n, s in re.findall(r"^GLIDE (\d+) (\d+) (\d+) (\S+)$", r.stderr, re.M)}
    for a, c, n in re.findall(r"^LAND (\d+) (\d+) (\d+)$", r.stderr, re.M):
        if (int(a), int(c), int(n)) in starts:
            starts[int(a), int(c), int(n)] = -99.0  # a chord's first note: it doesn't slide on
    m = re.search(r"peak (\S+) dBFS.* (\S+) LUFS", r.stdout)
    return ((float(m[1]), float(m[2])), starts) if m else "it says neither peak nor loudness"


def differ(wavs):
    """((the loudest 50 ms of the difference in dB to the louder render's level, its second, the average), a note on the length),
    or None if they are the same to the bit."""
    raw = [open(p, "rb").read() for p in wavs]
    x, y = (array.array("f", r[44:]) for r in raw)
    if not all(map(math.isfinite, y)):
        raise ValueError("not a number in the new render")
    if raw[0][44:] == raw[1][44:]:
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
    return (db(loud), at, db(math.sqrt(total / n))), note, (x, y)


def with_the_word(f, starts, old_wav, tmp):
    """The new engine and the song with glide_from=any on every gliding track, against the old engine: what's wrong, or ("", its tracks)."""
    tree, exe = trees["new"]
    subprocess.run([exe, f, "--export-events", f"{tmp}/e.json"], capture_output=True, cwd=tree)
    try:
        names = [n for n, c in json.load(open(f"{tmp}/e.json", encoding="utf-8"))["tracks"].items() if any(k[1] == c for k in starts)]
    except (OSError, ValueError):
        return "its tracks can't be read", []
    text = open(f"{tree}/{f}", encoding="utf-8").read()
    for n in names:
        if re.search(rf"^\s*track\s+{re.escape(n)}\s.*\bglide_from=any\b", text, re.M):
            continue
        text, k = re.subn(rf"^(\s*track\s+{re.escape(n)})(?=\s|$)(?!.*\bglide_from=)", r"\1 glide_from=any", text, flags=re.M)
        if k != 1:
            return f"track {n} is there {k} times", names
    twin = f"{f[:-5]}-with-the-word.song"  # next to the song, so that it finds its files
    with open(f"{tree}/{twin}", "w", encoding="utf-8") as w:
        w.write(text)
    said = play("new", twin, f"{tmp}/word.wav")
    os.remove(f"{tree}/{twin}")
    if isinstance(said, str):
        return f"does not play: {said}", names
    same = open(old_wav, "rb").read()[44:] == open(f"{tmp}/word.wav", "rb").read()[44:]
    return "" if same else "still differs", names


def song(f):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        wav = {t: f"{tmp}/{t}.wav" for t in trees}
        said = {t: play(t, f, wav[t]) for t in trees}
        if any(isinstance(s, str) for s in said.values()):
            return f, said, "did not play"
        d = differ([wav["old"], wav["new"]])
        if d is not None:
            head = open(wav["new"], "rb").read(44)
            a = max(0, int((d[0][1] - 4) * 48000)) * 2
            for t, x in zip(trees, d[2]):
                part = x[a:a + 8 * 96000].tobytes()
                with open(f"{keep}/{f.replace('/', '-')[:-5]}-{t}.wav", "wb") as w:
                    w.write(head[:4] + struct.pack("<I", 36 + len(part)) + head[8:40] + struct.pack("<I", len(part)) + part)
            d = (*d[:2], with_the_word(f, said["new"][1], wav["old"], tmp))
        return f, said, d


with cf.ThreadPoolExecutor(cpus) as pool:
    results = list(pool.map(song, files))
bad = 0
same = sum(d is None for _, _, d in results)
moved = [r for r in results if r[2] is not None and r[2] != "did not play"]
gliding = sum(not isinstance(s["old"], str) and bool(s["old"][1]) for _, s, _ in results)
print(f"\n=== {len(files)} songs, {len(stand)} with stand-ins for recordings, {gliding} with glide on for at least one note:"
      f" {same} the same to the bit, {len(moved)} differ")
for f, said, d in results:
    text = open(f"{trees['new'][0]}/{f}", encoding="utf-8").read()
    word = len(re.findall(r"^\s*track\s.*\bglide_from=any\b", text, re.M))
    if word or f.startswith("films/"):
        print(f"KEPT {f}, the word on {word} tracks: {'the same to the bit' if d is None else 'NOT AS EXPECTED, it changes'}")
        bad += d is not None
    if d is None:
        continue
    if d == "did not play":
        ends = {t: s if isinstance(s, str) else "plays" for t, s in said.items()}
        both = isinstance(said["old"], str) and isinstance(said["new"], str)
        print(f"{f}: DID NOT PLAY, old: {ends['old']} | new: {ends['new']}{' (on both, so not ours)' if both else ''}")
        bad += not both
        continue
    ((p0, l0), g0), ((p1, l1), g1) = said["old"], said["new"]
    level = lambda v: "silent" if v <= -60 else f"{v:.1f}"
    (loud, at, mean), note, (wrong_word, names) = d
    print(f"{f}{' (stand-ins)' if f in stand else ''}: {level(l0)} to {level(l1)} LUFS, peak {p0:.2f} to {p1:.2f} dBFS,"
          f" loudest 50 ms {loud:.1f} dB at {at:.2f} s, average {mean:.1f} dB{note}{'  OVER THE LIMIT NOW' if p1 > FULL >= p0 else ''}")
    keys = sorted(set(g0) | set(g1))
    move = [k for k in keys if abs(g0.get(k, -99.0) - g1.get(k, -99.0)) > 0.005]
    wrong = [abs(g0[k] - g1[k]) for k in move if min(g0.get(k, -99.0), g1.get(k, -99.0)) > -99]
    mute = sum(g0.get(k, -99.0) == -99 for k in move)
    print(f"    glide on for {len(keys)} notes; {len(move)} start elsewhere now: {len(wrong)} came from another pitch"
          f"{f' (up to {max(wrong):.1f} semitones off)' if wrong else ''}, {mute} didn't glide before, {len(move) - len(wrong) - mute} no longer glide")
    print(f"    with glide_from=any on {', '.join(names)}: {wrong_word or 'the same to the bit as before'}")
    bad += bool(wrong_word)
    if not move:
        bad += 1
        print("    NOT AS EXPECTED: it changes, and no glide starts elsewhere")
print(f"songs: {'as expected' if not bad else 'NOT AS EXPECTED'}")
sys.exit(1 if bad else 0)
