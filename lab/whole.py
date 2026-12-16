#!/usr/bin/env python3
"""A throwaway: what is most expensive in whole songs.   whole.py EXE [PERF]

First every song's blocks, timed, three songs side by side, each block's
faster time of two. Then once more under PERF, 499 samples a second, only those
taken while it played: by the source file they fall in (what is inlined from
other people's crates belongs to its user) and by function."""
import collections
import concurrent.futures
import glob
import os
import re
import shutil
import subprocess
import sys

EXE, PERF = os.path.abspath(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else ""
SONGS = os.environ.get("ONLY", "").split() or sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song"))


def name(song):
    return song[:-5].removeprefix("songs/")


def timed(song):
    try:
        run = subprocess.run([EXE, song, "2"], capture_output=True, text=True, timeout=1200)
    except subprocess.TimeoutExpired:
        return song, None, "over 20 minutes"
    if run.returncode:
        said = [line for line in run.stderr.splitlines() if line.strip() and not line.startswith("warning")]
        return song, None, " ".join(said)[:160]
    got = collections.defaultdict(list)
    for line in run.stdout.splitlines():
        key, *rest = line.split()
        got[key].append([float(v) for v in rest])
    return song, got, ""


def sampled(job):
    """(song, samples by (library or "", symbol, offset), how many were outside)"""
    at, song = job
    data = f"/tmp/whole-{at}.data"
    run = subprocess.run(["sudo", PERF, "record", "-q", "-e", "cpu-clock", "-F", "499", "-k", "CLOCK_MONOTONIC", "-o", data,
                          "--", EXE, song, "1"], capture_output=True, text=True)
    span = [float(v) for v in re.findall(r"^(?:from|to) (\S+)", run.stdout, re.M)]
    if run.returncode or len(span) != 2:
        return song, None, run.stderr[-300:]
    said = subprocess.run(["sudo", PERF, "script", "-i", data, "--no-demangle", "-F", "time,ip,sym,symoff,dso"],
                          capture_output=True, text=True).stdout
    hits, outside = collections.Counter(), 0
    for line in said.splitlines():
        m = re.match(r"\s*([\d.]+):\s+([0-9a-f]+)\s+(.*?)\s+\((.*)\)\s*$", line)
        if not m:
            continue
        if not span[0] <= float(m[1]) <= span[1]:
            outside += 1
            continue
        sym, _, off = m[3].partition("+0x")
        lib = os.path.basename(m[4])
        hits["" if lib == os.path.basename(EXE) else lib, sym, int(off or "0", 16)] += 1
    return song, hits, outside


def places(hits):
    """{(symbol, offset): [(function, file) innermost first]} for our own code."""
    start = {}
    for line in subprocess.run(["nm", EXE], capture_output=True, text=True).stdout.splitlines():
        part = line.split()
        if len(part) == 3 and part[1] in "tTwW":
            start[part[2]] = int(part[0], 16)
    want = sorted({(start[s] + off, s, off) for lib, s, off in hits if not lib and s in start})
    tool = next(filter(None, map(shutil.which, ["llvm-symbolizer", *(f"llvm-symbolizer-{v}" for v in range(21, 13, -1))])), None)
    tool = tool or next(iter(sorted(glob.glob("/usr/lib/llvm-*/bin/llvm-symbolizer"), reverse=True)), None)
    call = [tool, "--output-style=GNU"] if tool else ["addr2line"]
    print(f"{len(want)} addresses through {call[0]}", flush=True)
    said = subprocess.run([*call, "-a", "-f", "-i", "-C", "-e", EXE], text=True, capture_output=True,
                          input="".join(f"{a:#x}\n" for a, _, _ in want)).stdout
    at, lines, found = {a: (s, off) for a, s, off in want}, said.splitlines(), {}
    i = 0
    while i < len(lines):
        if re.fullmatch(r"0x[0-9a-f]+", lines[i]):
            here = found.setdefault(at.get(int(lines[i], 16)), [])
            i += 1
        else:
            here.append((lines[i], lines[i + 1] if i + 1 < len(lines) else ""))
            i += 2
    return found


def ours(file):
    if re.search("/library/|/rustc/|/deps/|/.cargo/", file):
        return None
    m = re.search(r"\bsrc/(.*)\.rs\b", file)
    return m and m[1]


def short(fn):
    fn = re.sub(r"::h[0-9a-f]{16}$", "", fn)
    fn = re.sub(r"<([^<>]*) as [^<>]*>", r"\1", fn)
    return "::".join(fn.replace("patina::", "").split("::")[-2:])[:60]


def table(title, rows, total, most):
    print(f"\n### {title}\n")
    for key, v in rows.most_common(most):
        print(f"  {100 * v / total:5.1f} %  {key}")


def main():
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        got = list(pool.map(timed, SONGS))
    fine = [(s, g) for s, g, _ in got if g]
    print(f"### Every song from start to end, one thread, us per 64 frames (limit 1,333), {len(fine)} songs, the slowest first\n")
    print(f"{'song':<34}{'long s':>7}{'mean':>7}{'half':>7}{'p99':>7}{'p99.9':>7}{'most':>7}  {'at s':>8} {'>1000':>6} {'>1333':>6}  next ones elsewhere")
    for s, g in sorted(fine, key=lambda x: -x[1]["slow"][0][0]):
        one = {k: v[0][0] for k, v in g.items() if v[0]}
        (most, where), *rest = g["slow"]
        print(f"{name(s):<34}{one['blocks'] * 64 / 48000:7.0f}{one['mean']:7.0f}{one['half']:7.0f}{one['p99']:7.0f}{one['p999']:7.0f}{most:7.0f}  {where:8.2f}"
              f" {one['over1000']:6.0f} {one['over1333']:6.0f}  " + ", ".join(f"{a:.0f} at {b:.1f}" for a, b in rest))
    cpu = sum(g["mean"][0][0] * g["blocks"][0][0] for _, g in fine) / 1e6
    long = sum(g["blocks"][0][0] * 64 / 48000 for _, g in fine)
    print(f"\nall: {long:.0f} s of music in {cpu:.0f} s of CPU, {100 * cpu / long:.1f} % of a core")
    for s, g, why in got:
        if not g:
            print(f"does not play: {name(s)}: {why}")
    sys.stdout.flush()
    if not PERF:
        return

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        runs = list(pool.map(sampled, enumerate(s for s, _ in fine)))
    every = collections.Counter()
    for _, hits, _ in runs:
        every.update(hits or {})
    where = places(every)
    files, functions, inner, songs = (collections.Counter() for _ in range(4))
    share, first = collections.Counter(), {}
    good = [(s, h) for s, h, _ in runs if h]
    for s, hits in good:
        mine, n = collections.Counter(), sum(hits.values())
        for (lib, sym, off), v in hits.items():
            chain = [] if lib else where.get((sym, off), [])
            own = [(fn, ours(file)) for fn, file in chain if ours(file)]
            file = own[0][1] if own else lib.split(".so")[0].split("-")[0] if lib else "other"
            mine[file] += v
            functions[f"{own[-1][1]}: {short(own[-1][0])}" if own else f"{lib or 'other'}: {short(sym)}"] += v
            inner[f"{own[0][1]}: {short(own[0][0])}" if own else f"{lib or 'other'}: {short(sym)}"] += v
        files.update(mine)
        first[s] = mine
        for k, v in mine.items():
            share[k] += v / n
    total = sum(files.values())
    print(f"\n{total} samples while playing; before and after it: {sum(o for _, h, o in runs if h)}")
    table("By source file, every song counted equally", share, len(good), 30)
    table("By source file, all seconds of CPU together", files, total, 30)
    table("By function that stands by itself in the program (with all that is inlined into it)", functions, total, 40)
    table("By innermost function of ours", inner, total, 60)
    print("\n### Each song's files\n")
    for s, mine in sorted(first.items()):
        n = sum(mine.values())
        print(f"{name(s):<34}" + ", ".join(f"{k} {100 * v / n:.0f}" for k, v in mine.most_common(6)))
    for s, h, why in runs:
        if not h:
            print(f"no profile: {name(s)}: {why}")


main()
