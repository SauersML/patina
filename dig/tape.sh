#!/usr/bin/env bash
# The WAV reader's warning about a take that breaks off, and its answer to files that are no WAV: every library test, and four broken copies.
#   JOBS=4 bash dig/tape.sh WORKDIR     in a full clone; one test build and four rebuilds of patina alone, no renders
# Leaves WORKDIR/tape.txt. Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../tape-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/tape.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$NEW" || { say "DID NOT RUN: no commit $NEW"; exit 1; }
[ "$(git -C "$W/tree" rev-parse HEAD)" = "$NEW" ] || { say "DID NOT RUN: the tree is at another commit"; exit 1; }
say "$(uname -srm), $(rustc -V), $NEW"
# name | a change to src/wav.rs, if any | cargo's choice of tests | the tests that must fail
check() {
  git -C "$W/tree" checkout -q -- src
  if [ -n "$2" ]; then
    sed -i "$2" "$W/tree/src/wav.rs"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/wav.rs"
  (cd "$W/tree" && cargo test --no-default-features --features editor --lib -- $3) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  for t in a_take_that_breaks_off_says_how_much_is_there an_aiff_or_a_caf_hears_to_come_as_wav; do
    grep -q "^test .*$t \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without $t"; BAD=1; }
  done
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs)
  [ "$got" = "$4" ] || { how="NOT AS EXPECTED, wanted: ${4:-none}"; BAD=1; }
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -12 | sed 's/^/    /' | tee -a "$OUT"
}
check new "" "" ""
check silent 's/(said - there >= 0\.01)/(said - there >= 1e12)/' "sampler::" "a_take_that_breaks_off_says_how_much_is_there"
check petty 's/(said - there >= 0\.01)/(said - there > 0.0)/' "sampler::" "a_take_that_breaks_off_says_how_much_is_there"
check gullible 's/if size < 0x7FFF_0000 {/if size < usize::MAX {/' "sampler::" "a_take_that_breaks_off_says_how_much_is_there"
check curt 's/ (AIFF, CAF, MP3 and the like: export it as WAV)//' "sampler::" "an_aiff_or_a_caf_hears_to_come_as_wav"
git -C "$W/tree" checkout -q -- src
say "=== done, exit $BAD"
exit $BAD
