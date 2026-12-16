#!/usr/bin/env bash
# What listens to a bus, and the duck that follows a level: the new tests on the old engine and on the new one,
# every test on the new one, and the songs with a duck_from= before and after, to the bit.
#   JOBS=4 bash dig/singer.sh WORKDIR     in a clone of this branch; writes WORKDIR/result.txt
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../singer-work}; mkdir -p "$W/songs"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4}
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
source "$HERE/commits.sh"
tree() { [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2"; }
tests() { # name, filter
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo test --no-default-features --lib -- $2 --test-threads "${JOBS:-4}") > "$W/$1-tests.log" 2>&1
  say "$1: $(grep '^test result' "$W/$1-tests.log" || echo 'DID NOT RUN')"
  grep '^test .*FAILED$' "$W/$1-tests.log" | tee -a "$OUT"
  grep -A12 '^error' "$W/$1-tests.log" | head -80 | tee -a "$OUT"
  grep -A2 'panicked at' "$W/$1-tests.log" | grep -v '^--\|RUST_BACKTRACE' | sed 's/^/    /' | head -40 | tee -a "$OUT"
}

# the new one first: it says whether anything compiles at all
tree new "$NEW"
tests new ""
say "    (every test: none may fail)"
grep '^warning: unused\|^warning: .*never' "$W/new-tests.log" | sort | uniq -c | tee -a "$OUT"

# each new test on the engine from before its commit
tree solo-old "$SOLO"
git -C "$W/solo-old" checkout -q "$BASE" -- src/voice_manager.rs
tests solo-old a_solo_hears_the_whole_bus_that_ducks_it
say "    (must fail: the stem and the solo do not dip)"
tree body-old "$BODY"
git -C "$W/body-old" checkout -q "$SOLO" -- src/voice_manager.rs
tests body-old a_bus_excites_a_body_that_is_not_on_it
say "    (must fail: the body is silent)"

tree step-old "$NEW"
sed -i 's|quickest: 1.0 / (0.005 [*] sample_rate)|quickest: 1.0|' "$W/step-old/src/inserts.rs"
say "    (lines changed back for the next test: $(git -C "$W/step-old" diff --numstat | cut -f1), must be 1)"
tests step-old a_level_key_sets_in_without_a_step
say "    (must fail: a step of 0.88)"

for side in "base $BASE" "new $NEW"; do
  set -- $side
  tree "$1" "$2"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/$1-build.log" 2>&1 \
    && cp "$W/target-$1/release/examples/bounce" "$W/bounce-$1" || { say "$1 did not build"; tail -20 "$W/$1-build.log" | tee -a "$OUT"; }
done
play() { (cd "$W/new" && "$W/bounce-$1" "$2" "$3" --no-normalize --threads "${JOBS:-4}") > "$3.log" 2>&1; }

say "=== songs with duck_from=, before and after"
for song in $(cd "$W/new" && git grep -l 'duck_from=' -- '*.song'); do
  n=$(basename "$song" .song)
  if play base "$song" "$W/songs/$n-before.wav" && play new "$song" "$W/songs/$n-after.wav"; then
    cmp -s "$W/songs/$n-before.wav" "$W/songs/$n-after.wav" && say "$n: the same to the bit" || say "$n: DIFFERENT"
  else
    say "$n: did not render: $(tail -1 "$W/songs/$n-before.wav.log" | cut -c1-160)"
  fi
done

say "=== how loud a loop of two bodies gets, against one body rung by the same kick"
printf 'bpm 120\nautomate reverb_wet\n0\ntrack kick kit=909\nBD R:15\ntrack a modal=plate excite=two\nC3:4 R:12\ntrack b string excite=one\nC3:4 R:12\nbus one tracks=a,kick\nbus two tracks=b\n' > "$W/loop.song"
printf 'bpm 120\nautomate reverb_wet\n0\ntrack kick kit=909\nBD R:15\ntrack b string excite=kick\nC3:4 R:12\n' > "$W/one.song"
for n in loop one; do
  "$W/bounce-new" "$W/$n.song" "$W/songs/$n.wav" --no-normalize --threads 1 > "$W/$n.log" 2>&1 || say "$n did not render"
  say "$n: $(grep -h 'LUFS\|dBFS\|arning' "$W/$n.log" | tr '\n' ' ' | cut -c1-300)"
done

clock() { # three runs of time-NAME.song on one thread
  for i in 1 2 3; do
    s=$(date +%s.%N)
    "$W/bounce-new" "$W/time-$1.song" "$W/songs/time.wav" --no-normalize --threads 1 > "$W/time-$1.log" 2>&1 || say "$1: $(tail -1 "$W/time-$1.log")"
    e=$(date +%s.%N)
    say "$1: $(echo "$e - $s" | bc) s"
  done
}
say "=== processor time: eight held chords, no key / a level / a level with a band"
for kind in none level band; do
  case $kind in
    none) key="" ;;
    level) key="duck=0.5 duck_from=vox.level" ;;
    band) key="duck=0.5 duck_from=vox.level:800..5000" ;;
  esac
  { echo "bpm 60"; echo "track vox gain=0"; echo "C4:60"
    for i in 1 2 3 4 5 6 7 8; do echo "track pad$i $key"; echo "[C3 E3 G3]:60"; done; } > "$W/time-$kind.song"
  clock "$kind"
done

say "=== processor time: a guitar that plays two bars and rests for four minutes"
for kind in plain key band eq; do
  case $kind in
    plain) key="" ;;
    key) key="duck=0.5 duck_from=kick.BD" ;;
    band) key="duck=0.5 duck_from=kick.BD:..200" ;;
    eq) key="eq_low=1" ;;
  esac
  printf 'bpm 60\ntrack kick kit=909 gain=0\nBD R:239\ntrack gtr guitar=steel vel=0.7 %s\nC:2=d.du G:2=d.du R:236\n' "$key" > "$W/time-$kind.song"
  clock "$kind"
done
# something else, small: a program change tells the panel its patch (goes with #71)
tree field "$FIELD"
(cd "$W/field" && CARGO_TARGET_DIR="$W/target-field" cargo test --features editor --lib -- midi_handler --test-threads "${JOBS:-4}") > "$W/field-tests.log" 2>&1
say "=== field ($FIELD), midi_handler: $(grep '^test result' "$W/field-tests.log" || echo 'DID NOT RUN')"
grep '^test .*FAILED$' "$W/field-tests.log" | tee -a "$OUT"
grep -A12 '^error' "$W/field-tests.log" | head -40 | tee -a "$OUT"

say "for bug-badger: result.txt (the songs can stay behind)"
say "=== done"
