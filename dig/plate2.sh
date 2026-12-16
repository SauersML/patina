#!/usr/bin/env bash
# The plate on the new base: the edge and two rare cases, the bend, and a look at the note let go.
#   JOBS=4 bash dig/plate2.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../plate2-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
# One target directory: cargo takes one package in two worktrees for the same, so every use makes the sources newer
export CARGO_TARGET_DIR="$W/target"
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; find "$W/$1" -name '*.rs' -exec touch {} +; }
# name | commit | tests | those that must fail
check() {
  tree "$1" "$2"
  (cd "$W/$1" && cargo test --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1.log" 2>&1
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort | xargs); want=$(echo "$4" | xargs -n1 | sort | xargs)
  say "$1 ($2): $(grep '^test result' "$W/$1.log" | cut -d. -f2 | xargs || true) | failing: ${got:-none} | $([ "$got" = "$want" ] && grep -q '^test result' "$W/$1.log" && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep -A9 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"
  grep '^LOOK .' "$W/$1.log" | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$1.log" | grep -v '^--\|RUST_BACKTRACE\|LOOK' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
check rare-old "$RARE_OLD" "plate::" "a_new_pitch_leaves_the_blow_beside_it_alone a_new_pitch_replaces_a_broken_plate"
check rare "$RARE" "plate::" ""
check bend "$BEND" "plate::" ""
check look-bend "$LOOK_BEND" "how_the_next_note_sounds" "how_the_next_note_sounds"
check look-letgo "$LOOK_LETGO" "how_the_next_note_sounds" "how_the_next_note_sounds"
for side in "base $BASE" "rare $RARE" "bend $BEND"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; exit 1; }
  for song in songs/singing-plate.song films/grain/grain.song; do
    n=$(basename "$song" .song)
    (cd "$W/$1" && "$W/bounce-$1" "$song" "$W/$n-$1.wav" --no-normalize --threads "${JOBS:-8}") > "$W/$n-$1.log" 2>&1 || say "$n, $1: did not render: $(tail -1 "$W/$n-$1.log")"
    [ "$1" = base ] || say "$n, base to $1: $(cmp "$W/$n-base.wav" "$W/$n-$1.wav" > /dev/null 2>&1 && echo "the same to the bit ($(wc -c < "$W/$n-$1.wav" | xargs) bytes)" || echo DIFFERENT)"
  done
done
for l in "$W"/*-build.log "$W"/rare*.log "$W"/bend.log "$W"/look*.log; do say "$(basename "$l"): patina built $(grep -c 'Compiling patina' "$l") time(s)"; done
say "for bug-badger: result.txt"
say "=== done"
