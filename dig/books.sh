#!/usr/bin/env bash
# The work of a blow against the energy it leaves in a plate, at three sample rates, with the late start and without.
#   JOBS=4 bash dig/books.sh WORKDIR     in a clone of this branch; one release test build, a minute of arithmetic, no renders
# Exit code 0 only if the table was printed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../books-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
say "$(git -C "$REPO" rev-parse HEAD)"
(cd "$REPO" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target" cargo test --release --no-default-features --lib -- the_books_of_a_blow --nocapture) > "$W/books.log" 2>&1
grep -A12 '^error\|panicked' "$W/books.log" | head -80 | tee -a "$OUT"
grep '^BOOKS' "$W/books.log" | tee -a "$OUT"
n=$(grep -c '^BOOKS   ' "$W/books.log")
grep -q '^test result: ok\. 1 passed' "$W/books.log" && [ "$n" = 42 ] && { say "=== done, exit 0"; exit 0; }
say "DID NOT RUN: $n of 42 lines"
say "=== done, exit 1"; exit 1
