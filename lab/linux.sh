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
export FPS=30 PRESET=${PRESET:-veryfast} PULL=${PULL:-up} KEYS=${KEYS:-1} ENTER=${ENTER:-no} AROUND=$AROUND
if [ -z "$DISPLAY" ]; then
  pulseaudio --start --exit-idle-time=-1
  # (from a take before this one both may still be there)
  pactl list short sinks | grep -q stage || pactl load-module module-null-sink sink_name=stage rate=48000
  pactl set-default-sink stage
  export DISPLAY=:7
  # (not `pgrep || Xvfb &`: that is a shell of its own, which holds the caller's pipe open for as long as the screen is there)
  if ! pgrep -x Xvfb > /dev/null; then
    Xvfb :7 -screen 0 1920x1080x24 > "$O/xvfb.txt" 2>&1 &
  fi
  sleep 2
fi
cp lab/puppet_x.py "$O/puppet" && chmod +x "$O/puppet"
nproc; free -m | head -2
# (every block of the sound is written down, and Patina's own samples are kept)
gcc -O2 -shared -fPIC -o "$O/late.so" lab/late_linux.c -ldl -lpthread || { echo "NO SOUND LOG, so no take"; exit 1; }
export LATE_SO="$O/late.so"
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
echo "-- Patina's own samples against the recording"
"$PY" -u lab/resound.py "$O"
echo "-- the hand's own higher note, in the recorded sound"
"$PY" -u lab/heard.py "$O"
gzip -f "$O/blocks.csv"
ffmpeg -v error -y -f f32le -ar 48000 -ac 2 -i "$O/samples.f32" -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 "$O/patina-own.flac"
ls -l "$O"/*.flac
