#!/usr/bin/env bash
# A duck with several keys: its tests on the old and the new code, and the songs that duck today, which must
# stay the same to the bit.
#   JOBS=4 bash dig/duck.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../duck-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
# A target directory for each tree: cargo takes one package in two worktrees for the same
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; }
tests() {
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1-tests.log" 2>&1
  say "$1 ($2): $(grep '^test result' "$W/$1-tests.log" || echo 'DID NOT RUN')"
  grep '^test .*FAILED$' "$W/$1-tests.log" | tee -a "$OUT"
  grep -A9 '^error' "$W/$1-tests.log" | head -60 | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$1-tests.log" | grep -v '^--\|RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
tests old "$OLD" "a_duck a_part_of_a_song"
say "    (old code with the new song tests: all three must fail)"
tests new "$NEW" ""
say "    (new code, every test: none may fail)"

for side in "base $BASE" "new $NEW"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target-$1/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; exit 1; }
done
cmp -s "$W/bounce-base" "$W/bounce-new" && { say "both programs are the same file: nothing to compare"; exit 1; }
TIMEFORMAT=%U
for song in $(cd "$W/new" && git grep -lE 'duck(=|_from|_at)' -- '*.song'); do
  t=()
  for side in base new; do
    t+=("$( { time (cd "$W/$side" && "$W/bounce-$side" "$song" "$W/$side.wav" --no-normalize --threads "${JOBS:-8}" > "$W/$side-render.log" 2>&1 || echo failed > "$W/$side.wav") ; } 2>&1 )")
  done
  if [ "$(head -c 6 "$W/new.wav")" = failed ]; then say "$song: did not render: $(tail -1 "$W/new-render.log" | cut -c1-160)"
  elif cmp -s "$W/base.wav" "$W/new.wav"; then say "$song: the same, $(wc -c < "$W/new.wav" | xargs) bytes; ${t[0]} s of processor time before, ${t[1]} after"
  else say "$song: DIFFERENT at $(cmp "$W/base.wav" "$W/new.wav" | cut -c1-120)"; fi
done
# The cost where a duck is all there is to pay: one thread, three times each, by turns
printf 'bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack kick kit=909\n(BD SD)x64\n%s' "$(for i in 1 2 3 4 5 6; do printf 'track p%s duck=0.8 duck_from=kick.BD\nC%s:128\n' $i $i; done)" > "$W/one.song"
sed 's/duck_from=kick.BD/duck_from=kick.BD@0.95,kick.SD@0.6/' "$W/one.song" > "$W/two.song"
for n in 1 2 3; do
  for run in "base one" "new one" "new two"; do
    set -- $run
    say "time, $1 code, $2 key(s): $( { time "$W/bounce-$1" "$W/$2.song" "$W/$1-$2.wav" --no-normalize --threads 1 > /dev/null 2>&1 ; } 2>&1 ) s"
  done
done
cmp -s "$W/base-one.wav" "$W/new-one.wav" && say "one key: the same to the bit" || say "one key: DIFFERENT"
cmp -s "$W/new-one.wav" "$W/new-two.wav" && say "two keys: NO DIFFERENCE from one" || say "two keys: another sound than one, as it should be"
say "for bug-badger: result.txt"
say "=== done"
