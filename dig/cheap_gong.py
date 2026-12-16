"""cheap_gong.py time ROUNDS TAKES NAME=BINARY ...    one struck plate in blocks of 64 samples, several builds in turn on one core
cheap_gong.py sound A B                            two files of `cheap_gong sound`, or two WAVs with a 44-byte header: how far apart?
A block is late if it takes longer than it lasts, 1333 us. All times are medians over the rounds; `before` is the first build.
`sound` ends with 0 if the two are the same to the bit, with 3 if not, and with 1 if it could not compare them."""
import array
import math
import os
import statistics
import subprocess
import sys

BUDGET = 64 / 48000 * 1e9
CASES, STEPS, NOTE, NOTES = 54, 40, 2 * 9600, 156


def run(path, takes):
    r = subprocess.run([path, "time", takes], capture_output=True, text=True)
    out = {"BLOCKS": {}, "BLOWS": {}, "BOTH": {}}
    for line in r.stdout.splitlines():
        kind, case, *ns = line.split()
        out[kind][case] = [100 * float(x) / BUDGET for x in ns]
    if r.returncode or any(len(v) != CASES for v in out.values()) or any(len(v) != 2 * STEPS for v in out["BLOCKS"].values()):
        sys.exit(f"DID NOT RUN: {path}, exit {r.returncode}: {r.stderr[-300:]}")
    return out


def middle(runs, kind):
    return {case: [statistics.median(r[kind][case][i] for r in runs) for i in range(len(runs[0][kind][case]))] for case in runs[0][kind]}


def span(xs):
    return f"{min(xs):.0f} to {max(xs):.0f}"


def time(rounds, takes, builds):
    if hasattr(os, "sched_setaffinity"):
        os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    names = list(builds)
    got = {b: [] for b in names}
    for i in range(rounds):
        for b in names[i % len(names):] + names[:i % len(names)]:
            got[b].append(run(builds[b], takes))
    m = {b: {kind: middle(got[b], kind) for kind in ("BLOCKS", "BLOWS", "BOTH")} for b in names}
    for when, what in (("first", "the first note of a track"), ("own", "the first note of a track with places of its own"), ("later", "a later note, another pitch")):
        cases = [c for c in m[names[0]]["BOTH"] if c.startswith(when)]
        print(f"=== {what}: {len(cases)} cases, in % of a block's time, smallest to largest case")
        for b in names:
            x = m[b]
            rest = [t for c in cases for i, t in enumerate(x["BLOCKS"][c]) if i % STEPS]
            print(f"  {b}: the blow {span([x['BLOWS'][c][0] for c in cases])}, the block after it {span([x['BLOCKS'][c][0] for c in cases])}, "
                  f"both {span([x['BOTH'][c][0] for c in cases])}; second blow, both {span([x['BOTH'][c][1] for c in cases])}; "
                  f"slowest other block {max(rest):.0f}, late ones {sum(t > 100 for t in rest)} of {len(rest)}")
        for b in names[1:]:
            for kind, how in (("BLOCKS", "without the blow itself"), ("BOTH", "with it")):
                def blocks(x, c):
                    return x["BLOCKS"][c] if kind == "BLOCKS" else [t if i % STEPS else x["BOTH"][c][i // STEPS] for i, t in enumerate(x["BLOCKS"][c])]
                late = sum(p <= 100 < q for c in cases for p, q in zip(blocks(m[names[0]], c), blocks(m[b], c)))
                grown = [100 * (max(blocks(m[b], c)) / max(blocks(m[names[0]], c)) - 1) for c in cases]
                was = [100 * (q / p - 1) for c in cases for p, q in zip(blocks(m[names[0]], c), blocks(m[b], c)) if p > 100]
                print(f"  {b}, {how}: {late} late blocks where none was before; the slowest block of each case against before: {min(grown):+.0f} to {max(grown):+.0f} %"
                      + (f"; the {len(was)} late before: {min(was):+.0f} to {max(was):+.0f} %" if was else ""))
        for c in cases:
            print(f"    {c}: slowest block with its blow " + " | ".join(
                f"{b} {max(m[b]['BOTH'][c] + [t for i, t in enumerate(m[b]['BLOCKS'][c]) if i % STEPS]):.0f}" for b in names))
    print(f"=== {rounds} rounds of {takes} takes; the same block across the rounds, largest over smallest, middle case: " + ", ".join(
        f"{b} {statistics.median(max(r['BLOCKS'][c][30] for r in got[b]) / min(r['BLOCKS'][c][30] for r in got[b]) for c in got[b][0]['BLOCKS']):.2f}" for b in names))


def floats(path):
    data = open(path, "rb").read()
    wav = data[:4] == b"RIFF"
    a = array.array("f")
    a.frombytes(data[44:] if wav else data)
    if sys.byteorder != "little":
        a.byteswap()
    if not wav and len(a) != NOTE * NOTES:
        sys.exit(f"DID NOT RUN: {path} has {len(a)} samples")
    if not a or not any(a):
        sys.exit(f"DID NOT RUN: {path} is silent")
    return a, wav, data


def db(x):
    return 20 * math.log10(x) if x > 0 else -math.inf


def sound(one, two):
    (a, wav, raw_a), (b, _, raw_b) = floats(one), floats(two)
    if len(a) != len(b):
        sys.exit(f"DID NOT RUN: {len(a)} and {len(b)} samples")
    if raw_a == raw_b:
        print("  the same to the bit")
        return 0
    if not all(map(math.isfinite, a)) or not all(map(math.isfinite, b)):
        sys.exit("DID NOT RUN: they differ, and one holds values that aren't numbers")
    size = len(a) if wav else NOTE
    apart = []
    for k in range(0, len(a), size):
        x, y = a[k:k + size], b[k:k + size]
        if x != y:
            apart.append((db(max(abs(p - q) for p, q in zip(x, y)) / max(map(abs, x))), k // size,
                          next(i for i, (p, q) in enumerate(zip(x, y)) if p != q) // 2))
    apart.sort(reverse=True)
    print(f"  {len(apart)} of {math.ceil(len(a) / size)} differ; the largest difference against the note's own peak, dB (note, from which sample): "
          + ", ".join(f"{d:.1f} ({k}, {i})" for d, k, i in apart[:12]))
    return 3


if sys.argv[1] == "time":
    time(int(sys.argv[2]), sys.argv[3], dict(a.split("=", 1) for a in sys.argv[4:]))
elif sys.argv[1] == "sound":
    sys.exit(sound(*sys.argv[2:4]))
else:
    sys.exit(__doc__)
