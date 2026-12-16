#!/usr/bin/env bash
# How loud a sung note is, and the rests between, for the default of duck_level=.
#   bash dig/breath.sh WORKDIR     one processor; downloads 40 public takes; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=${1:?a folder to work in}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy scipy
"$W/py/bin/python" "$HERE/breath.py" "$W/takes" > "$W/result.txt" 2>&1
echo "=== done, exit $?" >> "$W/result.txt"
tail -40 "$W/result.txt"
