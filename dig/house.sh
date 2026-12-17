#!/usr/bin/env bash
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../house-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
OUT="$W/house.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
C=$(git -C "$REPO" rev-parse HEAD~1)
export CARGO_BUILD_JOBS=${JOBS:-8} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
T="$W/tree"
if [ -d "$T" ]; then git -C "$T" checkout -q --detach "$C"; else git -C "$REPO" worktree add -q --detach --force "$T" "$C"; fi
[ "$(git -C "$T" rev-parse HEAD)" = "$C" ] || { say "DID NOT RUN: no commit $C"; exit 1; }
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
BEFORE=${TMPDIR:-/tmp}
[ -w /dev/shm ] || { say "DID NOT RUN: no /dev/shm"; exit 1; }
HOME=$(mktemp -d /dev/shm/h.XXXXXX); export HOME TMPDIR=$HOME
cat > "$W/tidy.py" <<'EOT'
import shutil, sys
if sys.argv[1].startswith("/dev/shm/h."):
    shutil.rmtree(sys.argv[1])
EOT
trap 'python3 -I "$W/tidy.py" "$HOME"' EXIT
say "disks: before $(stat -f -c %T "$BEFORE") ($BEFORE), now $(stat -f -c %T "$TMPDIR") ($TMPDIR)"
cat > "$HOME/gap.py" <<'END'
import ctypes, os, sys, threading
for folder in sys.argv[1:]:
    d = os.path.join(folder, "gap%d" % os.getpid())
    os.mkdir(d)
    a, b = os.path.join(d, "a"), os.path.join(d, "b")
    for how in ("swap", "rename"):
        gone, done, works = [0, 0], [False], 0
        open(a, "w").write("a")
        def read():
            while not done[0]:
                gone[1] += 1
                try:
                    open(a).read()
                except FileNotFoundError:
                    gone[0] += 1
        t = threading.Thread(target=read)
        t.start()
        for n in range(3000):
            open(b, "w").write("b")
            if how == "swap":
                works += ctypes.CDLL(None).syscall(316, -100, a.encode(), -100, b.encode(), 2) == 0
            else:
                os.rename(b, a)
                works += 1
        done[0] = True
        t.join()
        print("%s: %s worked %d of 3000 times, not there in %d of %d looks" % (folder, how, works, gone[0], gone[1]))
    for f in os.listdir(d):
        os.remove(os.path.join(d, f))
    os.rmdir(d)
END
python3 -I "$HOME/gap.py" "$BEFORE" "$TMPDIR" 2>&1 | tee -a "$OUT"
say "$(uname -srm), $(rustc -V), $C"

step() {
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo $2) > "$W/$1.log" 2>&1
  local r=$?
  if [ $r = 0 ]; then say "$1: ok"; else say "$1: exit $r"; BAD=1; fi
  grep -A14 '^error' "$W/$1.log" | head -200 | tee -a "$OUT"
  grep -A9 '^warning: ' "$W/$1.log" | grep -B1 -A8 'src/live\|tests/house' | head -60 | tee -a "$OUT"
  grep '^test .*\(ok\|FAILED\)$\|^test result' "$W/$1.log" | tee -a "$OUT"
  grep -A9 'panicked at' "$W/$1.log" | cut -c1-600 | head -90 | tee -a "$OUT"
  return $r
}
LEAN="--no-default-features --features editor"
step lean "check --lib --tests $LEAN" || { say "=== done, exit 1"; exit 1; }
step house "test --no-fail-fast $LEAN --test house --test live_door --test live_songs"
step join "test $LEAN --lib live::"
grep -q '^test result: ok. [1-9]' "$W/join.log" || { say "join: no test ran"; BAD=1; }
if [ $BAD = 0 ]; then
  for n in 1 2 3 4 5 6 7 8; do
    (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 600 cargo test -q $LEAN --test house) > "$W/again-$n.log" 2>&1 || { say "round $n: red"; BAD=1; grep -A9 'panicked at' "$W/again-$n.log" | cut -c1-600 | head -40 | tee -a "$OUT"; }
  done
  say "eight more rounds: done"
fi
step app "check --all-targets"
say "=== done, exit $BAD"
exit $BAD
