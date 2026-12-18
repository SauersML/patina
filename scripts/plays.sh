#!/usr/bin/env bash
# plays.sh PROGRAM [ARGUMENTS]: a finished Patina plays eight beats of a song
# into a file, and they must be louder than tape hiss. It needs no window and no
# sound card. Run it where songs/ is.
set -euo pipefail

file=$(mktemp -d)/eight-beats.wav
said=$("$@" --play songs/polaris.song --range 0..8 --render "$file" 2>&1) || { echo "$said"; exit 1; }
echo "$said"
# (the peak before the file is brought up to -1 dB; without a note there is none)
peak=$(sed -n 's/^Normalized: peak \([0-9.]*\) .*/\1/p' <<<"$said")
if ! awk -v peak="${peak:-0}" 'BEGIN { exit !(peak >= 0.01) }' || [[ ! -s "$file" ]]; then
    echo "::error::$* plays nothing (peak ${peak:-0})"
    exit 1
fi
