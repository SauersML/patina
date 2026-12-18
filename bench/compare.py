#!/usr/bin/env python3
"""What a change does to the songs.

    python3 bench/compare.py BASE HEAD > report.md

BASE and HEAD are two builds of the `bounce` example, run on one machine.
Twelve seconds from the middle of every song in songs/ and films/ go through
both: one line each, with the CPU seconds, the null test and the loudness. So
do the test songs in bench/, which play recordings: most songs that do need a
file that is not in the repo. BASE records bench/take.song for them. A song
that changed is only reported; one that crashes, goes silent or puts out
something that is not a number in HEAD, and did not in BASE, fails.

The seconds are rough: songs render side by side, once each. bench/live.py is
the measure of the engine's speed.
"""
import array
import concurrent.futures
import glob
import json
import math
import os
import re
import subprocess
import sys
import tempfile

SECONDS = 12


def bounce(exe, song, span, wav):
    """(samples, peak, LUFS, CPU seconds), or why it does not render."""
    run = subprocess.run([exe, song, wav, "--range", span, "--no-normalize", "--threads", "1"],
                         capture_output=True, text=True)
    if run.returncode:
        said = [line for line in run.stderr.splitlines() if line and not line.startswith("warning")]
        return " ".join(said[:2]) or f"exit {run.returncode}"
    peak, lufs = re.search(r"peak (\S+) dBFS.* (\S+) LUFS", run.stdout).groups()
    cpu = re.search(r"([\d.]+)s of CPU", run.stdout).group(1)
    with open(wav, "rb") as f:
        samples = array.array("f", f.read()[44:])
    os.remove(wav)
    return samples, float(peak), float(lufs), float(cpu)


def middle(exe, song, tmp):
    """A span from the middle of the song, as --range takes it."""
    path = f"{tmp}/{os.path.basename(song)}.json"
    if subprocess.run([exe, song, "--export-events", path], capture_output=True).returncode:
        return "0s..1s"
    with open(path) as f:
        end = max((e["t"] for e in json.load(f)["events"]), default=0.0)
    start = max(0.0, end / 2 - SECONDS / 2)
    return f"{start:.3f}s..{start + SECONDS:.3f}s"


def loudness(render):
    # (a tape hisses at -69 with no note on it; the quietest song is at -35)
    return "silent" if render[2] <= -60 else f"{render[2]:.1f}"


def null(b, h):
    """(what the null test says, whether HEAD broke the song)."""
    if isinstance(h, str):
        return f"BROKEN: {h}", True
    if b[0].tobytes() == h[0].tobytes():
        return "bit-identical", False
    if not all(map(math.isfinite, h[0])) and all(map(math.isfinite, b[0])):
        return "BROKEN: not a number", True
    if h[1] < -90 < b[1]:
        return "BROKEN: silent", True
    if len(b[0]) != len(h[0]):
        return f"{len(b[0])} and {len(h[0])} samples", False
    worst = max(abs(x - y) for x, y in zip(b[0], h[0]))
    peak = max(max(map(abs, b[0])), max(map(abs, h[0])), 1e-30)
    return f"differs, {20 * math.log10(peak / max(worst, 1e-30)):.0f} dB under the peak", False


def main():
    base, head = sys.argv[1:3]
    same, other, skipped, broke = [], [], [], 0
    with tempfile.TemporaryDirectory() as tmp:
        def both(song):
            span, name = middle(base, song, tmp), song[:-5].removeprefix("songs/")
            wav = f"{tmp}/{os.path.basename(song)}"
            b, h = (bounce(exe, song, span, f"{wav}.{k}.wav") for k, exe in enumerate((base, head)))
            if isinstance(b, str):
                return name, None, f"{name} ({b if isinstance(h, str) else 'renders now'})", False
            verdict, bad = null(b, h)
            seconds, lufs = ("-", "-") if isinstance(h, str) else (f"{h[3]:.2f}", loudness(h))
            row = f"| {name} | {b[3]:.2f} | {seconds} | {verdict} | {loudness(b)} | {lufs} |"
            return name, verdict, row, bad

        os.makedirs("renders", exist_ok=True)
        subprocess.run([base, "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True)
        songs = sorted(sum(map(glob.glob, ("songs/*.song", "films/*/*.song", "bench/*.song")), []))
        with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
            for _, verdict, row, bad in pool.map(both, songs):
                (skipped if verdict is None else same if verdict == "bit-identical" else other).append(row)
                broke += bad

        print(f"### {SECONDS} s from the middle of every song: {len(same)} bit-identical, "
              f"{len(other) - broke} changed, {broke} broken\n")
        print("| song | CPU s base | head | null test | LUFS base | head |\n|---|---|---|---|---|---|")
        print("\n".join(other + same))
        if skipped:
            print(f"\nThe base does not render: {', '.join(skipped)}")
    sys.exit(broke > 0)


main()
