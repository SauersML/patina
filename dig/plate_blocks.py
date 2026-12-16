"""plate_blocks.py BEFORE AFTER ROUNDS TAKES: the slowest block of eight plates struck together, two builds of examples/plate_blocks in turn
on one core. The growth is the median over the rounds, with the smallest and largest beside it. `same` is a stretch where both builds do the
same work (the blow is over, the plates ring): what differs there is the build and the machine, not the repair."""
import os
import statistics
import subprocess
import sys

builds, rounds, takes = {"before": sys.argv[1], "after": sys.argv[2]}, int(sys.argv[3]), sys.argv[4]
SPANS = {"first blow": (0, 40), "second blow": (40, 80), "same": (24, 40)}  # in steps of 64 samples
SIZES, LIMIT = (64, 128, 256), 1.05
if hasattr(os, "sched_setaffinity"):
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})


def run(build):
    r = subprocess.run([builds[build], takes], capture_output=True, text=True)
    out = {}
    for line in r.stdout.splitlines():
        if line.startswith("BLOCKS "):
            _, case, *ns = line.split()
            out[case] = [float(x) for x in ns]
    if r.returncode or not out or any(len(v) != 80 for v in out.values()):
        sys.exit(f"DID NOT RUN: {build}, exit {r.returncode}: {r.stderr[-300:]}")
    return out


def slowest(ns, span, size):
    n = size // 64
    a, b = SPANS[span]
    return max(sum(ns[i:i + n]) for i in range(a, b, n))


got = {b: [] for b in builds}
for i in range(rounds):
    for b in (list(builds) if i % 2 == 0 else list(builds)[::-1]):
        got[b].append(run(b))
over = []
for case in got["before"][0]:
    print(f"=== {case} (keys / hardness), velocity 0.8, 48 kHz")
    for span in SPANS:
        for size in SIZES:
            x, y = ([slowest(r[case], span, size) for r in got[b]] for b in builds)
            each = [q / p for p, q in zip(x, y)]
            grown, budget = statistics.median(each), size / 48000 * 1e9
            mark = span != "same" and grown > LIMIT
            if mark:
                over.append(f"{case}, {span}, {size}: {100 * (grown - 1):+.1f} %")
            print(f"  {span}, {size} samples: {statistics.median(x) / 1e3:.0f} -> {statistics.median(y) / 1e3:.0f} us, {100 * (grown - 1):+.1f} % "
                  f"({100 * (min(each) - 1):+.1f} to {100 * (max(each) - 1):+.1f}); of the time there is: {100 * statistics.median(x) / budget:.0f} -> "
                  f"{100 * statistics.median(y) / budget:.0f} %{'   OVER 5 %' if mark else ''}")
print("=== over 5 %: " + ("; ".join(over) if over else "none"))
