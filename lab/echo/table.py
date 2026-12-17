"""All songs of one run in one table: python table.py OUT"""
import json
import sys
from pathlib import Path

out = Path(sys.argv[1])
ROWS = ["beat", "bass", "chords", "lead", "pitched, any track"]
print("| song | " + " | ".join(ROWS) + " | with ends | Basic Pitch, mix | ... taken apart | far, dB | truth, got | s |")
print("|---" * (len(ROWS) + 7) + "|")
total, why = {}, {}
for f in sorted(out.glob("m*.result.json"), key=lambda f: int(f.name[1:].split(".")[0])):
    r = json.loads(f.read_text())
    t = f.with_name(f.name.replace("result", "theirs"))
    t = json.loads(t.read_text()) if t.exists() else {}
    cells = [f"{r[k]['f1']} ({r[k]['right']}/{r[k]['true']}, +{r[k]['made_up']})" if k in r else "" for k in ROWS]
    a, b = t.get("mix", {}).get("f1", ""), t.get("taken apart, together", {}).get("f1", "")
    print(f"| {r['n']} | " + " | ".join(cells) + f" | {r['pitched, any track']['with_ends']} | {a} | {b} | {r['far, dB']} | {r['ideal']}, {r['got']} | {r['seconds']} |")
    for k in ROWS:
        for x in ("true", "found", "right"):
            total.setdefault(k, {}).setdefault(x, 0)
            total[k][x] += r[k][x]
    for side, kinds in r["why"].items():
        for w, n in kinds.items():
            why.setdefault(side, {})[w] = why.get(side, {}).get(w, 0) + n
print()
for k, v in total.items():
    print(f"- {k}: {200 * v['right'] / max(1, v['true'] + v['found']):.1f} ({v['right']} of {v['true']} found, {v['found'] - v['right']} made up)")
for side, kinds in why.items():
    print(f"- {side}: " + ", ".join(f"{w} {n}" for w, n in sorted(kinds.items(), key=lambda x: -x[1])))
