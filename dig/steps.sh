#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../steps-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/steps.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target-steps"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$NEW" || { say "DID NOT RUN: no commit $NEW"; exit 1; }
[ "$(git -C "$W/tree" rev-parse HEAD)" = "$NEW" ] || { say "DID NOT RUN: the tree is at another commit"; exit 1; }
say "$(uname -srm), $(rustc -V), $NEW"
check() {
  git -C "$W/tree" checkout -q -- src
  if [ -n "$2" ]; then
    sed -i "$2" "$W/tree/src/guitar/score.rs"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/guitar/score.rs"
  (cd "$W/tree" && cargo test --no-default-features --features editor --lib -- $3) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  grep -q "^test .*errors_name_the_problem \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without its test"; BAD=1; }
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sort -u | xargs)
  [ "$got" = "$4" ] || { how="NOT AS EXPECTED, wanted: ${4:-none}"; BAD=1; }
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -12 | sed 's/^/    /' | tee -a "$OUT"
}
check new "" "" ""
for t in a_pitch_line_in_cents_breaks_no_card a_pitch_line_in_hertz_is_told_so a_circle_of_bodies_is_told_so two_bodies_that_excite_each_other_stay_bounded; do
  if grep -q "^test .*$t \.\.\. ok" "$W/new.log"; then say "  ok: $t"; else say "  DID NOT RUN or failed: $t"; BAD=1; fi
done
check endless 's/self\.grid > MOST_SLOTS {/self.grid > f64::MAX {/' "guitar::score" "guitar::score::tests::errors_name_the_problem"

git -C "$W/tree" checkout -q -- src
cat "$HERE/hunt.rs" >> "$W/tree/src/song/tests.rs"
cd "$W/tree" || exit 1
cargo test --no-default-features --features editor --lib --no-run > "$W/hunt-build.log" 2>&1
EXE=$(grep -o 'target-steps/[^)]*' "$W/hunt-build.log" | tail -1)
if [ -z "$EXE" ] || [ ! -x "$W/$EXE" ]; then
  say "DID NOT RUN: the hunt did not build"; grep -A12 '^error' "$W/hunt-build.log" | head -60 | tee -a "$OUT"; exit 1
fi
hunt() {
  export HUNT_SECONDS=$1 HUNT_SEED=$2 HUNT_BIG=1 HUNT_LAST="$W/last-$2.txt"
  (ulimit -v 6000000; timeout $(($1 + 60)) "$W/$EXE" the_typo_hunt --nocapture --test-threads 1) > "$W/hunt-$2.log" 2>&1
  local code=$?
  say "=== hunt, seed $2: exit $code, $(grep '^HUNT .* garbled' "$W/hunt-$2.log" || echo 'broke off')"
  grep -A5 'HUNT PANIC' "$W/hunt-$2.log" | cut -c1-260 | head -60 | tee -a "$OUT"
  if [ $code -ne 0 ]; then
    BAD=1; tail -3 "$W/hunt-$2.log" | cut -c1-260 | tee -a "$OUT"; tee -a "$OUT" < "$HUNT_LAST"; echo | tee -a "$OUT"
  elif ! grep -q '^HUNT .* garbled' "$W/hunt-$2.log" || grep -q 'HUNT PANIC' "$W/hunt-$2.log"; then
    BAD=1
  fi
}
for seed in 12 17 25 $(seq 31 45); do hunt 20 "$seed"; done
git -C "$W/tree" checkout -q -- src
say "=== done, exit $BAD"
exit $BAD

