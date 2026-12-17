#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../file-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/file.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
OLD=$(git -C "$REPO" rev-parse HEAD~2)
export CARGO_BUILD_JOBS=${JOBS:-8} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
T="$W/tree"
[ -d "$T" ] || git -C "$REPO" worktree add -q --detach --force "$T" "$C" || { say "DID NOT RUN: no commit $C"; exit 1; }
say "$(uname -srm), $(rustc -V), $C on $OLD"
fresh() { touch "$T"/src/lib.rs "$T"/src/live.rs "$T"/src/live/*.rs; }
whole() { git -C "$T" checkout -q "$C" -- src tests && fresh; }

run() {
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 2400 cargo test --no-fail-fast --features editor $2) > "$W/$1.log" 2>&1
  local r=$?
  [ $r = 124 ] && { say "DID NOT RUN: $1 took longer than 40 minutes"; tail -5 "$W/$1.log" | tee -a "$OUT"; BAD=1; return 1; }
  grep -q '^test result' "$W/$1.log" && return
  say "DID NOT RUN: $1"; grep -A14 '^error' "$W/$1.log" | head -260 | tee -a "$OUT"; BAD=1; return 1
}
failed() { sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | LC_ALL=C sort -u | xargs; }
red() { ! grep -q '^test result: ok' "$W/$1.log" || grep -q '^test result: FAILED' "$W/$1.log"; }
why() { grep -A7 'panicked at' "$W/$1.log" | cut -c1-300 | head -"$2" | sed 's/^/    /' | tee -a "$OUT"; }

whole || { say "DID NOT RUN: can't restore the tree"; exit 1; }
run plain "--test live_songs" || { say "=== done, exit 1"; exit 1; }
grep '^test ' "$W/plain.log" | tee -a "$OUT"
grep -A9 '^warning: ' "$W/plain.log" | grep -B1 -A8 'live' | head -40 | tee -a "$OUT"
f=$(failed plain); [ -z "$f" ] && ! red plain || { say "failing: $f"; why plain 120; say "=== done, exit 1"; exit 1; }

SCRIPT=a_script_that_never_reads_the_file_takes_nothing_back
NEVER=a_text_that_was_never_in_the_file_is_no_old_copy
LONG=an_old_copy_of_a_long_song_is_still_known
OTHER=another_song_in_the_file_replaces_this_one
git -C "$T" checkout -q "$OLD" -- src && fresh
if run before "--test live_songs"; then
  f=$(failed before)
  if [ "$f" = "$SCRIPT $NEVER $LONG $OTHER" ]; then say "the code before, with the new tests: failing: $f | as expected"
  else say "the code before, with the new tests: NOT AS EXPECTED, failing: ${f:-none}"; BAD=1; fi
  why before 40
fi
times() {
  cp "$HERE/file_time.rs" "$T/tests/file_time.rs"
  run "$1" "--release --test file_time -- --nocapture --test-threads 1"
  grep ' ms$\|^test result' "$W/$1.log" | sed "s/^/$2: /" | tee -a "$OUT"
  ! red "$1" || { why "$1" 20; [ "$2" = before ] || BAD=1; }
  python3 -I -c 'import os,sys; os.remove(sys.argv[1])' "$T/tests/file_time.rs"
}
times time-before "before"
whole
times time-after "after"

if (cd "$T" && CARGO_TARGET_DIR="$W/target" cargo check --lib --no-default-features --features editor) > "$W/lean.log" 2>&1; then
  say "without the app: compiles"
else
  say "DOES NOT COMPILE without the app"; grep -A14 '^error' "$W/lean.log" | head -40 | tee -a "$OUT"; BAD=1
fi

LIVE_STEPS=4000 LIVE_SEEDS=2 run long "--release --test live_songs three_at_random -- --nocapture"
grep '^test \|^test result\|songs, ' "$W/long.log" | sed 's/^/long: /' | tee -a "$OUT"
! red long || { why long 60; BAD=1; }

broken() {
  whole && python3 -I "$HERE/live_break.py" "$1" "$T" || { say "DID NOT RUN: $1"; BAD=1; return; }
  git -C "$T" diff --quiet "$C" -- src && { say "DID NOT RUN: $1 changes nothing"; BAD=1; return; }
  LIVE_STEPS=${3:-400} run "$1" "--test live_songs" || return
  local how="as expected" t
  for t in $2; do grep -q "^test $t .*FAILED" "$W/$1.log" || { how="NOT AS EXPECTED: $t is green"; BAD=1; }; done
  say "without $1: failing: $(failed "$1") | $how"
  why "$1" 8
}
FITS=what_fits_and_what_does_not
FOUR=four_edits_on_one_note_in_every_order
THREE=three_at_random_end_with_one_song
SAVED=a_file_saved_from_outside_is_an_edit
broken closest "$SAVED an_old_copy_saved_again_changes_nothing"
broken ties "$SAVED"
broken since "$SAVED a_file_put_back_takes_back_only_what_was_saved_from_there"
broken script "$SCRIPT"
broken another "$OTHER"
broken fits "$FITS $FOUR $THREE"
broken order "$FOUR $THREE"
broken count who_was_away_pushes_nobody_aside
broken words "$FITS"
broken truth broken_and_lying_lines_are_refused
broken late "$THREE" 1200
whole
say "=== done, exit $BAD"
exit $BAD
