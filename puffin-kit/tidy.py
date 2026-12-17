"""tidy.py PATH...: go.sh's own leftovers of one patch: the long WAV, the two songs, and an .err file if it is empty."""
import os, sys
for p in sys.argv[1:]:
    if os.path.exists(p) and (not p.endswith(".err") or os.path.getsize(p) == 0): os.remove(p)
