#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../live-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/live.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-8} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
T="$W/tree"
[ -d "$T" ] || git -C "$REPO" worktree add -q --detach --force "$T" "$C" || { say "DID NOT RUN: no commit $C"; exit 1; }
say "$(uname -srm), $(rustc -V), $C"
whole() { git -C "$T" checkout -q HEAD -- src tests && touch "$T"/src/lib.rs "$T"/src/live.rs "$T"/src/live/*.rs; }

run() { # log | cargo's words
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 2400 cargo test --no-fail-fast --features editor $2) > "$W/$1.log" 2>&1
  local r=$?
  [ $r = 124 ] && { say "DID NOT RUN: $1 took longer than 40 minutes"; tail -5 "$W/$1.log" | tee -a "$OUT"; BAD=1; return 1; }
  grep -q '^test result' "$W/$1.log" && return
  say "DID NOT RUN: $1"; grep -A14 '^error' "$W/$1.log" | head -260 | tee -a "$OUT"; BAD=1; return 1
}
failed() { sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sort -u | xargs; }
why() { grep -A7 'panicked at' "$W/$1.log" | cut -c1-300 | head -"$2" | sed 's/^/    /' | tee -a "$OUT"; }

whole || { say "DID NOT RUN: can't restore the tree"; exit 1; }
run plain "--test live_songs -- --nocapture --test-threads 1" || { say "=== done, exit 1"; exit 1; }
grep '^test \|^test result\|songs, ' "$W/plain.log" | tee -a "$OUT"
grep -A9 '^warning: ' "$W/plain.log" | grep -B1 -A8 'live' | head -40 | tee -a "$OUT"
f=$(failed plain); [ -z "$f" ] || { say "failing: $f"; why plain 120; BAD=1; }

if (cd "$T" && CARGO_TARGET_DIR="$W/target" cargo check --lib --no-default-features --features editor) > "$W/lean.log" 2>&1; then
  say "without the app: compiles"
else
  say "DOES NOT COMPILE without the app"; grep -A14 '^error' "$W/lean.log" | head -40 | tee -a "$OUT"; BAD=1
fi

LIVE_STEPS=4000 LIVE_SEEDS=2 run long "--release --test live_songs three_at_random -- --nocapture"
grep '^test \|^test result\|songs, ' "$W/long.log" | sed 's/^/long: /' | tee -a "$OUT"
[ -z "$(failed long)" ] || { why long 60; grep ' from ' "$W/long.log" | tail -8 | tee -a "$OUT"; BAD=1; }

cp "$HERE/live_time.rs" "$T/tests/live_time.rs"
run time "--release --test live_time -- --nocapture" && grep 'ms\|^test result' "$W/time.log" | tee -a "$OUT"
python3 -I -c 'import os,sys; os.remove(sys.argv[1])' "$T/tests/live_time.rs"

broken() { # name | tests that must fail | steps
  whole && python3 -I "$HERE/live_break.py" "$1" "$T" || { say "DID NOT RUN: $1"; BAD=1; return; }
  git -C "$T" diff --quiet HEAD -- src && { say "DID NOT RUN: $1 changes nothing"; BAD=1; return; }
  LIVE_STEPS=${3:-400} run "$1" "--test live_songs" || return
  local how="as expected" t
  for t in $2; do grep -q "^test $t .*FAILED" "$W/$1.log" || { how="NOT AS EXPECTED: $t is green"; BAD=1; }; done
  say "without $1: failing: $(failed "$1") | $how"
  why "$1" 40
}
FITS=what_fits_and_what_does_not
FOUR=four_edits_on_one_note_in_every_order
THREE=three_at_random_end_with_one_song
broken fits "$FITS $FOUR $THREE"
broken order "$FOUR $THREE"
broken count who_was_away_pushes_nobody_aside
broken words "$FITS"
broken closest a_file_saved_from_outside_is_an_edit
broken since "a_file_saved_from_outside_is_an_edit a_file_put_back_takes_back_only_what_was_saved_from_there"
broken truth broken_and_lying_lines_are_refused
broken late "$THREE" 1200
whole
say "=== done, exit $BAD"
exit $BAD
