#!/usr/bin/env bash
# "small change": do the new tests fail on the old code and pass on the train?
#   JOBS=4 bash dig/small.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../small-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_TARGET_DIR="$W/target" CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
# Cargo takes the same package in two worktrees for one, and builds again only
# when a source is newer than its last build: so every use makes them newer
tree() {
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"
  find "$W/$1" -name '*.rs' -exec touch {} +
}

# label | commit | test filters | tests that must fail (others may, when the old code cannot pass them; none may when none is named)
check() {
  tree "$1" "$2"
  (cd "$W/$1" && cargo test ${5:-} --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1.log" 2>&1
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$4" | xargs -n1 | sort | xargs)
  if ! grep -q '^test result' "$W/$1.log"; then
    say "$1 ($2): DID NOT RUN"; grep -A9 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; return
  fi
  say "$1 ($2): $(grep '^test result' "$W/$1.log" | cut -d. -f2 | xargs) | failing: ${got:-none} | $([ -z "$(comm -23 <(echo "$want" | xargs -n1) <(echo "$got" | xargs -n1))" ] && { [ -n "$want" ] || [ -z "$got" ]; } && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep -A2 'panicked at' "$W/$1.log" | grep -v '^--' | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
source "$HERE/commits.sh"
T="audition chorus echo:: pedal plate::"

# The app and the plugin compile: the tests below leave both out
compiles() {
  tree train "$TRAIN"
  if (cd "$W/train" && cargo check --all-targets $2) > "$W/check-$1.log" 2>&1; then say "$1: compiles"
  else say "$1: DOES NOT COMPILE"; grep -A12 '^error' "$W/check-$1.log" | head -60 | tee -a "$OUT"; fi
}
compiles app ""
compiles plugin "--no-default-features --features plugin,editor"

check old "$OLD" "$T" "a_range_inside_a_sung_note_has_its_voice a_range_keeps_what_the_pedal_holds a_reel_that_is_over_is_not_played_again a_range_does_not_hit_the_drums_again a_loud_bus_is_not_clipped a_fresh_echo_is_in_tune_and_glides_later a_songs_first_echo_is_on_time the_pedal_holds_a_card_not_a_key two_new_pitches_at_once_are_both_heard"
check tape "$TAPE" "audition" "the_pedal_does_not_hold_the_tape"
check train "$TRAIN" "$T mastering drums:: song::" ""
check guitars "$TRAIN" "harmonics_sound_at_their_nodes" ""
say "    the guitar test took $(grep '^test result' "$W/guitars.log" | sed 's/.*finished in //')"

# The violin's commit goes in front of the train later; here on its own, on the main it was written for
check violin-old "$VIOLIN_OLD" "a_violin_s_first_step" "a_violin_s_first_step_builds_nothing"
check violin-new "$VIOLIN_NEW" "a_violin_s_first_step" ""

# velvet-fracture has a pedal lane: the whole song, and beats 120 to 136 of it before and after
for side in "main $MAIN" "train $TRAIN"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$CARGO_TARGET_DIR/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log"; continue; }
  (cd "$W/$1" && "$W/bounce-$1" songs/velvet-fracture.song "$W/velvet-range-$1.wav" --range 120..136 --no-normalize --threads "${JOBS:-8}") > "$W/$1-render.log" 2>&1 || say "$1: the range did not render"
done
(cd "$W/train" && "$W/bounce-train" songs/velvet-fracture.song "$W/velvet-whole.wav" --no-normalize --bits 16 --threads "${JOBS:-8}") > "$W/whole-render.log" 2>&1 || say "the whole song did not render"
for l in "$W"/*.log; do case "$l" in *render.log) ;; *) say "$(basename "$l"): patina built $(grep -c 'Compiling patina' "$l") time(s)";; esac; done
say "for bug-badger: result.txt and the three velvet-*.wav"
say "=== done"
