#!/usr/bin/env bash
# look.sh APP OUT: open the app on this Mac, photograph its window, turn to other pages by mouse, move the window by its bar,
# make it as small as it goes, then open it over a song. Red if no window comes or the app ends by itself.
# Whether a click arrived is for the eye: the pictures show the page.
set -u
app=$1 out=$2 bad=0
mkdir -p "$out"
eye=$RUNNER_TEMP/eye
[ -x "$eye" ] || swiftc -O lab/eye.swift -o "$eye" || exit 1
sw_vers; "$eye" screen
system_profiler SPDisplaysDataType | head -30

shot() { screencapture -x -o -l "$id" "$out/$1.png" && sips -g pixelWidth -g pixelHeight "$out/$1.png" | tail -2; }

visit() { # visit NAME ARGUMENTS...: start the app and wait up to 30 s for its window
    name=$1; shift
    "$app" "$@" > "$out/$name.log" 2>&1 & pid=$!
    for _ in $(seq 60); do found=$("$eye" window "$pid") && break; sleep 0.5; done
    if [ -z "${found:-}" ]; then echo "$name: NO WINDOW"; bad=1; return 1; fi
    read -r id x y w h <<< "$found"
    echo "$name: window $id at $x,$y, $w x $h points"
    sleep 5
    screencapture -x "$out/$name-screen.png"
    shot "$name"
}

leave() {
    if kill -0 "$pid" 2> /dev/null; then echo "$name: still there, closing it"; kill "$pid"; else echo "$name: ENDED BY ITSELF"; bad=1; fi
    wait "$pid" 2> /dev/null
    echo "--- what $name said"; cat "$out/$name.log"
    found=""
}

if visit app; then
    # On a Mac the page reaches up under the title bar. The tabs begin at 160, right of the three buttons and the name
    tab=$(((w - 750) / 5)); [ $tab -gt 110 ] && tab=110; [ $tab -lt 80 ] && tab=80
    for page in "details 1" "effects 2" "drums 3" "mix 4" "synth 0"; do
        read -r to n <<< "$page"
        "$eye" click $((x + 160 + tab * n + tab / 2)) $((y + 28))
        sleep 1.5
        shot "app-$to"
    done
    echo "the bar, taken at an empty place and moved by 60, 40:"
    "$eye" drag $((x + 160 + tab * 5 + 20)) $((y + 6)) 60 40; sleep 1; "$eye" window "$pid"
    echo "as small as it goes:"
    osascript -e "tell application \"System Events\" to set size of window 1 of (first process whose unix id is $pid) to {400, 300}" & asks=$!
    sleep 8; kill $asks 2> /dev/null
    "$eye" window "$pid"; shot app-small
    leave
fi
if visit song --play songs/kick-bass.song; then sleep 3; shot song-later; leave; fi
exit $bad
