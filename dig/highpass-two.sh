#!/usr/bin/env bash
# Two questions about songs/already-there and the high-pass repair (dig/highpass_two.py). No builds, no renders.
#   bash dig/highpass-two.sh WORKDIR INPUT
#   INPUT: the folder with keep/ from dig/highpass-songs.sh; it is only read
# Leaves WORKDIR/two.txt and WORKDIR/pairs/ (two files of 15 s and KEY.txt). Exit code 0 only if everything was there and as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=${1:?a work folder}; mkdir -p "$W"; W=$(cd "$W" && pwd)
IN=$(cd "${2:?the folder with keep/}" && pwd) || exit 1
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { echo "DID NOT RUN: no numpy" | tee "$W/two.txt"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/highpass_two.py" "$W" "$IN" > "$W/two.txt" 2> "$W/two.err"
R=$?
tail -5 "$W/two.err" | tee -a "$W/two.txt"
echo "=== done, exit $R" | tee -a "$W/two.txt"
exit $R
