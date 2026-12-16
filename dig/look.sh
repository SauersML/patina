#!/usr/bin/env bash
# How the next note sounds after a note let go: two looks, two debug test builds, nothing else.
#   JOBS=4 bash dig/look.sh WORKDIR     in a full clone of this branch; writes WORKDIR/result.txt
# Both tests end by failing on purpose, that is how they print their LOOK lines.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../look-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-4}
export CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
T=how_the_next_note_sounds
look() {
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: $1, no commit $2"; return; }
  # One target directory for two worktrees: newer sources make cargo build again
  find "$W/$1" -name '*.rs' -exec touch {} +
  (cd "$W/$1" && cargo test --no-default-features --lib -- $T --test-threads "$J") > "$W/$1.log" 2>&1
  if grep -q "^test .*$T \.\.\. " "$W/$1.log"; then
    say "$1 ($2): $(grep -c '^LOOK .' "$W/$1.log") LOOK lines, patina built $(grep -c 'Compiling patina' "$W/$1.log") time(s)"
  else
    say "DID NOT RUN: $1 ($2)"
    grep -A9 '^error' "$W/$1.log" | head -40 | tee -a "$OUT"
  fi
  grep '^LOOK .' "$W/$1.log" | tee -a "$OUT"
}
look look-bend "$LOOK_BEND"
look look-letgo "$LOOK_LETGO"
say "for bug-badger: result.txt"
say "=== done"
