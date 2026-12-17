#!/bin/bash
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 SHORT=1
py() { uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python "$@"; }
export MOVES="-20,+50,-50,+100,-100,tuned,+300,-500"
export HEADS="bare:colour=None;curve:colour='curve';cut15:colour='curve',cut=1.5;cut25:colour='curve',cut=2.5;own:colour='curve',own=True;owncut:colour='curve',own=True,cut=1.5;wide:colour='curve',wide=0.05,cut=1.5;wider:colour='curve',wide=0.1,cut=1.5;widown:colour='curve',wide=0.05,own=True,cut=1.5"
py run.py
