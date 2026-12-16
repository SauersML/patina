#!/usr/bin/env bash
# Songs that play with nothing but the app, on top of the glide repair and the lanes: every test, once.
#   JOBS=8 bash dig/again.sh WORKDIR     in a full clone; one test build
# Leaves WORKDIR/again.txt. Exit code 0 only if everything compiled, ran and passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../again-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/again.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-8} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$C" || { say "DID NOT RUN: no commit $C"; exit 1; }
say "$(uname -srm), $(rustc -V), $C"
(cd "$W/tree" && CARGO_TARGET_DIR="$W/target" cargo test --no-fail-fast --features editor) > "$W/tests.log" 2>&1
R=$?
grep -q '^test result' "$W/tests.log" || { say "DID NOT RUN: it does not compile"; grep -A12 '^error' "$W/tests.log" | head -60 | tee -a "$OUT"; exit 1; }
grep '^test result\|^     Running' "$W/tests.log" | tee -a "$OUT"
for t in the_first_song_of_the_readme_plays_with_nothing_but_the_app a_song_finds_the_files_next_to_it \
  a_song_finds_its_own_patch_then_yours_then_the_one_built_in every_patch_of_the_repo_is_built_in a_song_alone_plays_and_a_slip_is_said \
  a_track_glides_from_its_own_last_note a_chords_first_note_lands_with_the_second tracks_on_the_panels_sound_glide_each_from_its_own_note; do
  grep -q "^test .*$t \.\.\. ok" "$W/tests.log" || { say "NOT AS EXPECTED: $t isn't green"; BAD=1; }
done
[ $R = 0 ] || { say "cargo's exit $R"; BAD=1; grep '^test .*FAILED\|^error' "$W/tests.log" | sort -u | head -40 | tee -a "$OUT"; grep -A6 'panicked at' "$W/tests.log" | head -80 | tee -a "$OUT"; }
grep -A6 '^warning: ' "$W/tests.log" | head -40 | tee -a "$OUT"
say "=== done, exit $BAD"
exit $BAD
