#!/usr/bin/env bash
# The songs the high-pass changes, compared by the level in each third of an octave, and five pairs for a listener.
#   JOBS=8 bash dig/highpass-bands.sh OLDWORK     OLDWORK: the work folder of dig/highpass-songs.sh, with its builds, renders and result.txt
# Renders each song that differs audibly once more (as it was before 12 December), then compares. Can be started again: what is done stays.
# Leaves OLDWORK/bands.txt and OLDWORK/pairs/ (ten files of 15 s and KEY.txt, about 45 MB). Exit code 0 only if every song was compared.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=$(cd "${1:?the work folder of highpass-songs.sh}" && pwd) || exit 1
export J=${JOBS:-8} W
OUT="$W/bands.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
export B="$W/target-before/release/examples/bounce"
[ -x "$B" ] && [ -s "$W/result.txt" ] && [ -d "$W/keep" ] || { say "DID NOT RUN: the build, the renders or result.txt are gone from $W"; exit 1; }
mkdir -p "$W/before"
cd "$W/fixed" || exit 1
one() {
  n=$(basename "$1" .song)
  [ -s "$W/keep/$n-fixed.wav" ] || return 0
  [ -s "$W/before/$n.wav" ] && return 0
  "$B" "$1" "$W/before/$n.part.wav" --no-normalize --threads 1 > "$W/before/$n.log" 2>&1 && mv "$W/before/$n.part.wav" "$W/before/$n.wav" || echo "DID NOT RUN: $1, $(tail -1 "$W/before/$n.log" | cut -c1-160)"
}
export -f one
sed -n 's/^\([^ ]*\.song\) (.*/\1/p' "$W/result.txt" | sort -u | xargs -P "$J" -I{} bash -c 'one {}' | tee -a "$OUT"
say "rendered: $(find "$W/before" -name '*.wav' ! -name '*.part.wav' | wc -l) of $(find "$W/keep" -name '*-fixed.wav' | wc -l)"
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/highpass_bands.py" "$J" "$W" >> "$OUT" 2> "$W/bands.err"
R=$?
tail -5 "$W/bands.err" | tee -a "$OUT"
cat "$W/pairs/KEY.txt" >> "$OUT"
say "=== done, exit $R"
exit $R
