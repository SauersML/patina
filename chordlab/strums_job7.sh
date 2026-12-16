#!/bin/bash
# Which of the strum's times spoils the last 60 ms before it?   strums_job7.sh PYTHON
#   first    as old: every note's true start, the ends as heard; as new: all notes of a strum at the true time of its first stroke, the ends as heard
#   second   as old: the times as heard; as new: true starts and true ends (as in run 49909061487, to see that nothing else changed)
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
echo "##### dry run: the times the program would be given"
"$PY" -B dry_true.py starts,first
sed "/^pub mod take;/d" plain/mod-try.rs > $C/mod.rs
(cd ../chordbox && CARGO_TARGET_DIR="$PWD/t-new" cargo build --release 2>&1 | tail -1)
cp now/mod.rs $C/
cp "$B/t-new/release/chordbox" "$B/told"
echo "##### before: every note's true start as old, the strum's first stroke for all as new"
"$PY" -B true_times.py starts,first "$B/t-new/release/chordbox" "$B/told" ps pn pg pf 2>&1
echo "##### let: as heard as old, true starts and ends as new"
"$PY" -B true_times.py heard,both "$B/t-new/release/chordbox" "$B/told" ps pn pg pf 2>&1
