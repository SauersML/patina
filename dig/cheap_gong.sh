#!/usr/bin/env bash
# The one attempt at a cheaper mallet repair: does ONE struck plate fit into blocks of 64 samples again?
#   JOBS=8 bash dig/cheap_gong.sh WORKDIR     in a full clone
# Six release builds, some 25 minutes on one core for the timing, then the tests and two songs.
# Leaves WORKDIR/cheap.txt (the timing stands in it first). Exit code 0 only if everything ran and the tests and the last commit's bits came
# out as expected; the times decide nothing here. The bar for them: no late block where there was none before, the slowest block at most 5 %
# slower, and with the blow itself counted no block that was late before may be later.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../cheap-gong-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/cheap.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
READY=$(git -C "$REPO" rev-parse HEAD~1); ROWS=$(git -C "$REPO" rev-parse HEAD~2); SPARSE=$(git -C "$REPO" rev-parse HEAD~3)
EVERY=$(git -C "$REPO" rev-parse HEAD~4); TODAY=$(git -C "$REPO" rev-parse HEAD~6); ALONE=$(git -C "$REPO" rev-parse HEAD^2)
export CARGO_BUILD_JOBS=${JOBS:-8} CARGO_TARGET_DIR="$W/target" PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$READY" || { say "DID NOT RUN: no commit $READY"; exit 1; }
say "$(uname -srm), $(rustc -V), $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2)"
say "today $TODAY (neither of the plate's repairs) | alone $ALONE (only the last two steps, on today's) | every $EVERY (looks on every sample) | sparse $SPARSE (looks when it may stretch) | rows $ROWS (and five rows side by side) | ready $READY (and the default places before the first note)"

go() { git -C "$W/tree" checkout -q --force --detach "$1" && git -C "$W/tree" checkout -q -- src; }
for b in "today $TODAY" "alone $ALONE" "every $EVERY" "sparse $SPARSE" "rows $ROWS" "ready $READY"; do
  set -- $b
  go "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  cp "$HERE/cheap_gong.rs" "$W/tree/examples/cheap_gong.rs"
  touch "$W/tree/src/lib.rs"
  (cd "$W/tree" && cargo build --release --no-default-features --example cheap_gong --example bounce) > "$W/build-$1.log" 2>&1 \
    && cp "$W/target/release/examples/cheap_gong" "$W/gong-$1" && cp "$W/target/release/examples/bounce" "$W/bounce-$1" \
    || { say "DID NOT RUN: $1 does not build"; grep -A12 '^error' "$W/build-$1.log" | head -60 | tee -a "$OUT"; exit 1; }
done

say "=== time, load $(cut -d' ' -f1-3 /proc/loadavg)"
python3 "$HERE/cheap_gong.py" time 6 6 today="$W/gong-today" alone="$W/gong-alone" every="$W/gong-every" sparse="$W/gong-sparse" rows="$W/gong-rows" ready="$W/gong-ready" >> "$OUT" 2> "$W/time.err" || BAD=1
tail -5 "$W/time.err" | tee -a "$OUT"
say "=== load $(cut -d' ' -f1-3 /proc/loadavg)"

for b in today alone every sparse ready; do
  "$W/gong-$b" sound "$W/$b.f32" > "$W/sound-$b.log" 2>&1 || { say "DID NOT RUN: the sound of $b: $(tail -2 "$W/sound-$b.log" | xargs)"; BAD=1; }
done
# compare NAME A B, and `same` if anything else is a fault
compare() {
  say "=== $1"
  python3 "$HERE/cheap_gong.py" sound "$2" "$3" >> "$OUT" 2> "$W/compare.err"
  local r=$?
  tail -3 "$W/compare.err" | tee -a "$OUT"
  case "$r $4" in "0 "*|"3 any") ;; *) say "NOT AS EXPECTED: exit $r"; BAD=1;; esac
}
compare "156 blows, today against the shape commits alone: must be the same" "$W/today.f32" "$W/alone.f32" same
compare "156 blows, looking on every sample against looking when it may stretch" "$W/every.f32" "$W/sparse.f32" any
compare "156 blows, without and with the last two commits: must be the same" "$W/sparse.f32" "$W/ready.f32" same

MALLET=a_plate_holds_what_the_mallet_gave_it
BURST=a_hard_blow_on_a_small_plate_does_not_feed_itself
SHAPE=a_mode_is_the_same_without_its_zeros
FIRST=a_first_note_finds_its_shapes_ready
# name | commit | file and an edit of one line in it, if any | cargo's choice | tests that must be there | the test that must fail, if any
check() {
  go "$2" || { say "DID NOT RUN: $1, no such tree"; BAD=1; return; }
  if [ -n "$4" ]; then
    sed -i "$4" "$W/tree/src/plate/$3"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/plate/mod.rs" "$W/tree/src/plate/ritz.rs"
  (cd "$W/tree" && cargo test --no-fail-fast --no-default-features --features editor --lib -- $5) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  for t in $6; do grep -q "^test .*$t \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without $t"; BAD=1; }; done
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs)
  if [ -z "$7" ]; then
    [ -z "$got" ] || { how="NOT AS EXPECTED, wanted: none"; BAD=1; }
  else
    case " $got " in *" $7 "*) ;; *) how="NOT AS EXPECTED, wanted: $7"; BAD=1;; esac
  fi
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -8 | cut -c1-400 | sed 's/^/    /' | tee -a "$OUT"
}
say "=== tests"
check all "$READY" "" "" "" "$MALLET $BURST $SHAPE $FIRST" ""
check sparse "$SPARSE" "" "" "plate::" "$MALLET $BURST $SHAPE" ""
# (the two about the shapes alone, without either of the plate's repairs)
check alone "$ALONE" "" "" "plate::" "$SHAPE $FIRST" ""
check late "$READY" mod.rs 's/if n % 64 != 0 \&\& bending < q\.look {/if n % 64 != 0 {/' "plate::" "$MALLET" "$MALLET"
check lax "$READY" mod.rs 's/q\.look = bending \* (enough \/ v)\.sqrt();/q.look = bending * (enough \/ v).powi(2);/' "plate::" "$MALLET" "$MALLET"
check torn "$READY" ritz.rs 's/\*row = s\.iter()\.sum::<f64>() + rest;/*row = s.iter().sum::<f64>() + 0.0 * rest;/' "plate::" "$SHAPE" "$SHAPE"
check cold "$READY" mod.rs 's/for (x, y) in \[l, r, (new\.p\.x, new\.p\.y)\] {/for (x, y) in [l, r] {/' "plate::" "$FIRST" "$FIRST"

go "$READY"
for song in songs/singing-plate.song films/grain/grain.song; do
  n=$(basename "$song" .song)
  for b in today alone every ready; do
    (cd "$W/tree" && "$W/bounce-$b" "$song" "$W/$n-$b.wav" --no-normalize --threads "${JOBS:-8}") > "$W/$n-$b.log" 2>&1 \
      || { say "DID NOT RUN: $n with $b: $(tail -2 "$W/$n-$b.log" | xargs)"; BAD=1; }
  done
  compare "$n, the whole song, today against the shape commits alone: must be the same" "$W/$n-today.wav" "$W/$n-alone.wav" same
  compare "$n, the whole song, looking on every sample against all three new commits" "$W/$n-every.wav" "$W/$n-ready.wav" any
done
say "=== done, load $(cut -d' ' -f1-3 /proc/loadavg), exit $BAD"
exit $BAD
