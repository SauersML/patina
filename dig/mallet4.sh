#!/usr/bin/env bash
# The mallet's repair as it is to land: every library test, the new test on a copy where the stretching starts late, as before; then
# single blows on plates at rest, a pair for a listener, and what plt_hard does to a whole track.
#   JOBS=8 bash dig/mallet4.sh WORKDIR     in a full clone; one test build, one rebuild, two release builds of one example, about 100 renders of four seconds
# Leaves WORKDIR/result-4.txt, WORKDIR/single.txt and WORKDIR/pairs/ (two files of 16 s and KEY.txt). Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../mallet4-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-8}; OUT="$W/result-4.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
BEFORE=6829f952
AFTER=60123fb5252c73a665d9e4525bd464dd218dbb25
NEW=plate::tests::a_plate_holds_what_the_mallet_gave_it
export CARGO_BUILD_JOBS=$J
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }; }
tree before $BEFORE; tree after $AFTER; tree late $AFTER
say "$(uname -srm), $(rustc -V), $BEFORE against $AFTER"

# name | cargo's choice of tests | the tests that must fail
check() {
  (cd "$W/$1" && touch src/lib.rs src/plate/mod.rs && CARGO_TARGET_DIR="$W/target-test" cargo test --no-default-features --features editor $2) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  if ! grep -q "^test $NEW \.\.\. " "$W/$1.log"; then say "DID NOT RUN: $1 without the new test"; BAD=1; fi
  local got
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sort -u | xargs)
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none}"
  if [ "$got" != "$3" ]; then say "    NOT AS EXPECTED, wanted: ${3:-none}"; grep -A3 'panicked at' "$W/$1.log" | head -40 | tee -a "$OUT"; BAD=1; fi
}
check after "--lib" ""
sed -i 's/^\(        let watched = q\.watch > 0 && !q\.stretching && bloom > 0\.0\);$/\1 \&\& q.watch == usize::MAX;/' "$W/late/src/plate/mod.rs"
if git -C "$W/late" diff --quiet -- src/plate/mod.rs; then say "DID NOT RUN: the line is not there"; exit 1; fi
check late "--lib -- plate::" "$NEW"
list=$(grep -o '\["key .*\]' "$W/late.log" | head -1)
say "    $list"
# Four plates start late and hold too much; the four that don't stretch must not be named.
four=$(echo "$list" | grep -o 'bloom 1: x' | wc -l); flat=$(echo "$list" | grep -o 'bloom 0: x' | wc -l)
if [ "$four" -ne 4 ] || [ "$flat" -ne 0 ]; then say "    NOT AS EXPECTED: wanted four with bloom 1 and none with bloom 0"; BAD=1; fi

for b in before after; do
  (cd "$W/$b" && CARGO_TARGET_DIR="$W/target-$b" cargo build --release --no-default-features --example bounce) > "$W/build-$b.log" 2>&1
  [ -x "$W/target-$b/release/examples/bounce" ] || { say "DID NOT RUN: $b does not build"; grep -A12 '^error' "$W/build-$b.log" | head -40 | tee -a "$OUT"; exit 1; }
done
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/single_hits.py" "$J" "$W" "$W/target-before/release/examples/bounce" "$W/target-after/release/examples/bounce" > "$W/single.txt" 2> "$W/single.err"
R=$?
tail -5 "$W/single.err" | tee -a "$W/single.txt"
if [ $R -ne 0 ]; then say "single_hits.py ended with $R"; BAD=1; fi
say "=== done, exit $BAD"
exit $BAD
