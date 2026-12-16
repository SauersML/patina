#!/usr/bin/env bash
# What a listener would notice of the high-pass repair: all songs it changes, the two films closely, and five pairs.
#   JOBS=8 bash dig/highpass-ears.sh OLDWORK     OLDWORK: the work folder of dig/highpass-songs.sh, with its builds, renders and result.txt
# One release build of one example, about 110 renders on one thread each. Can be started again: what is done stays.
# Leaves OLDWORK/ears.txt and OLDWORK/pairs/ (ten files of 15 s and KEY.txt, about 45 MB). Exit code 0 only if everything was compared.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=$(cd "${1:?the work folder of highpass-songs.sh}" && pwd) || exit 1
J=${JOBS:-8}; OUT="$W/ears.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
FIX=a486070a5c09f743e0b2efeec7eb6b2ecc9fd6af
for b in fault fixed before; do
  [ -x "$W/target-$b/release/examples/bounce" ] || { say "DID NOT RUN: the build $b is gone from $W"; exit 1; }
done
[ -s "$W/result.txt" ] && [ -d "$W/keep" ] || { say "DID NOT RUN: the renders or result.txt are gone from $W"; exit 1; }
if [ ! -x "$W/target-nudge/release/examples/bounce" ]; then
  sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
  [ -d "$W/nudge" ] || git -C "$REPO" worktree add -q --detach --force "$W/nudge" "$FIX" || { say "DID NOT RUN: no commit $FIX"; exit 1; }
  git -C "$W/nudge" checkout -q -- src
  python3 "$HERE/highpass_edit.py" "$W/nudge" nudge || { say "DID NOT RUN: edit nudge"; exit 1; }
  (cd "$W/nudge" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target-nudge" cargo build --release --no-default-features --example bounce) > "$W/build-nudge.log" 2>&1
  [ -x "$W/target-nudge/release/examples/bounce" ] || { say "DID NOT RUN: nudge does not build"; grep -A12 '^error' "$W/build-nudge.log" | head -40 | tee -a "$OUT"; exit 1; }
fi
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/highpass_ears.py" "$J" "$W" >> "$OUT" 2> "$W/ears.err"
R=$?
tail -5 "$W/ears.err" | tee -a "$OUT"
say "=== done, exit $R"
exit $R
