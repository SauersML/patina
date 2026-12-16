#!/usr/bin/env bash
# look.sh APP OUT: open the app on this Mac, photograph its window, turn to other pages by mouse, then open it over a song.
# Red if no window comes or the app ends by itself. Whether a click arrived is for the eye: the pictures show the page.
set -u
app=$1 out=$2 bad=0
mkdir -p "$out"
swiftc -O lab/eye.swift -o "$RUNNER_TEMP/eye" || exit 1
eye=$RUNNER_TEMP/eye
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
    # the tabs stand in the bar under the title bar
    for page in "details 264" "effects 373" "drums 484" "mix 593" "synth 153"; do
        read -r to across <<< "$page"
        "$eye" click $((x + across)) $((y + 58))
        sleep 1.5
        shot "app-$to"
    done
    leave
fi
if visit song --play songs/kick-bass.song; then sleep 3; shot song-later; leave; fi
exit $bad
