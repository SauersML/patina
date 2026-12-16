#!/usr/bin/env bash
# ferris-wheel and tide-engine have their notes back: the tests on the old and the new state, and both songs whole.
#   JOBS=4 bash dig/wheel.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt and WORKDIR/songs/
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../wheel-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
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
tests old "$OLD" "no_song_is_without_notes bundled_songs_parse"
say "    (the silent songs with the new tests: both must fail)"
tests new "$NEW" ""
say "    (every test: none may fail)"

for side in "main $MAIN" "new $NEW"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target-$1/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; exit 1; }
done
# program | song files | name of the WAV
for take in "new $NEW whole" "new $NOTES notes-only" "main $NEW without-bug-1"; do
  set -- $take
  for song in ferris-wheel tide-engine; do
    git -C "$REPO" show "$2:songs/$song.song" > "$W/new/songs/take.song"
    say "=== $song, $3"
    (cd "$W/new" && "$W/bounce-$1" songs/take.song "$W/songs/$song-$3.wav" --lufs -18 --threads "${JOBS:-8}") 2>&1 | grep -v '^Render\|^$' | tee -a "$OUT"
    if [ "$3" = whole ]; then
      # (as anybody gets it, only turned up to -1 dBFS; the others are equally loud, for comparing)
      (cd "$W/new" && "$W/bounce-$1" songs/take.song "$W/songs/$song.wav") 2>&1 | grep 'Levels\|Normalized\|warning' | tee -a "$OUT"
      (cd "$W/new" && "$W/bounce-$1" songs/take.song --render-stems "$W/songs/$song-stems" --no-normalize) 2>&1 | grep -i 'stem\|dBFS\|LUFS\|^ ' | tee -a "$OUT"
    fi
  done
done
# bench/compare.py: "silent" for the two as they are on main, a loudness for them now
for state in "$MAIN before" "$NEW after"; do
  set -- $state
  D="$W/compare-$2"; mkdir -p "$D/songs" "$D/bench"; ln -sfn "$W/new/patches" "$D/patches"
  for song in ferris-wheel tide-engine; do git -C "$REPO" show "$1:songs/$song.song" > "$D/songs/$song.song"; done
  git -C "$REPO" show "$NEW:bench/take.song" > "$D/bench/take.song"
  say "=== compare.py, the two songs $2"
  (cd "$D" && python3 "$W/new/bench/compare.py" "$W/bounce-new" "$W/bounce-new") 2>&1 | grep 'ferris\|tide\|Error\|broken' | tee -a "$OUT"
done
say "for bug-badger: result.txt and songs/"
say "=== done"
