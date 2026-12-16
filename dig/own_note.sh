#!/usr/bin/env bash
# A track glides from its own last note and a chord starts in tune, on drums + lanes: tests, eight broken copies, every song before and after.
#   JOBS=8 bash dig/own_note.sh WORKDIR     in a full clone; one test build, eight rebuilds of patina alone, two release builds, every song four or five times
# Leaves WORKDIR/own_note.txt, WORKDIR/lists/ (every note of every gliding track, a text file a song) and WORKDIR/keep/ (8 s of every song that changes, before and after, and grid-runner whole and track by track; below 450 MB).
# Exit code 0 only if everything ran, the tests came out as expected, The Last Warm Room is the same to the bit, and so is every other song once its gliding tracks have glide_from=any.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../own-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/own_note.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=$(git -C "$REPO" rev-parse HEAD~1)
OLD=$(git -C "$REPO" rev-parse HEAD~2)
J=${JOBS:-8}
export CARGO_BUILD_JOBS=$J PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
tree() { # name | commit
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  [ "$(git -C "$W/$1" rev-parse HEAD)" = "$2" ] || { say "DID NOT RUN: $1 is at another commit"; exit 1; }
}
tree old "$OLD"
tree new "$NEW"
whole() { git -C "$W/$1" checkout -q HEAD -- src && touch "$W/$1"/src/{lib,voice_manager}.rs; }
say "$(uname -srm), $(rustc -V), $OLD against $NEW"

tests() { # log | cargo's choice
  (cd "$W/new" && CARGO_TARGET_DIR="$W/target-test" cargo test --no-fail-fast --no-default-features --features editor $2) > "$W/$1.log" 2>&1
  grep -q '^test result' "$W/$1.log" && return
  say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return 1
}
failed() { sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs; }

LINE=a_track_glides_from_its_own_last_note
CHORD=a_chords_first_note_lands_with_the_second
PANEL=tracks_on_the_panels_sound_glide_each_from_its_own_note
whole old && whole new || { say "DID NOT RUN: can't restore the trees"; exit 1; }
if tests new "--lib --test doc_songs --test live_budget"; then
  grep '^test result' "$W/new.log" | sed 's/^/new: /' | tee -a "$OUT"
  [ "$(grep -c '^test result' "$W/new.log")" = 3 ] || { say "DID NOT RUN: not three lists of tests"; BAD=1; }
  for t in $LINE $CHORD $PANEL; do grep -q "^test .*$t \.\.\. ok" "$W/new.log" || { say "NOT AS EXPECTED: $t isn't green"; BAD=1; }; done
  f=$(failed new); say "new, failing: ${f:-none}"; [ -z "$f" ] || BAD=1
  grep -A6 '^warning: ' "$W/new.log" | grep -B1 -A5 'voice' | head -30 | tee -a "$OUT"
fi

# name | the test that must fail | the message its failure must carry
broken() {
  whole new || { say "DID NOT RUN: $1, can't restore the new tree"; BAD=1; return; }
  if [ "$1" = before ]; then git -C "$W/new" checkout -q "$OLD" -- src && git -C "$W/new" checkout -q HEAD -- src/voice_manager/tests.rs; else python3 "$HERE/own_break.py" "$1" "$W/new" || { say "DID NOT RUN: $1"; BAD=1; return; }; fi
  git -C "$W/new" diff --quiet HEAD -- src && { say "DID NOT RUN: $1 changes nothing"; BAD=1; return; }
  touch "$W/new"/src/{lib,voice_manager}.rs
  tests "$1-$2" "--lib -- $2" || return
  local how="as expected"
  [ "$(failed "$1-$2")" = "$2" ] && grep -q "$3" "$W/$1-$2.log" || { how="NOT AS EXPECTED"; BAD=1; }
  say "$1: failing: $(failed "$1-$2") | $how"
  grep -A4 'panicked at' "$W/$1-$2.log" | head -6 | cut -c1-240 | sed 's/^/    /' | tee -a "$OUT"
}
broken before $LINE "an octave up, from the bass"
broken before $CHORD "alone, it slides"
broken before $PANEL "glide_from=any"
broken pitch $LINE "an octave up, from the bass"
broken clock $LINE "no chord with the bass"
broken ids $LINE "played by id are one player"
broken everyone $CHORD "note slides on"
broken onecard $CHORD "in tune with the others"
broken deaf $PANEL "E3 comes from b"
broken lands $PANEL "E3 comes from b"
git -C "$W/new" reset -q
whole new || { say "DID NOT RUN: can't restore the new tree"; exit 1; }
git -C "$W/new" diff --quiet HEAD || { say "DID NOT RUN: the new tree isn't whole again"; exit 1; }

# Both song builds also print their notes, where each slide starts and which slide a chord ends. That is the only thing added to them.
for t in old new; do
  python3 "$HERE/own_break.py" tell "$W/$t" || { say "DID NOT RUN: $t can't be made to tell"; exit 1; }
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" cargo build --release --no-default-features --example bounce) > "$W/build-$t.log" 2>&1
  [ -x "$W/target-$t/release/examples/bounce" ] || { say "DID NOT RUN: $t does not build"; grep -A12 '^error' "$W/build-$t.log" | head -40 | tee -a "$OUT"; exit 1; }
done
say ""
say "=== every gliding track, before this change -> after"
python3 "$HERE/notes_list.py" "$J" "$W" >> "$OUT" 2> "$W/notes.err"
R=$?
[ $R = 0 ] || { BAD=1; tail -5 "$W/notes.err" | tee -a "$OUT"; }
python3 "$HERE/glide_songs.py" "$J" "$W" >> "$OUT" 2> "$W/songs.err"
S=$?
[ $S = 0 ] || { BAD=1; tail -5 "$W/songs.err" | tee -a "$OUT"; }
grep '^songs/last-warm-room.song' "$OUT" | grep -q 'LUFS\|DID NOT PLAY' && { say "NOT AS EXPECTED: The Last Warm Room changes"; BAD=1; }
# grid-runner whole and track by track, for golden-ears' marks
G="$W/keep/grid-runner"; mkdir -p "$G"
for t in old new; do
  (cd "$W/$t" && B="$W/target-$t/release/examples/bounce" && "$B" songs/grid-runner.song "$G/$t.wav" --no-normalize && "$B" songs/grid-runner.song --render-stems "$G/stems-$t") > "$W/grid-$t.log" 2>&1
  [ -s "$G/$t.wav" ] && [ -s "$G/stems-$t/acid.wav" ] && [ -s "$G/stems-$t/stabs.wav" ] || { say "DID NOT RUN: grid-runner, $t"; tail -5 "$W/grid-$t.log"; BAD=1; }
done
du -sh "$W/keep" "$W/lists"
say "=== done, notes $R, songs $S, exit $BAD"
exit $BAD
