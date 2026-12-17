#!/bin/bash
# seen.sh OUT LAB APP: lab only, on GitHub's Mac. What somebody sees who opens songs with APP, the app this commit makes: the most
# important first, in case the time runs out. Last, four questions about the released 0.1.1. What the screen shows is in OUT/*.png,
# what was said in OUT/said.txt. Nothing here may wait for a click: every command has its limit. If an app brings no window within
# twenty seconds, OUT/hang-* says what it was doing, it is ended, and the next case follows.
O=$1; LAB=$2; NEW=$3; mkdir -p "$O"
exec > "$O/said.txt" 2>&1
register=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
events() { limit 20 osascript -e "tell application \"System Events\" to $1"; }
shot() { limit 20 screencapture -x "$O/$1.png" || echo "no picture $1"; }
quit() { for p in $(pgrep -x Patina); do kill -9 "$p"; done; sleep 1; }
count() { pgrep -x Patina | wc -l | tr -d ' '; }
front() { events 'set frontmost of process "Patina" to true'; }
# A question from macOS on the screen, the microphone say, that wasn't there at the start? It stays unanswered: a Space could press its button
questions() { limit 5 "$O/hand" windows all | grep -E "UserNotificationCenter|CoreServicesUIAgent|SecurityAgent|universalAccessAuthWarn"; }
key() {
  local now; now=$(questions)
  if [ "$now" != "$before" ]; then
    echo "MACOS ASKS SOMETHING, so the key $1 isn't pressed: $now"; shot "question-$(date +%H%M%S)"; return 1
  fi
  "$O/hand" key "$@"
}
say() { echo; echo "== $*"; }
clock() { began=$(perl -MTime::HiRes=time -e 'print time'); }
since() { perl -MTime::HiRes=time -e 'printf "%04.1f", time - shift' "$began"; }
lies() { limit 20 osascript -e "tell application \"Finder\" to get desktop position of item \"$1\" of desktop"; }
windows() { limit 5 "$O/hand" windows; }

# No window: a picture, whose windows there are instead (a question from macOS?), what the process is doing, and its end
hangs() {
  echo "NO WINDOW: $1"; shot "hang-$1"
  echo "the windows on the screen:"; limit 10 "$O/hand" windows all
  [ "$(count)" = 0 ] && echo "and Patina doesn't run"
  for p in $(pgrep -x Patina); do
    ps -o pid=,stat=,etime=,command= -p "$p"
    limit 60 sudo -n sample "$p" 5 -file "$O/hang-$1-$p.txt" > /dev/null || echo "no sample of $p"
    grep -m1 -A40 "Call graph" "$O/hang-$1-$p.txt"
  done
  echo "macOS says:"
  limit 60 log show --last 1m --style compact --predicate 'process == "Patina" OR eventMessage CONTAINS[c] "patina"' > "$O/hang-$1-log.txt"
  grep -i -E "tcc|microphone|denied|prompt" "$O/hang-$1-log.txt" | cut -c1-300 | tail -20; echo "..."; tail -20 "$O/hang-$1-log.txt" | cut -c1-300
  quit
}

# opened NAME: waits for the window, and four seconds more for what is in it
opened() {
  local start=$SECONDS
  until [ "$(windows)" -ge 1 ] 2> /dev/null; do
    [ $((SECONDS - start)) -ge 20 ] && { hangs "$1"; return 1; }
    sleep 0.5
  done
  echo "$1: a window after about $((SECONDS - start)) s"; sleep 4
}

# app NAME [SONG]: opened as the Finder does it, and what it says is kept
app() {
  local name=$1; shift
  limit 30 open --stdout "$O/app-$name.txt" --stderr "$O/app-$name.txt" "$@"; echo "open ends with $?"
  opened "$name"
}
end() { echo "Patina runs: $(count)"; [ -f "$O/app-$1.txt" ] && cat "$O/app-$1.txt"; quit; }

swiftc -O "$LAB/hand.swift" -o "$O/hand" || exit 1
echo "the screen is $("$O/hand" screen) points wide; macOS $(sw_vers -productVersion)"
# (if this script itself needs a permission, that shows here and isn't taken for Patina's)
echo "Finder and System Events answer: $(limit 20 osascript -e 'tell application "Finder" to get name of desktop'), $(events 'get name of first process')"
sleep 1; before=$(questions); echo "questions on the screen before anything: ${before:-none}"; shot start

