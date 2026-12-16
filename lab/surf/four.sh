#!/usr/bin/env bash
# four.sh OUT [CPUS]: is it the slew limiter that puts the 384 kHz reference off, and what does it add to chords? Python needs numpy.
set +e +o pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); cpus=${2:-4}; here=$(git rev-parse --show-toplevel); cd "$here"
export CARGO_TERM_COLOR=never CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/t-surf}
echo "##### $(git rev-parse HEAD)"
cp lab/surf/whistle.rs examples/
x=$CARGO_TARGET_DIR/release/examples
make() {
  cargo build --release --no-default-features --example whistle > "$out/build-$1.txt" 2>&1
  code=$?; echo "build $1: exit $code"
  if [ $code != 0 ]; then grep -A9 '^error' "$out/build-$1.txt" | head -60; exit 1; fi
  cp "$x/whistle" "$out/whistle-$1"
}
make as-it-is
python3 lab/surf/nostage.py || exit 1
make nostage
python3 lab/surf/noslew.py || exit 1
make neither
map() { python3 lab/surf/map.py "$out/whistle-$2" "$out/whistle-$3" patches "$out/$1" "$cpus" "$4"; echo "map $1: exit $?"; }
echo "=== neither stage, against itself at 384 kHz: is the level right now?"
map clean neither neither "dry|triad|six"
echo "=== what the slew limiter adds (reference: neither)"
map limiter nostage neither "dry|triad|six"
echo "=== what both add (reference: neither)"
map both as-it-is neither "triad|six"
echo done
