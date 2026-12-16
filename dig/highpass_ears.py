"""highpass_ears.py CPUS WORK: what a listener would notice of the high-pass repair, from the finished renders of dig/highpass-songs.sh.
For every song that differs audibly: now (the fault) against the repair, how it was before 12 December against the repair, and chance: the
repair against the repair with every high-pass 0.01 % higher, which nobody hears but which moves phases just as well.
For the two films: ten seconds at a time, each affected track alone, and whether the film keeps today's sound with its cutoffs written as 16.
Everything rendered or measured stays in WORK, so it can be started again. Five pairs for a listener go to WORK/pairs."""
import concurrent.futures as cf
import json
import os
import random
import re
import subprocess
import sys

import numpy as np

from highpass_bands import CENTRES, HOP, K, RATE, THIRDS, GROUPS, compare, load, look, loudness, pair

FILMS = {"thread": ["pad", "tune", "voice", "ctr"], "bird": ["air_l", "air_r"]}
KT = (THIRDS * K).sum(axis=1) / np.maximum(THIRDS.sum(axis=1), 1)  # how loud each third is to an ear, roughly
LOWS = CENTRES < 140  # the thirds up to 125 Hz end at 140
db = lambda q, p: 10 * np.log10((q + 1e-30) / (p + 1e-30))


def render(work, build, song, out, *more):
    if os.path.exists(out):
        return
    part = out[:-4] + ".part.wav"
    r = subprocess.run([f"{work}/target-{build}/release/examples/bounce", song, part, "--no-normalize", "--threads", "1", *more],
                       cwd=f"{work}/fixed", capture_output=True, text=True, errors="replace")
    if r.returncode or not os.path.exists(part):
        raise RuntimeError(f"{build} {song} {more}: {(r.stderr.strip().splitlines() or ['no word'])[-1][:200]}")
    os.replace(part, out)


def whole(a, b):
    """b against a over the whole song: every third that is heard, once both are equally loud; the lows as they are; ten seconds at a time."""
    gain = loudness(b[1]) - loudness(a[1])
    p, q = a[0].mean(axis=0), b[0].mean(axis=0)
    ear = np.maximum(p, q) * KT
    heard = ear > ear.max() * 10 ** -3.5
    d = np.where(heard, db(q, p) - gain, 0.0)
    worst = int(np.abs(d).argmax())
    n = int(10 * RATE / HOP)
    rows = []
    for i in range(0, min(len(a[0]), len(b[0])), n):
        x, y = a[0][i:i + n].mean(axis=0), b[0][i:i + n].mean(axis=0)
        e = np.maximum(x, y) * KT
        if e.sum() > ear.sum() / 100:
            rows += list(np.abs(db(y, x) - gain)[e > e.max() * 10 ** -3])
    return dict(louder=float(gain), worst=float(d[worst]), third=float(CENTRES[worst]), over=int((np.abs(d) > 1).sum()),
                thirds={f"{c:.0f}": round(float(v), 2) for c, v, h in zip(CENTRES, d, heard) if h},
                ten=float(np.percentile(rows, 95)) if rows else 0.0,
                lows=float(db(q[LOWS].sum(), p[LOWS].sum())), share=float(db(p[LOWS].sum(), p.sum())))


def song(work, name, path):
    out = f"{work}/ears/{name}.json"
    if os.path.exists(out):
        return json.load(open(out))
    render(work, "before", path, f"{work}/before/{name}.wav")
    render(work, "nudge", path, f"{work}/nudged/{name}.wav")
    fault, fixed = (look(load(f"{work}/keep/{name}-{s}.wav")) for s in ("fault", "fixed"))
    before, nudged = (look(load(f"{work}/{d}/{name}.wav")) for d in ("before", "nudged"))
    r = dict(now=whole(fault, fixed), back=whole(before, fixed), chance=whole(nudged, fixed), local=compare(fault, fixed))
    with open(out + ".part", "w") as f:
        json.dump(r, f)
    os.replace(out + ".part", out)
    return r


