"""scripts/bundle-au.sh without its two delete lines, for a fresh machine where there is nothing to delete."""
import re
P = "scripts/bundle-au.sh"
lines = open(P).read().split("\n")
kept = [l for l in lines if not re.match(r"\s*rm\s", l)]
assert len(lines) - len(kept) in (0, 2), "not the script I know"
assert not any(re.search(r"\brm\b", l) for l in kept), "an rm is left"
open(P, "w").write("\n".join(kept))
print("taken out:", len(lines) - len(kept))
