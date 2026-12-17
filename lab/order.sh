#!/bin/bash
# order.sh: lab only: what the Mac that stays does now.
. lab/shoplib.sh
tools || { echo "NO TOOLS"; exit 1; }
ff || { echo "NO FFMPEG"; exit 1; }
# Patina's own samples of the takes, before this Mac is gone, and beside them what was recorded
for r in 27 26; do
  D="$RUNNER_TEMP/out/$r"
  ls -l "$D/samples.f32" "$D/film.mov" "$D/blocks.csv"
  ffmpeg -v error -y -f f32le -ar 48000 -ac 2 -i "$D/samples.f32" -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 "$UP/patina-$r.flac"
  ffmpeg -v error -y -i "$D/film.mov" -map 0:a -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 "$UP/recorded-$r.flac"
  gzip -c "$D/blocks.csv" > "$UP/blocks-$r.csv.gz"; cp "$D/marks.json" "$UP/marks-$r.json"
done
ls -l "$UP"
for r in 27 26; do say "round $r"; "$TOOLS/py/bin/python" -u lab/resound.py "$RUNNER_TEMP/out/$r"; done