A="$HOME/after"; mkdir -p "$A"; cd "$A" || exit 1
ditto "$NEW" "$A/Patina.app"
"$register" -f "$A/Patina.app"
cp "$LAB/after.song" first.song; cp "$LAB/another.song" .
mkdir -p "$HOME/Music/Patina/patches"
printf 'cutoff 500\n' > "$HOME/Music/Patina/patches/user-1.patch"
printf 'bpm 120\ntrack a patch=user-1\n(A2:1 C3:1)x8\n' > mine.song

ten_seconds() {
  say "1. the first ten seconds: a song on the desktop is double-clicked, Space five seconds later (or once there is a window)"
  cp "$LAB/another.song" "$HOME/Desktop/the-long-way-home.song"; sleep 4
  IFS=', ' read -r X Y <<< "$(lies the-long-way-home.song)"
  echo "it lies at $X $Y"
  "$O/hand" move $X $Y; sleep 1; shot ten-00
  clock; "$O/hand" double $X $Y
  local there="" struck="" start=$SECONDS
  while [ $((SECONDS - start)) -lt 13 ] || { [ -z "$there" ] && [ $((SECONDS - start)) -lt 20 ]; }; do
    [ -z "$there" ] && [ "$(windows)" -ge 1 ] 2> /dev/null && there=$(since)
    if [ -z "$struck" ] && [ -n "$there" ] && [ $((SECONDS - start)) -ge 5 ]; then
      if key 49; then struck=$(since); else struck="no key, a question at $(since)"; fi
    fi
    shot "ten-$(since)"; sleep 0.4
  done
  echo "a window after ${there:-no} s, Space after ${struck:-no} s; Patina runs: $(count)"
  [ -n "$there" ] || { hangs double-click; return; }
  echo "in front: $(events 'get name of first process whose frontmost is true')"
  echo "the windows on the screen:"; limit 10 "$O/hand" windows all
  quit
}

drop() {
  say "2. a song is dragged from the desktop into the window of a Patina without a song"
  cp "$LAB/after.song" "$HOME/Desktop/first.song"
  app panel "$A/Patina.app" || return
  events 'set position of window 1 of process "Patina" to {0, 30}'
  events 'set size of window 1 of process "Patina" to {1000, 640}'; sleep 1
  echo "it lies at $(lies first.song); the window: $(events 'get {position, size} of window 1 of process "Patina"')"
  IFS=', ' read -r X Y <<< "$(lies first.song)"
  if [ -n "$Y" ]; then
    shot drop-1-before
    "$O/hand" move $X $Y; sleep 0.5; "$O/hand" down $X $Y; sleep 0.5
    "$O/hand" drag $X $Y 400 400; sleep 1; "$O/hand" drag 400 400 420 420; sleep 1; shot drop-2-over-it
    "$O/hand" up 420 420; sleep 5
    shot drop-3-dropped
  fi
  say "2b. a double-click on another song on the desktop, while Patina is open"
  IFS=', ' read -r X Y <<< "$(lies the-long-way-home.song)"
  echo "it lies at $X $Y; Patina is $(pgrep -x Patina | tr '\n' ' ')"
  "$O/hand" double $X $Y; sleep 6
  shot double-click-while-open
  echo "Patina is $(pgrep -x Patina | tr '\n' ' '); in front: $(events 'get name of first process whose frontmost is true')"
  end panel
}

midi() {
  say "3. a double-click on a MIDI file: it waits, Space plays it, Space stops it"
  limit 60 ./Patina.app/Contents/MacOS/Patina --play another.song --export-midi "$HOME/Desktop/tune.mid"; sleep 4
  IFS=', ' read -r X Y <<< "$(lies tune.mid)"
  echo "it lies at $X $Y"
  "$O/hand" double $X $Y; sleep 8; shot midi-0-double-click
  echo "after the double-click Patina runs: $(count); in front: $(events 'get name of first process whose frontmost is true')"
  if [ "$(count)" = 0 ]; then
    echo "(another program has .mid files here, so this is Open with ... Patina)"
    app midi -a "$A/Patina.app" "$HOME/Desktop/tune.mid" || return
  else
    opened midi || return
  fi
  shot midi-1-waits
  front; key 49; sleep 4; shot midi-2-plays
  key 49; sleep 2; shot midi-3-stands
  end midi
}

