#!/bin/sh
# render the song and its numbers
cd "$(dirname "$0")" && python3 ice.py && nice -n 10 ${PATINA:-../../target/release/examples/bounce} ice.song build/ice.wav 2>&1 | tail -6 && python3 trim.py build/ice.wav && python3 ../tools/ear.py build/ice.wav build/ear.png
