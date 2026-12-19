#!/bin/bash
# order.sh: lab only: what the Mac that stays does now.
. lab/shoplib.sh
export PRESET=medium
# (from the next round on, whoever takes the orders lets one say how long it may take)
python3 -m py_compile lab/shop.py && cp lab/shop.py "$TOOLS/shop.py"
tools || { echo "NO TOOLS"; exit 1; }
ff || { echo "NO FFMPEG"; exit 1; }
if ! app; then
  say "THIS ONE DOESN'T BUILD; what follows is the program from before"
  APP="$TOOLS/app/Patina.app/Contents/MacOS/Patina"
  [ -x "$APP" ] || exit 1
fi
# who is late when there is a hole in the sound?
clang -O2 -dynamiclib -o "$OUT/late.dylib" lab/late.c -framework CoreAudio -framework AudioToolbox || exit 1
export SECS=70 SAME_WORK=1
"$TOOLS/py/bin/python" -u lab/load.py "$OUT" "$APP" "$RUNNER_TEMP/out/18/versions.txt" late-bare-1 late-film-1
for d in late-bare-1 late-film-1; do cp "$OUT/$d/app.txt" "$UP/$d-app.txt"; gzip -c "$OUT/$d/blocks.csv" > "$UP/$d-blocks.csv.gz"; cp "$OUT/$d/ticks.csv" "$UP/$d-ticks.csv"; gzip -c "$OUT/$d/pieces.csv" > "$UP/$d-pieces.csv.gz"; done
