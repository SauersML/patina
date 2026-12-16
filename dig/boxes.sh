#!/usr/bin/env bash
# A track under another track's FM allocates nothing while it plays: with the repair, and with the line in `add_route` taken out.
#   JOBS=4 bash dig/boxes.sh WORKDIR     in a full clone; one test build and one rebuild of patina alone, no renders
set -u
cd "$(dirname "$0")/.." || exit 1
W=${1:-../boxes-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
# name | cargo's choice of tests | the tests that must fail
check() {
  touch src/lib.rs src/voice_manager.rs
  cargo test --no-default-features --features editor $2 > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  local got
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sort -u | xargs)
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none}"
  grep 'allocated: ' "$W/$1.log" | sed 's/^/    /' | tee -a "$OUT"
  if [ "$got" != "$3" ]; then say "    NOT AS EXPECTED, wanted: ${3:-none}"; BAD=1; fi
}
say "$(uname -srm), $(rustc -V), $(git rev-parse HEAD^)"
check fixed "--test live_budget" ""
check fixed-cards "--lib -- voice:: xmod:: keys::" ""
sed -i '/^            self\.voices\.iter_mut()\.for_each(Voice::ready_for_fm);$/d' src/voice_manager.rs
if git diff --quiet -- src/voice_manager.rs; then say "DID NOT RUN: the line is not there"; exit 1; fi
check old "--test live_budget" "keys_on_a_track_never_allocate"
# (the only guilty one must be the track under FM)
if ! grep -q 'allocated: \["five: [0-9]*"\]' "$W/old.log"; then say "    NOT AS EXPECTED: 'five' has to be the only one"; BAD=1; fi
git checkout -q -- src/voice_manager.rs
exit $BAD
