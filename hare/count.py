import re, sys
name, body = None, {}
for line in open(sys.argv[1]):
    m = re.match(r"_?(lab_\w+):", line)
    if m:
        name = m[1]; body[name] = []
    elif ".cfi_endproc" in line:
        name = None
    elif name and re.match(r"\s+[a-z]", line):
        body[name].append(line.split())
for name, ops in body.items():
    stack = sum("sp" in " ".join(o[1:]) for o in ops)
    neg = sum(o[0].startswith("fneg") for o in ops)
    print(f"{name:<24} {len(ops):>5} instructions, {stack:>4} touch the stack, {neg:>3} negate")
