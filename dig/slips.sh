#!/usr/bin/env bash
# "slip of the paw": do the four new tests fail on the old code and pass on the new?
#   JOBS=4 bash dig/slips.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../slips-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_TARGET_DIR="$W/target" CARGO_BUILD_JOBS=${JOBS:-8}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
# Cargo takes the same package in two worktrees for one, and builds again only
# when a source is newer than its last build: so every use makes them newer
tree() {
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"
  find "$W/$1" -name '*.rs' -exec touch {} +
}

# label | commit | test filters | tests that must fail (others may, when the old code cannot pass them; none may when none is named)
check() {
  tree "$1" "$2"
  (cd "$W/$1" && cargo test ${5:-} --no-default-features --lib -- $3 --test-threads "${JOBS:-8}") > "$W/$1.log" 2>&1
  local got want
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort | xargs)
  want=$(echo "$4" | xargs -n1 | sort | xargs)
  if ! grep -q '^test result' "$W/$1.log"; then
    say "$1 ($2): DID NOT RUN"; grep -A9 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; return
  fi
  say "$1 ($2): $(grep '^test result' "$W/$1.log" | cut -d. -f2 | xargs) | failing: ${got:-none} | $([ -z "$(comm -23 <(echo "$want" | xargs -n1) <(echo "$got" | xargs -n1))" ] && { [ -n "$want" ] || [ -z "$got" ]; } && echo 'as expected' || echo "NOT AS EXPECTED, wanted: ${want:-none}")"
  grep -A2 'panicked at' "$W/$1.log" | grep -v '^--' | grep -v 'RUST_BACKTRACE' | sed 's/^/    /' | head -24 | tee -a "$OUT"
}
source "$HERE/commits.sh"
T="typos_do_not_vanish a_strip_knob_without_a_track a_base_stays_out phase_lane sections_name_the_arithmetic"
check old "$OLD" "$T" "typos_do_not_vanish a_strip_knob_without_a_track_says_it_turns_nothing a_base_stays_out_of_the_other_sections phase_lane_leaves_no_note_ringing"
check new "$NEW" "song::" ""
for l in "$W"/*.log; do say "$(basename "$l"): patina built $(grep -c 'Compiling patina' "$l") time(s)"; done
say "for bug-badger: result.txt"
say "=== done"
