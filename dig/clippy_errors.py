"""clippy_errors.py WORK TITLE EXIT < cargo's JSON: every error once, with its place and the lines clippy shows; the warnings only counted.
With a fourth argument, a prefix (clippy::): messages of any level whose lint is on, for the run where the errors are turned into warnings."""
import collections
import json
import sys

work, title, code = sys.argv[1:4]
every = len(sys.argv) > 4
seen, warnings, units, broken = {}, collections.Counter(), set(), 0
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        broken += 1
        continue
    if m.get("reason") == "compiler-artifact" and "patina" in m.get("package_id", ""):
        units.add("/".join(m["target"]["kind"]) + " " + m["target"]["name"])
    if m.get("reason") != "compiler-message":
        continue
    d = m["message"]
    lint = (d.get("code") or {}).get("code") or ""
    if d["level"] != "error" and not (every and lint.startswith("clippy::")):
        warnings[lint or "no name"] += 1
        continue
    if d["message"].startswith("aborting due to") or d["message"].startswith("could not compile"):
        continue
    at = next((f"{s['file_name']}:{s['line_start']}:{s['column_start']}" for s in d["spans"] if s["is_primary"]), "no place")
    key = (lint, at, d["message"])
    seen.setdefault(key, (d["rendered"], set()))[1].add("/".join(m["target"]["kind"]) + " " + m["target"]["name"])
print(f"\n=== {title}: exit {code}, {len(seen)} {'findings' if every else 'errors'}, {sum(warnings.values())} other messages left alone, {len(units)} parts of patina got through")
print("    through: " + ", ".join(sorted(units)[:60]))
for (lint, at, message), (rendered, targets) in sorted(seen.items(), key=lambda t: (t[0][0], t[0][1])):
    kind = "clippy" if lint.startswith("clippy::") else ("the compiler's own lint" if lint and not lint.startswith("E0") else "doesn't compile")
    print(f"--- {lint or 'no name'} at {at} ({kind}; in {', '.join(sorted(targets)[:4])})")
    print("\n".join("    " + l for l in rendered.rstrip().splitlines()[:30]))
if broken:
    print(f"    {broken} lines weren't JSON")
