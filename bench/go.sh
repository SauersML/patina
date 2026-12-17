#!/bin/bash
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 SHORT=1
py() { uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python "$@"; }
export MOVES="-20,+50,-50,+100,-100,tuned,+300,-500"
export HEADS="bare:colour=None;curve:colour='curve';ramp:colour='curve',ramp=0.01;own:colour='curve',own=True;ownline:own=True;wide:colour='curve',wide=0.05;wider:colour='curve',wide=0.1;lift1:colour='curve',lift=1.5;lift2:colour='curve',lift=3.0;all:colour='curve',own=True,wide=0.05,lift=2.0"
py run.py
