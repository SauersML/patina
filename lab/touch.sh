#!/bin/bash
# touch.sh: lab only. The app in a real window on a screen that nobody sees, a real pointer, and its sound recorded.
# It stands still, somebody saves the file, a hand holds a note, Space plays; while it plays a note is pulled up and let
# go, taken back, and changed by somebody else; Space stops it and plays it again. ear.py says what was heard.
O=$PWD/pictures/touched; mkdir -p $O
export DISPLAY=:99 WGPU_BACKEND=vulkan
printf 'pcm.!default pulse\nctl.!default pulse\n' > ~/.asoundrc
pulseaudio --start --exit-idle-time=-1
pactl load-module module-null-sink sink_name=ear
pactl set-default-sink ear
Xvfb :99 -screen 0 1420x960x24 > $O/x.txt 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
sleep 1

S=$O/one.song
# (a chorus hisses by itself, and nobody may hear that before the first hand)
printf 'bpm 120\nautomate chorus_mix\n0.3\ntrack a additive release=0.05\n(A3:4)x16\n' > $S
mark() { echo "$(date +%s.%N) $*" | tee -a $O/marks.txt; }
shot() { import -window root $O/$1.png; }
says() { mark "the file says: $(sed -n 5p $S)"; }
others() { sed "$1" $S > $S.new && mv $S.new $S; }

mark recording
parec -d ear.monitor --raw --format=s16le --rate=48000 --channels=1 --latency-msec=20 > $O/ear.raw &
P=$!
sleep 1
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
  xdotool getwindowgeometry $W
  sleep 3
  shot 1-opened

  mark "somebody else writes C4"
  others 's/A3/C4/'
  sleep 2
  mark "somebody else writes A3 again"
  others 's/C4/A3/'
  sleep 2

  # the third A3 lies on the beats 8 to 12; from afar a beat is 19.5 points wide, and the only band in the middle
  xdotool mousemove --window $W 287 478
  sleep 0.5
  mark "hand: it holds the A3"
  xdotool mousedown 1
  sleep 1
  mark "hand: off"
  xdotool mouseup 1
  sleep 1.5

  mark "Space: from the pointer"
  xdotool key space
  sleep 3
  shot 2-plays
  for i in $(seq 10); do xdotool click 4; sleep 0.08; done
  sleep 1
  shot 3-close
  xdotool mousedown 1
  for i in $(seq 10); do xdotool mousemove_relative -- 0 -6; sleep 0.04; done
  mark "pulled, still in the hand"
  sleep 0.5
  shot 4-in-the-hand
  says
  mark "let go"
  xdotool mouseup 1
  sleep 2.5
  says
  shot 5-let-go

  mark "Ctrl-Z"
  xdotool key ctrl+z
  sleep 2.5
  says

  mark "somebody else writes C4"
  others 's/A3/C4/'
  sleep 2.5
  shot 6-somebody-else

  mark "Space: stop"
  xdotool key space
  sleep 2
  shot 7-stopped
  mark "Space: again"
  xdotool key space
  sleep 2.5
fi
mark end
kill -0 $A && echo "the app is still there"
kill $A
sleep 0.5
kill $P
echo "== what the app said"; head -40 $O/app.txt
python3 $1 $O | tee $O/heard.txt
[ -n "$W" ]
