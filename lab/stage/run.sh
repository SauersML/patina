#!/usr/bin/env bash
# run.sh OUT [CPUS]: the engine's last stage in every song, and the table with its harmonics shifted. Python needs numpy.
set +e +o pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); cpus=${2:-4}; here=$(git rev-parse --show-toplevel); cd "$here"
export CARGO_TERM_COLOR=never CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/t-stage} OMP_NUM_THREADS=1
echo "##### $(git rev-parse HEAD)"
echo "=== control"; python3 lab/stage/control.py 2>&1 | tee "$out/control.txt"
(cd "$out" && python3 "$here/lab/stage/phases.py" > phases.txt 2>&1; echo "phases: exit $?" >> phases.txt) &
echo "=== songs"
python3 lab/stage/nostage.py || { wait; exit 1; }
cargo build --release --no-default-features --example bounce > "$out/build.txt" 2>&1; code=$?; echo "build: exit $code"
if [ $code != 0 ]; then grep -A9 '^error' "$out/build.txt" | head -60; wait; exit 1; fi
python3 lab/stage/songs.py "$CARGO_TARGET_DIR/release/examples/bounce" "$out/songs" $((cpus > 1 ? cpus - 1 : 1)) 2>&1 | tee "$out/songs.txt"
wait; echo "=== phases"; cat "$out/phases.txt"
echo done
