#!/usr/bin/env bash
# The high-pass of a card that changes tracks: every library test with the fix, and the filter's own tests with the old `settle`.
#   JOBS=4 bash dig/highpass.sh WORKDIR     in a full clone; one debug test build and one rebuild of patina alone, no renders
set -u
cd "$(dirname "$0")/.." || exit 1
W=${1:-../highpass-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
# name | filter | the tests that must fail
check() {
  touch src/lib.rs src/hpf.rs
  cargo test --no-default-features --features editor --lib -- $2 --test-threads "${JOBS:-4}" > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  local got
  got=$(sed -n '/^failures:$/,$p' "$W/$1.log" | sed -n 's/^    \([a-z_]*::.*\)$/\1/p' | sort -u | xargs)
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none}"
  grep ' Hz: .*, not ' "$W/$1.log" | sed 's/^/    /' | tee -a "$OUT"
  if [ "$got" != "$3" ]; then say "    NOT AS EXPECTED, wanted: ${3:-none}"; BAD=1; fi
}
say "$(uname -srm), $(rustc -V), $(git rev-parse HEAD^)"
check fixed "" ""
sed -i 's/^        self\.tune(self\.target_cutoff);$/        self.cutoff = self.target_cutoff;/' src/hpf.rs
if git diff --quiet -- src/hpf.rs; then say "DID NOT RUN: the line is not there"; exit 1; fi
check old-settle "hpf::" "hpf::tests::a_settled_filter_filters_at_its_new_cutoff"
git checkout -q -- src/hpf.rs
exit $BAD
