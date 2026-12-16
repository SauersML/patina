#!/bin/bash
# The chord tuner before and after the prior's repair, then two trials on top of it.   strums_job5.sh PYTHON
#   old    before the repair          new   with it
#   let    new, and a note is let go 20 ms before the strum that ends it
#   lead   new, and a piece of the take begins 0.15 s earlier than it fades in
# PYTHON with numpy and scipy; cargo. Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=../src/tune/chords
B=$PWD/../chordbox
mkdir -p now
cp $C/mod.rs $C/fit.rs now/
box() { # NAME LET LEAD FIT
  sed "s/^const LET: f64 = .*/const LET: f64 = $2;/; s/^const LEAD: f64 = .*/const LEAD: f64 = $3;/; /^pub mod take;/d" plain/mod-try.rs > $C/mod.rs
  grep -q "^const LET: f64 = $2;" $C/mod.rs
  grep -q "^const LEAD: f64 = $3;" $C/mod.rs
  cp "$4" $C/fit.rs
  (cd ../chordbox && CARGO_TARGET_DIR="$PWD/t-$1" cargo build --release 2>&1 | tail -1)
}
box old 0.0 0.0 plain/fit-before.rs
box new 0.0 0.0 now/fit.rs
box let 0.02 0.0 now/fit.rs
box lead 0.0 0.15 now/fit.rs
cp now/mod.rs now/fit.rs $C/
echo "##### patina plays its single notes"
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
"$PY" -B last_notes.py "$PWD/../target/release/patina"
echo "##### before the repair as old, with it as new; single chords with it"
SINGLE=1 "$PY" -B last_strums.py "$B/t-old/release/chordbox" "$B/t-new/release/chordbox" ps pn pg pf 2>&1
echo "##### let as old, lead as new"
"$PY" -B last_strums.py "$B/t-let/release/chordbox" "$B/t-lead/release/chordbox" ps pn pg pf 2>&1
