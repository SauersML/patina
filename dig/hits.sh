#!/usr/bin/env bash
# Single hits on a plate, today and with the mallet's repair: a pair for a listener, and which knob makes the default A4 loud again.
#   JOBS=8 bash dig/hits.sh WORKDIR     in a full clone; two release builds of one example, about 200 renders of four seconds
# Leaves WORKDIR/hits.txt and WORKDIR/pairs/ (two files of 15 s and KEY.txt). Exit code 0 only if everything ran.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../hits-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
J=${JOBS:-8}; OUT="$W/hits.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BEFORE=6829f952
AFTER=99c2648e5cc0459bdbcd5121a33b01e54eebc3de
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
for b in "before $BEFORE" "after $AFTER"; do
  set -- $b
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  (cd "$W/$1" && CARGO_BUILD_JOBS=$J CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example bounce) > "$W/build-$1.log" 2>&1
  [ -x "$W/target-$1/release/examples/bounce" ] || { say "DID NOT RUN: $1 does not build"; grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; exit 1; }
done
say "$(uname -srm), $(rustc -V), $BEFORE against $AFTER"
[ -x "$W/py/bin/python" ] || { uv venv -q --python 3.12 "$W/py" && uv pip install -q --python "$W/py/bin/python" numpy; } || { say "DID NOT RUN: no numpy"; exit 1; }
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1
"$W/py/bin/python" "$HERE/hits.py" "$J" "$W" "$W/target-before/release/examples/bounce" "$W/target-after/release/examples/bounce" >> "$OUT" 2> "$W/hits.err"
R=$?
tail -5 "$W/hits.err" | tee -a "$OUT"
say "=== done, exit $R"
exit $R
