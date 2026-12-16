#!/usr/bin/env bash
# plays.sh PROGRAM [ARGUMENTS]: a finished Patina plays eight beats of a song
# into a file, and they must not be silent. It needs no window and no sound
# card. Run it where songs/ is.
set -euo pipefail

file=$(mktemp -d)/eight-beats.wav
said=$("$@" --play songs/polaris.song --range 0..8 --render "$file" 2>&1) || { echo "$said"; exit 1; }
echo "$said"
# (a render is brought up to a peak of -1 dB, unless there is nothing in it)
if ! grep -qF 'Levels: peak -1.0 dBFS' <<<"$said" || [[ ! -s "$file" ]]; then
    echo "::error::$* plays nothing"
    exit 1
fi
