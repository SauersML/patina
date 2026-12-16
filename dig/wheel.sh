#!/usr/bin/env bash
# Lanes without a track's name play the tracks without a patch, and two songs get their notes back: tests, four broken copies, every song.
#   JOBS=8 bash dig/wheel.sh WORKDIR     in a full clone; one test build, four rebuilds of patina alone, two release builds, every song twice
# Leaves WORKDIR/wheel.txt and WORKDIR/keep/ (whole renders of the songs that change, before and after; below 1 GB).
# Exit code 0 only if everything ran, the tests came out as expected and exactly the five expected songs change.
# The peaks of those five are only reported: polaris and grid-runner must stay under 0 dB ahead of the output stage, or lose no more there than before (maestro).
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../wheel-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/wheel.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
OLD=a3e8c00379fcfb85ab642e47a9645dc4ef612bd4
NEW=$(git -C "$REPO" rev-parse HEAD~1)
J=${JOBS:-8}
export CARGO_BUILD_JOBS=$J PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
tree() { # name | commit
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  [ "$(git -C "$W/$1" rev-parse HEAD)" = "$2" ] || { say "DID NOT RUN: $1 is at another commit"; exit 1; }
}
tree old "$OLD"
tree new "$NEW"
whole() { git -C "$W/new" checkout -q "$NEW" -- src songs && touch "$W"/new/src/{lib,song,voice_manager}.rs; }
say "$(uname -srm), $(rustc -V), $OLD against $NEW"

tests() { # log | cargo's choice
  (cd "$W/new" && CARGO_TARGET_DIR="$W/target-test" cargo test --no-fail-fast --no-default-features --features editor $2) > "$W/$1.log" 2>&1
  grep -q '^test result' "$W/$1.log" && return
  say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return 1
}
failed() { sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs; }

PLAYS=a_lane_without_a_track_plays_the_tracks_without_a_patch
ALONE=a_lane_without_a_track_leaves_the_other_tracks_alone
NOTES=no_song_is_without_notes
BUNDLED=bundled_songs_parse
whole || { say "DID NOT RUN: can't restore the new tree"; exit 1; }
if tests new "--lib --test doc_songs --test live_budget"; then
  grep '^test result' "$W/new.log" | sed 's/^/new: /' | tee -a "$OUT"
  [ "$(grep -c '^test result' "$W/new.log")" = 3 ] || { say "DID NOT RUN: not three lists of tests"; BAD=1; }
  for t in $PLAYS $ALONE $NOTES $BUNDLED; do
    grep -q "^test .*$t \.\.\. ok" "$W/new.log" || { say "NOT AS EXPECTED: $t isn't green"; BAD=1; }
  done
  f=$(failed new); say "new, failing: ${f:-none}"; [ -z "$f" ] || BAD=1
fi

# name | what to break, run in the new tree | the tests that must fail
broken() {
  whole || { say "DID NOT RUN: $1, can't restore the new tree"; BAD=1; return; }
  (cd "$W/new" && eval "$2")
  git -C "$W/new" diff --quiet "$NEW" -- src songs && { say "DID NOT RUN: $1 changes nothing"; BAD=1; return; }
  touch "$W/new/src/lib.rs"
  tests "$1" "--lib -- $PLAYS $ALONE $NOTES $BUNDLED" || return
  [ "$(grep -cE "^test .*($PLAYS|$ALONE|$NOTES|$BUNDLED) \.\.\. " "$W/$1.log")" = 4 ] || { say "DID NOT RUN: $1 without all four tests"; BAD=1; }
  local got how="as expected"; got=$(failed "$1")
  for t in $3; do case " $got " in *" $t "*) ;; *) how="NOT AS EXPECTED, wanted: $3"; BAD=1;; esac; done
  say "$1 ($(git -C "$W/new" diff --shortstat "$NEW" -- src songs | xargs)): failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -8 | cut -c1-240 | sed 's/^/    /' | tee -a "$OUT"
}
broken undone "sed -i 's/^    share_panel_lanes(&mut events, &bare);/    share_panel_lanes(\\&mut events, \\&[]);/' src/song.rs" "$PLAYS"
broken greedy "sed -i 's/filter(|&&c| !own\.contains(&(c, param)))/filter(|_| true)/' src/song.rs" "$ALONE"
broken bending "git checkout -q $OLD -- src/voice_manager.rs" "$ALONE"
broken silent "git checkout -q $OLD -- songs/ferris-wheel.song songs/tide-engine.song" "$NOTES $BUNDLED"
whole || { say "DID NOT RUN: can't restore the new tree"; exit 1; }
git -C "$W/new" diff --quiet "$NEW" || { say "DID NOT RUN: the new tree isn't whole again"; exit 1; }

for t in old new; do
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" cargo build --release --no-default-features --example bounce --example listen) > "$W/build-$t.log" 2>&1
  [ -x "$W/target-$t/release/examples/bounce" ] && [ -x "$W/target-$t/release/examples/listen" ] || { say "DID NOT RUN: $t does not build"; grep -A12 '^error' "$W/build-$t.log" | head -40 | tee -a "$OUT"; exit 1; }
done
python3 "$HERE/wheel_songs.py" "$J" "$W" >> "$OUT" 2> "$W/songs.err"
R=$?
[ $R = 0 ] || BAD=1
tail -5 "$W/songs.err"
du -sh "$W/keep"
say "=== done, songs $R, exit $BAD"
exit $BAD
