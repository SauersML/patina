"""highpass_songs.py CPUS KEEP FAULT FIXED BEFORE: every song on three builds, in the current folder (a checkout with its history).
FAULT: main's high-pass, with a log line for each note. FIXED: the repair. BEFORE: the high-pass as it was until 12 December.
Prints two groups: songs last changed before the fault came in, and songs changed since. KEEP gets both renders of what differs audibly."""
import array, collections, concurrent.futures as cf, glob, math, os, re, shutil, struct, subprocess, sys, tempfile
cpus, keep = int(sys.argv[1]), sys.argv[2]
builds = dict(zip(("fault", "fixed", "before"), sys.argv[3:6]))
CAME_IN = 1797129060  # 12 December 2026, 20:31 -0600, when 1398f3b9 was written
STEP = 4800           # 2,400 frames, 50 ms at 48 kHz
files = sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song") + glob.glob("bench/*.song"))
os.makedirs("renders", exist_ok=True)
os.makedirs(keep, exist_ok=True)
subprocess.run([builds["fixed"], "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True)

# Recordings that aren't in the repo get stand-ins (as in whole_songs.sh): they show whether a song moves, not how it sounds
N = 48000 * 60
tone = array.array("f", [0.4 * math.sin(i * .0288) * (0.6 + 0.4 * math.sin(i * .0004)) + 0.15 * math.sin(i * .0863) for i in range(N)]).tobytes()
flat = array.array("f", [57.0] * N).tobytes()
stand = set()
for f in files:
    for k, p in re.findall(r"\b(\w+)=(\S+\.wav)", open(f).read()):
        here = os.path.join(os.path.dirname(f), p)
        if not os.path.exists(p) and not os.path.exists(here):
            stand.add(f)
            d = flat if k == "pitch" else tone
            head = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, 48000, 192000, 4, 32) + b"data" + struct.pack("<I", len(d))
            for q in {p, here}:
                os.makedirs(os.path.dirname(q) or ".", exist_ok=True)
                open(q, "wb").write(head + d)


def changed(path):
    said = subprocess.run(["git", "log", "-1", "--format=%ct %cs", "--", path], capture_output=True, text=True).stdout.split()
    return (int(said[0]), said[1]) if said else (0, "never")


def differ(a, b):
    """dB to the song's own level: the loudest 50 ms of the difference, its average, and its seconds over -35."""
    x, y = (array.array("f", open(p, "rb").read()[44:]) for p in (a, b))
    if len(x) != len(y) or not all(map(math.isfinite, y)):
        return None
    level = math.sqrt(sum(v * v for v in x) / max(len(x), 1)) or 1e-30
    loud = at = total = 0.0
    over = 0
    for i in range(0, len(x), STEP):
        p, q = x[i:i + STEP], y[i:i + STEP]
        if p == q:
            continue
        e = sum((u - v) ** 2 for u, v in zip(p, q))
        total += e
        r = math.sqrt(e / len(p))
        if r > loud:
            loud, at = r, i / 96000
        over += r > level * 10 ** (-35 / 20)
    if total == 0.0:
        return dict(same=True, loud=-999.0, at=0.0, mean=-999.0, over=0.0)
    db = lambda v: 20 * math.log10(max(v, 1e-30) / level)
    return dict(same=False, loud=db(loud), at=at, mean=db(math.sqrt(total / len(x))), over=over * 0.05)


def patches(f):
    """The patch of each track that names one."""
    return {m[1]: m[2] for m in re.finditer(r"^\s*track\s+(\S+)[^#\n]*?\bpatch=(\S+)", open(f).read(), re.M)}


def song(f):
    with tempfile.TemporaryDirectory(dir=os.path.expanduser("~")) as tmp:
        wav, log = {}, ""
        for name, exe in builds.items():
            wav[name] = f"{tmp}/{name}.wav"
            r = subprocess.run([exe, f, wav[name], "--no-normalize", "--threads", "1"], capture_output=True, text=True, errors="replace")
            if r.returncode:
                said = [l for l in r.stderr.splitlines() if l and not l.startswith(("warning", "HPF"))]
                return f, dict(error=f"{name}: " + " ".join(said[:2])[:160])
            if name == "fault":
                log = r.stderr
        out = dict(now=differ(wav["fault"], wav["fixed"]), back=differ(wav["before"], wav["fixed"]))
        if out["now"] is None or out["back"] is None:
            return f, dict(error="another length, or not a number")
        if out["now"]["over"] > 0:
            for name in ("fault", "fixed"):
                shutil.move(wav[name], os.path.join(keep, f"{os.path.splitext(os.path.basename(f))[0]}-{name}.wav"))
    names, notes = collections.defaultdict(set), collections.Counter()
    for line in log.splitlines():
        w = line.split()
        if line.startswith("HPFTRACK ") and len(w) >= 3:
            names[w[1]].add(w[2])
        elif line.startswith("HPFNOTE ") and len(w) == 5:
            real, says = float(w[2]), float(w[3])
            wrong = w[4] == "1" and abs(real / max(says, 1e-3) - 1) > 0.02
            notes[(w[1], round(real) if wrong else None, round(says) if wrong else None)] += 1
    out["tracks"] = collections.defaultdict(list)
    whole = collections.Counter()
    for (channel, real, says), n in notes.items():
        whole[channel] += n
        if real is not None:
            out["tracks"][channel].append((n, real, says))
    out["whole"], out["names"] = whole, {c: "/".join(sorted(s)) for c, s in names.items()}
    return f, out


results, first_use = {}, collections.defaultdict(set)
with cf.ThreadPoolExecutor(cpus) as pool:
    for f, out in pool.map(song, files):
        results[f] = out
show = lambda d: "to the bit" if d["same"] else f"loudest 50 ms {d['loud']:.1f} dB at {d['at']:.2f} s, average {d['mean']:.1f} dB, {d['over']:.2f} s over -35"
groups = {"1: last changed before the fault came in": [], "2: changed since": []}
one, two = groups
for f, out in results.items():
    when, day = changed(f)
    newer = [p for p in sorted(set(patches(f).values())) if changed(f"patches/{p}.patch")[0] >= CAME_IN]
    out["day"], out["newer"] = day, newer
    groups[two if when >= CAME_IN else one].append(f)
bad = 0
for title, songs in groups.items():
    played = [f for f in songs if "error" not in results[f]]
    moved = sorted((f for f in played if not results[f]["now"]["same"]), key=lambda f: -results[f]["now"]["mean"])
    print(f"\n=== GROUP {title}: {len(songs)} songs, {len(moved)} differ, {len(played) - len(moved)} are the same to the bit")
    for f in moved:
        out = results[f]
        print(f"\n{f} ({out['day']}{', stand-ins' if f in stand else ''}{', patches changed since: ' + ' '.join(out['newer']) if out['newer'] else ''})")
        print(f"  the repair against the fault: {show(out['now'])}")
        print(f"  the repair against how it was before 12 December: {show(out['back'])}")
        if out["back"]["over"] > 0:
            print("  LOOK: over -35 dB away from how it was")
        named = patches(f)
        for channel, wrong in sorted(out["tracks"].items(), key=lambda t: -sum(w[0] for w in t[1])):
            name = out["names"].get(channel, f"channel {channel}")
            patch = named.get(name, "-")
            said = ", ".join(f"{n} at {real} Hz instead of {says}" for n, real, says in sorted(wrong, reverse=True)[:4])
            print(f"    {name} (patch {patch}): {sum(w[0] for w in wrong)} of {out['whole'][channel]} notes wrong: {said}")
            if any(real <= 17 < says for _, real, says in wrong):
                first_use[patch].add(f)
    for f in songs:
        if "error" in results[f]:
            bad += 1
            print(f"\n{f}: DID NOT PLAY, {results[f]['error']}")
print("\n=== PATCHES WHOSE HIGH-PASS IS MISSING (the card stands at 16 Hz), and the songs they are in")
for patch, songs in sorted(first_use.items(), key=lambda t: (-len(t[1]), t[0])):
    print(f"  {patch}: {' '.join(sorted(songs))}")
sys.exit(1 if bad else 0)
