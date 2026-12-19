#!/bin/bash
# sound.sh OUT: lab only, on GitHub's Mac, which has no loudspeaker: an output that Patina can play into (a known way:
# the driver asks for a restart, but starting the Mac's audio service again is enough). And ffmpeg for the cut.
O=$1
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
limit 400 brew install --quiet blackhole-2ch switchaudio-osx ffmpeg > "$O/brew.txt" 2>&1; echo "brew: $?"
limit 20 sudo killall coreaudiod; sleep 5
limit 20 SwitchAudioSource -t output -s "BlackHole 2ch"
limit 20 SwitchAudioSource -t input -s "BlackHole 2ch"
limit 20 SwitchAudioSource -t system -s "BlackHole 2ch"
limit 20 SwitchAudioSource -c -t output
# Nobody is in the picture but Patina, and nothing may take the front while the hand works
defaults write com.apple.dock autohide -bool true; killall Dock
defaults write com.apple.CrashReporter DialogType none
exit 0
