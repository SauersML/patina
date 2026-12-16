#!/usr/bin/env bash
# The chorus switch and the tracks' sends: the library's tests, the same with today's switch put back and with the line
# emptied too early, and the songs that
# send to the chorus or move its switch, before and after, to the bit.
#   JOBS=4 bash dig/sends.sh WORKDIR     in a full clone; two debug test builds and one again after a changed line, two release builds of examples/bounce
# Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../sends-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
finish() { say "=== done, exit $BAD"; exit $BAD; }
stop() { BAD=1; say "DID NOT RUN: $*"; finish; }
source "$HERE/sends-commits.sh"
say "$NEW on $BASE"
for side in "base $BASE" "new $NEW" "today $NEW"; do
  set -- $side
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || stop "no commit $2"
  [ "$(git -C "$W/$1" rev-parse HEAD)" = "$2" ] || stop "$W/$1 is at another commit"
  git -C "$W/$1" checkout -q -- src
done
# today's switch under the new tests
sed -i -e 's/ \* self\.send_heard;/;/' -e 's/0\.25 \* self\.send_heard/0.25/' \
  -e 's/ && self\.send_heard < 1e-8 {/ {/' -e 's/ || self\.send_heard != 0\.0 {/ {/' "$W/today/src/chorus.rs"
n=$(git -C "$W/today" diff --numstat | cut -f1)
[ "$n" = 5 ] || stop "today's switch has $n changed lines, not 5"
run() { # tree, filters, the tests that must fail
  local log="$W/$1-tests.log" got how='as expected'
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --features editor --lib -- $2 --test-threads "$J") > "$log" 2>&1
  if ! grep -q '^test result' "$log"; then
    grep -A12 '^error' "$log" | head -120 | tee -a "$OUT"
    stop "$1"
  fi
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$log" | sed 's/.*:://' | sort | xargs)
  [ "$got" = "$3" ] || { BAD=1; how="NOT AS EXPECTED, wanted: ${3:-none}"; }
  say "$1: $(grep '^test result' "$log") | failing: ${got:-none} | $how"
  grep -A4 'panicked at' "$log" | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -60 | tee -a "$OUT"
}
run new "" ""
run today "chorus" "a_switched_off_line_keeps_no_sends the_sends_fade_with_the_switch"
say "the next one: the repaired switch, but the line is emptied as early as for the bus"
git -C "$W/today" checkout -q -- src
sed -i 's/self\.send_heard < 1e-8 {/self.send_heard < 1e-4 {/' "$W/today/src/chorus.rs"
[ "$(git -C "$W/today" diff --numstat | cut -f1)" = 1 ] || stop "the early copy has not one changed line"
touch "$W/today/src/chorus.rs"
run today "chorus" "the_sends_fade_with_the_switch"
for side in base new; do
  (cd "$W/$side" && CARGO_TARGET_DIR="$W/target-$side" cargo build --release --no-default-features --example bounce) > "$W/$side-build.log" 2>&1 \
    && cp "$W/target-$side/release/examples/bounce" "$W/bounce-$side" || { tail -20 "$W/$side-build.log" | tee -a "$OUT"; stop "$side did not build"; }
done
play() { (cd "$W/new" && "$W/bounce-$1" "$2" "$3" --no-normalize --threads "$J") > "$3.log" 2>&1; }
say "=== songs, before and after"
rendered=0
for song in $SONGS; do
  a="$W/songs/$song-before.wav"; b="$W/songs/$song-after.wav"
  play base "songs/$song.song" "$a" || { say "$song: did not render before: $(tail -1 "$a.log" | cut -c1-160)"; continue; }
  play new "songs/$song.song" "$b" || { BAD=1; say "NOT AS EXPECTED: $song does not render any more: $(tail -1 "$b.log" | cut -c1-160)"; continue; }
  rendered=$((rendered + 1))
  cmp -s "$a" "$b" && say "$song: the same to the bit" || { BAD=1; say "NOT AS EXPECTED: $song is different"; }
done
[ $rendered -ge 10 ] || stop "only $rendered songs rendered"
say "for bug-badger: result.txt (the songs can stay behind)"
finish
