#!/bin/bash
# How far off are the times the tuner hears, note by note?   strums_job8.sh PYTHON
# Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=../src/tune/chords
B=$PWD/../chordbox
mkdir -p now
cp $C/mod.rs now/
echo "##### patina plays its single notes"
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
"$PY" -B last_notes.py "$PWD/../target/release/patina"
sed "/^pub mod take;/d" plain/mod-try.rs > $C/mod.rs
(cd ../chordbox && CARGO_TARGET_DIR="$PWD/t-new" cargo build --release 2>&1 | tail -1)
cp now/mod.rs $C/
echo "##### how far off"
"$PY" -B how_far_off.py "$B/t-new/release/chordbox" ps pn pg pf 2>&1
