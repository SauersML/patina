#!/bin/bash
# The chord tuner before the repair, now, and with the solver's last knots cut: steps, times, and takes with several strums.
#   strums_job3.sh PYTHON     PYTHON with numpy and scipy; cargo. Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=../src/tune/chords
mkdir -p now
cp $C/mod.rs $C/share.rs $C/fit.rs now/
box() {
  sed -i '/^pub mod take;/d' $C/mod.rs
  (cd ../chordbox && CARGO_TARGET_DIR="$PWD/$1" cargo build --release 2>&1 | tail -3)
}
cp before/mod.rs before/share.rs $C/
cp tell/fit-old.rs $C/fit.rs
box t-old
cp now/mod.rs now/share.rs $C/
cp tell/fit.rs $C/fit.rs
box t-new
cp tell/fit-cut.rs $C/fit.rs
box t-cut
B=$PWD/../chordbox
echo "##### times: old, new, cut, in turn"
uptime
for i in 1 2 3; do
  for v in old new cut; do echo "$v: $("$B/t-$v/release/chordbox" ten 5)"; done
done
for v in old new cut; do echo "$v: $("$B/t-$v/release/chordbox" ten 15)"; done
echo "##### where the time goes"
for v in old new cut; do
  echo "--- $v"
  CHORD_TELL=1 "$B/t-$v/release/chordbox" ten 5 2>&1 | grep "^tell" | sort | uniq -c | sort -rn | head -40
done
cp now/mod.rs now/share.rs now/fit.rs $C/
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
"$PY" -B last_notes.py "$PWD/../target/release/patina"
SINGLE=1 "$PY" -B last_strums.py "$B/t-old/release/chordbox" "$B/t-new/release/chordbox" ps pn pg pf 2>&1
echo "the same, with the solver's last knots cut in place of new, new in place of old"
"$PY" -B last_strums.py "$B/t-new/release/chordbox" "$B/t-cut/release/chordbox" ps pg 2>&1
