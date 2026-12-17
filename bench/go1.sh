#!/bin/bash
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 SHORT=1
py() { uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python "$@"; }
export HEADS="bare:colour=None;head:;curve:colour='curve';avg1:avg=1;avg6:avg=6;cyc4:cycles=4.0;mu0:mu=0.0;mu4:mu=4.0;long:fade=0.9,quiet=0.25;short:fade=0.25,quiet=0.55"
py run.py
HEADS="head:" py bands.py alto,-100 low,tuned raspy,+50
