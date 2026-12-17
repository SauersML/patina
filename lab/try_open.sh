#!/bin/bash
# try_open.sh OUT: lab only, on GitHub's Mac: the zip unpacked in Downloads with the mark of a download and opened as a
# person would; what macOS shows is in opened-1.png. Then without the mark: Space, a picture, where its song is; and once
# more from another folder. Nothing here may wait for a click: every command has its limit.
O=$1; name="Patina second try"
exec > "$O/opened.txt" 2>&1
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
events() { limit 20 osascript -e "tell application \"System Events\" to $1"; }
shot() { limit 20 screencapture -x "$O/$1.png" || echo "no picture $1"; }
me='(first process whose name contains "second try")'
windows() { events "count windows of $me" 2>/dev/null || echo 0; }
running() { ps -axo stat,command | grep "MacOS/$name" | grep -v grep; }
quit() { pkill -9 -f "MacOS/$name"; sleep 1; }

echo "== in Downloads, with the mark of a download"
T="$HOME/Downloads/somewhere"; mkdir -p "$T"
limit 60 ditto -x -k "$O/patina-second-try.zip" "$T"
T="$T/$name"; ls -l "$T"
xattr -r -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$T"
xattr "$T/$name.app"
limit 60 spctl --assess -vv "$T/$name.app"
limit 40 open "$T/$name.app" &
sleep 15
shot opened-1
echo "windows of its own: $(windows)"; running
echo "who has a window: $(events 'get name of every process whose visible is true')"
events 'get value of every static text of every window of process "CoreServicesUIAgent"'
events 'get name of every button of every window of process "CoreServicesUIAgent"'
quit; killall CoreServicesUIAgent; sleep 2

echo "== the same without the mark"
limit 20 xattr -dr com.apple.quarantine "$T"
limit 40 open "$T/$name.app" &
sleep 12
echo "windows of its own: $(windows)"; running
events "get name of every window of $me"
shot opened-2
own="$HOME/Library/Application Support/$name/The Long Way Home.song"
[ -f "$own" ] && echo "its song is its own copy" || echo "its song is the one beside it"
ls "$HOME/Music"
events "set frontmost of $me to true"; events 'key code 49'
sleep 4
shot opened-3
quit

echo "== from a folder that is not Downloads"
limit 60 ditto "$T" "$HOME/here"
limit 40 open "$HOME/here/$name.app" &
sleep 10
echo "windows of its own: $(windows)"; running
events "set frontmost of $me to true"; events 'key code 49'
sleep 3
shot opened-4
[ -f "$own" ] && echo "its song is its own copy" || echo "its song is the one beside it"
quit
