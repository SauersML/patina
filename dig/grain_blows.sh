#!/usr/bin/env bash
# films/grain with and without the repair of the bursting plate: every blow from 3.5 to 104.5 s, in the whole song and on the glass plate alone.
#   JOBS=8 bash dig/grain_blows.sh WORKDIR     in a full clone; two release builds, a test build, four renders of 140 s of music
# Leaves WORKDIR/grain-blows.txt, numbers only. Exit code 0 if everything ran, whatever the verdict.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../grain-blows-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/grain-blows.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
stop() { say "DID NOT RUN: $*"; exit 1; }
AFTER=$(git -C "$REPO" rev-parse HEAD~1); BEFORE=$(git -C "$REPO" rev-parse HEAD~2)
export CARGO_BUILD_JOBS=${JOBS:-8} CARGO_TARGET_DIR="$W/target" PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy || stop "no numpy"
"$W/py/bin/python" "$HERE/grain_blows.py" try > "$W/try.txt" 2>&1 || { tail -30 "$W/try.txt" | tee -a "$OUT"; stop "the reader's own try"; }
grep '  try:' "$W/try.txt" | tee -a "$OUT"
say "$(uname -srm), $(rustc -V), $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2), before $BEFORE, after $AFTER"
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$BEFORE" || stop "no commit $BEFORE"
SONG=films/grain/grain.song
for b in "before $BEFORE" "after $AFTER"; do
  set -- $b
  git -C "$W/tree" checkout -q --force --detach "$2" || stop "no commit $2"
  touch "$W/tree/src/lib.rs"
  (cd "$W/tree" && cargo build --release --no-default-features --example bounce) > "$W/build-$1.log" 2>&1 \
    || { grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; stop "$1 does not build"; }
  (cd "$W/tree" && "$W/target/release/examples/bounce" "$SONG" "$W/$1.wav" --no-normalize --threads "${JOBS:-8}") > "$W/$1.log" 2>&1 \
    && (cd "$W/tree" && "$W/target/release/examples/bounce" "$SONG" "$W/$1-tiny.wav" --solo tiny --no-normalize --threads "${JOBS:-8}") >> "$W/$1.log" 2>&1 \
    && (cd "$W/tree" && "$W/target/release/examples/bounce" "$SONG" --export-events "$W/$1.json") >> "$W/$1.log" 2>&1 \
    || { tail -5 "$W/$1.log" | tee -a "$OUT"; stop "$1 does not render"; }
  say "$1: $(grep -h 'LUFS\|dBFS' "$W/$1.log" | tr '\n' ' ' | cut -c1-300)"
done
cmp -s "$W/before.json" "$W/after.json" || stop "the two play other notes"
BAD=0
for part in "" -tiny; do
  cmp -s "$W/before$part.wav" "$W/after$part.wav" && say "THE SAME TO THE BIT: ${part:-the whole song}" || say "they differ: ${part:-the whole song}"
done
# The tree is at the version after: the plate's own tests, the one of the bursting plate among them
(cd "$W/tree" && CARGO_TARGET_DIR="$W/target-test" cargo test --no-fail-fast --no-default-features --features editor --lib -- plate) > "$W/tests.log" 2>&1
grep '^test result' "$W/tests.log" | sed 's/^/plate tests: /' | tee -a "$OUT"
grep -q '^test .*a_hard_blow_on_a_small_plate_does_not_feed_itself \.\.\. ok' "$W/tests.log" && ! grep -q 'FAILED$' "$W/tests.log" \
  || { say "THE TESTS DID NOT PASS"; grep -A6 'panicked at\|^error' "$W/tests.log" | head -40 | tee -a "$OUT"; BAD=1; }
for part in "" -tiny; do
  LABEL="the whole song"; [ -z "$part" ] || LABEL="the glass plate (track tiny) alone"
  "$W/py/bin/python" "$HERE/grain_blows.py" "$W/tree/$SONG" "$W/after.json" "$W/before$part.wav" "$W/after$part.wav" "$LABEL" ${part#-} >> "$OUT" 2> "$W/table.err" \
    || { tail -5 "$W/table.err" | tee -a "$OUT"; BAD=1; }
done
say "=== done, exit $BAD"
exit $BAD
