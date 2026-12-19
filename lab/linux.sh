#!/bin/bash
# linux.sh setup | OUT: lab only. The choreography on a Linux screen that nobody sees. It isn't the film: it shows whether the
# minute works.
if [ "$1" = setup ]; then
  sudo apt-get update -q
  sudo apt-get install -y -q libasound2-dev xvfb xdotool ffmpeg pulseaudio pulseaudio-utils libasound2-plugins \
    mesa-vulkan-drivers libvulkan1 libegl1 libgl1 libgl1-mesa-dri libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libxtst6 \
    python3-numpy python3-pil > /dev/null || exit 1
  printf 'pcm.!default { type pulse }\nctl.!default { type pulse }\n' > ~/.asoundrc
  exit 0
fi
O=$1; mkdir -p "$O"
PROGRAM=${PROGRAM:-target/release/patina}; PY=${PY:-python3}
export FPS=30 PRESET=veryfast PULL=${PULL:-up} KEYS=${KEYS:-1} ENTER=${ENTER:-no} AROUND=$AROUND
if [ -z "$DISPLAY" ]; then
  pulseaudio --start --exit-idle-time=-1
  pactl load-module module-null-sink sink_name=stage rate=48000 && pactl set-default-sink stage
  export DISPLAY=:7
  Xvfb :7 -screen 0 1920x1080x24 > "$O/xvfb.txt" 2>&1 &
  sleep 2
fi
cp lab/puppet_x.py "$O/puppet" && chmod +x "$O/puppet"
nproc; free -m | head -2
timeout -k 5 600 python3 -u lab/minute.py "$O" "$PROGRAM"
echo "the minute: $?"
echo "-- what Patina said"; tail -20 "$O/app.txt"
if [ ! -s "$O/film.mov" ]; then
  mkdir -p "$O/stills"
  [ -s "$O/stopped.mov" ] && ffmpeg -v error -y -sseof -1.5 -i "$O/stopped.mov" -frames:v 1 -q:v 4 "$O/stills/stopped.jpg"
  exit 1
fi
timeout -k 5 600 "$PY" -u lab/cut.py "$O" "Patina" "${LINE:-A rehearsal. Scripts play Lark, Wren and the hand.}" assets/fonts/BarlowSemiCondensed-Medium.ttf
echo "the cut: $?"
