#!/bin/bash
# two.sh OUT: the short second job, on the eleven as they are to land: riser's song to the bit, the levels and pictures once
# more, the command's own preview, every test.
set -euo pipefail
out=$1; kit=$PWD/puffin-kit; mkdir -p "$out/riser" "$out/preview"; say() { echo "$(date +%T) $*" | tee -a "$out/said.txt"; }
uv venv -q --python 3.12 ~/py && uv pip install -q --python ~/py/bin/python numpy scipy; export PATH=~/py/bin:$PATH
grep -q "fn tune" src/hpf.rs || { say "THE HIGH-PASS REPAIR IS NOT IN"; exit 1; }
cp -r "$PWD" ~/weigh; cp -r "$PWD" ~/riser
export CARGO_TARGET_DIR=~/t1
cargo build --release --locked --no-default-features --example bounce --example patches 2>&1 | tail -3
B=~/t1/release/examples/bounce; P=~/t1/release/examples/patches
$P --page > "$out/patches.md"; diff -q "$out/patches.md" docs/patches.md > /dev/null && say "the page is the program's own" || say "THE PAGE DIFFERS"
# riser before, after, and with a key_track that a song must hear: the first two the same, the third not
cd ~/riser
song() { cp "$1" patches/riser.patch; $B songs/kick-bass.song ~/"riser-$2.wav" --no-normalize > "$out/riser/$2.log" 2>&1; sha256sum ~/"riser-$2.wav" | tee -a "$out/riser/sums.txt"; }
grep -q '^key_track 0$' patches/riser.patch || { say "RISER IS NOT CHANGED"; exit 1; }
cp patches/riser.patch ~/after.patch; sed 's/^key_track 0$/key_track 0.5/' ~/after.patch > ~/heard.patch
song "$kit/riser-before.patch" before; song ~/after.patch after; song ~/heard.patch heard
cmp ~/riser-before.wav ~/riser-after.wav && say "kick-bass.song: the same to the bit before and after riser's change" || say "KICK-BASS.SONG CHANGED"
cmp -s ~/riser-before.wav ~/riser-heard.wav && say "BUT THE CHECK IS DEAF: key_track 0.5 changes nothing either" || say "with key_track 0.5 it would differ, so the check can hear"
cd ~/weigh; export BOUNCE=$B
bash "$kit/go.sh" "$out/weighed" 4 $(cat "$kit/dozen.txt") | tee -a "$out/said.txt"; say "the eleven are measured"
# what `patina patches NAME --render` writes, against the kit's own phrase
for n in $(cat "$kit/dozen.txt"); do $P "$n" --render ~/"$n.wav" --no-normalize > "$out/preview/$n.log" 2>&1 || say "NO PREVIEW OF $n"; $P "$n" --song > "$out/preview/$n.song"; done
python3 "$kit/same.py" "$kit/dozen.txt" "$out/weighed" ~ | tee -a "$out/said.txt"
cd "$(dirname "$kit")"; export CARGO_TARGET_DIR=~/t2
t() { name=$1; shift; "$@" > ~/"$name.log" 2>&1 && say "green: $*" || say "TESTS RED: $*"; grep -E "^test result|FAILED|panicked|^error" ~/"$name.log" > "$out/$name.txt" || true; tail -60 ~/"$name.log" > "$out/$name.end.txt"; }
t tests cargo test --locked --features editor
t plugin cargo test --locked --no-default-features --features plugin,editor --lib -- plugin:: host_params:: editor::
grep -h -E "FAILED|panicked|^test result|^error" "$out/tests.txt" "$out/plugin.txt" || true
grep -h -A12 panicked "$out"/*.end.txt | cut -c1-300 | head -60 || true
say "done"
