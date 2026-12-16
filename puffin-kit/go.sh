#!/bin/bash
# go.sh OUT JOBS [names...], started inside a patina checkout. Puts this kit's patches into patches/, renders each patch's
# phrase and its single keys with the `bounce` example, measures them, keeps the phrase WAVs and throws the rest away.
set -euo pipefail
mkdir -p "$1"; export out=$(realpath "$1") jobs=${2:-8} here=$(dirname "$(realpath "$0")") repo=$PWD; shift; shift || true
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
cp "$here"/patches/*.patch patches/
[ -n "${BOUNCE:-}" ] || cargo build --release --no-default-features --example bounce 2>&1 | tail -3
export bin="${BOUNCE:-${CARGO_TARGET_DIR:-$repo/target}/release/examples/bounce}"; [ -x "$bin" ]
one() { n=$1
  for k in phrase keys; do cp "$here/songs/$n.$k.song" "$repo/puffin-$n-$k.song"
    s=$(date +%s.%N); "$bin" "puffin-$n-$k.song" "$out/$n.$k.wav" --no-normalize --threads 1 > "$out/$n.$k.log" 2>&1 || { echo "FAILED $n $k: $(tail -1 "$out/$n.$k.log")"; return 0; }
    echo "$n $k $(python3 -c "import time,sys;print(round(time.time()-float(sys.argv[1]),2))" "$s")" >> "$out/seconds.txt"; done
  python3 "$here/weigh.py" "$n" "$out/$n.phrase.wav" "$out/$n.keys.wav" "$here/marks.json" "$out/$n.json" 2> "$out/$n.err" || echo "FAILED to weigh $n: $(tail -1 "$out/$n.err")"
  python3 "$here/draw.py" "$out/pictures" "$out/$n.phrase.wav" || echo "FAILED to draw $n"
  python3 "$here/small.py" "$out/$n.phrase.wav"
  grep -h '^warning' "$out/$n.phrase.log" | sed "s/^/$n /" || true
  python3 -c 'import os,sys
for p in sys.argv[1:]:
    if os.path.exists(p) and (not p.endswith((".err", ".log")) or os.path.getsize(p) == 0): os.remove(p)' "$out/$n.keys.wav" "$out/$n.err" "$repo/puffin-$n-phrase.song" "$repo/puffin-$n-keys.song"; }
export -f one
if [ $# -gt 0 ]; then printf '%s\n' "$@"; else ls "$here"/songs/*.phrase.song | xargs -n1 basename | sed 's/.phrase.song//'; fi | xargs -P "$jobs" -I{} bash -c 'one {}'
echo "$(ls "$out"/*.json | wc -l) patches weighed"
