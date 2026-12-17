#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../house-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/house.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-4} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
T="$W/tree"
if [ -d "$T" ]; then git -C "$T" checkout -q --detach "$C"; else git -C "$REPO" worktree add -q --detach --force "$T" "$C"; fi
[ "$(git -C "$T" rev-parse HEAD)" = "$C" ] || { say "DID NOT RUN: no commit $C"; exit 1; }
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
BIG=${HOUSE_TMP:-${TMPDIR:-/tmp}}; mkdir -p "$BIG"
HOME=$(mktemp -d /tmp/h.XXXXXX); TMPDIR=$(mktemp -d "$BIG/h.XXXXXX"); export HOME TMPDIR
MADE=("$HOME" "$TMPDIR")
cat > "$W/tidy.py" <<'EOT'
import os, shutil, sys, time
for path in sys.argv[1:]:
    if not os.path.basename(path).startswith("h.") or len(os.path.basename(path)) != 8:
        sys.exit("not mine: " + path)
    for n in range(20):
        shutil.rmtree(path, ignore_errors=True)
        if not os.path.exists(path):
            break
        time.sleep(0.5)
    print("tidied" if not os.path.exists(path) else "LEFT BEHIND", path)
EOT
trap 'python3 -I "$W/tidy.py" "${MADE[@]}" | tee -a "$OUT"' EXIT
say "disks: $(stat -f -c %T "$TMPDIR") ($TMPDIR), $(stat -f -c %T "$W") ($W)"
say "$(uname -srm), $(rustc -V), $C"

step() {
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo $2) > "$W/$1.log" 2>&1
  local r=$?
  if [ $r = 0 ]; then say "$1: ok"; else say "$1: exit $r"; BAD=1; fi
  grep -A14 '^error' "$W/$1.log" | head -200 | tee -a "$OUT"
  grep -A9 '^warning: ' "$W/$1.log" | grep -B1 -A8 'src/live\|tests/house' | head -60 | tee -a "$OUT"
  grep '^test .*\(ok\|FAILED\)$\|^test result\|NOT TESTED' "$W/$1.log" | tee -a "$OUT"
  grep -A9 'panicked at' "$W/$1.log" | cut -c1-600 | head -90 | tee -a "$OUT"
  return $r
}
LEAN="--no-default-features --features editor"
step lean "check --keep-going --lib --tests $LEAN" || { say "=== done, exit 1"; exit 1; }
step house "test --no-fail-fast $LEAN --test house --test live_door --test live_songs"
step join "test $LEAN --lib live:: -- --nocapture"
grep -q '^test result: .* [1-9][0-9]* passed' "$W/join.log" || { say "join: no test ran"; BAD=1; }
if [ $BAD = 0 ]; then
  for n in 1 2 3 4 5 6 7 8; do
    (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 600 cargo test -q $LEAN --test house) > "$W/again-$n.log" 2>&1 || { say "round $n: red"; BAD=1; grep -A9 'panicked at' "$W/again-$n.log" | cut -c1-600 | head -40 | tee -a "$OUT"; }
  done
  say "eight more rounds: done"
fi
if [ $BAD = 0 ]; then
  A=a69888823c0ace40d116e66b1f28b24d7210eb21
  git -C "$T" checkout -q --detach "$A" && git -C "$T" checkout -q "$C" -- tests/house.rs
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 900 cargo test $LEAN --test house what_could_not_be_written) > "$W/counter.log" 2>&1
  if grep -q '^test result: FAILED. 0 passed; 1 failed' "$W/counter.log"; then say "counter: red without the repair, as it should be"; else say "counter: PROVES NOTHING"; BAD=1; fi
  grep -A9 'panicked at\|^error' "$W/counter.log" | cut -c1-600 | head -30 | tee -a "$OUT"
  git -C "$T" checkout -q -f --detach "$C"
fi
[ "$(git -C "$T" rev-parse HEAD)" = "$C" ] || { say "the tree is another one"; exit 1; }
step app "check --all-targets"
say "=== done, exit $BAD"
exit $BAD
