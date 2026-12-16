"""notes_list.py CPUS WORKDIR: every note of every gliding track, from the engine: what its slide starts from before and after the change.

WORKDIR/old and WORKDIR/new are the two trees, each with its own build that tells its notes (own_break.py tell). Leaves
WORKDIR/lists/SONG.txt, one line a note, and prints one line a track, judged by golden-ears' rule:
  smeared: not within 25 cents of its pitch before half its length is over
  counted per hit: notes struck at once are one, and doubles that are cut off at once (no length) are left out
  remedy:  the largest `glide` with which at most 1 in 10 of the track's notes is smeared
Exit code 0 only if every song that plays gave the same notes in both trees and every repaired slide starts at the track's last note."""
import array, collections, concurrent.futures as cf, glob, json, math, os, re, struct, subprocess, sys, tempfile
cpus, work = int(sys.argv[1]), os.path.abspath(sys.argv[2])
RATE = 48000
trees = {t: (f"{work}/{t}", f"{work}/target-{t}/release/examples/bounce") for t in ("old", "new")}
os.makedirs(f"{work}/lists", exist_ok=True)
files = sorted({os.path.relpath(f, trees["new"][0]) for g in ("songs/*.song", "films/*/*.song", "bench/*.song") for f in glob.glob(f"{trees['new'][0]}/{g}")})

