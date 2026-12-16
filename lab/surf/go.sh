#!/usr/bin/env bash
# go.sh OUT [CPUS]: the table's tests, what folds in patina itself, what it costs, and the first bass. Python needs numpy.
set +e +o pipefail; out=$(mkdir -p "$1" && cd "$1" && pwd); cpus=${2:-4}; here=$(git rev-parse --show-toplevel); cd "$here"
export CARGO_TERM_COLOR=never CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/t-surf}
echo "##### $(git rev-parse HEAD)"
cp lab/surf/whistle.rs examples/; cp lab/surf/*.patch patches/
cargo test --no-default-features --features editor --lib --no-fail-fast > "$out/tests.txt" 2>&1; echo "library tests: exit $?"; grep -E '^test result|^error|FAILED|panicked' "$out/tests.txt" | sort | uniq -c | head -40
grep -A3 "panicked" "$out/tests.txt" | head -60; grep -A9 -E '^(error|warning: unused)' "$out/tests.txt" | head -80
cargo test --no-default-features --features plugin,editor --lib -- plugin:: host_params:: editor:: > "$out/plugin.txt" 2>&1; echo "plugin tests: exit $?"; grep -E '^test result|^error|FAILED|panicked' "$out/plugin.txt"
cargo test --test live_budget > "$out/budget.txt" 2>&1; echo "live budget: exit $?"; grep -E '^test |^error|panicked' "$out/budget.txt"
cargo build --release --no-default-features --example whistle --example performance --example bounce > "$out/build.txt" 2>&1; echo "build: exit $?"
x=$CARGO_TARGET_DIR/release/examples
"$x/whistle" build | tee "$out/build-time.txt"
for i in 1 2 3; do "$x/performance" init-1 init-8 digital-8 table-8 supersaw; done | tee "$out/cost.txt"
for p in yawner yawner-saw; do sed "s/patch=yawner/patch=$p/" lab/surf/first-bass.song > "$out/$p.song"; "$x/bounce" "$out/$p.song" "$out/$p.wav" --threads 2; echo "$p: exit $?"; done
python3 lab/surf/map.py "$x/whistle" "$x/whistle" patches "$out" "$cpus"
for s in slow chord yawn; do "$x/bounce" lab/surf/$s.song "$out/$s.wav" --threads 1; echo "$s: exit $?"; done
echo done
