#!/usr/bin/env bash
# A lane without a track name: the tests on the old and the new code, three pairs to listen to,
# and the songs that must stay the same to the bit.
#   JOBS=4 bash dig/sesame.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../sesame-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export JOBS=${JOBS:-8}; export CARGO_BUILD_JOBS=$JOBS
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
# A target directory for each tree: cargo takes one package in two worktrees for the same
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; }

for side in "old $OLD" "after $AFTER"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --lib -- a_lane_without_a_track --test-threads "$JOBS") > "$W/$1-tests.log" 2>&1
  say "$1 ($2): $(grep '^test result' "$W/$1-tests.log" || echo 'DID NOT RUN')"
  grep '^test .*FAILED$\|^error' -A6 "$W/$1-tests.log" | head -40 | tee -a "$OUT"
done
say "    (old = main with the new tests: both must fail; after: both must pass)"

for side in "before $BEFORE" "after $AFTER"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target-$1/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; exit 1; }
done
cmp -s "$W/bounce-before" "$W/bounce-after" && { say "both programs are the same file: nothing to compare"; exit 1; }
PY=python3
"$PY" -c 'import numpy, scipy' 2>/dev/null || { python3 -m venv "$W/py" && "$W/py/bin/pip" install -q numpy scipy; PY="$W/py/bin/python"; }
"$PY" "$HERE/sesame.py" "$W" "$W/pairs" 2>&1 | tee -a "$OUT"
say "for bug-badger: result.txt and pairs/*.wav"
say "=== done"
