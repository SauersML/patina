#!/usr/bin/env bash
# A pitch line (`vox pitch=`) in hertz or cents: every library test, and four broken copies.
#   JOBS=4 bash dig/line.sh WORKDIR     in a full clone; one test build and four rebuilds of patina alone, no renders
# Leaves WORKDIR/line.txt. Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../line-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/line.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$NEW" || { say "DID NOT RUN: no commit $NEW"; exit 1; }
[ "$(git -C "$W/tree" rev-parse HEAD)" = "$NEW" ] || { say "DID NOT RUN: the tree is at another commit"; exit 1; }
say "$(uname -srm), $(rustc -V), $NEW"
# name | file under src/ | a change to it, if any | cargo's choice of tests | the tests that must fail
check() {
  git -C "$W/tree" checkout -q -- src
  if [ -n "$3" ]; then
    sed -i "$3" "$W/tree/src/$2"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/$2"
  (cd "$W/tree" && cargo test --no-default-features --features editor --lib -- $4) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  for t in a_pitch_line_in_cents_breaks_no_card a_pitch_line_in_hertz_is_told_so; do
    grep -q "^test .*$t \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without $t"; BAD=1; }
  done
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs)
  [ "$got" = "$5" ] || { how="NOT AS EXPECTED, wanted: ${5:-none}"; BAD=1; }
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -12 | sed 's/^/    /' | tee -a "$OUT"
}
check new vox.rs "" "" ""
check endless vox.rs 's/\*m = m\.min(LINE_TOP);/*m = m.min(f32::MAX);/' "a_pitch_line" "a_pitch_line_in_cents_breaks_no_card"
check mute song.rs 's/if top > 127\.0 {/if top > 1e9 {/' "a_pitch_line" "a_pitch_line_in_hertz_is_told_so"
check strict song.rs 's/if top > 127\.0 {/if top > 126.0 {/' "a_pitch_line" "a_pitch_line_in_hertz_is_told_so"
check nameless song.rs 's/"pitch={v} goes up to/"the pitch goes up to/' "a_pitch_line" "a_pitch_line_in_hertz_is_told_so"
git -C "$W/tree" checkout -q -- src
say "=== done, exit $BAD"
exit $BAD
