#!/bin/bash
# touch.sh LAB: lab only. The app in a real window on a screen that nobody sees, a real pointer, and its sound recorded.
# What the hand does is in touching.sh; ear.py says what was heard and whether that is right.
LAB=$1; O=$PWD/pictures/touched; S=$O/one.song; mkdir -p $O
export DISPLAY=:99 WGPU_BACKEND=vulkan
. $LAB/touching.sh
go() { xdotool mousemove $1 $2; }
down() { xdotool mousemove $1 $2 mousedown 1; }
up() { xdotool mousemove $1 $2 mouseup 1; }
pull() { for i in 1 2 3 4 5 6 7 8 9 10; do xdotool mousemove $1 $(($2 + ($3 - $2) * i / 10)); sleep 0.05; done; }
closer() { for i in $(seq 10); do xdotool click 4; sleep 0.08; done; }
farther() { for i in $(seq 14); do xdotool click 5; sleep 0.08; done; }
space() { xdotool key space; }
only() { xdotool key shift+space; }
undo() { xdotool key ctrl+z; }
shot() { import -window root $O/$1.png; }

printf 'pcm.!default pulse\nctl.!default pulse\n' > ~/.asoundrc
pulseaudio --start --exit-idle-time=-1
pactl load-module module-null-sink sink_name=ear
pactl set-default-sink ear
Xvfb :99 -screen 0 1420x960x24 > $O/x.txt 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
sleep 1

song
parec -d ear.monitor --raw --format=s16le --rate=48000 --channels=1 --latency-msec=20 > $O/ear.raw &
P=$!
sleep 3
mark start
./target/fast/patina $S --surface > $O/app.txt 2>&1 &
A=$!
for i in $(seq 40); do
  W=$(xdotool search --onlyvisible --name Patina 2>/dev/null | tail -1)
  [ -n "$W" ] && break
  kill -0 $A || break
  sleep 0.5
done
mark "window $W after $i looks"
if [ -n "$W" ]; then
  xdotool windowactivate --sync $W
  sleep 3
  eval "$(xdotool getwindowgeometry --shell $W)"; WIDE=$WIDTH; HIGH=$HEIGHT; SCREEN=1420
  # (its X and Y count the frame twice)
  xdotool mousemove --window $W 0 0
  eval "$(xdotool getmouselocation --shell | grep "^[XY]=")"
  echo "the window: $X $Y, $WIDE by $HIGH"
  touching
fi
kill -0 $A && echo "the app is still there"
kill $P; mark "the recording ends"
kill $A
echo "== what the app said"; head -40 $O/app.txt
[ -n "$W" ] || exit 1
set -o pipefail
python3 -I $LAB/ear.py $O | tee $O/heard.txt
