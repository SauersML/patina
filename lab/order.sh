#!/bin/bash
# order.sh: lab only: what the Mac that stays does now.
. lab/shoplib.sh
tools || { echo "NO TOOLS"; exit 1; }
app || { echo "NO PATINA"; exit 1; }
say "which camera works"
python3 -u lab/probe.py "$OUT" "$APP" songs/the-long-way-home.song
mkdir -p "$UP/probe"
cp "$OUT"/sck*.png "$OUT"/ffmpeg.png "$OUT"/*.txt "$OUT/sck-h264-60.mp4" "$UP/probe/"
minute "Patina" "A rehearsal"
