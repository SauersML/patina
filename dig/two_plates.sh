#!/usr/bin/env bash
# Both plate repairs on the high notes: every library test, the plate's after the first one alone, and three broken copies.
#   JOBS=8 bash dig/two_plates.sh WORKDIR     in a full clone; one test build, four rebuilds of patina alone; no songs
# Leaves WORKDIR/two_plates.txt. Exit code 0 only if everything ran and came out as expected.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../two-plates-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/two_plates.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
SECOND=$(git -C "$REPO" rev-parse HEAD~1); FIRST=$(git -C "$REPO" rev-parse HEAD~2)
export CARGO_BUILD_JOBS=${JOBS:-8} CARGO_TARGET_DIR="$W/target" PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$SECOND" || { say "DID NOT RUN: no commit $SECOND"; exit 1; }
say "$(uname -srm), $(rustc -V), $FIRST then $SECOND"
MALLET=a_plate_holds_what_the_mallet_gave_it
BURST=a_hard_blow_on_a_small_plate_does_not_feed_itself

# name | commit | an edit of one line in src/plate/mod.rs, if any | cargo's choice | tests that must be there | the test that must fail, if any
check() {
  git -C "$W/tree" checkout -q --force --detach "$2" && git -C "$W/tree" checkout -q -- src || { say "DID NOT RUN: $1, no such tree"; BAD=1; return; }
  if [ -n "$3" ]; then
    sed -i "$3" "$W/tree/src/plate/mod.rs"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/plate/mod.rs"
  (cd "$W/tree" && cargo test --no-fail-fast --no-default-features --features editor --lib -- $4) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  for t in $5; do grep -q "^test .*$t \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without $t"; BAD=1; }; done
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs)
  if [ -z "$6" ]; then
    [ -z "$got" ] || { how="NOT AS EXPECTED, wanted: none"; BAD=1; }
  else
    case " $got " in *" $6 "*) ;; *) how="NOT AS EXPECTED, wanted: $6"; BAD=1;; esac
  fi
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -8 | cut -c1-400 | sed 's/^/    /' | tee -a "$OUT"
}
check both "$SECOND" "" "" "$MALLET $BURST" ""
check first "$FIRST" "" "plate::" "$BURST" ""
check late "$SECOND" 's/if n % 64 != 0 && !watched {/if n % 64 != 0 {/' "plate::" "$MALLET $BURST" "$MALLET"
# (without the mallet's repair, where the burst was found: that one takes energy out of the blow as well)
check fed "$FIRST" 's/if gift <= 0\.0 || q\.given + gift < LENT {/if gift <= 0.0 || q.given + gift < 1e9 * LENT {/' "plate::" "$BURST" "$BURST"
check low "$SECOND" 's/110\.0 \* ((key as f64 - 45\.0) \/ 12\.0)\.exp2()/110.0 * ((key - 45) as f64 \/ 12.0).exp2()/' "plate::" "$MALLET $BURST" "$MALLET"
git -C "$W/tree" checkout -q --force --detach "$SECOND"
say "=== done, exit $BAD"
exit $BAD
