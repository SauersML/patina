#!/bin/bash
# The chord tuner on takes with several strums: tests, where the time goes, and what a mute leaves behind.
#   strums_job2.sh PYTHON OUT     PYTHON with numpy and scipy; cargo. Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
# before/: mod.rs and share.rs before the repair. tell/: fit.rs that says how it spends its time, as it is and with short lines in groups of their own.
set -eu
cd "$(dirname "$0")"; PY=$1; OUT=$(mkdir -p "$2"; cd "$2"; pwd); export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1; C=../src/tune/chords; mkdir -p now
echo "##### the tests with the repair"
(cd .. && cargo test --release --lib tune:: -- --nocapture) 2>&1 | grep -v "^   Compiling" || true
cp $C/mod.rs $C/share.rs $C/fit.rs now/
echo "##### with the repair and short lines in groups of their own"
cp tell/fit-groups.rs $C/fit.rs
(cd .. && cargo test --release --lib tune::chords -- --nocapture) 2>&1 | grep -v "^   Compiling" || true
echo "##### without the repair: the three new ones should fail"
cp now/fit.rs before/mod.rs before/share.rs $C/
(cd .. && cargo test --release --lib tune::chords -- --nocapture) 2>&1 | grep -v "^   Compiling" || true
box() { sed -i '/^pub mod take;/d' $C/mod.rs; (cd ../chordbox && CARGO_TARGET_DIR="$PWD/$1" cargo build --release 2>&1 | tail -3); }
cp tell/fit.rs $C/fit.rs; box t-old
cp now/mod.rs now/share.rs $C/; box t-new
cp tell/fit-groups.rs $C/fit.rs; box t-groups
B=$PWD/../chordbox
echo "##### times: old, new, groups, in turn"; uptime
for i in 1 2 3; do for v in old new groups; do echo "$v: $("$B/t-$v/release/chordbox" ten 5)"; done; done
for v in old new groups; do echo "$v: $("$B/t-$v/release/chordbox" ten 15)"; done
echo "##### where the time goes"
for v in old new groups; do echo "--- $v"; CHORD_TELL=1 "$B/t-$v/release/chordbox" ten 5 2>&1 | grep "^tell" | sort | uniq -c | sort -rn | head -40; done
cp now/mod.rs now/share.rs now/fit.rs $C/
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
PATINA=$(cd ..; cargo metadata --format-version 1 --no-deps | "$PY" -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')/release/patina
"$PY" -B last_notes.py "$PATINA"
"$PY" -B last_strums.py "$B/t-old/release/chordbox" "$B/t-new/release/chordbox" ps pn pg pf 2>&1 | tee "$OUT/strums.txt"
echo "the same, with short lines in groups of their own in place of new" | tee -a "$OUT/strums.txt"
"$PY" -B last_strums.py "$B/t-new/release/chordbox" "$B/t-groups/release/chordbox" ps pg 2>&1 | tee -a "$OUT/strums.txt"
