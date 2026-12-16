#!/bin/bash
# One trial on top of the prior's repair.   strums_job6.sh PYTHON
#   old    the repair as it is: a step of an envelope is weighed by the doubt where it ends
#   new    a step is weighed by the smallest doubt it touches, so a strum's doubt doesn't tie the envelope before it to what follows
# The tuner's tests with the trial first, then the takes with several strums and the single chords. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=../src/tune/chords
B=$PWD/../chordbox
mkdir -p now
cp $C/mod.rs $C/fit.rs now/
echo "##### the tests with the trial"
cp plain/fit-low.rs $C/fit.rs
(cd .. && cargo test --lib tune::chords -- --nocapture 2>&1 | grep -E "^test |dB|panicked|test result|^error" || true)
box() { # NAME FIT
  sed "/^pub mod take;/d" plain/mod-try.rs > $C/mod.rs
  cp "$2" $C/fit.rs
  (cd ../chordbox && CARGO_TARGET_DIR="$PWD/t-$1" cargo build --release 2>&1 | tail -1)
}
box new now/fit.rs
box low plain/fit-low.rs
cp now/mod.rs now/fit.rs $C/
echo "##### patina plays its single notes"
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
"$PY" -B last_notes.py "$PWD/../target/release/patina"
echo "##### before the trial as old, with it as new; single chords with it"
SINGLE=1 "$PY" -B last_strums.py "$B/t-new/release/chordbox" "$B/t-low/release/chordbox" ps pn pg pf 2>&1
