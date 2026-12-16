#!/usr/bin/env bash
# The plate that stretches with the blow: tests on both sides, what a blow leaves in it, rolls, and Grain and
# singing-plate before and after, with pairs of 15 seconds.
#   JOBS=4 bash dig/mallet.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt and WORKDIR/songs/
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../mallet-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; }
tests() {
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1-tests.log" 2>&1
  say "$1 ($2): $(grep '^test result' "$W/$1-tests.log" || echo 'DID NOT RUN')"
  grep '^test .*FAILED$' "$W/$1-tests.log" | tee -a "$OUT"
  grep -A12 '^error' "$W/$1-tests.log" | head -80 | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$1-tests.log" | grep -v '^--\|RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
tests old "$OLD" "a_plate_is_as_loud_as_it_was_struck"
say "    (the late start with the new test: must fail)"
grep -q '^test .*a_plate_is_as_loud_as_it_was_struck \.\.\. FAILED$' "$W/old-tests.log" || say "NOT AS EXPECTED: the new test did not run and fail on the old code"
tests new "$NEW" ""
say "    (every test: none may fail)"
grep -q '^test result: ok\. [1-9]' "$W/new-tests.log" || say "NOT AS EXPECTED: the new code did not run and pass"

tree look "$LOOK"
(cd "$W/look" && CARGO_TARGET_DIR="$W/target-look" cargo test --release --no-default-features --lib -- the_look_at_the_mallet --nocapture) > "$W/look.log" 2>&1
say "=== the energy and the peak against the same blow without stretching; refused gifts: during blows / in all"
grep -A9 'STRUCK\|ROLL\|panicked\|^error' "$W/look.log" | head -160 | tee -a "$OUT"

for side in "base $BASE" "new $NEW" "look $LOOK"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target-$1/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; }
done
play() { (cd "$W/new" && "$W/bounce-$1" "$2" "$3" --no-normalize --threads "${JOBS:-8}") 2>&1; }
for song in songs/singing-plate.song films/grain/grain.song; do
  n=$(basename "$song" .song)
  play base "$song" "$W/songs/$n-before.wav" > "$W/$n-before.log" || say "$n before: $(tail -1 "$W/$n-before.log")"
  play new "$song" "$W/songs/$n-after.wav" > "$W/$n-after.log" || say "$n after: $(tail -1 "$W/$n-after.log")"
  say "=== $n, before and after"
  grep -h 'LUFS\|dBFS\|realtime' "$W/$n-before.log" "$W/$n-after.log" | tee -a "$OUT"
  PLATE_LOOK=1 play look "$song" "$W/look-$n.wav" | grep 'LOOK\|rror' | tee -a "$OUT"
  cmp "$W/songs/$n-after.wav" "$W/look-$n.wav" && say "(the gauges change no sample)"
done
uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy
"$W/py/bin/python" "$HERE/cut.py" "$W/songs" 2>&1 | tee -a "$OUT"
say "for bug-badger: result.txt and songs/"
grep -q 'DID NOT RUN\|NOT AS EXPECTED\|did not build' "$OUT" && { say "=== done, exit 1"; exit 1; }
say "=== done, exit 0"
