#!/bin/bash
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 SHORT=1
py() { uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python "$@"; }
export MOVES="+100,-100,+200,-200,+300,-300,-500,-700"
O="colour='curve',own=True,lift=2.0,cut=1.5"
export HEADS="free:$O;cap0:$O,cap=0.001;cap50:$O,cap=50;cap100:$O,cap=100;cap200:$O,cap=200"
py run.py
