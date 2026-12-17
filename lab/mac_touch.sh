#!/bin/bash
# mac_touch.sh FOLDER APP LAB: lab only, on GitHub's Mac. As touch.sh, with the app that a person gets. What the hand does
# is in touching.sh; ear.py says what was heard, if that machine lets us record, and whether it is right.
O=$1; APP=$2; LAB=$3; S="$O/one.song"; name="Patina second try"; mkdir -p "$O"
swiftc -O "$LAB/hand.swift" -o "$O/hand" || exit 1
. "$LAB/touching.sh"
go() { "$O/hand" move $1 $2; }
down() { "$O/hand" down $1 $2; }
up() { "$O/hand" up $1 $2; }
pull() { "$O/hand" drag $1 $2 $1 $3; }
closer() { "$O/hand" wheel $1 $2 10; }
farther() { "$O/hand" wheel $1 $2 -14; }
space() { "$O/hand" key 49; }
only() { "$O/hand" key 49 shift; }
undo() { "$O/hand" key 6 cmd; }
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
shot() { limit 20 screencapture -x "$O/$1.png"; }
window() { limit 10 osascript -e "tell application \"System Events\" to tell (first process whose name contains \"second try\") to get {position, size} of window 1"; }

song
sox -D -t coreaudio "BlackHole 2ch" -t raw -e signed -b 16 -c 1 -r 48000 "$O/ear.raw" 2> "$O/sox.txt" &
P=$!
sleep 3
mark start
"$APP/Contents/MacOS/$name" "$S" --surface > "$O/app.txt" 2>&1 &
A=$!
for i in $(seq 40); do W=$(window 2>/dev/null) && [ -n "$W" ] && break; sleep 0.5; done
mark "window $W after $i looks"
IFS=', ' read -r X Y WIDE HIGH <<< "$W"
SCREEN=$("$O/hand" screen); echo "the screen is $SCREEN points wide"
if [ -n "$HIGH" ]; then
  limit 20 osascript -e 'tell application "System Events" to set frontmost of (first process whose name contains "second try") to true'
  sleep 3
  touching
else
  shot no-window
fi
kill -0 $A && echo "the app is still there"
kill $P; mark "the recording ends"
kill $A
head -40 "$O/app.txt"
[ -n "$HIGH" ] || exit 1
python3 -c 'import numpy' 2>/dev/null || pip3 install --quiet --break-system-packages numpy
set -o pipefail
python3 "$LAB/ear.py" "$O" | tee "$O/heard.txt"
