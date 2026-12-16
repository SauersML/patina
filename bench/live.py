#!/usr/bin/env python3
"""The live engine's cost in one build, or in two side by side.

    bench/live.py [--count] HEAD [BASE]      (builds of examples/performance.rs)

Times come from running the builds in turn on each case, base head head base,
and keeping the lowest of each number. --count gives instead, through callgrind,
the instructions a frame takes, which are the same on every run, and which source
files they are spent in (give the build line tables:
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only). A case BASE cannot play has a dash
there; one HEAD cannot play fails, and its reason is on stderr. So do two cases
that sound the same: one of them does not play what its name says.
"""
import collections, concurrent.futures, os, re, subprocess, sys, tempfile


def times(exe, case):
    """[ns a frame, worst 64, worst 128, the sound's fingerprint] of a case, None if it crashes."""
    done = subprocess.run([exe, case], stdout=subprocess.PIPE, text=True)
    *numbers, sound = done.stdout.split()[-4:] or [""]
    return None if done.returncode else [*map(float, numbers), sound]


FRAMES = 4800


def spent(exe, case, frames):
    """Instructions of a whole run by source file, a library's by its name. None if it crashes."""
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "out")
        done = subprocess.run(["valgrind", "-q", "--tool=callgrind", f"--callgrind-out-file={out}",
                               exe, "--runs", "1", "--frames", str(frames), case], stdout=subprocess.DEVNULL)
        if done.returncode:
            return None
        with open(out) as f:
            lines = f.read().splitlines()
    names, files = {}, collections.Counter()
    library = where = home = ""
    callee = False
    for line in lines:
        key, _, value = line.partition("=")
        if key in ("ob", "cob", "fl", "fi", "fe", "cfl", "cfi"):
            # "(7) name" the first time, "(7)" from then on
            number, _, full = value.partition(" ")
            full = names.setdefault((key.endswith("ob"), number), full)
            if key == "ob":
                file = os.path.basename(full)
                library = "" if file == os.path.basename(exe) else file.split(".")[0]
            elif key in ("fl", "fi", "fe"):
                # (what is inlined from other people's crates belongs to its user)
                ours = not re.search("/library/|/deps/|/.cargo/", full) and re.search(r"\bsrc/(.*)\.rs$", full)
                where = ours.group(1) if ours else "other" if key == "fl" else where
                home = where if key == "fl" else home
        elif key == "fn":
            # (back from what was inlined into the function before)
            where = home
        elif key == "calls":
            callee = True
        elif re.match(r"[-+*\d]", line):
            # (the line after `calls` is what the callee took: counted there)
            if not callee:
                files[library or where] += int(line.split()[1])
            callee = False
        elif line.startswith("totals:"):
            total = int(line.split()[1])
            if abs(sum(files.values()) - total) > total / 100:
                sys.exit(f"{case}: {sum(files.values())} instructions by file, but callgrind counted {total}")
    return files


def count(exe, case):
    """Instructions a frame by source file: a run of FRAMES frames, less one of none."""
    whole, start = spent(exe, case, FRAMES), spent(exe, case, 0)
    return whole and start and {k: (v - start[k]) / FRAMES for k, v in whole.items()}


def cell(values):
    return " -> ".join("-" if v is None else f"{v:,.0f}" for v in reversed(values))


def change(values):
    return "" if len(values) < 2 or None in values else f"{100 * (values[0] / values[1] - 1):+.1f}%"


def main():
    exes = [a for a in sys.argv[1:] if a != "--count"]
    cases = subprocess.run([exes[0], "--list"], check=True, stdout=subprocess.PIPE, text=True).stdout.split()
    crashed, heard = [], collections.defaultdict(list)
    if "--count" in sys.argv:
        print("| case | instructions/frame | | spent in |\n|---|--:|--:|---|")
        with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
            jobs = {case: [pool.submit(count, exe, case) for exe in exes] for case in cases}
        for case, runs in jobs.items():
            files = [r.result() for r in runs]
            if files[0] is None:
                crashed.append(case)
                continue
            total = [s and sum(s.values()) for s in files]
            top = collections.Counter(files[0]).most_common(6)
            share = ", ".join(f"{k} {100 * v / total[0]:.0f}%" for k, v in top)
            print(f"| {case} | {cell(total)} | {change(total)} | {share} |")
    else:
        print("| case | ns/frame | | worst 64 frames, us | worst 128, us | sound |\n|---|--:|--:|--:|--:|---|")
        for case in cases:
            there = [times(exe, case) for exe in reversed(exes)]
            back = [times(exe, case) for exe in exes]
            best = [a and b and [min(p) for p in zip(a, b)] for a, b in zip(reversed(there), back)]
            if best[0] is None:
                crashed.append(case)
                continue
            ns, w64, w128, sound = zip(*(b or [None] * 4 for b in best))
            heard[sound[0]].append(case)
            same = "" if len(sound) < 2 or None in sound else "same" if sound[0] == sound[1] else "differs"
            print(f"| {case} | {cell(ns)} | {change(ns)} | {cell(w64)} | {cell(w128)} | {same} |")
    if crashed:
        print(f"\n**Crashed:** {', '.join(crashed)}")
    twins = [", ".join(cases) for cases in heard.values() if len(cases) > 1]
    if twins:
        print(f"\n**The same sound under two names:** {'; '.join(twins)}")
    sys.exit(bool(crashed or twins))


main()
