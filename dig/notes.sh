#!/usr/bin/env bash
# Every note of every gliding track, before and after the glide repair, from the engine. For golden-ears.
#   JOBS=8 bash dig/notes.sh WORKDIR     in a full clone; two release builds of the bounce example, every song once or twice, one thread each
# Leaves WORKDIR/notes.txt (one line a track) and WORKDIR/lists/ (one text file a song). No sound is kept.
# Exit code 0 only if everything ran and every repaired slide starts at the track's own last note.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../notes-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/notes.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
NEW=$(git -C "$REPO" rev-parse HEAD~1)
OLD=$(git -C "$REPO" rev-parse HEAD~2)
J=${JOBS:-8}
export CARGO_BUILD_JOBS=$J PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
say "$(uname -srm), $OLD against $NEW"
for t in old new; do
  c=$NEW; [ $t = old ] && c=$OLD
  [ -d "$W/$t" ] || git -C "$REPO" worktree add -q --detach --force "$W/$t" "$c" || { say "DID NOT RUN: no commit $c"; exit 1; }
  [ "$(git -C "$W/$t" rev-parse HEAD)" = "$c" ] || { say "DID NOT RUN: $t is at another commit"; exit 1; }
  git -C "$W/$t" checkout -q HEAD -- src && python3 "$HERE/notes_tell.py" "$W/$t" || { say "DID NOT RUN: $t can't be made to tell"; exit 1; }
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" cargo build --release --no-default-features --example bounce) > "$W/build-$t.log" 2>&1
  [ -x "$W/target-$t/release/examples/bounce" ] || { say "DID NOT RUN: $t does not build"; grep -A12 '^error' "$W/build-$t.log" | head -40 | tee -a "$OUT"; exit 1; }
done
python3 "$HERE/notes_list.py" "$J" "$W" >> "$OUT" 2> "$W/notes.err"
R=$?
tail -5 "$W/notes.err" | tee -a "$OUT"
du -sh "$W/lists"
say "=== done, exit $R"
exit $R
