#!/usr/bin/env bash
# What the averages over a whole song hid of the high-pass repair, and pairs at their own loudness. No builds, no renders.
#   JOBS=4 bash dig/highpass-more.sh WORKDIR INPUT
#   INPUT: the folder with keep/ from dig/highpass-songs.sh; it is only read
# Leaves WORKDIR/more.txt and WORKDIR/pairs/ (up to six files of 15 s and KEY.txt). Exit code 0 only if everything was there and as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=${1:?a work folder}; mkdir -p "$W"; W=$(cd "$W" && pwd)
IN=$(cd "${2:?the folder with keep/}" && pwd) || exit 1
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { echo "DID NOT RUN: no numpy" | tee "$W/more.txt"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/highpass_more.py" "${JOBS:-4}" "$W" "$IN" > "$W/more.txt" 2> "$W/more.err"
R=$?
tail -5 "$W/more.err" | tee -a "$W/more.txt"
echo "=== done, exit $R" | tee -a "$W/more.txt"
exit $R
