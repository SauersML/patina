#!/usr/bin/env bash
# The typo hunt, and the tempo fix's two tests on the old and the new code.
#   JOBS=4 bash dig/hunt.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
# Memory: every hunt runs under a limit of 6 GB of address space of its own, one after the other.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../hunt-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; }

for side in "old $OLD tempo" "new $NEW tempo" "new $NEW song::"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --lib -- $3 --test-threads "${JOBS:-4}") > "$W/$1.log" 2>&1
  say "$1 ($2), tests with '$3': $(grep '^test result' "$W/$1.log" || echo 'DID NOT RUN')"
  grep '^test .*FAILED$' "$W/$1.log" | tee -a "$OUT"
  grep -A9 '^error\|panicked at' "$W/$1.log" | head -40 | tee -a "$OUT"
  if [ "$1" = old ]; then
    [ "$(grep -c '^test .*tempo.* \.\.\. FAILED$' "$W/$1.log")" = 2 ] || say "NOT AS EXPECTED: two tempo tests had to run and fail on the old code"
  else
    grep -q '^test result: ok\. [1-9]' "$W/$1.log" || say "NOT AS EXPECTED: $1, '$3' did not run and pass"
  fi
done
say "    (old: the two new tempo tests must fail; new: none may fail)"

tree hunt "$HUNT"
cd "$W/hunt" || exit 1
CARGO_TARGET_DIR="$W/target-hunt" cargo test --no-default-features --lib --no-run > "$W/hunt-build.log" 2>&1
EXE=$(grep -o 'target-hunt/[^)]*' "$W/hunt-build.log" | head -1)
[ -n "$EXE" ] || { say "the hunt did not build"; grep -A12 '^error' "$W/hunt-build.log" | head -60 | tee -a "$OUT"; exit 1; }
hunt() { # seconds, seed, big
  export HUNT_SECONDS=$1 HUNT_SEED=$2 HUNT_BIG=$3 HUNT_LAST="$W/last-$2-$3.txt"
  (ulimit -v 6000000; timeout $(($1 + 60)) "$W/$EXE" the_typo_hunt --nocapture --test-threads 1) > "$W/hunt-$2-$3.log" 2>&1
  code=$?
  say "=== hunt, seed $2, big numbers $3: exit $code"
  grep -A7 'HUNT' "$W/hunt-$2-$3.log" | head -150 | cut -c1-260 | tee -a "$OUT"
  # (out of memory or out of time: the case it was at)
  [ $code -eq 0 ] || { tail -3 "$W/hunt-$2-$3.log" | cut -c1-260 | tee -a "$OUT"; tee -a "$OUT" < "$HUNT_LAST"; echo | tee -a "$OUT"; }
}
hunt 300 1 0
hunt 300 2 0
for seed in $(seq 11 30); do hunt 15 "$seed" 1; done
say "for bug-badger: result.txt"
grep -q 'DID NOT RUN\|NOT AS EXPECTED\|did not build' "$OUT" && { say "=== done, exit 1"; exit 1; }
say "=== done, exit 0"
