#!/usr/bin/env bash
# WAV reader, panic, all-notes-off, shut feeds and the level duck in one line: every test, and two copies with cures taken out again.
#   JOBS=4 bash dig/supper.sh WORKDIR     in a full clone; three debug builds one after the other, one cargo check, no renders, no timings
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../supper-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/supper-commits.sh"
F="--no-default-features --features editor"
for t in new old older; do
  [ -d "$W/$t" ] || git -C "$REPO" worktree add -q --detach --force "$W/$t" "$NEW" || { say "DID NOT RUN: no commit $NEW"; exit 1; }
done
git -C "$W/old" checkout -q -- src
git -C "$W/older" checkout -q -- src
say "old: $(python3 "$HERE/undo.py" "$W/old" cures 2>&1 | tail -1)"
say "older: $(python3 "$HERE/undo.py" "$W/older" panic 2>&1 | tail -1)"
# tree | name | what to run | filters | the tests that must fail
check() {
  local log="$W/$1-$2.log"
  # One target directory for two trees: newer sources make cargo build again
  find "$W/$1" -name '*.rs' -exec touch {} +
  (cd "$W/$1" && cargo test $3 -- $4 --test-threads "$J") > "$log" 2>&1
  if ! grep -q '^test result' "$log"; then
    say "DID NOT RUN: $1 $2"
    grep -A12 '^error' "$log" | head -120 | tee -a "$OUT"
    return
  fi
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$5" | xargs -n1 | sort | xargs)
  say "$1 $2: $(grep '^test result' "$log") | failing: ${got:-none} | $([ "$got" = "$want" ] && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep '^warning: unused\|^warning: .*never' "$log" | sort | uniq -c | tee -a "$OUT"
  grep -A20 'panicked at' "$log" | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -80 | tee -a "$OUT"
}
check new lib "$F --lib" "" ""
check new budget "$F --test live_budget" "" ""
check new docs "$F --test doc_songs" "" ""
T="a_panic_shuts_a_runaway_feed_loop_until_its_next_note a_split_duck_goes_as_deep_as_its_deepest_key a_feed_path_forgets_what_it_held"
check old lib "$F --lib" "$T" "$T"
T="sixteen_panics_at_once_never_allocate"
check old budget "$F --test live_budget" "$T" "$T"
T="a_panic_silences_every_kind_of_track all_sound_off_ends_a_long_release a_panic_shuts_a_runaway_feed_loop_until_its_next_note"
T="$T all_notes_off_leaves_a_playing_song_alone a_key_up_leaves_the_songs_note_alone the_song_and_the_player_have_a_pedal_each"
check older lib "$F --lib" "$T" "$T"
check new midi "--features editor --lib" "midi_handler" ""
(cd "$W/new" && cargo check --lib --no-default-features --features plugin) > "$W/plugin.log" 2>&1 \
  && say "plugin: compiles" || { say "plugin: DOES NOT COMPILE"; grep -A12 '^error' "$W/plugin.log" | head -60 | tee -a "$OUT"; }
say "for bug-badger: result.txt"
say "=== done"
