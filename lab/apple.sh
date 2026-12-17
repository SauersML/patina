#!/bin/bash
# apple.sh VERSIONS: lab only. On a Mac with Apple's own chip: does the window draw, how many pictures a second, how many holes, and who was late?
# Three takes of full length in a row as the film would be made, then one with the device's own size, then one with no camera at all.
. lab/shoplib.sh
PROFILE=fast
sw_vers -productVersion; uname -m; sysctl -n machdep.cpu.brand_string hw.ncpu hw.memsize
system_profiler SPDisplaysDataType 2>/dev/null | grep -i "chipset\|resolution\|metal"
tools || { echo "NO TOOLS"; exit 1; }
ff || { echo "NO FFMPEG"; exit 1; }
app || { echo "IT DOESN'T BUILD"; exit 1; }
clang -O2 -dynamiclib -o "$OUT/late.dylib" lab/late.c -framework CoreAudio -framework AudioToolbox || exit 1
takes() {
  "$TOOLS/py/bin/python" -u lab/load.py "$OUT" "$APP" "$VERSIONS" "$@"
  local d t
  for d in "$@"; do
    cp "$OUT/$d/app.txt" "$UP/$d-app.txt"; cp "$OUT/$d/ticks.csv" "$UP/$d-ticks.csv"; gzip -c "$OUT/$d/blocks.csv" > "$UP/$d-blocks.csv.gz"
    [ -s "$OUT/$d/pieces.csv" ] && gzip -c "$OUT/$d/pieces.csv" > "$UP/$d-pieces.csv.gz"
    [ -s "$OUT/$d/film.mov" ] || continue
    for t in 5 60 120; do ffmpeg -v error -y -ss $t -i "$OUT/$d/film.mov" -frames:v 1 -vf scale=1280:-2 -q:v 4 "$UP/$d-$t.jpg"; done
  done
}
VERSIONS=$1
# (beside Patina always the same small piece of work, in every take: does the machine take time away?)
export SAME_WORK=1
SECS=145 takes late-film-1 late-film-2 late-film-3
# (Patina's own samples against the recording: does it follow them, and did the song stand still in the holes?)
for d in late-film-1 late-film-2 late-film-3; do say "$d"; "$TOOLS/py/bin/python" -u lab/resound.py "$OUT/$d"; done
SECS=60 takes late-512 late-bare-1
