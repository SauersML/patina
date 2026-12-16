#!/usr/bin/env bash
# One WAV reader instead of three: its tests on the old readers and on the new one.
#   JOBS=4 bash dig/wav.sh WORKDIR     in a full clone; two debug test builds, no renders, no timings
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../wav-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/wav-commits.sh"
# name | commit | filters | the tests that must fail
check() {
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: $1, no commit $2"; return; }
  # One target directory for two worktrees: newer sources make cargo build again
  find "$W/$1" -name '*.rs' -exec touch {} +
  (cd "$W/$1" && cargo test --no-default-features --lib -- $3 --test-threads "$J") > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1 ($2)"
    grep -A12 '^error' "$W/$1.log" | head -80 | tee -a "$OUT"
    return
  fi
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$4" | xargs -n1 | sort | xargs)
  say "$1 ($2): $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $([ "$got" = "$want" ] && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep '^warning: unused\|^warning: .*never' "$W/$1.log" | tee -a "$OUT"
  grep -A115 'panicked at' "$W/$1.log" | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -130 | tee -a "$OUT"
}
check old "$OLD" "ordinary_wav broken_number empty_wav" "every_ordinary_wav_loads a_broken_number_in_a_float_wav_is_silence"
check new "$NEW" "sampler:: vox:: song:: tune:: feel:: render:: guitar::check" ""
say "for bug-badger: result.txt"
grep -q 'DID NOT RUN\|NOT AS EXPECTED\|did not build' "$OUT" && { say "=== done, exit 1"; exit 1; }
say "=== done, exit 0"
