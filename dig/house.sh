#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../house-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/house.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
T="$W/tree"
if [ -d "$T" ]; then git -C "$T" checkout -q --detach "$C"; else git -C "$REPO" worktree add -q --detach --force "$T" "$C"; fi
[ "$(git -C "$T" rev-parse HEAD)" = "$C" ] || { say "DID NOT RUN: no commit $C"; exit 1; }
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
BIG=${HOUSE_TMP:-${TMPDIR:-/tmp}}; mkdir -p "$BIG"
HOME=$(mktemp -d /tmp/h.XXXXXX); TMPDIR=$(mktemp -d "$BIG/h.XXXXXX"); export HOME TMPDIR
MADE=("$HOME" "$TMPDIR")
cat > "$W/tidy.py" <<'EOT'
import os, shutil, sys, time
for path in sys.argv[1:]:
    if not os.path.basename(path).startswith("h.") or len(os.path.basename(path)) != 8:
        sys.exit("not mine: " + path)
    for n in range(20):
        shutil.rmtree(path, ignore_errors=True)
        if not os.path.exists(path):
            break
        time.sleep(0.5)
    print("tidied" if not os.path.exists(path) else "LEFT BEHIND", path)
EOT
trap 'python3 -I "$W/tidy.py" "${MADE[@]}" | tee -a "$OUT"' EXIT
say "disks: $(stat -f -c %T "$TMPDIR") ($TMPDIR), $(stat -f -c %T "$W") ($W)"
say "$(uname -srm), $(rustc -V), $C"

step() {
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo $2) > "$W/$1.log" 2>&1
  local r=$?
  if [ $r = 0 ]; then say "$1: ok"; else say "$1: exit $r"; BAD=1; fi
  grep -A14 '^error' "$W/$1.log" | head -200 | tee -a "$OUT"
  grep -A9 '^warning: ' "$W/$1.log" | grep -B1 -A8 'src/live\|tests/house' | head -60 | tee -a "$OUT"
  grep '^test .*\(ok\|FAILED\)$\|^test result\|NOT TESTED' "$W/$1.log" | tee -a "$OUT"
  grep -A60 'panicked at' "$W/$1.log" | cut -c1-900 | head -260 | tee -a "$OUT"
  return $r
}
cp "$HERE/pairs.rs" "$T/tests/pairs.rs"
step app "check --keep-going --all-targets" || { say "=== done, exit 1"; exit 1; }
step songs "test --no-fail-fast --test live_songs --test house --test live_door -- --skip what_is_saved_while --skip another_version_is_told_apart"
(cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 600 cargo test --test house -- what_is_saved_while another_version_is_told_apart) > "$W/gap.log" 2>&1
say "not counted: two that are red wherever two files can't change places, one that is mended elsewhere:"
grep '^test ' "$W/gap.log" | tee -a "$OUT"
step core "test --lib live:: -- --nocapture"
step window "test --lib surface::"
export PAIRS="$W/pairs-${C:0:8}"; mkdir -p "$PAIRS"
say "$(python3 -V 2>&1)"
K=0
for SEED in 61 62 63 64; do
  K=$((K + 1)); python3 -I "$HERE/pairs.py" make "$PAIRS/$K.pairs" ${MANY:-240000} $SEED &
done
wait
step pairs "test --test pairs"
head -90 "$PAIRS/made.txt" | cut -c1-900 | tee -a "$OUT"
for K in 1 2 3 4; do
  (python3 -I "$HERE/pairs.py" compare "$PAIRS/$K.pairs" > "$PAIRS/$K.txt" 2>&1; echo $? > "$PAIRS/$K.exit") &
done
wait
for K in 1 2 3 4; do
  head -40 "$PAIRS/$K.txt" | cut -c1-900 | tee -a "$OUT"
  if [ "$(cat "$PAIRS/$K.exit")" = 0 ]; then say "model $K: the same"; else say "model $K: NOT THE SAME"; BAD=1; fi
done
for N in core window pairs; do
  grep -q '^test result: .* [1-9][0-9]* passed' "$W/$N.log" || { say "$N: no test ran"; BAD=1; }
done
against() {
  git -C "$T" checkout -q -f --detach "$C"
  git -C "$T" checkout -q "$C~$1" -- src
  if [ "$1" != 1 ]; then
    [ "$(grep -c 'aside\.lost' "$T/tests/live_songs.rs")" = 2 ] || { say "$2: PROVES NOTHING"; BAD=1; return; }
    sed -i '/aside\.lost/d' "$T/tests/live_songs.rs"
  fi
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo test --test live_songs -- $3) > "$W/$2.log" 2>&1
  if grep -q "^test result: FAILED. 0 passed; $4 failed" "$W/$2.log"; then say "$2: red without the repair, as it should be"; else say "$2: PROVES NOTHING"; BAD=1; fi
  grep -A9 'panicked at\|^error' "$W/$2.log" | cut -c1-900 | head -40 | tee -a "$OUT"
}
if [ $BAD = 0 ]; then
  git -C "$T" checkout -q "$C~11" -- src/surface/others.rs
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo test --lib surface::others -- the_outline_is what_has_no_place) > "$W/counter-window.log" 2>&1
  if grep -q "^test result: FAILED. 0 passed; 2 failed" "$W/counter-window.log"; then say "counter-window: red without the repair, as it should be"; else say "counter-window: PROVES NOTHING"; BAD=1; fi
  grep -A9 'panicked at\|^error' "$W/counter-window.log" | cut -c1-900 | head -40 | tee -a "$OUT"
  against 1 counter-rules "what_was_set_aside_stays_at_its_note a_line_that_is_made_again" 2
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo test --test live_songs -- a_wish_in_a_block) > "$W/wish.log" 2>&1
  say "a wish in a block, with the rules before: $(grep '^test result' "$W/wish.log")"
  against 12 counter-place what_was_set_aside_stays_at_its_note 1
  against 12 counter-word "two_changes_never two_in_one_line every_two_changes" 3
  against 13 counter-later what_is_set_aside_later 1
else
  say "counter: not run, something is red already"
fi
git -C "$T" checkout -q -f --detach "$C"
say "=== done, exit $BAD"
exit $BAD
