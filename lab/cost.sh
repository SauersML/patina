#!/bin/bash
# The two numbers for the pull request: the slowest block, and what a new board costs before and after.
set -uo pipefail
OUT=$PWD/out; mkdir -p "$OUT"; BASE=879cc0463c9548054ad248eaa0ed21d0404de4aa
cp lab/new_board.rs lab/slowest_block.rs examples/
cargo build --release --no-default-features --example new_board --example slowest_block 2>&1 | grep -E '^(error|warning: unused)' -A9
{ echo "after (break kit in):"; target/release/examples/new_board; target/release/examples/slowest_block; } | tee "$OUT/cost.txt"
git fetch -q --depth 1 origin $BASE && git worktree add -q --detach "$RUNNER_TEMP/before" $BASE || exit 1
cp lab/new_board.rs "$RUNNER_TEMP/before/examples/"
(cd "$RUNNER_TEMP/before" && CARGO_TARGET_DIR=$RUNNER_TEMP/before-target cargo build --release --no-default-features --example new_board 2>&1 | grep -E '^error' -A9)
{ echo "before (879cc04):"; "$RUNNER_TEMP/before-target/release/examples/new_board"; } | tee -a "$OUT/cost.txt"
grep -m1 'model name' /proc/cpuinfo | tee -a "$OUT/cost.txt"