# Recordings that aren't in the repo get stand-ins: their notes are the song's own all the same
N = RATE * 60
tone = array.array("f", [0.4 * math.sin(i * .0288) for i in range(N)]).tobytes()
flat = array.array("f", [57.0] * N).tobytes()
for tree, exe in trees.values():
    os.makedirs(f"{tree}/renders", exist_ok=True)
    subprocess.run([trees["old"][1], "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True, cwd=tree)
    for f in files:
        if not os.path.exists(f"{tree}/{f}"):
            continue
        for k, p in re.findall(r"\b(\w+)=(\S+\.wav)", open(f"{tree}/{f}", encoding="utf-8").read()):
            places = {os.path.join(tree, p), os.path.join(tree, os.path.dirname(f), p)}
            if not any(map(os.path.exists, places)):
                d = flat if k == "pitch" else tone
                head = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, RATE, 4 * RATE, 4, 32) + b"data" + struct.pack("<I", len(d))
                for q in places:
                    os.makedirs(os.path.dirname(q), exist_ok=True)
                    with open(q, "wb") as w:
                        w.write(head + d)

NAMES = "C C# D D# E F F# G G# A A# B".split()


def name(st):
    """Semitones from A440 as a note: A2, or A2+14c."""
    k = round(st)
    cents = round((st - k) * 100)
    return f"{NAMES[(k + 69) % 12]}{(k + 69) // 12 - 1}" + (f"{cents:+d}c" if cents else "")


def listen(t, f, tmp):
    """The notes a tree starts: [sample, channel, semitones, start or None, glide, mono, end or None], or why it doesn't play."""
    tree, exe = trees[t]
    wav = f"{tmp}/{t}.wav"
    r = subprocess.run([exe, f, wav, "--no-normalize", "--threads", "1"], capture_output=True, text=True, errors="replace", cwd=tree)
    if r.returncode or not os.path.exists(wav):
        said = [l for l in r.stderr.splitlines() if l and not l.startswith(("warning", "ON ", "OFF ", "GLIDE ", "LAND "))]
        return " ".join(said[:2])[:160] or f"exit {r.returncode}"
    os.remove(wav)
    # A bounce is rendered while the song loads, on an engine of its own: the song itself is what comes after the last step back in time
    last, notes, open_ = -1, [], collections.defaultdict(collections.deque)
    for l in r.stderr.splitlines():
        w = l.split()
        if w and w[0] == "LAND":  # the note struck then was a chord's first: it stops sliding
            for n in reversed(notes):
                if n[:2] == [int(w[1]), int(w[2])]:
                    n[3] = None
                    break
            continue
        if not w or w[0] not in ("ON", "OFF"):
            continue
        at, ch, key = int(w[1]), int(w[2]), int(w[3])
        if at < last:
            notes, open_ = [], collections.defaultdict(collections.deque)
        last = at
        if w[0] == "ON":
            start = float(w[5])
            n = [at, ch, key - 69 + float(w[4]) / 100, None if start == -99 else start, float(w[6]), w[7] == "1", None]
            notes.append(n)
            open_[ch, key].append(n)
        elif open_[ch, key]:
            open_[ch, key].popleft()[6] = at
    return notes


def song(f):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        new = listen("new", f, tmp)
        if isinstance(new, str) or not any(n[4] >= 1e-3 for n in new):
            return f, new, None, {}
        old = listen("old", f, tmp)
        subprocess.run([trees["new"][1], f, "--export-events", f"{tmp}/e.json"], capture_output=True, cwd=trees["new"][0])
        try:
            tracks = {}
            for n, c in json.load(open(f"{tmp}/e.json", encoding="utf-8"))["tracks"].items():
                tracks[c] = f"{tracks[c]}+{n}" if c in tracks else n  # vox tracks share a channel
        except (OSError, ValueError):
            tracks = {}
        return f, new, old, tracks


def slide(n):
    """How far and how long: (semitones, seconds), or (0, 0)."""
    if n[3] is None or n[4] < 1e-3:
        return 0.0, 0.0
    far = min(abs(n[3] - n[2]), 60.0)
    return far, far / 12 * n[4]


def smeared(n, length):
    far, _ = slide(n)
    return far > 0.25 and (far - 0.25) / 12 * n[4] > length / 2


with cf.ThreadPoolExecutor(cpus) as pool:
    results = list(pool.map(song, files))
bad = still = 0
print("track: hits | smeared before -> after | slides longer than a quarter of the note, before -> after | notes that slide, before -> after | glide | remedy")
for f, new, old, tracks in results:
    if isinstance(new, str) or isinstance(old, str):
        print(f"\n{f}: DOES NOT PLAY: {new if isinstance(new, str) else old}")
        continue
    if old is None:
        still += 1
        continue
    if [n[:3] + n[4:] for n in old] != [n[:3] + n[4:] for n in new]:
        print(f"\n{f}: NOT AS EXPECTED: the two trees don't start the same notes ({len(old)} and {len(new)})")
        bad += 1
        continue
    print(f"\n{f}")
    lines = []
    by = collections.defaultdict(list)
    for i, n in enumerate(new):
        by[n[1]].append(i)
    for ch, idx in sorted(by.items()):
        if not any(new[i][4] >= 1e-3 for i in idx):
            continue
        track = tracks.get(ch, f"channel {ch}")
        text = open(f"{trees['new'][0]}/{f}", encoding="utf-8").read()
        old_way = any(re.search(rf"^\s*track\s+{re.escape(n)}\s.*\bglide_from=any\b", text, re.M) for n in track.split("+"))
        hits = set()
        end = max(max(n[6] or n[0] for n in new), 1)
        count = collections.Counter()
        limits, glides, astray = [], set(), 0
        for k, i in enumerate(idx):
            a, b = old[i], new[i]
            stop = b[6] if b[6] is not None else end
            if b[5] and k + 1 < len(idx):
                stop = min(stop, new[idx[k + 1]][0])  # one voice: the next note takes the pitch away
            if stop <= b[0]:
                continue
            hits.add(b[0])
            length = (stop - b[0]) / RATE
            before = new[idx[k - 1]] if k else None
            (fa, ta), (fb, tb) = slide(a), slide(b)
            sa, sb = smeared(a, length), smeared(b, length)
            count.update({"smeared0": sa, "smeared1": sb, "slides0": fa > 0, "slides1": fb > 0, "slow0": ta > length / 4, "slow1": tb > length / 4})
            glides.add(round(b[4], 4))
            if fb > 0.25:
                limits.append(length / 2 * 12 / (fb - 0.25) / b[4])
            # right: at this track's own last note (one voice may have fallen back to a key still held)
            if old_way:
                astray += a[3] != b[3]
            elif b[3] is not None and (before is None or (abs(b[3] - before[2]) > 0.01 and not b[5])):
                astray += 1
            show = lambda n, far: "-" if n[3] is None else name(n[3]) if far or n[4] >= 1e-3 else "off"
            lines.append((b[0], f"{track}\t{b[0] / RATE:.3f}\t{length:.3f}\t{name(b[2])}\t{show(a, fa)}\t{show(b, fb)}\t{name(before[2]) if before else '-'}"
                                f"\t{ta:.3f}\t{tb:.3f}\t{b[4]:.4g}\t{'smeared' if sa else ''}\t{'smeared' if sb else ''}"))
        limits.sort()
        k = len(hits) // 10
        glide = f"{min(glides):g}" if len(glides) == 1 else f"{min(glides):g} to {max(glides):g}"
        fits = count["smeared1"] <= len(hits) / 10
        remedy = "fits" if fits or k >= len(limits) else f"x {limits[k]:.2f}" + (f" = {limits[k] * min(glides):.3g}" if len(glides) == 1 else "")
        worse = count["smeared1"] - count["smeared0"] > len(hits) / 10 or (count["slides0"] == 0 and count["slow1"] > 0)
        print(f"  {track}{' (glide_from=any)' if old_way else ''}: {len(hits)} | {count['smeared0']} -> {count['smeared1']} | {count['slow0']} -> {count['slow1']}"
              f" | {count['slides0']} -> {count['slides1']} | {glide} | {remedy}{'  WORSE' if worse else ''}{f'  ASTRAY: {astray}' if astray else ''}")
        bad += bool(astray)
    lines.sort(key=lambda l: l[0])
    with open(f"{work}/lists/{f.replace('/', '-')[:-5]}.txt", "w", encoding="utf-8") as w:
        w.write("track\tstart s\tlength s\tpitch\tslides from, before\tslides from, after\tthis track's note before\tslide s, before\tslide s, after\tglide s/octave\tbefore\tafter\n")
        w.writelines(l + "\n" for _, l in lines)
print(f"\n{still} songs have no gliding note")
print(f"notes: {'as expected' if not bad else 'NOT AS EXPECTED'}")
sys.exit(1 if bad else 0)
