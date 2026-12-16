"""true_times.py with a stand-in for the Rust: hears every note 12 ms late, changes nothing. Shows what times the Rust would be given."""
import re
import runpy
import sys

import numpy as np

who = sys.argv[1]
sys.argv = ["true_times.py", "OLD", "NEW", "ps"]
import last_bench as L
import last_strums as S

sys.argv.insert(1, who)

hz = lambda m: 440 * 2 ** ((m - 69) / 12)
seen = set()


def call(cmd, *a):
    if cmd == "change":
        (np.fromfile(a[0], "<f4") * 1).astype("<f4").tofile(a[2])
        said = L.BOX + " " + " | ".join(re.sub(r"(\d+) (\d+) ([\d.]+) .* (\S+) (\S+)$", lambda m: f"{int(m[1]) / 44.1:.1f}-{int(m[2]) / 44.1:.1f} {float(m[3]):.0f}Hz {m[4]} {m[5]}", s) for s in map(str, a[3:]))
        if said not in seen and " 0 0" in said:
            seen.add(said)
            print("   ", said)
        return ""
    out, n = [], int(S.SECS * S.SR)
    chords = [(float(s.split(":")[0]) - 0.2, [int(k) for k in s.split(":")[1].split(",")]) for s in a[2:]]
    for t, keys in chords:
        out += [(int((t + 0.012) * 44100), k) for k in keys if not any(k2 == k and NOW == "rings through" for _, k2 in out)]
    ends = [min([o for o, _ in out if o > on + 4410] or [n]) for on, _ in out]
    return "\n".join(f"{on} {end} {hz(k)} 0.0001" for (on, k), end in zip(out, ends))


one = S.one


def named(inst, name):
    global NOW
    NOW = name
    print(name)
    return one(inst, name)


L.call, S.one = call, named
runpy.run_path("true_times.py", run_name="dry")
