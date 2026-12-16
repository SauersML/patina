#!/usr/bin/env bash
# The plate's fixes, for one Linux machine: which tests fail before and pass
# after, and whether the songs that play a plate stay the same to the bit.
#   bash dig/plate.sh [WORKDIR]     in a clone of this branch; writes WORKDIR/result.txt
#   JOBS=8 sets how many cores it may use
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../plate-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_TARGET_DIR="$W/target" CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
# Cargo takes the same package in two worktrees for one, and builds again only
# when a source is newer than its last build: so every use makes them newer
tree() {
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"
  find "$W/$1" -name '*.rs' -exec touch {} +
}

# label | commit | test filters | tests that must fail
check() {
  tree "$1" "$2"
  (cd "$W/$1" && cargo test ${5:-} --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1.log" 2>&1
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$4" | xargs -n1 | sort | xargs)
  if ! grep -q '^test result' "$W/$1.log"; then
    say "$1 ($2): DID NOT RUN"; grep -A9 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; return
  fi
  say "$1 ($2): $(grep '^test result' "$W/$1.log" | cut -d. -f2 | xargs) | failing: ${got:-none} | $([ "$got" = "$want" ] && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep -A2 'panicked at' "$W/$1.log" | grep -v '^--' | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
source "$HERE/commits.sh"
T="plate:: physical::"

say "=== 1. the crash and the click"
check main "$MAIN" "$T" ""
check old "$OLD" "plate::" "a_ninth_pitch_takes_a_plate_of_few_modes a_plate_taken_while_it_rings_does_not_click a_loud_bowed_note_keeps_its_bend a_note_let_go_does_not_pull_the_next_one the_edge_is_ready_before_the_first_note"
check no-fade "$NOFADE" "plate::" "a_plate_taken_while_it_rings_does_not_click a_loud_bowed_note_keeps_its_bend a_note_let_go_does_not_pull_the_next_one the_edge_is_ready_before_the_first_note"
check gongs "$GONGS" "$T" ""
check rosin "$ROSIN" "$T" ""

say "=== 2. songs, to the bit"
bounce() {
  tree "$1" "$2"
  (cd "$W/$1" && cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$CARGO_TARGET_DIR/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log"; }
}
# singing-plate as its author has it now, on every side, and as it was
git -C "$REPO" show "$MAIN:songs/singing-plate.song" > "$W/singing-plate.song"
git -C "$REPO" show "$SONG:songs/singing-plate.song" > "$W/old-plate.song"
render() {
  for song in "$W/singing-plate.song" films/grain/grain.song; do
    wav="$W/$(basename "$song" .song)-$1.wav"
    (cd "$W/$1" && "$W/bounce-$1" "$song" "$wav" --no-normalize --threads "${JOBS:-8}") > "$W/$1-render.log" 2>&1 \
      || { say "$1 did not render $song"; tail -5 "$W/$1-render.log"; }
  done
}
# the bowed track alone, for its pitch
disc() {
  for name in singing-plate old-plate; do
    (cd "$W/$1" && "$W/bounce-$1" "$W/$name.song" "$W/$name-disc-$1.wav" --solo disc --no-normalize --threads "${JOBS:-8}") > "$W/$1-disc.log" 2>&1 \
      || { say "$1 did not render the disc of $name"; tail -5 "$W/$1-disc.log"; }
  done
}
same() {
  for name in singing-plate grain; do
    a="$W/$name-$1.wav" b="$W/$name-$2.wav"
    if ! { [ -s "$a" ] && [ -s "$b" ]; }; then say "$name, $1 to $2: NO FILE"
    elif cmp -s "$a" "$b"; then say "$name, $1 to $2: the same to the bit ($(wc -c < "$b" | xargs) bytes)"
    else say "$name, $1 to $2: DIFFERENT ($(cmp "$a" "$b" 2>&1 | head -1 | sed "s#$W/##g"))"; fi
  done
}
bounce main "$MAIN"; render main
bounce gongs "$GONGS"; render gongs; same main gongs
bounce rosin "$ROSIN"; render rosin; same main rosin

say "=== 3. how long the edge takes, release build"
check stopwatch "$WATCH" "how_long" "how_long_the_edge_takes" --release

say "=== 4. the bend, for its own pull request"
check bend "$BEND" "$T" ""
check letgo "$LETGO" "$T" ""
bounce bend "$BEND"; render bend; same main bend
bounce letgo "$LETGO"; render letgo; same bend letgo
disc main; disc letgo
say "for bug-badger: the four *-disc-*.wav, and the WAVs of any song that is DIFFERENT"
say "=== built, not taken over from another side"
for l in "$W"/*.log; do case "$l" in *render.log|*disc.log) ;; *) say "$(basename "$l"): $(grep -c 'Compiling patina' "$l") time(s)";; esac; done
say "=== done"
