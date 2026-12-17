#!/bin/bash
# try_sound.sh OUT: lab only, on GitHub's Mac: a sound output that can be recorded, if that machine lets us
O=$1
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
echo "this Mac: $(sw_vers -productVersion), $(uname -m)"
spctl --status
limit 200 brew install --quiet blackhole-2ch switchaudio-osx sox > "$O/brew.txt" 2>&1; echo "brew: $?"
limit 20 sudo killall coreaudiod; sleep 5
limit 20 SwitchAudioSource -a -t output
limit 20 SwitchAudioSource -t output -s "BlackHole 2ch"
limit 20 SwitchAudioSource -t input -s "BlackHole 2ch"
limit 5 sox -D -t coreaudio "BlackHole 2ch" -t raw -e signed -b 16 -c 1 -r 48000 "$O/probe.raw"
ls -l "$O/probe.raw"
