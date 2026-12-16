#!/usr/bin/env bash
# Does the leading line take energy a small plate should keep (the hard A5)? Then: by how much does Grain change with the
# bursting-plate fix, and would a looser limit leave it alone and still stop the bursts?
#   JOBS=4 bash dig/grain.sh WORKDIR     in a full clone; one release build, one debug test build; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../grain-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
cd "$REPO" || exit 1
for t in the_look_at_the_leading the_look_at_every_note the_look_at_the_long_ring; do
  cargo test --no-default-features --lib -- "$t" --nocapture > "$W/$t.log" 2>&1
  say "=== $t: $(grep '^test result' "$W/$t.log" || echo 'DID NOT RUN')"
  grep -q '^test result: ok\. [1-9]' "$W/$t.log" || say "NOT AS EXPECTED: $t did not run and pass"
  grep '^SUM' "$W/$t.log" | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$t.log" | tee -a "$OUT"
  grep -A12 '^error' "$W/$t.log" | head -60 | tee -a "$OUT"
  grep 'GRID\|RING\|LEAD' "$W/$t.log" | tee -a "$OUT"
done
cargo build --release --no-default-features --example bounce > "$W/build.log" 2>&1 \
  || { say "DID NOT RUN: bounce did not build"; grep -A12 '^error' "$W/build.log" | head -60 | tee -a "$OUT"; exit 1; }
B="$W/target/release/examples/bounce"
uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy || { say "no numpy"; exit 1; }
for song in films/grain/grain.song songs/singing-plate.song; do
  n=$(basename "$song" .song)
  say "=== $n, as it is on main"
  PLATE_LOOK=1 PLATE_OLD=1 "$B" "$song" "$W/$n-old.wav" --no-normalize --threads "$J" 2>&1 | grep 'LOOK\|rror' | tee -a "$OUT"
  for l in 0.02 0.05 0.1 0.2 0.5; do
    say "--- $n, limit $l: refused, plate by plate: $(PLATE_LOOK=1 PLATE_LENT=$l "$B" "$song" "$W/$n-$l.wav" --no-normalize --threads "$J" 2>&1 | sed -n 's/^LOOK.*refused \([0-9]*\);.*/\1/p' | xargs)"
    "$W/py/bin/python" -I "$HERE/diff.py" "$W/$n-old.wav" "$W/$n-$l.wav" "$n, limit $l" 2>&1 | tee -a "$OUT"
  done
done
say "for bug-badger: result.txt"
grep -q 'DID NOT RUN\|NOT AS EXPECTED\|did not build' "$OUT" && { say "=== done, exit 1"; exit 1; }
say "=== done, exit 0"
