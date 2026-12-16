#!/usr/bin/env bash
# The map: main and the fix, built side by side, then every case. go.sh OUT [THREADS] [FILTER]
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); shift
top=$(git rev-parse --show-toplevel); here=$top/lab/whiskers
main=1e509bb; fix=$(git rev-parse HEAD~1)
for side in main fix; do
  tree=$out/tree-$side
  [ -d "$tree" ] || git -C "$top" worktree add -q --detach "$tree" "${!side}"
  cp "$here/whistle.rs" "$tree/examples/"
  (cd "$tree" && CARGO_TARGET_DIR=$out/target-$side cargo build --release --no-default-features --example whistle)
done
(cd "$out/tree-fix" && CARGO_TARGET_DIR=$out/target-fix cargo test --release --no-default-features --lib -- oscillator voice sources filter) | tee "$out/tests-fix.txt" || true
python3 "$here/map.py" "$out/target-main/release/examples/whistle" "$out/target-fix/release/examples/whistle" "$top/patches" "$out" "$@"
