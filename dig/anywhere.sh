#!/usr/bin/env bash
# Songs that play with nothing but the app: three commits on main. All tests, the state before each, two broken copies,
# the real app in an empty folder, every song's bits before and after.
#   JOBS=8 bash dig/anywhere.sh WORKDIR     in a full clone; two test builds, four rebuilds of patina alone, two release builds, every song twice
# Leaves WORKDIR/anywhere.txt (below 100 KB), nothing else is needed.
# Exit code 0 only if everything ran, the tests came out as expected and every song has the bits it had.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../anywhere-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/anywhere.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
bad() { say "$*"; BAD=1; }
at() { git -C "$REPO" rev-parse "HEAD~$1"; }
NEW=$(at 1); FILES=$(at 2); PATCHES=$(at 3); OLD=$(at 4)
J=${JOBS:-8}
export CARGO_BUILD_JOBS=$J PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
tree() { # name | commit
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  [ "$(git -C "$W/$1" rev-parse HEAD)" = "$2" ] || { say "DID NOT RUN: $1 is at another commit"; exit 1; }
}
tree new "$NEW"
tree old "$OLD"
say "$(uname -srm), $(rustc -V)"
say "main $OLD, patches $PATCHES, files $FILES, command line $NEW"

tests() { # log | cargo's choice
  (cd "$W/new" && CARGO_TARGET_DIR="$W/target-test" cargo test --no-fail-fast --features editor $2) > "$W/$1.log" 2>&1
  grep -q '^test result' "$W/$1.log" && return
  bad "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; return 1
}
failed() { sed -n 's/^test \([^ ]*\) .*FAILED$/\1/p' "$W/$1.log" | sed 's/.*:://' | sort -u | xargs; }
back() { # the new tree whole again
  git -C "$W/new" checkout -q "$NEW" -- . && git -C "$W/new" diff --quiet "$NEW" && touch "$W/new/src/lib.rs" "$W/new/src/main.rs" && return
  say "DID NOT RUN: can't restore the new tree"; exit 1
}

README=the_first_song_of_the_readme_plays_with_nothing_but_the_app
BESIDE=a_song_finds_the_files_next_to_it
ORDER=a_song_finds_its_own_patch_then_yours_then_the_one_built_in
back
if tests new ""; then
  grep '^test result\|^     Running' "$W/new.log" | sed 's/^/new: /' | tee -a "$OUT"
  for t in $README $BESIDE $ORDER every_patch_of_the_repo_is_built_in a_song_alone_plays_and_a_slip_is_said; do
    grep -q "^test .*$t \.\.\. ok" "$W/new.log" || bad "NOT AS EXPECTED: $t isn't green"
  done
  f=$(failed new); say "new, failing: ${f:-none}"; [ -z "$f" ] || { BAD=1; grep -A6 'panicked at' "$W/new.log" | head -60 | tee -a "$OUT"; }
  grep -A6 '^warning: ' "$W/new.log" | grep -B1 -A5 'src/\(song\|patch\|main\|midi_file\|synth/mod\).rs' | head -40 | tee -a "$OUT"
fi

# name | cargo's choice | tests that must fail, sorted | what they must say
expect() {
  tests "$1" "$2" || return
  local how="as expected"
  [ "$(failed "$1")" = "$3" ] && grep -q "$4" "$W/$1.log" || { how="NOT AS EXPECTED"; BAD=1; }
  say "$1: failing: $(failed "$1") | $how"
  grep -A2 'panicked at' "$W/$1.log" | cut -c1-260 | head -8 | sed 's/^/    /' | tee -a "$OUT"
}
# The sources as they were, with today's test
git -C "$W/new" checkout -q "$OLD" -- src && touch "$W/new/src/lib.rs"
expect main "--test from_anywhere" "$BESIDE $README" "No such file"
back
git -C "$W/new" checkout -q "$PATCHES" -- src && touch "$W/new/src/lib.rs"
expect patches-alone "--test from_anywhere" "$BESIDE" "tone.wav\|left: 1000"
back
git -C "$W/new" checkout -q "$FILES" -- src && touch "$W/new/src/lib.rs" "$W/new/src/main.rs"
if tests files-alone "--bin patina --test from_anywhere"; then
  f=$(failed files-alone); say "files-alone, failing: ${f:-none}"; [ -z "$f" ] || BAD=1
