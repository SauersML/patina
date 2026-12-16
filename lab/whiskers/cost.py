"""What does a voice cost before and after the fix? cost.py OUT [ROUNDS], after pairs.sh OUT (it uses its two builds).

Eight and sixteen held notes with a pulse, a sub and a triangle, before and after taking turns, one render at a time:
run it with nothing else on the machine. Writes OUT/cost.txt."""
import os, re, statistics, subprocess, sys, tempfile

OUT, ROUNDS, SECONDS = os.path.abspath(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 9, 40
NOTES = "C3 E3 G3 B3 D4 F#4 A4 C5 E5 G5 B5 D6 F#6 A6 C7 E7".split()
KINDS = [("pulse", "hollowpad"), ("saw and sub", "nc-bass"), ("triangle, sine", "glasslead"), ("saw, unchanged", "aurora")]


def cpu(side, song, wav):
    run = subprocess.run([f"{OUT}/target-{side}/release/examples/bounce", song, wav, "--no-normalize", "--threads", "1"],
                         cwd=f"{OUT}/{side}", capture_output=True, text=True)
    if run.returncode:
        sys.exit(f"{side} {song}: {run.stderr[-500:]}")
    return float(re.search(r"([\d.]+)s of CPU", run.stdout).group(1))


lines = ["| voice | cost before | after | change | spread of the change over the rounds |", "|---|---|---|---|---|"]
with tempfile.TemporaryDirectory() as tmp:
    for kind, patch in KINDS:
        songs = {}
        for n in (8, 16):
            songs[n] = f"{tmp}/{patch}-{n}.song"
            with open(songs[n], "w") as f:
                f.write(f"bpm 60\ngate 1\n\ntrack t vel=0.2 patch={patch}\n[{' '.join(NOTES[:n])}]:{SECONDS}\n")
        cost = {"before": [], "after": []}
        for r in range(ROUNDS):
            for side in ("before", "after") if r % 2 else ("after", "before"):
                # eight more voices, so whatever runs once per song drops out
                eight, sixteen = (cpu(side, songs[n], f"{tmp}/x.wav") for n in (8, 16))
                cost[side].append((sixteen - eight) / 8 / SECONDS * 100)
        b, a = (statistics.median(cost[s]) for s in ("before", "after"))
        steps = sorted(y - x for x, y in zip(cost["before"], cost["after"]))
        lines.append(f"| {kind} ({patch}) | {b:.3f} % of a core | {a:.3f} % | {100 * (a / b - 1):+.1f} % of the voice | "
                     f"{100 * steps[0] / b:+.1f} to {100 * steps[-1] / b:+.1f} % |")
        print(lines[-1], flush=True)
open(f"{OUT}/cost.txt", "w").write("\n".join(lines) + "\n")
