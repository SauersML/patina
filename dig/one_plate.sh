#!/usr/bin/env bash
# Does ONE plate struck hard fit into blocks of 64 samples, without and with the mallet's repair? On one core.
#   JOBS=8 bash dig/one_plate.sh WORKDIR     in a full clone; two release builds of one small example, then one busy core for a few minutes
# Leaves WORKDIR/one.txt. Exit code 0 if everything ran, whatever the numbers say.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../one-plate-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/one.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BEFORE=6829f952
AFTER=60123fb5252c73a665d9e4525bd464dd218dbb25
export CARGO_BUILD_JOBS=${JOBS:-8}
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
for b in "before $BEFORE" "after $AFTER"; do
  set -- $b
  [ -d "$W/$1" ] || git -C "$REPO" worktree add -q --detach --force "$W/$1" "$2" || { say "DID NOT RUN: no commit $2"; exit 1; }
  cp "$HERE/one_plate.rs" "$W/$1/examples/one_plate.rs"
  (cd "$W/$1" && CARGO_TARGET_DIR="$W/target-$1" cargo build --release --no-default-features --example one_plate) > "$W/build-$1.log" 2>&1
  [ -x "$W/target-$1/release/examples/one_plate" ] || { say "DID NOT RUN: $1 does not build"; grep -A12 '^error' "$W/build-$1.log" | head -40 | tee -a "$OUT"; exit 1; }
done
say "$(uname -srm), $(rustc -V), $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2), load $(cut -d' ' -f1-3 /proc/loadavg), $BEFORE against $AFTER"
python3 "$HERE/one_plate.py" "$W/target-before/release/examples/one_plate" "$W/target-after/release/examples/one_plate" 10 10 >> "$OUT" 2> "$W/one.err"
R=$?
tail -5 "$W/one.err" | tee -a "$OUT"
say "=== done, load $(cut -d' ' -f1-3 /proc/loadavg), exit $R"
exit $R
