#!/usr/bin/env python3
"""The live engine's cost in one build, or in two side by side.

    bench/live.py [--count] HEAD [BASE]      (builds of examples/performance.rs)

Times come from running the builds in turn on each case, base head head base,
and keeping the lowest of each number. --count gives instead, through callgrind,
the instructions a frame takes, which are the same on every run, and which source
files they are spent in (give the build line tables:
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only). A case BASE cannot play has a dash
there; one HEAD cannot play fails, and its reason is on stderr.
"""
import collections, concurrent.futures, os, re, subprocess, sys, tempfile


def times(exe, case):
    """[ns a frame, worst 64, worst 128] of a case, None if it crashes."""
    done = subprocess.run([exe, case], stdout=subprocess.PIPE, text=True)
    return None if done.returncode else [float(v) for v in done.stdout.split()[-3:]]


def count(exe, case, frames=4800):
    """Instructions a frame, by source file. Library code counts for the file that uses it."""
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "out")
        done = subprocess.run(["valgrind", "-q", "--tool=callgrind", "--collect-atstart=no", "--toggle-collect=performance::play*",
                        f"--callgrind-out-file={out}", exe, "--runs", "1", "--frames", str(frames), case],
                       stdout=subprocess.DEVNULL)
        if done.returncode:
            return None
        lines = open(out).read().splitlines()
    names, spent = {}, collections.Counter()
    obj = called = where = ""
    program, inclusive = None, False

    def name(kind, text):
        number, _, full = text.partition(" ")
        if full:
            names[kind, number] = full
        return names.get((kind, number), text)

    for line in lines:
        key, eq, value = line.partition("=")
        if key == "ob" and eq:
            obj = name("ob", value)
            program = program or obj
        elif key == "cob" and eq:
            called = name("ob", value)
        elif key in ("fl", "fi", "fe") and eq:
            file = name("fl", value)
            # (a line inlined from the standard library belongs to its user)
            ours = None if "/library/" in file else re.search(r"\bsrc/(.*)\.rs$", file)
            where = ours.group(1) if ours else "other" if key == "fl" else where
        elif key in ("cfl", "cfi") and eq:
            name("fl", value)
        elif key in ("fn", "cfn") and eq:
            name("fn", value)
            called = called if key == "cfn" else ""
        elif key == "calls" and eq:
            inclusive = True
        elif re.match(r"[-+*\d]", line) and obj == program:
            cost = int(line.split()[1])
            if not inclusive:
                spent[where] += cost
            elif called and called != program:
                spent[where] += cost
            if inclusive:
                inclusive, called = False, ""
        elif re.match(r"[-+*\d]", line):
            inclusive = False
    return {k: v / frames for k, v in spent.items()}


def cell(values):
    return " -> ".join("-" if v is None else f"{v:,.0f}" for v in reversed(values))


def change(values):
    return "" if len(values) < 2 or None in values else f"{100 * (values[0] / values[1] - 1):+.1f}%"


def main():
    exes = [a for a in sys.argv[1:] if a != "--count"]
    cases = subprocess.run([exes[0], "--list"], check=True, stdout=subprocess.PIPE, text=True).stdout.split()
    crashed = []
    if "--count" in sys.argv:
        print("| case | instructions/frame | | spent in |\n|---|--:|--:|---|")
        with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
            jobs = {case: [pool.submit(count, exe, case) for exe in exes] for case in cases}
        for case, runs in jobs.items():
            spent = [r.result() for r in runs]
            if spent[0] is None:
                crashed.append(case)
                continue
            total = [s and sum(s.values()) for s in spent]
            top = collections.Counter(spent[0]).most_common(6)
            share = ", ".join(f"{k} {100 * v / total[0]:.0f}%" for k, v in top)
            print(f"| {case} | {cell(total)} | {change(total)} | {share} |")
    else:
        print("| case | ns/frame | | worst 64 frames, us | worst 128, us |\n|---|--:|--:|--:|--:|")
        for case in cases:
            there = [times(exe, case) for exe in reversed(exes)]
            back = [times(exe, case) for exe in exes]
            best = [a and b and [min(p) for p in zip(a, b)] for a, b in zip(reversed(there), back)]
            if best[0] is None:
                crashed.append(case)
                continue
            ns, w64, w128 = zip(*(b or [None] * 3 for b in best))
            print(f"| {case} | {cell(ns)} | {change(ns)} | {cell(w64)} | {cell(w128)} |")
    if crashed:
        print(f"\n**Crashed:** {', '.join(crashed)}")
        sys.exit(1)


main()
