#!/usr/bin/env python3
"""A throwaway: whole songs before the night and after.   night.py BEFORE AFTER

Every song from start to end once in each build, one thread, three songs side
by side; every other song starts with the other build. Both play the song files
of the folder this runs in."""
import collections
import concurrent.futures
import glob
import subprocess
import sys

EXES = dict(before=sys.argv[1], after=sys.argv[2])


def play(job):
    at, song = job
    got = {}
    for which in ("before", "after") if at % 2 == 0 else ("after", "before"):
        run = subprocess.run([EXES[which], song, "1"], capture_output=True, text=True)
        if run.returncode:
            said = [l for l in run.stderr.splitlines() if l.strip() and not l.startswith(("warning", "note"))]
            return song, None, f"{which}: " + " ".join(said)[:170]
        rows = collections.defaultdict(list)
        for line in run.stdout.splitlines():
            key, *rest = line.split()
            rows[key].append([float(v) for v in rest])
        got[which] = {k: v[0][0] for k, v in rows.items() if v[0]}
    return song, got, ""


songs = sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song"))
with concurrent.futures.ThreadPoolExecutor(3) as pool:
    all_ = list(pool.map(play, enumerate(songs)))
fine = [(s[:-5].removeprefix("songs/"), g) for s, g, _ in all_ if g]
print(f"{len(fine)} songs, us per 64 frames (limit 1,333), before -> after\n")
print(f"{'song':<30}{'long s':>7} {'mean':>15} {'change':>7}   {'p99':>15}   {'blocks > 1333':>16}")
for s, g in sorted(fine, key=lambda x: x[1]["after"]["mean"] / x[1]["before"]["mean"]):
    b, a = g["before"], g["after"]
    print(f"{s:<30}{a['blocks'] * 64 / 48000:7.0f} {b['mean']:6.0f} -> {a['mean']:5.0f} {100 * (a['mean'] / b['mean'] - 1):+6.1f}%"
          f"   {b['p99']:6.0f} -> {a['p99']:5.0f}   {b['over1333']:7.0f} -> {a['over1333']:5.0f}")
for name, some in (("all", fine), ("without the plate songs", [x for x in fine if "plate" not in x[0] and "grain/" not in x[0]])):
    cpu = {w: sum(g[w]["mean"] * g[w]["blocks"] for _, g in some) / 1e6 for w in EXES}
    long = {w: sum(g[w]["blocks"] for _, g in some) * 64 / 48000 for w in EXES}
    share = {w: 100 * cpu[w] / long[w] for w in EXES}
    print(f"\n{name}: {long['before']:.0f} and {long['after']:.0f} s of music, CPU {cpu['before']:.0f} -> {cpu['after']:.0f} s, "
          f"{share['before']:.1f} -> {share['after']:.1f} % of a core, {100 * (share['after'] / share['before'] - 1):+.1f} %")
    ratios = sorted(g["after"]["mean"] / g["before"]["mean"] for _, g in some)
    print(f"  the middle song: {100 * (ratios[len(ratios) // 2] - 1):+.1f} %; lighter by over 1 %: {sum(r < 0.99 for r in ratios)}, heavier by over 1 %: {sum(r > 1.01 for r in ratios)}")
for s, g, why in all_:
    if not g:
        print(f"left out: {s}: {why}")