def ranges(a, b, under=None):
    """The change in each range, and in brackets how far it lies under the whole (or under the whole of another take)."""
    p, q = a.sum(axis=0), b.sum(axis=0)
    full = (a if under is None else under).sum()
    cells = []
    for lo, hi in GROUPS:
        pick = (CENTRES >= lo) & (CENTRES < hi)
        cells.append(f"{lo}-{hi}: {db(q[pick].sum(), p[pick].sum()):+.1f} ({db(p[pick].sum(), full):.0f})")
    return "  ".join(cells)


def film(work, name, path):
    """The words for one film."""
    say = [f"\n=== FILM {name}: the repair against now, no loudness made equal; in brackets how far that range lies under the whole mix"]
    fault, fixed = (look(load(f"{work}/keep/{name}-{s}.wav")) for s in ("fault", "fixed"))
    say.append(f"  whole film: {loudness(fixed[1]) - loudness(fault[1]):+.2f} LU  {ranges(fault[0], fixed[0])}")
    n = int(10 * RATE / HOP)
    for i in range(0, len(fault[0]), n):
        x, y = fault[0][i:i + n], fixed[0][i:i + n]
        say.append(f"  from {i * HOP / RATE:5.0f} s: {db(fixed[1][i:i + n].sum(), fault[1][i:i + n].sum()):+.1f} LU  {ranges(x, y)}")
    for t in FILMS[name]:
        for b in ("fault", "fixed"):
            render(work, b, path, f"{work}/films/{name}-{t}-{b}.wav", "--solo", t)
        a, b = (look(load(f"{work}/films/{name}-{t}-{x}.wav")) for x in ("fault", "fixed"))
        on = np.flatnonzero(a[1] > a[1].max() / 1000)
        m = min(len(fault[0]), len(a[0]))
        on = on[on < m]
        say.append(f"  {t} alone, sounding from {on[0] * HOP / RATE:.0f} to {on[-1] * HOP / RATE:.0f} s: {loudness(b[1]) - loudness(a[1]):+.2f} LU  "
                   f"{ranges(a[0][on], b[0][on], fault[0][on])}")
    text = open(f"{work}/fixed/{path}").read()
    lines = 0
    for t in FILMS[name]:
        text, found = re.subn(rf"(?m)^(automate {t}\.hpf\n)[\d.]+$", r"\g<1>16", text)
        if not found:
            text = text.rstrip("\n") + f"\n\nautomate {t}.hpf\n16\n"
        lines += 1
    kept = f"{work}/films/{name}-kept.song"
    old = open(kept).read() if os.path.exists(kept) else ""
    if old != text:
        open(kept, "w").write(text)
    render(work, "fixed", kept, kept[:-5] + ".wav")
    x, y = load(f"{work}/keep/{name}-fault.wav"), load(kept[:-5] + ".wav")
    if x.shape == y.shape and np.array_equal(x.view("u4"), y.view("u4")):
        end = "is the same to the bit as today"
    else:
        c = whole(fault, look(y))
        end = f"is NOT the same as today: {c['louder']:+.2f} LU, worst third {c['worst']:+.1f} dB at {c['third']:.0f} Hz"
    say.append(f"  KEEPING IT: with the repair and {lines} cutoffs written as 16 Hz ({', '.join(FILMS[name])}) the film {end}")
    return "\n".join(say)


def again(work, build, name, path):
    """Whether today's build gives the finished render once more, to the bit: else keep/ can't be compared with what is rendered here."""
    out = f"{work}/again/{name}-{build}.wav"
    render(work, build, path, out)
    x, y = load(f"{work}/keep/{name}-{build}.wav"), load(out)
    return x.shape == y.shape and np.array_equal(x.view("u4"), y.view("u4"))


