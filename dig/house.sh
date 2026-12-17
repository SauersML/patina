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
  grep -A60 'panicked at' "$W/$1.log" | cut -c1-900 | head -260 | tee -a "$OUT"
  return $r
}
step app "check --keep-going --all-targets" || { say "=== done, exit 1"; exit 1; }
step songs "test --no-fail-fast --test live_songs --test house --test live_door"
step core "test --lib live:: -- --nocapture"
step window "test --lib surface::"
for N in core window; do
  grep -q '^test result: .* [1-9][0-9]* passed' "$W/$N.log" || { say "$N: no test ran"; BAD=1; }
done
against() {
  git -C "$T" checkout -q -f --detach "$C"
  git -C "$T" checkout -q "$C~$1" -- src
  [ "$(grep -c 'aside\.lost' "$T/tests/live_songs.rs")" = 1 ] || { say "$2: PROVES NOTHING"; BAD=1; return; }
  sed -i '/aside\.lost/d' "$T/tests/live_songs.rs"
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo test --test live_songs -- $3) > "$W/$2.log" 2>&1
  if grep -q "^test result: FAILED. 0 passed; $4 failed" "$W/$2.log"; then say "$2: red without the repair, as it should be"; else say "$2: PROVES NOTHING"; BAD=1; fi
  grep -A9 'panicked at\|^error' "$W/$2.log" | cut -c1-900 | head -40 | tee -a "$OUT"
}
if [ $BAD = 0 ]; then
  against 1 counter-place what_was_set_aside_stays_at_its_note 1
  against 1 counter-word "two_changes_never two_in_one_line every_two_changes" 3
  against 2 counter-later what_is_set_aside_later 1
else
  say "counter: not run, something is red already"
fi
git -C "$T" checkout -q -f --detach "$C"
say "=== done, exit $BAD"
exit $BAD
