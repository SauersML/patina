#!/usr/bin/env bash
# two.sh OUT [CPUS]: the wavetable as read (ONE) and with cheaper steps (TWO), next to a build without it (MAIN):
# tests of TWO, folding, cost, build time, and the three short songs. Python needs numpy, the count needs valgrind.
set +e +o pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); cpus=${2:-4}; here=$(git rev-parse --show-toplevel); cd "$here"
MAIN=3f62d04d04e66e63045901c9e188d3f26f10e6d8 ONE=01cdb6241be5abfdf81eb0c99b90598abb41f0e3 TWO=$(git rev-parse HEAD~1)
export CARGO_TERM_COLOR=never
echo "##### $(git rev-parse HEAD): $TWO against $ONE and $MAIN"
git fetch -q --unshallow 2>/dev/null
sed -i "s/os\.cpu_count()/$cpus/" bench/live.py

CARGO_TARGET_DIR=$HOME/t-surf cargo test --no-default-features --features editor --lib --no-fail-fast > "$out/tests.txt" 2>&1
echo "library tests: exit $?"; grep -E '^test result|^error|FAILED|panicked' "$out/tests.txt" | sort | uniq -c | head -40

export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
for x in "main $MAIN" "one $ONE" "two $TWO"; do
  set -- $x; w=$HOME/surf-$1; git worktree add -q --detach "$w" "$2" || exit 8
  e="--example performance"
  if [ "$1" != main ]; then cp lab/surf/whistle.rs "$w/examples/"; cp lab/surf/*.patch "$w/patches/"; e="$e --example whistle --example bounce --example listen"; fi
  (cd "$w" && CARGO_TARGET_DIR=$HOME/t-surf-$1 cargo build --release --no-default-features $e > "$out/build-$1.txt" 2>&1; echo "build $1: exit $?")
  grep -A9 '^error' "$out/build-$1.txt" | head -40
done
main=$HOME/t-surf-main/release/examples one=$HOME/t-surf-one/release/examples two=$HOME/t-surf-two/release/examples

for i in 1 2 3; do echo "one: $("$one/whistle" build | tr '\n' ' ') two: $("$two/whistle" build | tr '\n' ' ')"; done | tee "$out/build-time.txt"
for b in one two; do echo "## instructions, $b against main"; python3 bench/live.py --count "${!b}/performance" "$main/performance"; done 2>&1 | tee "$out/count.md"
echo "## times, two against one"; python3 bench/live.py "$two/performance" "$one/performance" 2>&1 | tee "$out/times.md"

cp lab/surf/slow.song lab/surf/chord.song lab/surf/yawn.song "$out/"
for p in yawner yawner-saw; do sed "s/patch=yawner/patch=$p/" lab/surf/first-bass.song > "$out/$p.song"; done
# (from TWO's own folder: that is where the patches are)
for s in slow chord yawn yawner yawner-saw; do
  (cd "$HOME/surf-two" && "$two/bounce" "$out/$s.song" "$out/$s.wav" --threads 1 > "$out/$s.txt" 2>&1; echo "$s: exit $?")
done
python3 lab/surf/sweep.py "$out"/*.wav | tee "$out/sweep.txt"
"$two/listen" lab/surf/yawn.song 2>&1 | tee "$out/listen.txt"
python3 lab/surf/map.py "$one/whistle" "$two/whistle" patches "$out" "$cpus"; echo "map: exit $?"
echo done
