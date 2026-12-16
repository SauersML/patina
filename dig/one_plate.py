"""one_plate.py BEFORE AFTER ROUNDS TAKES: does ONE plate struck hard fit into blocks of 64 samples? Two builds of examples/one_plate in turn
on one core. Medians over the rounds, with the smallest and largest beside them. A block is late if it takes longer than it lasts: 1333 us
for 64 samples at 48 kHz. `ringing` is a stretch where both builds do the same work; what differs there is the build and the machine."""
import os
import statistics
import subprocess
import sys

builds, rounds, takes = {"before": sys.argv[1], "after": sys.argv[2]}, int(sys.argv[3]), sys.argv[4]
SPANS = {"first blow": (0, 40), "second blow": (40, 80), "ringing": (24, 40)}  # in blocks of 64 samples
BUDGET = 64 / 48000 * 1e9
if hasattr(os, "sched_setaffinity"):
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})


def run(build):
    r = subprocess.run([builds[build], takes], capture_output=True, text=True)
    out = {line.split()[1]: [float(x) for x in line.split()[2:]] for line in r.stdout.splitlines() if line.startswith("BLOCKS ")}
    if r.returncode or len(out) != 18 or any(len(v) != 80 for v in out.values()):
        sys.exit(f"DID NOT RUN: {build}, exit {r.returncode}, {len(out)} cases: {r.stderr[-300:]}")
    return out


def show(xs, form):
    return f"{form % statistics.median(xs)} ({form % min(xs)} to {form % max(xs)})"


got = {b: [] for b in builds}
for i in range(rounds):
    for b in (list(builds) if i % 2 == 0 else list(builds)[::-1]):
        got[b].append(run(b))
worst = {b: (0.0, "") for b in builds}
late = {b: 0 for b in builds}
for case in got["before"][0]:
    print(f"=== {case} (key / hardness), velocity 0.8, one plate")
    for span, (a, z) in SPANS.items():
        top = {b: [100 * max(r[case][a:z]) / BUDGET for r in got[b]] for b in builds}
        over = {b: [sum(x > BUDGET for x in r[case][a:z]) for r in got[b]] for b in builds}
        grown = [100 * (q / p - 1) for p, q in zip(top["before"], top["after"])]
        for b in builds:
            if span != "ringing":
                worst[b] = max(worst[b], (statistics.median(top[b]), f"{case}, {span}"))
                late[b] += statistics.median(over[b])
        print(f"  {span}: the slowest block takes {show(top['before'], '%.0f')} -> {show(top['after'], '%.0f')} % of its time, {show(grown, '%+.1f')} %; "
              f"late blocks of {z - a}: {show(over['before'], '%.0f')} -> {show(over['after'], '%.0f')}")
for b in builds:
    print(f"=== {b}: slowest {worst[b][0]:.0f} % ({worst[b][1]}); late blocks over all 36 blows, 1440 blocks: {late[b]:.0f}")
