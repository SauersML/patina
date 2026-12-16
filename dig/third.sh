#!/usr/bin/env bash
# The rest of what dig/supper.sh proved for 6909744b: two of its tests were wrong, and only they have changed.
#   JOBS=4 bash dig/third.sh WORKDIR     in a full clone; the library's tests in a debug build, then one test on a broken copy
# Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../third-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
finish() { say "=== done, exit $BAD"; exit $BAD; }
stop() { BAD=1; say "DID NOT RUN: $*"; finish; }
source "$HERE/third-commits.sh"
F="--no-default-features --features editor"
say "$NEW"
changed=$(git -C "$REPO" diff --name-only "$PROVEN" "$NEW") || stop "no commit $PROVEN or $NEW"
[ "$changed" = src/song/tests.rs ] || stop "more than the tests changed since $PROVEN: $changed"
say "since $PROVEN only src/song/tests.rs changed"
[ -d "$W/new" ] || git -C "$REPO" worktree add -q --detach --force "$W/new" "$NEW" || stop "no commit $NEW"
[ "$(git -C "$W/new" rev-parse HEAD)" = "$NEW" ] || stop "$W/new is at another commit"
git -C "$W/new" checkout -q -- src
run() { # name, filters, the tests that must fail
  local log="$W/$1.log" got how='as expected'
  (cd "$W/new" && cargo test $F --lib -- $2 --test-threads "$J") > "$log" 2>&1
  if ! grep -q '^test result' "$log"; then
    grep -A12 '^error' "$log" | head -120 | tee -a "$OUT"
    stop "$1"
  fi
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$log" | sed 's/.*:://' | sort | xargs)
  [ "$got" = "$3" ] || { BAD=1; how="NOT AS EXPECTED, wanted: ${3:-none}"; }
  say "$1: $(grep '^test result' "$log") | failing: ${got:-none} | $how"
  grep -A6 'panicked at' "$log" | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -60 | tee -a "$OUT"
}
run whole "" ""
# With the gates that listen to excite= always open the loop outlives its notes, and the test has to say so
sed -i 's/input \* self\.gate as f32;/input;/; s/input \* self\.gate;/input;/' "$W/new/src/physical.rs"
n=$(git -C "$W/new" diff --numstat | cut -f1)
[ "$n" = 2 ] || stop "the broken copy has $n changed lines, not 2"
touch "$W/new/src/physical.rs"
T=two_bodies_that_excite_each_other_stay_bounded
run open-gates "$T" "$T"
grep -q 'it goes on without its notes' "$W/open-gates.log" || { BAD=1; say "NOT AS EXPECTED: it failed for another reason"; }
git -C "$W/new" checkout -q -- src
finish
