#!/bin/bash
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 SHORT=1
py() { uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python "$@"; }
export MOVES="-20,+20,+50,-50,+100,-100,tuned,+200,-200,-300,-700"
O="colour='curve',own=True"
export HEADS="own:$O;cut15:$O,cut=1.5;cut25:$O,cut=2.5;lift15:$O,lift=1.5;lift2:$O,lift=2.0;both:$O,lift=2.0,cut=2.0;both15:$O,lift=2.0,cut=1.5;quiet3:$O,lift=2.0,cut=1.5,quiet=0.3;reach1:$O,lift=2.0,cut=1.5,reach=1"
py run.py
