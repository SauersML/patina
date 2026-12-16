#!/usr/bin/env bash
# What a listener would notice of the high-pass repair: all songs it changes, the two films closely, and five pairs.
#   JOBS=8 bash dig/highpass-ears.sh WORKDIR INPUT     in a full clone
#   INPUT: a folder with keep/ and result.txt from dig/highpass-songs.sh; it is only read
# Four release builds of one example (the dependencies once), about 115 renders on one thread each. Can be started again: what is done stays.
# Leaves WORKDIR/ears.txt and WORKDIR/pairs/ (ten files of 15 s and KEY.txt, about 45 MB). Exit code 0 only if everything was compared.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:?a work folder}; mkdir -p "$W"; W=$(cd "$W" && pwd)
IN=$(cd "${2:?the folder with keep/ and result.txt}" && pwd) || exit 1
J=${JOBS:-8}; OUT="$W/ears.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BASE=455a309a583ea037a583b916cc6e2486b92eced3
FIX=a486070a5c09f743e0b2efeec7eb6b2ecc9fd6af
[ -s "$IN/result.txt" ] && [ -d "$IN/keep" ] || { say "DID NOT RUN: no keep/ or result.txt in $IN"; exit 1; }
[ -e "$W/keep" ] || ln -s "$IN/keep" "$W/keep"
cp "$IN/result.txt" "$W/result.txt"
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
build() { # name | commit | edit, if any
  local exe="$W/target-$1/release/examples/bounce"
  [ -x "$exe" ] && return
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  git -C "$W/$1" checkout -q -- src
  if [ -n "${3:-}" ]; then python3 "$HERE/highpass_edit.py" "$W/$1" "$3" >> "$W/edits.txt" 2>&1 || { say "DID NOT RUN: edit $3"; cat "$W/edits.txt"; exit 1; }; fi
  local made="$W/target/release/examples/bounce"
  [ -e "$made" ] && mv "$made" "$made.last"
  (cd "$W/$1" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target" cargo build --release --no-default-features --example bounce) > "$W/build-$1.log" 2>&1
  [ -x "$made" ] || { say "DID NOT RUN: $1 does not build"; grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; exit 1; }
  mkdir -p "$(dirname "$exe")" && cp "$made" "$exe"
}
build fault "$BASE"
build fixed "$FIX"
build before "$FIX" before
build nudge "$FIX" nudge
say "$(uname -srm), $(rustc -V), $BASE against $FIX"
[ "$(for b in fault fixed before nudge; do cksum < "$W/target-$b/release/examples/bounce"; done | sort -u | wc -l)" -eq 4 ] || { say "DID NOT RUN: two of the four builds are the same file"; exit 1; }
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
(cd "$W/fixed" && "$W/py/bin/python" "$HERE/highpass_stand_ins.py" "$W/target-fixed/release/examples/bounce") | tee -a "$OUT"
"$W/py/bin/python" "$HERE/highpass_ears.py" "$J" "$W" >> "$OUT" 2> "$W/ears.err"
R=$?
tail -5 "$W/ears.err" | tee -a "$OUT"
say "=== done, exit $R"
exit $R
