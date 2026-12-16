#!/usr/bin/env bash
# The metal plate that bursts when it is hit hard: the new test on the old line and the new, every note before and
# after, and the only songs that play this plate, singing-plate and the film Grain.
#   JOBS=4 bash dig/burst.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt and WORKDIR/songs/
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../burst-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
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
  grep -A12 '^error' "$W/$1-tests.log" | head -80 | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$1-tests.log" | grep -v '^--\|RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
tests old "$OLD" "a_hard_blow_on_a_small_plate"
say "    (the old line: this one must fail)"
tests new "$NEW" ""
say "    (the fix, every test: none may fail)"

tree look "$LOOK"
(cd "$W/look" && CARGO_TARGET_DIR="$W/target-look" cargo test --no-default-features --lib -- the_look_at_every_note --nocapture) > "$W/look.log" 2>&1
say "=== every note, dB under a full blow's order of 1"
grep -A9 'GRID\|panicked\|^error' "$W/look.log" | head -200 | tee -a "$OUT"
(cd "$W/look" && CARGO_TARGET_DIR="$W/target-look" cargo test --no-default-features --lib -- the_look_at_the_long_ring --nocapture) > "$W/ring.log" 2>&1
say "=== the energy left at 1.5 s of what there was at 0.2 s"
grep 'RING\|panicked\|^error' "$W/ring.log" | tee -a "$OUT"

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
  if cmp "$W/songs/$n-before.wav" "$W/songs/$n-after.wav" > /dev/null 2>&1; then same="the same to the bit"; else same=DIFFERENT; fi
  say "=== $n: $same ($(wc -c < "$W/songs/$n-after.wav" | xargs) bytes)"
  grep -h 'LUFS\|dBFS' "$W/$n-before.log" "$W/$n-after.log" | tee -a "$OUT"
  say "the hits, before:"; PLATE_LOOK=1 PLATE_OLD=1 play look "$song" "$W/look-before.wav" | grep 'LOOK\|rror' | tee -a "$OUT"
  say "the hits, after:"; PLATE_LOOK=1 play look "$song" "$W/look-after.wav" | grep 'LOOK\|rror' | tee -a "$OUT"
  cmp "$W/songs/$n-before.wav" "$W/look-before.wav" && cmp "$W/songs/$n-after.wav" "$W/look-after.wav" && say "(the gauges change no sample)"
done
say "=== glass-gnome's four songs, with the fix"
for h in 20 35 50 65; do
  play new "$W/look/lab-plate/plate-$h.song" "$W/songs/plate-$h-after.wav" | grep 'LUFS\|dBFS\|rror' | tee -a "$OUT"
done
say "for bug-badger: result.txt and songs/"
say "=== done"
