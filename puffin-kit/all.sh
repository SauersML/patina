#!/bin/bash
# all.sh OUT: started inside a checkout of my measuring branch (the dozen's branch plus this kit). First the twelve, their
# rivals and variants, then every test, then the rest of the library. Each part's files are whole
# before the next begins, so a job that runs out of time still brings the important ones.
set -euo pipefail
out=$1; kit=$PWD/puffin-kit; mkdir -p "$out"; say() { echo "$(date +%T) $*" | tee -a "$out/said.txt"; }
uv venv -q --python 3.12 ~/py && uv pip install -q --python ~/py/bin/python numpy scipy; export PATH=~/py/bin:$PATH
cp -r "$PWD" ~/weigh      # the renders get more patches than the branch has; the tests run in the branch as it is
export CARGO_TARGET_DIR=~/t1
cargo build --release --locked --no-default-features --example bounce --example patches --example knobs 2>&1 | tail -3
P=~/t1/release/examples/patches; $P --page > "$out/patches.md"; $P > "$out/list.txt"; $P acid >> "$out/list.txt"; $P tin-bell >> "$out/list.txt"
diff -q "$out/patches.md" docs/patches.md > /dev/null && say "the page is the program's own" || say "THE PAGE DIFFERS"
# The high-pass repair has to be in, or a song's track plays a patch without its hpf
grep -q "fn tune" src/hpf.rs || { say "THE HIGH-PASS REPAIR IS NOT IN"; exit 1; }
~/t1/release/examples/knobs patches > "$out/knobs.txt" && say "old patches counted"
export BOUNCE=~/t1/release/examples/bounce
(cd ~/weigh && bash "$kit/go.sh" "$out/weighed" 4 $(cat "$kit/first.txt")) | tee -a "$out/said.txt"; say "the first ones are measured"
t() { name=$1; shift; "$@" > ~/"$name.log" 2>&1 && say "green: $*" || say "TESTS RED: $*"; grep -E "^test result|FAILED|panicked|^error" ~/"$name.log" > "$out/$name.txt" || true; tail -60 ~/"$name.log" > "$out/$name.end.txt"; }
export CARGO_TARGET_DIR=~/t2
t tests cargo test --locked --features editor
t plugin cargo test --locked --no-default-features --features plugin,editor --lib -- plugin:: host_params:: editor::
(cd ~/weigh && bash "$kit/go.sh" "$out/weighed" 4 $(cat "$kit/rest.txt")) | tee -a "$out/said.txt"; say "the library is measured"
# what travels: the phrases of the first ones; the others only as numbers and pictures
python3 "$kit/tidy.py" $(for n in $(cat "$kit/rest.txt"); do echo "$out/weighed/$n.phrase.wav"; done); say "done"