long_song() {
  say "4. a song that takes long to read, while another one plays"
  printf 'bpm 120\ntrack pad patch=aurora\n([C3 G3 C4 E4]:4)x300\nbounce b from 0..1200 tracks=pad\ntrack mem sample=@b slice=1 vel=1\n>6 0\n' > long.song
  clock; limit 120 ./Patina.app/Contents/MacOS/Patina --play long.song --export-midi long.mid
  echo "reading it alone takes $(since) s"
  app long another.song || return
  front; key 49; sleep 3
  clock; limit 30 open long.song; sleep 1; shot "long-1-opening-$(since)"
  sleep 2; shot "long-2-opening-$(since)"
  sleep 30; shot long-3-it-is-there
  end long
}

somebody_else() {
  say "5. somebody else saves the file, thirty seconds after Space; then another song, while this one plays"
  app else first.song || return
  front; key 49; sleep 30
  sed 's/A1 A1 A2 A1 |/A1 C2 A2 D2 |/' first.song > new.song && mv new.song first.song
  sleep 2; shot after-3-somebody-else
  sleep 4; shot after-4-it-goes-on
  limit 30 open another.song; sleep 6
  shot after-5-another-song
  end else
}

own_sound() {
  say "6. a song with a sound that the window has saved, from a terminal, and opened in the Finder"
  limit 60 ./Patina.app/Contents/MacOS/Patina mine.song --render x.wav
  app own mine.song || return
  shot after-6-own-sound
  end own
}

no_songs() {
  say "7. Patina is open without a song, and gets things that aren't songs, or not yet"
  app not "$A/Patina.app" || return
  shot after-7-the-panel
  front; for k in 49 12 14 17; do key $k; done; sleep 1
  shot after-19-space-holds-a-chord
  key 49; sleep 1
  printf 'RIFF' > take.wav
  limit 30 open -a "$A/Patina.app" take.wav; sleep 3
  shot after-8-not-a-song
  printf 'bpm 120\ntrack a patch=nobody-has-this\nC4:4\n' > slip.song
  limit 30 open slip.song; sleep 3
  shot after-9-a-slip
  end not
}

changed_sound() {
  say "8. a sound is changed on the panel, and then a song is opened"
  app changed "$A/Patina.app" || return
  IFS=', ' read -r X Y WIDE HIGH <<< "$(events 'get {position, size} of window 1 of process "Patina"')"
  front; "$O/hand" wheel $((X + WIDE / 2)) $((Y + HIGH * 36 / 100)) -6; sleep 1
  shot after-13-a-changed-sound
  limit 30 open another.song; sleep 5
  shot after-14-it-is-saved-first
  ls -l "$HOME/Music/Patina/patches"; grep cutoff "$HOME/Music/Patina/patches/"*.patch
  end changed
}

pulled_note() {
  say "9. a note is pulled, and an editor that has the text from before saves it"
  printf 'bpm 120\ntrack a additive release=0.05\n(A3:4)x16\n' > one.song; cp one.song editor.txt
  app pulled one.song || return
  IFS=', ' read -r X Y WIDE HIGH <<< "$(events 'get {position, size} of window 1 of process "Patina"')"
  SCREEN=$("$O/hand" screen); front; sleep 1
  # (the beat 9 of 64, in the third A3, as in the picture's own test on a Mac)
  px=$((X + 92 + 9 * (WIDE - 132) / 64)); py=$((Y + (92 + HIGH - 36) / 2))
  "$O/hand" wheel $px $py 10; sleep 2
  shot after-15-close
  py=$(python3 "$LAB/aim.py" "$O/after-15-close.png" $px $py $SCREEN) || echo "no note: $py"
  "$O/hand" down $px $py; "$O/hand" drag $px $py $px $((py - 60)); sleep 0.5; "$O/hand" up $px $((py - 60)); sleep 1
  echo "after the pull the file says: $(sed -n 3p one.song)"
  sed 's/bpm 120/bpm 100/' editor.txt > one.song; sleep 2
  shot after-16-saved-without-the-pull
  echo "after the save: $(sed -n 1p one.song), $(sed -n 3p one.song)"
  key 6 cmd shift; sleep 2
  shot after-17-brought-back
  echo "after Shift-Cmd-Z: $(sed -n 1p one.song), $(sed -n 3p one.song)"
  end pulled
}

