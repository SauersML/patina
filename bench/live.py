#!/usr/bin/env python3
"""The live engine's cost in one build, or in two side by side.

    bench/live.py [--count] HEAD [BASE]      (builds of examples/performance.rs)

Times come from running the builds in turn, base head head base, and keeping
the lowest of each number. --count adds, through callgrind, the instructions a
frame takes, which are the same on every run, and which source files they are
spent in (give the build line tables: CARGO_PROFILE_RELEASE_DEBUG=line-tables-only).
"""
import collections, concurrent.futures, os, re, subprocess, sys, tempfile


def times(exe):
    rows = subprocess.run([exe], check=True, capture_output=True, text=True).stdout.splitlines()[1:]
    return {name: [float(v) for v in values] for name, *values in map(str.split, rows)}


def count(exe, case, frames=4800):
    """Instructions a frame, by source file. Library code counts for the file that uses it."""
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "out")
        subprocess.run(["valgrind", "--tool=callgrind", "--collect-atstart=no", "--toggle-collect=performance::play*",
                        f"--callgrind-out-file={out}", exe, "--runs", "1", "--frames", str(frames), case],
                       check=True, capture_output=True)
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


def main():
    exes = [a for a in sys.argv[1:] if a != "--count"]
    best = [{} for _ in exes]
    for i in [*reversed(range(len(exes))), *range(len(exes))]:
        for case, values in times(exes[i]).items():
            best[i][case] = [min(p) for p in zip(values, best[i].get(case, values))]
    cell = lambda values: " -> ".join(f"{v:,.0f}" for v in reversed(values))
    change = lambda values: f"{100 * (values[0] / values[1] - 1):+.1f}%" if len(values) > 1 else ""
    print("| case | ns/frame | | worst 64 frames, us | worst 128, us |\n|---|--:|--:|--:|--:|")
    for case in best[0]:
        ns, w64, w128 = zip(*(b[case] for b in best))
        print(f"| {case} | {cell(ns)} | {change(ns)} | {cell(w64)} | {cell(w128)} |")
    if "--count" not in sys.argv:
        return
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        jobs = {case: [pool.submit(count, exe, case) for exe in exes] for case in best[0]}
    print("\n| case | instructions/frame | | spent in |\n|---|--:|--:|---|")
    for case, runs in jobs.items():
        spent = [r.result() for r in runs]
        total = [sum(s.values()) for s in spent]
        share = ", ".join(f"{k} {100 * v / total[0]:.0f}%" for k, v in collections.Counter(spent[0]).most_common(6))
        print(f"| {case} | {cell(total)} | {change(total)} | {share} |")


main()
