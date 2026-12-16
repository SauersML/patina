#!/bin/bash
# Every song in the repository that has a drum board, on 879cc04 and here: the same bits? (first 16 beats)
set -uo pipefail
OUT=$PWD/out; NEW=$PWD/target/release/examples/bounce; W=$(mktemp -d)
(cd "$RUNNER_TEMP/before" && CARGO_TARGET_DIR=$RUNNER_TEMP/before-target cargo build --release --no-default-features --example bounce 2>&1 | grep -E '^error' -A9)
OLD=$RUNNER_TEMP/before-target/release/examples/bounce; [ -x "$OLD" ] || { echo "the old one does not build"; exit 1; }
for f in $(grep -lE 'kit=' songs/*.song); do n=$(basename "$f" .song)
  timeout 240 "$OLD" "$f" "$W/a.wav" --range 0..16 --threads 4 > "$W/a.txt" 2>&1; a=$?
  timeout 240 "$NEW" "$f" "$W/b.wav" --range 0..16 --threads 4 > "$W/b.txt" 2>&1; b=$?
  if [ $a != 0 ] || [ $b != 0 ]; then echo "$n NOT COMPARED (exit $a, $b)"; elif cmp -s "$W/a.wav" "$W/b.wav"; then echo "$n same"; else echo "$n DIFFERENT"; fi
done | tee "$OUT/songs.txt" | grep -v ' same$'
echo "same: $(grep -c ' same$' "$OUT/songs.txt") of $(wc -l < "$OUT/songs.txt")"
grep -q same "$OUT/songs.txt" && ! grep -qv ' same$' "$OUT/songs.txt"
