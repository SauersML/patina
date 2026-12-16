#!/usr/bin/env python3
"""A throwaway: what the voice cards of ordinary songs spend their time on.
   cards.py EXE PERF     (built with frame pointers and line tables)

Every song once under PERF with its calls, so that the maths library counts for
whoever called it. Songs that are mostly something else are left out."""
import collections
import concurrent.futures
import glob
import os
import re
import shutil
import subprocess
import sys

EXE, PERF = os.path.abspath(sys.argv[1]), sys.argv[2]
NOT = {"singing-plate", "films/grain/grain", "films/bird/bird", "films/water/water", "first-rain", "guitar", "strings", "wire-and-bell"}
SONGS = [s for s in sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song")) if s[:-5].removeprefix("songs/") not in NOT]


def sampled(job):
    """(song, {frames, the innermost first: samples})"""
    at, song = job
    data = f"/tmp/cards-{at}.data"
    run = subprocess.run(["sudo", PERF, "record", "-q", "-e", "cpu-clock", "-F", "499", "-k", "CLOCK_MONOTONIC", "--call-graph", "fp", "-o", data,
                          "--", EXE, song, "1"], capture_output=True, text=True)
    span = [float(v) for v in re.findall(r"^(?:from|to) (\S+)", run.stdout, re.M)]
    if run.returncode or len(span) != 2:
        return song, None
    said = subprocess.Popen(["sudo", PERF, "script", "-i", data, "--no-demangle", "-F", "time,ip,sym,symoff,dso"], stdout=subprocess.PIPE, text=True)
    hits, now, frames = collections.Counter(), None, []
    for line in said.stdout:
        m = re.match(r"\s*([\d.]+):\s*$", line)
        if m:
            now, frames = float(m[1]), []
        elif not line.strip():
            if now is not None and frames and span[0] <= now <= span[1]:
                hits[tuple(frames[:6])] += 1
            now = None
        elif now is not None:
            m = re.match(r"\s*[0-9a-f]+\s+(.*?)\s+\((.*)\)\s*$", line)
            if m:
                sym, _, off = m[1].partition("+0x")
                lib = os.path.basename(m[2])
                frames.append(("" if lib == os.path.basename(EXE) else lib, sym, int(off or "0", 16)))
    subprocess.run(["sudo", "python3", "-c", f"import os; os.remove('{data}')"])
    return song, hits


def places(spots):
    start = {}
    for line in subprocess.run(["nm", EXE], capture_output=True, text=True).stdout.splitlines():
        part = line.split()
        if len(part) == 3 and part[1] in "tTwW":
            start[part[2]] = int(part[0], 16)
    want = {start[s] + off: (s, off) for s, off in spots if s in start}
    tool = next(filter(None, (shutil.which(f"llvm-symbolizer-{v}") for v in range(21, 13, -1))), None) or shutil.which("llvm-symbolizer")
    call = [tool, "--output-style=GNU"] if tool else ["addr2line"]
    said = subprocess.run([*call, "-a", "-f", "-i", "-C", "-e", EXE], text=True, capture_output=True, input="".join(f"{a:#x}\n" for a in want)).stdout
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
    return "::".join(fn.split("::")[-2:])[:56]


def table(title, rows, total, most):
    print(f"\n### {title}\n")
    for key, v in rows.most_common(most):
        print(f"  {100 * v / total:5.1f} %  {key}")


with concurrent.futures.ThreadPoolExecutor(4) as pool:
    runs = [(s, h) for s, h in pool.map(sampled, enumerate(SONGS)) if h]
# (a caller's address is the one it returns to: one back lies in the call)
where = places({(s, off if n == 0 else off - 1) for _, h in runs for f in h for n, (lib, s, off) in enumerate(f) if not lib})
whole, parts, files, finer, songs = (collections.Counter() for _ in range(5))
CARD = re.compile(r"run_cards|run_card\b|Voice>?::|LadderFilter|LadderBank|midpoint")
for song, hits in runs:
    mine = collections.Counter()
    for frames, v in hits.items():
        chain = []
        for n, (lib, sym, off) in enumerate(frames):
            chain += [] if lib else [(fn, ours(file)) for fn, file in where.get((sym, off if n == 0 else off - 1), [])]
        known = [(fn, f) for fn, f in chain if f]
        lib = frames[0][0]
        if any(CARD.search(fn) for fn, _ in known):
            group = "voice cards"
            fn, file = known[0]
            files[file] += v
            finer[f"{file}: {short(fn)}" + (f" calling {frames[0][1].split('@')[0]}" if lib else "")] += v
        elif any("Tape" in fn or "tape::" in fn for fn, _ in known):
            group = "tape"
        elif any("master_effects" in fn for fn, _ in known):
            group = "effects of the whole mix"
        elif any("DrumMachine" in fn for fn, _ in known):
            group = "drums"
        elif any("physical" in (f or "") for _, f in known):
            group = "struck and blown bodies"
        elif any("desk_next" in fn or "strip_one" in fn or "onto_desk" in fn for fn, _ in known):
            group = "the desk: strips, sends, players"
        else:
            group = f"rest ({known[-1][1]})" if known else f"rest ({lib or 'unknown'})"
        whole[group] += v
        mine[group] += v
    songs[song] = mine["voice cards"] / sum(mine.values())
total = sum(whole.values())
print(f"{len(runs)} ordinary songs, {total} samples while playing; left out: {', '.join(sorted(NOT))}")
table("The whole of these songs", whole, total, 14)
cards = sum(files.values())
table(f"The voice cards, by file ({100 * cards / total:.0f} % of these songs)", files, cards, 14)
table("The voice cards, by innermost function of ours", finer, cards, 60)
order = sorted(songs.items(), key=lambda x: -x[1])
print("\nshare of the voice cards by song, most:", ", ".join(f"{s[:-5].removeprefix('songs/')} {100 * v:.0f} %" for s, v in order[:6]))
print("least:", ", ".join(f"{s[:-5].removeprefix('songs/')} {100 * v:.0f} %" for s, v in order[-6:]))