a_voice() {
  say "10. a song with a recorded voice, from a terminal"
  ./Patina.app/Contents/MacOS/Patina --say "HH-AH-L-OW1 W-ER1-L-D" --out take.wav > /dev/null
  printf 'bpm 90\ntrack lead vocal=take.wav\ntrack bass patch=sunbass\n(A1:1 E2:1)x8\n' > sung.song
  ./Patina.app/Contents/MacOS/Patina sung.song > "$O/app-voice.txt" 2>&1 &
  opened voice || return
  front; key 49; sleep 2; shot after-18-a-voice
  end voice
}

at_once() {
  say "11. --play from a terminal: it starts at once, and Space stops it"
  ./Patina.app/Contents/MacOS/Patina --play first.song > "$O/app-play.txt" 2>&1 &
  opened play || return
  shot after-12-play
  front; key 49; sleep 3; shot after-12-play-stopped
  end play
}

with_words() {
  say "12. open Patina.app --args SONG --surface, which brought no window with live/with-main"
  limit 30 open --stdout "$O/app-words.txt" --stderr "$O/app-words.txt" "$A/Patina.app" --args "$A/first.song" --surface
  opened words || return
  shot after-20-with-words
  end words
}

released() {
  B="$HOME/before"; mkdir -p "$B"; cd "$B" || return
  curl -fsSL -o app.zip https://github.com/SauersML/patina/releases/download/v0.1.1/Patina-app-macos.zip
  ditto -x -k app.zip .
  old=./Patina.app/Contents/MacOS/Patina
  cp "$LAB/before.song" first.song; cp "$A/mine.song" .

  say "0.1.1: a double-click on first.song"
  "$register" -f "$B/Patina.app"
  limit 20 open first.song; echo "open ends with $?"
  sleep 4; echo "Patina runs: $(count)"
  shot before-1-double-click
  quit

  say "0.1.1: first.song --watch, and its file is saved twenty seconds later"
  $old first.song --watch > watch.txt 2>&1 &
  if opened old-watch; then
    shot before-2-plays
    sleep 14; echo "(saved)" >> watch.txt
    sed 's/bpm 122/bpm 140/' first.song > new.song && mv new.song first.song
    sleep 5; front; key 49; sleep 2
    shot before-3-saved-after-the-end
  fi
  cat watch.txt; quit

  say "0.1.1: --surface"
  limit 20 $old first.song --surface

  say "0.1.1: the song as TextEdit saves it when nobody has chosen plain text"
  limit 20 textutil -convert rtf first.song -output formatted.song
  limit 20 $old formatted.song --render x.wav

  say "0.1.1: a sound that the window has saved, in a song that a terminal starts"
  limit 30 $old mine.song --render x.wav
  "$register" -u "$B/Patina.app"
}

# (SCENES="ten_seconds drop": only those)
all="ten_seconds drop midi long_song somebody_else own_sound no_songs changed_sound pulled_note a_voice at_once with_words"
for scene in ${SCENES:-$all}; do
  # (one that is left over would take the next song for itself, and one hang would look like many)
  if [ "$(count)" != 0 ]; then
    echo; echo "LEFT OVER before $scene: $(pgrep -x Patina | tr '\n' ' ')"; quit
    [ "$(count)" = 0 ] || echo "IT CAN'T BE ENDED, so what follows says nothing: $(ps -o pid=,stat=,etime= -p "$(pgrep -x Patina | head -1)")"
  fi
  $scene
done
"$register" -u "$A/Patina.app"
[ -n "$SCENES" ] || released
exit 0