def main():
    cpus, work = int(sys.argv[1]), os.path.abspath(sys.argv[2])
    for d in ("ears", "before", "nudged", "films", "pairs", "again"):
        os.makedirs(f"{work}/{d}", exist_ok=True)
    group, songs, stand = 0, {}, set()
    for line in open(f"{work}/result.txt"):
        if line.startswith("=== "):
            group = int(line.split()[2].rstrip(":")) if line.startswith("=== GROUP") else 0
        m = re.match(r"(\S+\.song) \(", line)
        if group and m:
            name = os.path.basename(m[1])[:-5]
            if os.path.exists(f"{work}/keep/{name}-fixed.wav"):
                songs[name] = (group, m[1])
            if "stand-ins" in line:
                stand.add(name)
    done, words, bad = {}, {}, 0
    with cf.ProcessPoolExecutor(cpus) as pool:
        jobs = {pool.submit(song, work, n, p): (done, n) for n, (_, p) in songs.items()}
        jobs.update({pool.submit(film, work, n, songs[n][1]): (words, n) for n in FILMS if n in songs})
        for job in cf.as_completed(jobs):
            into, n = jobs[job]
            try:
                into[n] = job.result()
            except Exception as e:  # (one song must not take the others with it)
                bad += 1
                print(f"DID NOT RUN: {n}: {e!r}")
    for build, n in (("fixed", "spectral"), ("fault", "spectral"), ("fixed", "claude-drive")):
        if n in songs:
            same = again(work, build, n, songs[n][1])
            bad += not same
            print(f"{n}, {build}: {'the same to the bit as in keep/' if same else 'NOT THE SAME as in keep/, so nothing below can be trusted'}")
    order = sorted(done, key=lambda n: -done[n]["local"]["thirds"])
    for g in (2, 1):
        print(f"\n=== GROUP {g}: the repair against now, what is noticed most first")
        print("song | average change of a third, 0.7 s at a time, equally loud | loudness | below 140 Hz (its share of the song) | the third that changes most")
        for n in (n for n in order if songs[n][0] == g):
            o, l = done[n]["now"], done[n]["local"]
            print(f"{n}{' (stand-ins)' if n in stand else ''} | {l['thirds']:.2f} dB | {o['louder']:+.1f} LU | {o['lows']:+.1f} dB ({o['share']:.0f}) | {o['worst']:+.1f} dB at {o['third']:.0f} Hz")
    good = [n for n in order if done[n]["back"]["over"] == 0 and abs(done[n]["back"]["louder"]) <= 1]
    print(f"\n=== BACK: {len(good)} of {len(done)} have no third over the whole song more than 1 dB away from before 12 December: {' '.join(sorted(good))}")
    print("=== NOT BACK, with what chance alone does to the same song")
    print("song | thirds over 1 dB | worst | loudness | 95 of 100 thirds of ten seconds within")
    for n in sorted(set(done) - set(good), key=lambda n: -abs(done[n]["back"]["worst"])):
        b, c = done[n]["back"], done[n]["chance"]
        same = c["thirds"].get(f"{b['third']:.0f}", 0.0)
        print(f"{n} | {b['over']} (chance {c['over']}) | {b['worst']:+.1f} dB at {b['third']:.0f} Hz (chance there {same:+.1f}, its worst {c['worst']:+.1f} at "
              f"{c['third']:.0f}) | {b['louder']:+.2f} LU (chance {c['louder']:+.2f}) | {b['ten']:.1f} dB (chance {c['ten']:.1f})")
    print("=== the same for the ones that are back: song, 95 of 100 thirds of ten seconds within, chance")
    print("  ".join(f"{n} {done[n]['back']['ten']:.1f}/{done[n]['chance']['ten']:.1f}" for n in sorted(good, key=lambda n: -done[n]["back"]["ten"])))
    for n in FILMS:
        print(words.get(n, f"\n=== FILM {n}: DID NOT RUN"))
        bad += n not in words
    film_order = [n for n in order if songs[n][0] == 2]
    old = [n for n in order if songs[n][0] == 1 and n not in stand]
    chosen = film_order[:1] + old[:1] + film_order[1:2] + old[len(old) // 2:len(old) // 2 + 1] + old[1:2]
    chosen = list(dict.fromkeys(chosen))
    chance = random.SystemRandom()
    key = [pair(work, i, n, done[n]["local"]["at"], chance) for i, n in enumerate(chosen, 1)]
    with open(f"{work}/pairs/KEY.txt", "w") as f:
        f.write("\n".join(key) + "\n")
    print("\n=== PAIRS: the film that changes more, the old song that changes most, the other film, a typical old song, the second of the old ones")
    print("\n".join(key))
    print(f"\n{len(done)} of {len(songs)} songs compared, {len(words)} films, {len(key)} pairs")
    sys.exit(1 if bad or not done or len(done) != len(songs) else 0)


if __name__ == "__main__":
    main()
