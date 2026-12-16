#!/bin/bash
# The search for each string's stroke, before and after.   strums_job9.sh PYTHON far|new|lone
#   old    main before the search (plain/old/)      new    this checkout      lone   the same without the ear's own rough guess: every string starts from its strum's time
#   far    how far off each one's times are, and how long it takes
#   new    the 28 takes and the single chords, old against new        lone   the same, new against lone
# Runs inside a checkout of patina, in its folder chordlab/. No recording is fetched or needed.
set -eu
cd "$(dirname "$0")"
PY=$1
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
C=$PWD/../src/tune/chords
B=$PWD/../chordbox
mkdir -p now lone
cp "$C"/*.rs now/
cp now/*.rs lone/
"$PY" -B lone.py lone/hear.rs
echo "##### patina plays its single notes"
(cd .. && cargo build --release --bin patina 2>&1 | tail -2)
"$PY" -B last_notes.py "$PWD/../target/release/patina"
box() { # NAME FOLDER
  cp "$2"/*.rs "$C/"
  sed -i '/^pub mod take;/d; /^#\[cfg(test)\]$/,$d' "$C/mod.rs"
  (cd "$B" && CARGO_TARGET_DIR="$B/t-$1" cargo build --release 2>&1 | tail -1)
  echo "$1 is built"
}
box old plain/old
box new now
[ "$2" = new ] || box lone lone
b() { echo "$B/t-$1/release/chordbox"; }
if [ "$2" = far ]; then
  for w in old new lone; do
    echo "##### time of $w"
    for k in 5 15 5 15; do "$(b $w)" ten $k; done
    echo "##### how far off: $w"
    "$PY" -B how_far_off.py "$(b $w)" ps pn pg pf 2>&1
  done
elif [ "$2" = new ]; then
  echo "##### before: main as old, the search as new"
  "$PY" -B before_after.py "$(b old)" "$(b new)" ps pn pg pf 2>&1
else
  echo "##### before: the search as old, without the rough guess as new"
  "$PY" -B before_after.py "$(b new)" "$(b lone)" ps pn pg pf 2>&1
fi
