"""A check-up for every song: does it load, render, clip, go silent, crash?

    checkup.py SONGDIR BINARY SHARD/OF       (from a patina checkout)

One line a song. Bugs, not taste: a crash or load error, non-finite samples,
samples at full scale, a silent mix, a stem that never sounds though its track
has notes, a hole of 4 s or more inside the song, DC, stolen voices.
"""
import glob
import os
import re
import shutil
import subprocess
import sys

import ears

songs, binary, shard = sys.argv[1:4]
i, n = map(int, shard.split("/"))
for song in sorted(glob.glob(f"{songs}/*.song"))[i::n]:
    name = os.path.basename(song)[:-5]
    bad, note = [], []
    text = open(song).read()
    need = [f for f in re.findall(r"(?:sample|vocal|wav|pitch|smp)=(\S+\.wav)", text) if not os.path.exists(f)]
    if need:
        print(f"{name}: SKIPPED, needs recordings that are not in the repo: {', '.join(sorted(set(need))[:3])}", flush=True)
        continue

    def run(*args):
        try:
            r = subprocess.run([binary, song, *args], capture_output=True, text=True, timeout=1200)
        except subprocess.TimeoutExpired:
            return None, "", "took over 20 minutes"
        return r.returncode, r.stdout, r.stderr

    code, out, err = run("mix.wav", "--no-normalize")
    lines = [l for l in err.splitlines() if l.strip()]
    if code != 0:
        print(f"{name}: {'CRASH' if code in (101, None) or code < 0 else 'ERROR'} {' / '.join(lines[-3:])[:300]}", flush=True)
        continue
    m = ears.whole(ears.load("mix.wav"))
    speed = re.search(r"\(([\d.]+)x realtime", out)
    for what, on in ((f"NOT-FINITE {m['bad']}", m["bad"]), ("SILENT", m.get("silent")), (f"CLIPS {m.get('over')} samples at 0 dBFS", m.get("over")),
                     (f"FLAT-TOPS {m.get('flat')}", m.get("flat", 0) > 3), (f"DC {m.get('dc', 0):.3f}", m.get("dc", 0) > 0.005)):
        if on:
            bad.append(what)
    at, long = m.get("hole", (0, 0))
    if long >= 4 and at + long < m["secs"] - 0.5:
        note.append(f"silent {long:.0f} s from {at:.0f} s")
    note += [f"{len(w)} warnings: {w[0][:140]}" for w in [[l for l in lines if l.startswith("warning")]] if w]
    code, out, err = run("--render-stems", "stems")
    if code != 0:
        bad.append("STEMS FAIL " + " / ".join(err.splitlines()[-2:])[:200])
    for stem, peak in re.findall(r"^(\S+) +(-?[\d.]+|-inf|NaN) +\S+ +\S+$", out, re.M):
        if stem != "stem" and (peak in ("-inf", "NaN") or float(peak) < -80):
            # silent on purpose: a modulator at gain=0
            line = next((l for l in text.splitlines() if re.match(rf"track {re.escape(stem)}\b", l)), "")
            (note if re.search(r"\bgain=0\b", line) else bad).append(f"SILENT STEM {stem} ({peak} dBFS)")
    shutil.rmtree("stems", ignore_errors=True)
    print(f"{name}: {'; '.join(bad) or 'ok'}  [{m['lufs']:.1f} LUFS, peak {m['peak']:.1f}, true {m.get('true', -120):.1f}, crest {m.get('crest', 0):.1f}, "
          f"{m['secs']:.0f}s, {speed[1] if speed else '?'}x]{'  note: ' + '; '.join(note) if note else ''}", flush=True)