fi
back
# Broken copies
python3 "$HERE/anywhere_break.py" yours-first "$W/new" && touch "$W/new/src/lib.rs" && expect yours-first "--lib -- $ORDER" "$ORDER" "cutoff" || bad "DID NOT RUN: yours-first"
back
python3 "$HERE/anywhere_break.py" comment "$W/new" && touch "$W/new/src/lib.rs" && expect comment "--test from_anywhere" "$BESIDE" "no closing quote" || bad "DID NOT RUN: comment"
back

# The real app, alone in a folder with the README's first song
for t in old new; do
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" cargo build --release --bin patina) > "$W/build-$t.log" 2>&1
  [ -x "$W/target-$t/release/patina" ] || { bad "DID NOT RUN: $t does not build"; grep -A12 '^error' "$W/build-$t.log" | head -40 | tee -a "$OUT"; exit 1; }
  mkdir -p "$W/alone-$t" && cp "$W/target-$t/release/patina" "$W/alone-$t/"
  awk '/^```song$/ {on = 1; next} /^```/ {if (on) exit} on' "$W/new/README.md" > "$W/alone-$t/first.song"
done
grep -q 'patch=' "$W/alone-new/first.song" || bad "DID NOT RUN: no song in the README"
app() { # tree | words...
  local t=$1; shift
  say "--- $t: patina $*"
  (cd "$W/alone-$t" && timeout 300 ./patina "$@") > "$W/app.log" 2>&1
  local r=$?; grep -v '^$' "$W/app.log" | cut -c1-240 | head -4 | sed 's/^/    /' | tee -a "$OUT"; say "    exit $r"; return $r
}
app old --play first.song --render old.wav && bad "NOT AS EXPECTED: main plays it"
app new first.song --render new.wav || bad "NOT AS EXPECTED: it doesn't play"
app new -psn_0_12345 first.song --render psn.wav || bad "NOT AS EXPECTED: the number from the Finder stops it"
app new first.song --rendr x.wav && bad "NOT AS EXPECTED: a slip passes"
app new --play first.song --loud && bad "NOT AS EXPECTED: an unknown option passes"
app new nothing.song && bad "NOT AS EXPECTED: a song that isn't there passes"
printf 'track a patch=sunbas\nC2\n' > "$W/alone-new/slip.song"
app new slip.song --render x.wav && bad "NOT AS EXPECTED: a patch that isn't there passes"
(cd "$W/old" && "$W/target-old/release/patina" --play "$W/alone-old/first.song" --render "$W/in-repo.wav") > "$W/in-repo.log" 2>&1
if [ -s "$W/in-repo.wav" ] && cmp "$W/in-repo.wav" "$W/alone-new/new.wav"; then
  say "the README's song: alone in a folder the same bytes as main in the repo ($(stat -c %s "$W/in-repo.wav") bytes)"
else bad "NOT AS EXPECTED: the README's song differs, or main didn't render it"; fi

# Every song of the repo, before and after
for t in old new; do
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" HASH_OUT="$W/hash-$t.txt" HASH_THREADS=$J cargo test --release --test hash_songs -- --ignored) > "$W/hash-$t.log" 2>&1
  [ -s "$W/hash-$t.txt" ] || bad "DID NOT RUN: the songs of $t"
done
say "songs: $(grep -vc ' ERR ' "$W/hash-old.txt") play on main, $(grep -vc ' ERR ' "$W/hash-new.txt") now; $(grep -c ' ERR ' "$W/hash-new.txt") can't be loaded"
if cmp -s "$W/hash-old.txt" "$W/hash-new.txt"; then say "every line is the same"; else
  bad "NOT AS EXPECTED: songs differ"; diff "$W/hash-old.txt" "$W/hash-new.txt" | cut -c1-200 | head -40 | tee -a "$OUT"; fi
say "=== done, exit $BAD"
exit $BAD
