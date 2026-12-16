#!/usr/bin/env bash
# May the leading give back what it took from a plate? At 48 and 44.1 kHz: six notes against the same blows at four times the rate, every
# note at three strengths for growing by itself,
# with the mallet's repair and without; then Grain and singing-plate, by sample and by ear.
#   JOBS=8 bash dig/owed.sh WORKDIR     in a clone of this branch; one release test build, one release example, twelve renders of two songs
# Leaves WORKDIR/owed.txt and WORKDIR/pairs/. Exit code 0 only if everything ran.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../owed-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export JOBS=${JOBS:-8}
export CARGO_BUILD_JOBS=$JOBS CARGO_TARGET_DIR="$W/target"
OUT="$W/owed.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
cd "$REPO" || exit 1
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
say "$(uname -srm), $(rustc -V), $(git rev-parse HEAD)"
cargo test --release --no-default-features --lib -- the_look_at_what_is_owed --nocapture > "$W/look.log" 2>&1
grep '^OWED' "$W/look.log" | sed 's/^OWED //' | tee -a "$OUT"
if ! grep -q '^test result: ok\. 1 passed' "$W/look.log"; then say "DID NOT RUN: the look"; grep -A12 '^error\|panicked' "$W/look.log" | head -60 | tee -a "$OUT"; BAD=1; fi
cargo build --release --no-default-features --example bounce > "$W/build.log" 2>&1 || { say "DID NOT RUN: bounce"; grep -A12 '^error' "$W/build.log" | head -60 | tee -a "$OUT"; exit 1; }
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/owed_songs.py" "$JOBS" "$W" "$W/target/release/examples/bounce" >> "$OUT" 2> "$W/songs.err" || { BAD=1; tail -5 "$W/songs.err" | tee -a "$OUT"; }
say "=== done, exit $BAD"
exit $BAD
