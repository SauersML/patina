#!/usr/bin/env python3
"""A throwaway: light songs through a row of builds, to see where they got heavier.
   steps.py ROUNDS WORKERS NAME=EXE ...      (SONGS="a.song b.song")

Every song ROUNDS times in every build, one thread, the builds in another order
each round. The least of the rounds counts, against the first build; the last
column is how far the rounds of one build lie apart, at most."""
import concurrent.futures
import os
import subprocess
import sys

ROUNDS, WORKERS = int(sys.argv[1]), int(sys.argv[2])
BUILDS = [a.split("=", 1) for a in sys.argv[3:]]
SONGS = os.environ["SONGS"].split()


def mean(exe, song):
    run = subprocess.run([exe, song, "1"], capture_output=True, text=True)
    assert run.returncode == 0, (exe, song, run.stderr[-300:])
    return next(float(line.split()[1]) for line in run.stdout.splitlines() if line.startswith("mean "))


def play(song):
    got = {name: [] for name, _ in BUILDS}
    for turn in range(ROUNDS):
        order = BUILDS[turn % len(BUILDS):] + BUILDS[:turn % len(BUILDS)]
        for name, exe in order if turn % 2 == 0 else order[::-1]:
            got[name].append(mean(exe, song))
    return got


with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
    table = list(pool.map(play, SONGS))
names = [s[:-5].removeprefix("songs/").removeprefix("films/").split("/")[-1] for s in SONGS]
print(f"mean us per 64 frames in {BUILDS[0][0]}, then the change in % against it; {ROUNDS} rounds, {WORKERS} at a time\n")
print(f"{'':<34}" + "".join(f"{n[:13]:>14}" for n in names))
for k, (name, _) in enumerate(BUILDS):
    least = [min(got[name]) for got in table]
    first = [min(got[BUILDS[0][0]]) for got in table]
    print(f"{name:<34}" + "".join(f"{a:14.2f}" if k == 0 else f"{100 * (a / b - 1):+13.1f}%" for a, b in zip(least, first)))
print(f"{'noise, the most of any build':<34}" + "".join(f"{100 * max(sorted(v)[1] / min(v) - 1 for v in got.values()):13.1f}%" for got in table))
