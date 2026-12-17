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

cat > "$W/probe.py" <<'EOT'
import os, sys, time
d = sys.argv[1]
a, b, c = (os.path.join(d, n) for n in ("one", "two", "three"))
took = []
for n in range(300):
    for p in (a, b):
        with open(p, "w") as f:
            f.write("x" * 400)
    t = time.perf_counter()
    with open(a) as f:
        f.read()
    os.rename(b, a)
    took.append(1000 * (time.perf_counter() - t))
took.sort()
try:
    os.link(a, c)
    link = "yes"
    f = open(a, "w")
    with open(b, "w") as g:
        g.write("new")
    os.rename(b, a)
    f.write("late")
    f.close()
    link += ", late writing arrives" if open(c).read() == "late" else ", late writing is lost"
    os.remove(c)
except OSError as e:
    link = "no, %s" % e
os.remove(a)
print("second name: %s; from reading to renaming: middle %.2f ms, longest %.1f ms" % (link, took[150], took[-1]))
EOT
cat > "$W/count.py" <<'EOT'
import re, sys
name = sys.argv[1]
saves = lost = unheard = other = runs = losing = 0
kinds = {}
for path in sys.argv[2:]:
    text = open(path, errors="replace").read()
    runs += len(re.findall(r"^test \w+ \.\.\.", text, re.M))
    for n in re.findall(r"^(\d+) saves, \d+ stand", text, re.M):
        saves += int(n)
    for n, m in re.findall(r"(\d+) of (\d+) saves are lost", text):
        lost += int(n)
        losing += 1
        saves += int(m)
    unheard += len(re.findall(r"Save \{ who: .*\}: \[\]", text))
    said = len(re.findall(r"panicked at", text)) - len(re.findall(r"saves are lost", text))
    other += said
print("%s: %d of %d rounds lose something; %d saves, %d lost, %d of those heard by nobody, %d other failures" % (name, losing, runs, saves, lost, unheard, other))
EOT
NEAR="$HOME"; NET="$TMPDIR"
say "disk 1: $(python3 -I "$W/probe.py" "$NEAR")"
say "disk 2: $(python3 -I "$W/probe.py" "$NET")"
A=$(git -C "$T" rev-parse "$C~1")
for V in A B; do
  if [ $V = A ]; then AT=$A; else AT=$C; fi
  git -C "$T" checkout -q -f --detach "$AT"
  (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 1500 cargo test --no-run --test live_processes --test house) > "$W/build-$V.log" 2>&1 || { say "$V: does not build"; grep -A14 '^error' "$W/build-$V.log" | head -60 | tee -a "$OUT"; BAD=1; continue; }
  say "$V is $AT"
  for D in 1 2; do
    if [ $D = 1 ]; then export TMPDIR="$NEAR"; else export TMPDIR="$NET"; fi
    for S in 1 2 3 4 5 6 7 8; do
      (cd "$T" && CARGO_TARGET_DIR="$W/target" LIVE_SEED=$S LIVE_STEPS=240 timeout 300 cargo test --test live_processes -- --nocapture) > "$W/trial-$V-$D-$S.log" 2>&1
      grep -q '^test result' "$W/trial-$V-$D-$S.log" || { say "$V on disk $D, seed $S: DID NOT RUN"; tail -5 "$W/trial-$V-$D-$S.log" | cut -c1-300 | tee -a "$OUT"; BAD=1; }
    done
    say "$(python3 -I "$W/count.py" "$V on disk $D" "$W"/trial-$V-$D-*.log)"
    (cd "$T" && CARGO_TARGET_DIR="$W/target" timeout 600 cargo test --test house) > "$W/house-$V-$D.log" 2>&1
    say "$V on disk $D, the House: $(grep '^test result' "$W/house-$V-$D.log" || echo 'did not run')"
    grep '^test .*FAILED$' "$W/house-$V-$D.log" | tee -a "$OUT"
    grep -A9 'panicked at' "$W/house-$V-$D.log" | cut -c1-600 | head -40 | tee -a "$OUT"
  done
done
export TMPDIR="$NET"
for F in "$W"/trial-*.log; do
  if grep -q 'panicked at' "$F"; then echo "== $(basename "$F")"; grep -A40 'panicked at' "$F" | cut -c1-400 | head -60; fi
done > "$W/lost.txt"
say "=== done, exit $BAD"
exit $BAD
