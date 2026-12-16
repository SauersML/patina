#!/usr/bin/env bash
# Bodies that excite each other in a circle: every library test, five broken copies, and how loud such a circle gets at each excite_gain.
#   JOBS=4 bash dig/howl.sh WORKDIR     in a full clone; one test build, five rebuilds of patina alone, one release build, about 25 renders of 3 s
# Leaves WORKDIR/howl.txt. Exit code 0 only if everything ran and the tests came out as expected; the levels are only reported.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../howl-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
OUT="$W/howl.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
NEW=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
[ -d "$W/tree" ] || git -C "$REPO" worktree add -q --detach --force "$W/tree" "$NEW" || { say "DID NOT RUN: no commit $NEW"; exit 1; }
[ "$(git -C "$W/tree" rev-parse HEAD)" = "$NEW" ] || { say "DID NOT RUN: the tree is at another commit"; exit 1; }
say "$(uname -srm), $(rustc -V), $NEW"
# name | a change to src/song.rs, if any | cargo's choice of tests | the tests that must fail
check() {
  git -C "$W/tree" checkout -q -- src
  if [ -n "$2" ]; then
    sed -i "$2" "$W/tree/src/song.rs"
    [ "$(git -C "$W/tree" diff --numstat | cut -f1,2 | xargs)" = "1 1" ] || { say "DID NOT RUN: $1 has not one changed line"; BAD=1; return; }
  fi
  touch "$W/tree/src/lib.rs" "$W/tree/src/song.rs"
  (cd "$W/tree" && cargo test --no-default-features --features editor --lib -- $3) > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  for t in a_circle_of_bodies_is_told_so two_bodies_that_excite_each_other_stay_bounded; do
    grep -q "^test .*$t \.\.\. " "$W/$1.log" || { say "DID NOT RUN: $1 without $t"; BAD=1; }
  done
  local got how="as expected"
  got=$(sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs)
  [ "$got" = "$4" ] || { how="NOT AS EXPECTED, wanted: ${4:-none}"; BAD=1; }
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none} | $how"
  grep -A3 'panicked at' "$W/$1.log" | head -8 | cut -c1-300 | sed 's/^/    /' | tee -a "$OUT"
}
ONE="a_circle_of_bodies_is_told_so"
BOTH="a_circle_of_bodies_is_told_so two_bodies_that_excite_each_other_stay_bounded"
check new "" "" ""
check deaf 's/if circle\.iter()\.min() == Some(&i) {/if false \&\& circle.iter().min() == Some(\&i) {/' "bodies" "$BOTH"
check twice 's/if circle\.iter()\.min() == Some(&i) {/if circle.contains(\&i) {/' "bodies" "$BOTH"
check straight 's/Some((_, on)) => on\.iter()\.filter_map(body)\.collect(),/Some(_) => Vec::new(),/' "bodies" "$BOTH"
check jumpy 's/circle\.retain(|&j| rings(j)\.contains(&i));/circle.push(i);/' "bodies" "$ONE"
check vain 's/if on\.iter()\.any(|c| body(c) == Some(i)) => /if on.is_empty() => /' "bodies" "$ONE"
git -C "$W/tree" checkout -q -- src
touch "$W/tree/src/lib.rs"

say "=== how loud, by excite_gain on both: the body 'a' by itself, in the circle and without it (rms over the same 2 s note, no room)"
(cd "$W/tree" && cargo build --release --no-default-features --example bounce) > "$W/release.log" 2>&1
B="$W/target/release/examples/bounce"
[ -x "$B" ] || { say "DID NOT RUN: no release build"; grep -A12 '^error' "$W/release.log" | head -30 | tee -a "$OUT"; say "=== done, exit 1"; exit 1; }
level() { # song | its text
  printf "$2" > "$W/songs/$1.song"
  "$B" "$W/songs/$1.song" "$W/songs/$1.wav" --solo a --no-normalize --threads 1 > "$W/songs/$1.log" 2>&1
  sed -n 's/.*rms \(-*[0-9.]*\) dBFS.*/\1/p' "$W/songs/$1.log" | tail -1
}
H="bpm 120\nautomate reverb_wet\n0\ntail 0.2\ntrack kick kit=909\nBD\n"
for g in 1 0.3 0.1 0.03 0.01; do
  over=$(level "over-$g" "${H}track a modal=plate excite=two excite_gain=$g\nC3:4\ntrack b string excite=one excite_gain=$g\nC3:4\nbus one tracks=a,kick\nbus two tracks=b\n")
  alone=$(level "over-$g-alone" "${H}track a modal=plate excite=two excite_gain=$g\nC3:4\nbus two tracks=kick\n")
  straight=$(level "straight-$g" "${H}track a modal=plate modal_excite=0 excite=b excite_gain=$g\nC3:4\ntrack b string excite=a excite_gain=$g\nC3:4\n")
  struck=$(level "straight-$g-alone" "${H}track a modal=plate modal_excite=0\nC3:4\n")
  line=$(awk -v g="$g" -v o="$over" -v a="$alone" -v s="$straight" -v k="$struck" 'BEGIN { if (o == "" || a == "" || s == "" || k == "") exit 1; printf("excite_gain=%s: over buses %.1f dBFS, rung by the kick alone %.1f, so %+.1f dB | straight %.1f, struck alone %.1f, so %+.1f dB", g, o, a, o - a, s, k, s - k) }')
  if [ -n "$line" ]; then say "$line"; else say "DID NOT RUN: a level is missing at $g ('$over' '$alone' '$straight' '$struck')"; BAD=1; fi
done
say "what the song says: $(grep -h 'in a circle' "$W/songs/over-1.log" | head -1)"
grep -q 'in a circle' "$W/songs/over-1.log" || { say "DID NOT RUN: bounce prints no warning"; BAD=1; }
say "=== done, exit $BAD"
exit $BAD
