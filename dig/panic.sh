#!/usr/bin/env bash
# A panic in the middle of a song, and MIDI's all-notes-off: the new tests before and after; then every library test.
#   JOBS=4 bash dig/panic.sh WORKDIR     in a full clone; six debug test builds in one target directory, one cargo check, no renders, no timings
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../panic-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/panic-commits.sh"
# name | commit | features | filters | the tests that must fail
check() {
  local tree="$W/$2" log="$W/$1.log"
  [ -d "$tree" ] || git -C "$REPO" worktree add -q --detach --force "$tree" "$2" || { say "DID NOT RUN: $1, no commit $2"; return; }
  # One target directory for two worktrees: newer sources make cargo build again
  find "$tree" -name '*.rs' -exec touch {} +
  (cd "$tree" && cargo test $3 --lib -- $4 --test-threads "$J") > "$log" 2>&1
  if ! grep -q '^test result' "$log"; then
    say "DID NOT RUN: $1 ($2)"
    grep -A12 '^error' "$log" | head -80 | tee -a "$OUT"
    return
  fi
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$5" | xargs -n1 | sort | xargs)
  say "$1 ($2): $(grep '^test result' "$log") | failing: ${got:-none} | $([ "$got" = "$want" ] && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep -A20 'panicked at' "$log" | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -60 | tee -a "$OUT"
}
LAB="--no-default-features --features editor"
T="a_panic_silences_every_kind_of_track all_sound_off_ends_a_long_release"
check panic-old "$OLD_PANIC" "$LAB" "$T" "$T"
N="all_notes_off_leaves_a_playing_song_alone a_key_up_leaves_the_songs_note_alone the_song_and_the_player_have_a_pedal_each"
check notes-off-old "$OLD_NOTES_OFF" "$LAB" "$N" "$N"
check panic-new "$PANIC" "$LAB" "$T" ""
check new "$NEW" "--no-default-features" "" ""
check host "$NEW" "$LAB" "host_params" ""
check midi "$NEW" "--features editor" "midi_handler" ""
(cd "$W/$NEW" && cargo check --lib --no-default-features --features plugin) > "$W/plugin.log" 2>&1 \
  && say "plugin: compiles" || { say "plugin: DOES NOT COMPILE"; grep -A12 '^error' "$W/plugin.log" | head -60 | tee -a "$OUT"; }
say "for bug-badger: result.txt"
say "=== done"
