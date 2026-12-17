#!/bin/bash
# job.sh OUT JOBS [names...]: for a machine that has only this folder. Fetches patina, builds bounce (or uses the one
# lying here, with its commit beside it) and hands over to go.sh.
set -euo pipefail
kit=$PWD; mkdir -p "$1"; out=$(realpath "$1"); shift
base=$(cat "$kit/commit.txt")
uv venv -q --python 3.12 ~/py && uv pip install -q --python ~/py/bin/python numpy scipy; export PATH=~/py/bin:$PATH
git clone -q https://github.com/SauersML/patina.git ~/patina && cd ~/patina && git checkout -q "$base"
if [ -x "$kit/bounce" ]; then export BOUNCE=$kit/bounce; else cargo build --release --locked --no-default-features --example bounce 2>&1 | tail -2; export BOUNCE=${CARGO_TARGET_DIR:-$PWD/target}/release/examples/bounce; cp "$BOUNCE" "$out/bounce"; echo "$base" > "$out/bounce-commit.txt"; fi
bash "$kit/go.sh" "$out" "$@"
