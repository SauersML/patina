#!/usr/bin/env python3
"""A throwaway: whole songs in two builds, with the noise beside them.
   truth.py BEFORE AFTER ROUNDS WORKERS      (ONLY="a.song b.song" for a few)

Every song from start to end ROUNDS times in each build, one thread, the builds
taking turns at going first. The least of the rounds counts, and `noise` is how
far the rounds of one and the same build lie apart. Both play the song files of
the folder this runs in."""
import concurrent.futures
import glob
import os
import subprocess
import sys

EXES = dict(before=sys.argv[1], after=sys.argv[2])
ROUNDS, WORKERS = int(sys.argv[3]), int(sys.argv[4])
SONGS = os.environ.get("ONLY", "").split() or sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song"))


def play(job):
    at, song = job
    got = dict(before=[], after=[])
    for turn in range(ROUNDS):
        for which in ("before", "after") if (at + turn) % 2 == 0 else ("after", "before"):
            run = subprocess.run([EXES[which], song, "1"], capture_output=True, text=True)
            if run.returncode:
                said = [l for l in run.stderr.splitlines() if "panicked" in l or "Error" in l]
                return song, None, f"{which}: {' '.join(said)[:120]}"
            rows = {}
            for line in run.stdout.splitlines():
                key, *rest = line.split()
                if rest:
                    rows.setdefault(key, float(rest[0]))
            got[which].append(rows)
    return song, got, ""


with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
    all_ = list(pool.map(play, enumerate(SONGS)))
rows, total = [], dict(before=0.0, after=0.0, long=0.0)
for song, got, _ in all_:
    if not got:
        continue
    best = {w: min(r["mean"] for r in runs) for w, runs in got.items()}
    noise = max(max(r["mean"] for r in runs) / best[w] - 1 for w, runs in got.items())
    late = {w: min(r["over1333"] for r in runs) for w, runs in got.items()}
    p99 = {w: min(r["p99"] for r in runs) for w, runs in got.items()}
    cpu = {w: best[w] * got[w][0]["blocks"] / 1e6 for w in got}
    long = got["after"][0]["blocks"] * 64 / 48000
    for w in EXES:
        total[w] += cpu[w]
    total["long"] += long
    rows.append((best["after"] / best["before"] - 1, noise, song[:-5].removeprefix("songs/"), long, cpu, p99, late))
print(f"{len(rows)} songs, {ROUNDS} rounds, {WORKERS} at a time; CPU seconds for the whole song, before -> after\n")
print(f"{'song':<30}{'long s':>7} {'CPU s':>17} {'change':>8} {'noise':>7}   {'p99 us':>15}   {'blocks > 1333':>16}")
for change, noise, song, long, cpu, p99, late in sorted(rows, key=lambda r: r[0]):
    print(f"{song:<30}{long:7.0f} {cpu['before']:7.2f} -> {cpu['after']:6.2f} {100 * change:+7.1f}% {100 * noise:6.1f}%"
          f"   {p99['before']:6.0f} -> {p99['after']:5.0f}   {late['before']:7.0f} -> {late['after']:5.0f}")
sure = [r for r in rows if abs(r[0]) > max(2 * r[1], 0.01)]
print(f"\nall: {total['long']:.0f} s of music, CPU {total['before']:.0f} -> {total['after']:.0f} s, "
      f"{100 * total['before'] / total['long']:.1f} -> {100 * total['after'] / total['long']:.1f} % of a core")
print(f"changed by over 1 % and over twice their noise: {sum(r[0] < 0 for r in sure)} lighter, {sum(r[0] > 0 for r in sure)} heavier")
print("the middle noise:", f"{100 * sorted(r[1] for r in rows)[len(rows) // 2]:.1f} %")
print(f"left out: {sum(not g for _, g, _ in all_)}")
for song, got, why in all_:
    if not got:
        print(f"  {song}: {why}")
