#!/bin/bash
# render the mix and the stems, and print what they weigh
cd "$(dirname "$0")/../.."; T=films/thread; python3 $T/gen.py || exit 1; B=${PATINA:-target/release/examples/bounce}
nice -n 5 $B $T/thread.song $T/build/thread.wav --bits 16 2>&1 | grep -v "^$" | tail -6; python3 $T/trim.py $T/build/thread.wav
python3 films/tools/ear.py $T/build/thread.wav $T/build/ear.png
