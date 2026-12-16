#!/usr/bin/env bash
# The high-pass of a card that changes tracks: every song with the fault, with the repair, and as it was before 12 December.
#   JOBS=8 bash dig/highpass-songs.sh WORKDIR     in a full clone; three release builds of one example, then every song three times
# Leaves WORKDIR/result.txt and WORKDIR/keep/ (both renders of each song that differs audibly; a few GB).
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../highpass-songs-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-8}; OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BASE=455a309a583ea037a583b916cc6e2486b92eced3
FIX=a486070a5c09f743e0b2efeec7eb6b2ecc9fd6af
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
build() { # name | commit | edit, if any
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  git -C "$W/$1" checkout -q -- src
  if [ -n "${3:-}" ]; then python3 "$HERE/highpass_edit.py" "$W/$1" "$3" >> "$W/edits.txt" 2>&1 || { say "DID NOT RUN: edit $3"; cat "$W/edits.txt"; exit 1; }; fi
  (cd "$W/$1" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/build-$1.log" 2>&1
  [ -x "$W/target-$1/release/examples/bounce" ] || { say "DID NOT RUN: $1 does not build"; grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; exit 1; }
}
build fault $BASE log
build fixed $FIX
build before $FIX before
say "$(uname -srm), $(rustc -V), $BASE against $FIX"
cd "$W/fixed" || exit 1
python3 "$HERE/highpass_songs.py" "$J" "$W/keep" "$W"/target-{fault,fixed,before}/release/examples/bounce >> "$OUT" 2> "$W/songs.err"
R=$?
tail -5 "$W/songs.err"
say "exit $R"
du -sh "$W/keep"
exit $R
