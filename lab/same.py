# same.py A.txt B.txt: which songs have the same samples in both. Wrong (exit 1) only if hardly any song rendered.
import sys, os
def read(p): return dict(l.rstrip("\n").split(" ", 1) for l in open(p) if l.strip())
a, b = map(read, sys.argv[1:3])
name = [os.path.basename(p)[:-4] for p in sys.argv[1:3]]
err = lambda d, s: d[s].startswith("ERR")
both = [s for s in a if s in b and not err(a, s) and not err(b, s)]
differ = [s for s in both if a[s] != b[s]]
print(f"== {name[0]} against {name[1]}: {len(both)} songs rendered in both, {len(both) - len(differ)} identical, {len(differ)} differ")
for s in differ: print(f"   {s}: {a[s]} -> {b[s]}")
for s in sorted(set(a) ^ set(b)): print(f"   only in {name[0] if s in a else name[1]}: {s}")
for s in a:
    if s in b and err(a, s) != err(b, s): print(f"   loads in only one: {s}")
for n, d in zip(name, (a, b)):
    for s in d:
        if not err(d, s) and not d[s].endswith("bad 0"): print(f"   not finite in {n}: {s} {d[s]}")
sys.exit(len(both) < 60)
