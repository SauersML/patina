#!/bin/bash
# touch.sh: lab only. The app in a real window on a screen that nobody sees, a real pointer, and its sound recorded.
# A note is pulled up and let go, taken back, changed by somebody else; Space stops and plays. ear.py says what was heard.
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
printf 'bpm 120\ntrack a additive release=0.05\n(A3:4)x16\n' > $S
mark() { echo "$(date +%s.%N) $*" | tee -a $O/marks.txt; }
shot() { import -window root $O/$1.png; }
says() { mark "the file says: $(sed -n 3p $S)"; }

mark recording
parec -d ear.monitor --raw --format=s16le --rate=48000 --channels=1 --latency-msec=20 > $O/ear.raw &
P=$!
sleep 1
mark start
./target/fast/patina $S --surface > $O/app.txt 2>&1 &
A=$!
for i in $(seq 60); do
  W=$(xdotool search --onlyvisible --pid $A 2>/dev/null | tail -1)
  [ -n "$W" ] && break
  sleep 0.5
done
mark "window $W after $i looks"
xdotool windowactivate --sync $W
xdotool getwindowgeometry $W
sleep 3
shot 1-from-afar

# the third A3 lies on the beats 8 to 12; from afar a beat is 19.5 points wide, and the only band in the middle
xdotool mousemove --window $W 287 478
sleep 0.5
shot 2-pointed
for i in $(seq 10); do xdotool click 4; sleep 0.08; done
sleep 1.5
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
sed 's/A3/C4/' $S > $S.new && mv $S.new $S
sleep 2.5
shot 6-somebody-else

mark "Space: from the pointer"
xdotool key space
sleep 2.5
shot 7-plays
mark "Space: stop"
xdotool key space
sleep 2
mark "Space: again"
xdotool key space
sleep 2.5
mark end
kill -0 $A && echo "the app is still there"
kill $A
sleep 0.5
kill $P
grep -a "seconds\|Maximum\|elapsed" $O/app.txt
echo "== what the app said"; head -40 $O/app.txt
python3 $1 $O | tee $O/heard.txt
