#!/usr/bin/env python3
"""A throwaway: which of our functions a song's CPU goes to, in two builds.
   where.py PERF BEFORE AFTER ROUNDS SONG ...     (built with line tables)

Milliseconds of CPU for one pass through the song, by the innermost function of
ours that a sample lands in; the functions that changed most come first."""
import collections
import os
import re
import shutil
import subprocess
import sys

PERF, EXES, ROUNDS, SONGS = sys.argv[1], [os.path.abspath(e) for e in sys.argv[2:4]], int(sys.argv[4]), sys.argv[5:]
HZ = 4999


def sampled(exe, song):
    """{(symbol, offset) or library: samples} while the song plays"""
    data = "/tmp/where.data"
    run = subprocess.run(["sudo", "--preserve-env=SPAN", PERF, "record", "-q", "-e", "cpu-clock", "-F", str(HZ), "-k", "CLOCK_MONOTONIC", "-o", data, "--", exe, song, "1"],
                         capture_output=True, text=True)
    span = [float(v) for v in re.findall(r"^(?:from|to) (\S+)", run.stdout, re.M)]
    assert run.returncode == 0 and len(span) == 2, run.stderr[-300:]
    said = subprocess.Popen(["sudo", PERF, "script", "-i", data, "--no-demangle", "--no-inline", "-F", "time,ip,sym,symoff,dso"], stdout=subprocess.PIPE, text=True)
    hits = collections.Counter()
    for line in said.stdout:
        m = re.match(r"\s*([\d.]+):\s+[0-9a-f]+\s+(.*?)\s+\((.*)\)\s*$", line)
        if m and span[0] <= float(m[1]) <= span[1]:
            sym, _, off = m[2].partition("+0x")
            lib = os.path.basename(m[3])
            hits[(sym, int(off or "0", 16)) if lib == os.path.basename(exe) else f"{lib}: {sym.split('@')[0]}"] += 1
    subprocess.run(["sudo", "python3", "-c", f"import os; os.remove('{data}')"])
    return hits


def places(exe, spots):
    start = {}
    for line in subprocess.run(["nm", exe], capture_output=True, text=True).stdout.splitlines():
        part = line.split()
        if len(part) == 3 and part[1] in "tTwW":
            start[part[2]] = int(part[0], 16)
    want = {start[s] + off: (s, off) for s, off in spots if s in start}
    tool = next(filter(None, (shutil.which(f"llvm-symbolizer-{v}") for v in range(21, 13, -1))), None) or shutil.which("llvm-symbolizer")
    call = [tool, "--output-style=GNU"] if tool else ["addr2line"]
    said = subprocess.run([*call, "-a", "-f", "-i", "-C", "-e", exe], text=True, capture_output=True, input="".join(f"{a:#x}\n" for a in want)).stdout
    lines, found, i, here = said.splitlines(), {}, 0, []
    while i < len(lines):
        if re.fullmatch(r"0x[0-9a-f]+", lines[i]):
            here = found.setdefault(want.get(int(lines[i], 16)), [])
            i += 1
        else:
            here.append((lines[i], lines[i + 1] if i + 1 < len(lines) else ""))
            i += 2
    return found


def ours(file):
    if re.search("/library/|/rustc/|/deps/|/.cargo/|hashbrown", file):
        return None
    m = re.search(r"\bsrc/(.*)\.rs\b", file)
    return m and m[1]


def short(fn):
    fn = re.sub(r"::h[0-9a-f]{16}$", "", fn).replace("patina::", "")
    fn = re.sub(r"<([^<>]*) as [^<>]*>", r"\1", fn)
    return "::".join(fn.split("::")[-2:])[:60]


def by_function(exe, song):
    hits = sum((sampled(exe, song) for _ in range(ROUNDS)), collections.Counter())
    where = places(exe, {k for k in hits if isinstance(k, tuple)})
    rows = collections.Counter()
    for key, v in hits.items():
        known = [(short(fn), ours(file)) for fn, file in where.get(key, []) if ours(file)] if isinstance(key, tuple) else []
        name = f"{known[0][1]}: {known[0][0]}" if known else key if isinstance(key, str) else f"other: {short(key[0])}"
        # (what the library or a hash table did for the sample loop, apart)
        if known and where[key] and not ours(where[key][0][1]):
            name += f"  <- {short(where[key][0][0])[:30]}"
        rows[name] += 1000 * v / HZ / ROUNDS
    return rows


for song in SONGS:
    a, b = (by_function(exe, song) for exe in EXES)
    print(f"\n### {song}: {sum(a.values()):.0f} -> {sum(b.values()):.0f} ms of CPU\n")
    print("  before     after    change   ms")
    names = sorted(set(a) | set(b), key=lambda n: -max(a[n], b[n]))
    for n in names[:45]:
        print(f"{a[n]:8.1f}  {b[n]:8.1f}  {b[n] - a[n]:+8.1f}   {n}")
