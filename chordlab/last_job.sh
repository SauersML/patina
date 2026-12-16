#!/bin/bash
# The chord tuner on notes that patina plays itself. No recording is fetched or needed.
#   last_job.sh PYTHON OUT sweep PROCESSES [MINUTES]   which constants: grand piano and steel guitar; ends itself after MINUTES (90)
#   last_job.sh PYTHON OUT last [MEMORY DOUBT]   the tuner's tests, its times, the Rust on all four instruments, files to listen to
# PYTHON with numpy and scipy; cargo. Runs inside a checkout of patina, in its folder chordlab/.
# MEMORY and DOUBT, if given, replace the constants of that name in src/tune/chords/fit.rs before anything is built.
set -eu
cd "$(dirname "$0")"; PY=$1; OUT=$(mkdir -p "$2"; cd "$2"; pwd); export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
if [ "$3" = last ] && [ $# -ge 5 ]; then
  sed -i "s/^const MEMORY: f64 = .*;/const MEMORY: f64 = $4;/; s/^const DOUBT: f64 = .*;/const DOUBT: f64 = $5;/" ../src/tune/chords/fit.rs
fi
grep -E "^const (MEMORY|DOUBT)" ../src/tune/chords/fit.rs
(cd .. && cargo build --release --bin patina)
PATINA=$(cd ..; cargo metadata --format-version 1 --no-deps | "$PY" -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')/release/patina
"$PY" -B last_notes.py "$PATINA"
if [ "$3" = sweep ]; then "$PY" -B sweep_model.py "$4" "${5:-90}"; exit; fi
(cd .. && cargo test --release --lib tune::) || echo "TESTS FAILED"
# the box takes the chord tuner without its song part
sed -i '/^pub mod take;/d' ../src/tune/chords/mod.rs
(cd ../chordbox && CARGO_TARGET_DIR="$PWD/t" cargo build --release)
BOX=$PWD/../chordbox/t/release/chordbox
for n in 5 5 5 15; do "$BOX" ten $n; done                                        # takes of 10 s and 30 s
"$PY" -B last_wavs.py "$BOX" "$OUT/chords" ps pn pg pf
"$PY" -B last_bench.py "$BOX" ps pn pg pf
