#!/usr/bin/env bash
# The mallet's repair: every library test, and the new test on a copy where the stretching starts late, as before.
#   JOBS=4 bash dig/mallet3.sh WORKDIR     in a clone of this branch; one test build and one rebuild of patina alone, no renders
# Exit code 0 only if everything ran and came out as expected.
set -u
cd "$(dirname "$0")/.." || exit 1
W=${1:-../mallet3-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=plate::tests::a_plate_holds_what_the_mallet_gave_it
# The low gongs' table, from the build that is there. It judges nothing, but it has to be there.
low() {
  cargo test --no-default-features --features editor --lib -- the_books_of_low_gongs --nocapture > "$W/low-$1.log" 2>&1
  grep '^LOW' "$W/low-$1.log" | sed "s/^LOW/$1:/" | tee -a "$OUT"
  if [ "$(grep -c '^LOW' "$W/low-$1.log")" != 22 ]; then say "DID NOT RUN: the table, $1"; BAD=1; fi
}
# name | cargo's choice of tests | the tests that must fail
check() {
  touch src/lib.rs src/plate/mod.rs
  cargo test --no-default-features --features editor $2 > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  if ! grep -q "^test $NEW \.\.\. " "$W/$1.log"; then say "DID NOT RUN: $1 without the new test"; BAD=1; fi
  local got
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sort -u | xargs)
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none}"
  if [ "$got" != "$3" ]; then say "    NOT AS EXPECTED, wanted: ${3:-none}"; grep -A3 'panicked at' "$W/$1.log" | head -40 | tee -a "$OUT"; BAD=1; fi
}
say "$(uname -srm), $(rustc -V), 99c2648e with $(git rev-parse HEAD)"
check fixed "--lib" ""
low fixed
sed -i 's/^\(        let watched = q\.watch > 0 && !q\.stretching && bloom > 0\.0\);$/\1 \&\& q.watch == usize::MAX;/' src/plate/mod.rs
if git diff --quiet -- src/plate/mod.rs; then say "DID NOT RUN: the line is not there"; exit 1; fi
check late "--lib -- plate::" "$NEW"
low late
list=$(grep -o '\["key .*\]' "$W/late.log" | head -1)
say "    $list"
# Three plates start late and hold too much; the three that don't stretch must not be named.
three=$(echo "$list" | grep -o 'bloom 1: x' | wc -l); flat=$(echo "$list" | grep -o 'bloom 0: x' | wc -l)
if [ "$three" -ne 3 ] || [ "$flat" -ne 0 ]; then say "    NOT AS EXPECTED: wanted three with bloom 1 and none with bloom 0"; BAD=1; fi
git checkout -q -- src/plate/mod.rs
say "=== done, exit $BAD"
exit $BAD
