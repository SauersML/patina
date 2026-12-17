#!/bin/bash
# first_try.sh FOLDER LAB: lab only, on GitHub's Mac, in a checkout that first_try.py has changed: the app with its own
# name and its song beside it, zipped in FOLDER. Then it is unpacked somewhere else with the mark of a download, opened as a
# person would, photographed, and listened to if that machine lets us; and then mac_touch.sh pulls a note with the mouse. (LAB: where the
# other scripts are.)
set -euo pipefail
O=$1; name="Patina first try"
cargo build --release --bin patina
box="$O/$name"; app="$box/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/patina "$app/Contents/MacOS/$name"
cp songs/the-long-way-home.song "$app/Contents/Resources/The Long Way Home.song"
printf 'APPL????' > "$app/Contents/PkgInfo"
python3 -I scripts/thank_you_notes.py app "$app/Contents/Resources/licenses" aarch64-apple-darwin
p() { plutil -insert "$1" "-$2" "$3" "$app/Contents/Info.plist"; }
plutil -create xml1 "$app/Contents/Info.plist"
p CFBundleDevelopmentRegion string English
p CFBundleExecutable string "$name"
p CFBundleIdentifier string com.sauers.patina.first-try
p CFBundleName string "$name"
p CFBundleInfoDictionaryVersion string 6.0
p CFBundlePackageType string APPL
p CFBundleShortVersionString string 0.0.1
p CFBundleVersion string 0.0.1
p LSApplicationCategoryType string public.app-category.music
p LSMinimumSystemVersion string 11.0
p NSHighResolutionCapable bool true
# (as scripts/bundle-app.sh signs the released one)
codesign --force --sign - "$app"
codesign --verify --strict "$app"
codesign -dv "$app" 2>&1 | grep -i "identifier\|signature\|team"
cp songs/the-long-way-home.song "$box/The Long Way Home.song"
ditto -c -k --norsrc --noextattr --keepParent "$box" "$O/patina-first-try.zip"
ls -l "$O/patina-first-try.zip"

set +e
exec > >(tee "$O/opened.txt") 2>&1
echo "== this Mac: $(sw_vers -productVersion), $(uname -m)"
spctl --status
system_profiler SPAudioDataType | grep -v "^$"
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }

echo "== a sound output that can be recorded"
limit 240 brew install --quiet blackhole-2ch switchaudio-osx sox > "$O/brew.txt" 2>&1; echo "brew: $?"
sudo killall coreaudiod; sleep 5
SwitchAudioSource -a -t output
SwitchAudioSource -t output -s "BlackHole 2ch"
hears=no
sox -D -t coreaudio "BlackHole 2ch" -t raw -e floating-point -b 32 -c 2 -r 48000 "$O/ear.raw" 2> "$O/sox.txt" &
S=$!
sleep 2
kill -0 $S 2>/dev/null && hears=yes
echo "recording: $hears"; head -5 "$O/sox.txt"

echo "== unpacked in Downloads, with the mark of a download"
T="$HOME/Downloads/somewhere"; mkdir -p "$T"
cp "$O/patina-first-try.zip" "$T/"
ditto -x -k "$T/patina-first-try.zip" "$T"
T="$T/$name"; ls -l "$T"
xattr -r -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$T"
xattr "$T/$name.app"
spctl --assess -vv "$T/$name.app"
is_open() { pgrep -f "MacOS/$name" > /dev/null; }
mark() { echo "$(python3 -c 'import time; print(time.time())') $*" >> "$O/marks.txt"; }
mark start
open "$T/$name.app"; echo "open: $?"
sleep 12
screencapture -x "$O/opened-1.png" || echo "no picture"
if is_open; then
  echo "it opened with the mark"
else
  echo "it did not open with the mark; the picture says what a person sees. Now without it:"
  osascript -e 'tell application "System Events" to key code 53'
  xattr -dr com.apple.quarantine "$T/$name.app"
  open "$T/$name.app"; echo "open: $?"
  sleep 12
  screencapture -x "$O/opened-2.png" || echo "no picture"
fi
is_open; opened=$?
ps -axo command | grep "MacOS/$name" | grep -v grep
osascript -e 'tell application "System Events" to get name of every window of (first process whose name contains "first try")'
own="$HOME/Library/Application Support/Patina first try/The Long Way Home.song"
song="$T/The Long Way Home.song"; [ -f "$own" ] && song=$own
echo "its song is $song"
cmp "$song" songs/the-long-way-home.song && echo "and it is as it was"
ls "$HOME/Music"

echo "== it stands still, somebody saves the file, and then Space"
printf '\n# somebody was here\n' >> "$song"
sleep 4
mark Space
osascript -e 'tell application "System Events" to set frontmost of (first process whose name contains "first try") to true'
osascript -e 'tell application "System Events" to key code 49'; echo "Space: $?"
sleep 5
screencapture -x "$O/opened-3.png" || echo "no picture"
mark stop
osascript -e 'tell application "System Events" to key code 49'
sleep 2
mark end
pkill -f "MacOS/$name"; sleep 1
echo "== opened again, without the mark, as from a folder that nobody has downloaded: the song beside it"
# (outside of Downloads: there macOS asks whether the app may read that folder)
ditto "$T" "$HOME/here"; xattr -dr com.apple.quarantine "$HOME/here"; T="$HOME/here"
open "$T/$name.app"; sleep 8
is_open && echo "it is open"
screencapture -x "$O/opened-4.png"
ps -axo command | grep "MacOS/$name" | grep -v grep
grep -c "somebody was here" "$song"
pkill -f "MacOS/$name"
kill $S 2>/dev/null; sleep 1
python3 -I "$2/mac_ear.py" "$O"
echo "== a note is pulled with the mouse"
bash "$2/mac_touch.sh" "$O/touched" "$T/$name.app" "$2"
touched=$?; echo "touched: $touched"
exit $((opened || touched))
