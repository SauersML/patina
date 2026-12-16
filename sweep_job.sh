#!/bin/bash
# The chord tuner's assumptions, swept. Needs python 3.8 to 3.12 (aifc), numpy, scipy, curl and the open net.
# Fetches single notes from the University of Iowa ("may be downloaded and used for any projects, without restrictions").
#   sweep_job.sh PYTHON PROCESSES
set -eu
cd "$(dirname "$0")"; mkdir -p real
"$1" -B borrow_real_notes.py; "$1" -B slice_guitar.py > slices.txt; "$1" -B pack.py
"$1" -B - <<'P'
import numpy as np
z = np.load("notes.npz")
for i, n, want in (("rp", 41, 0.00678505), ("rg", 25, 0.01148378)):
    v = [np.sqrt(np.mean(z[k].astype(float) ** 2)) for k in z.files if k.startswith(i)]
    print("notes", i, len(v), "of", n, "level %.8f, on the Mac %.8f" % (np.mean(v), want))
    assert len(v) == n and abs(np.mean(v) / want - 1) < 1e-3
P
time "$1" -B sweep_model.py "$2"
