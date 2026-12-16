#!/bin/bash
# How long before a strum should the fit let go of the notes it ends?   strums_job4.sh PYTHON
# PYTHON with numpy and scipy; cargo. Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=../src/tune/chords
B=$PWD/../chordbox
mkdir -p now
cp $C/mod.rs $C/fit.rs now/
box() { # NAME SECONDS FIT
  sed "s/^const LET: f64 = .*/const LET: f64 = $2;/; /^pub mod take;/d" now/mod.rs > $C/mod.rs
  grep -c "^const LET: f64 = $2;" $C/mod.rs
  cp "$3" $C/fit.rs
  (cd ../chordbox && CARGO_TARGET_DIR="$PWD/t-$1" cargo build --release 2>&1 | tail -1)
}
box 0 0.0 now/fit.rs
box 10 0.01 now/fit.rs
box 20 0.02 now/fit.rs
box 30 0.03 now/fit.rs
box 40 0.04 now/fit.rs
box 20cut 0.02 plain/fit-cut.rs
cp now/mod.rs now/fit.rs $C/
two() {
  echo "##### let go: $1 ms as old, $2 ms as new"
  "$PY" -B last_strums.py "$B/t-$1/release/chordbox" "$B/t-$2/release/chordbox" ps pn pg pf 2>&1
}
two 0 10
two 20 30
two 20cut 40
echo "##### tests with 20 ms"
(cd .. && cargo test --release --lib tune::chords -- --nocapture 2>&1 | tail -60)
echo "##### tests with 20 ms and the solver's last knots cut"
cp plain/fit-cut.rs $C/fit.rs
(cd .. && cargo test --release --lib tune::chords -- --nocapture 2>&1 | tail -60)
cp now/fit.rs $C/
