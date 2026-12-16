#!/usr/bin/env bash
# Do films II and V stay the same to the bit on main with the high-pass repair, once a given patch is applied to films/?
#   JOBS=8 bash dig/films.sh WORKDIR PATCHFILE     in a full clone; PATCHFILE is only read
# Two release builds of one example and six renders on one thread each. Can be started again: what is done stays.
# Leaves WORKDIR/films.txt. Exit code 0 only if both films are the same with the patch AND both differ without it.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:?a work folder}; mkdir -p "$W"; W=$(cd "$W" && pwd)
PATCH=$(cd "$(dirname "${2:?the patch file}")" && pwd)/$(basename "$2")
J=${JOBS:-8}; OUT="$W/films.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
stop() { say "DID NOT RUN: $*"; exit 1; }
TODAY=13c2fa7c3d8a07cc42500be59f8dd976bc2dfc75
FIXED=dfe27ee3d8528fddb174c550a3297c4996a2064c
[ -s "$PATCH" ] || stop "no patch at $PATCH"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
build() { # name | commit
  local exe="$W/target-$1/release/examples/bounce" made="$W/target/release/examples/bounce"
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || stop "no commit $2"
  [ -x "$exe" ] && return
  [ -e "$made" ] && mv "$made" "$made.last"
  (cd "$W/$1" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target" cargo build --release --no-default-features --example bounce) > "$W/build-$1.log" 2>&1
  [ -x "$made" ] || { grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; stop "$1 does not build"; }
  mkdir -p "$(dirname "$exe")" && cp "$made" "$exe"
}
build today "$TODAY"
build fixed "$FIXED"
cmp -s "$W/target-today/release/examples/bounce" "$W/target-fixed/release/examples/bounce" && stop "the two builds are the same file"
[ -d "$W/kept" ] || git -C "$REPO" worktree add -q --detach --force "$W/kept" "$FIXED" || stop "no commit $FIXED"
git -C "$W/kept" checkout -q -- films
git -C "$W/kept" apply "$PATCH" || stop "the patch does not apply"
say "$(uname -srm), $(rustc -V), $TODAY against $FIXED, patch $(sha256sum < "$PATCH" | cut -c1-16)"
render() { # build | tree with the song | film; the patched ones are always rendered again, the patch may be a new one
  local wav="$W/$2-$3.wav"
  [ "$2" != kept ] && [ "$(cat "$wav.exit" 2> /dev/null)" = 0 ] && return
  (cd "$W/$2" && "$W/target-$1/release/examples/bounce" "films/$3/$3.song" "$wav" --no-normalize --threads 1) > "$W/$2-$3.log" 2>&1
  echo $? > "$wav.exit"
}
for f in thread bird; do render today today $f & render fixed fixed $f & render fixed kept $f & done; wait
R=0
for f in thread bird; do
  for t in today fixed kept; do [ "$(cat "$W/$t-$f.wav.exit")" = 0 ] && [ -s "$W/$t-$f.wav" ] || { tail -5 "$W/$t-$f.log" | tee -a "$OUT"; stop "$t $f did not render"; }; done
  say "$f: $(stat -c %s "$W/today-$f.wav") bytes"
  if cmp -s "$W/today-$f.wav" "$W/kept-$f.wav"; then say "  repair and patch: the same to the bit as main today"; else say "  repair and patch: NOT the same as main today"; R=1; fi
  if cmp -s "$W/today-$f.wav" "$W/fixed-$f.wav"; then say "  repair without the patch: the same too, so this comparison proves nothing"; R=1; else say "  repair without the patch: differs, as it should"; fi
done
say "=== done, exit $R"
exit $R
