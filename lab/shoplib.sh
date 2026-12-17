# shoplib.sh: lab only, read by order.sh on the Mac that stays. $TOOLS stays from round to round, $OUT is this round's,
# $UP is what gets put up.
CPU=$(uname -m | sed 's/arm64/aarch64/')-apple-darwin
# (there is no cache for an Intel Mac, and the whole program at once takes it half an hour)
[ "$CPU" = x86_64-apple-darwin ] && PROFILE=${PROFILE:-fast}
PROFILE=${PROFILE:-release}
say() { echo "$(date -u +%H:%M:%S) == $*"; }

# The camera and the hand, if they have changed
tools() {
  local t
  for t in camera puppet; do
    if ! cmp -s "lab/$t.swift" "$TOOLS/$t.swift"; then
      say "builds the $t"
      swiftc -O "lab/$t.swift" -o "$TOOLS/$t" 2>&1 | grep -A3 "error:"
      [ "${PIPESTATUS[0]}" = 0 ] || return 1
      cp "lab/$t.swift" "$TOOLS/$t.swift"
    fi
    cp "$TOOLS/$t" "$OUT/$t"
  done
}

# ffmpeg as a finished file: Homebrew would have to build it on an Intel Mac
ff() {
  export PATH="$TOOLS/bin:$PATH"
  command -v ffmpeg > /dev/null && return 0
  "$TOOLS/py/bin/pip" install --quiet imageio-ffmpeg || return 1
  mkdir -p "$TOOLS/bin"
  ln -sf "$("$TOOLS/py/bin/python" -c 'import imageio_ffmpeg; print(imageio_ffmpeg.get_ffmpeg_exe())')" "$TOOLS/bin/ffmpeg"
  ffmpeg -hide_banner -version | head -1
}

# cut FOLDER TO TITLE LINE: the film from what was filmed there
cut_it() {
  "$TOOLS/py/bin/python" -u lab/cut.py "$1" "$3" "$4" assets/fonts/BarlowSemiCondensed-Medium.ttf
  mkdir -p "$2"
  cp -R "$1/patina-film.mp4" "$1/stills" "$1"/sheet-*.jpg "$2/"
}

# Patina with eyes, if anything it is made of has changed. Then $APP is the program
app() {
  local key
  key=$( (git ls-tree HEAD | grep -v '[[:space:]]\(lab\|docs\|\.github\)$'; git rev-parse HEAD:lab/eyes.py; echo "$PROFILE") | shasum)
  APP="$TOOLS/app/Patina.app/Contents/MacOS/Patina"
  if [ "$(cat "$TOOLS/app.key" 2>/dev/null)" != "$key" ]; then
    say "builds Patina"
    python3 -I lab/eyes.py || return 1
    cargo build --profile "$PROFILE" --bin patina --target "$CPU" 2>&1 | grep -v "Compiling\|Fresh" | tail -40
    [ "${PIPESTATUS[0]}" = 0 ] || return 1
    mkdir -p "$TOOLS/app"
    bash lab/app.sh "$TOOLS/app" "target/$CPU/$PROFILE/patina" || return 1
    echo "$key" > "$TOOLS/app.key"
  fi
  say "Patina is ready"
}

# wire_up: the way to the players, who are somewhere else; waits until they are there. wire_down afterwards, always.
# (Nothing of the folder `wire` is ever printed or put up.)
wire_up() {
  export WIRE_WORK="$RUNNER_TEMP/wire/work"
  say "the wire"
  "$TOOLS/py/bin/python" lab/wire.py up "$WIRE_WORK" --key "$RUNNER_TEMP/wire/key" --wait "${1:-900}" && export PLAYERS=real
}
wire_down() {
  "$TOOLS/py/bin/python" lab/wire.py down "$RUNNER_TEMP/wire/work"
}

# minute TITLE LINE: film lab/minute.py, cut it, put it up. A minute that has stopped gives no film
minute() {
  say "the minute"
  python3 -u lab/minute.py "$OUT" "$APP"
  cp "$OUT/marks.json" "$OUT/app.txt" "$OUT/versions.txt" "$OUT/hand.txt" "$OUT/lark.txt" "$OUT/wren.txt" "$OUT"/*.song "$UP/"
  gzip -c "$OUT/eyes.txt" > "$UP/eyes.txt.gz"
  if [ ! -s "$OUT/film.mov" ]; then
    say "NO FILM of it; what Patina said:"; tail -20 "$OUT/app.txt"
    [ -s "$OUT/stopped.mov" ] && ffmpeg -v error -y -sseof -1.5 -i "$OUT/stopped.mov" -frames:v 1 -q:v 4 "$UP/stopped.jpg"
    return 1
  fi
  say "the cut"
  cut_it "$OUT" "$UP" "$1" "$2"
  say "done"
}

# The finished film taken apart, for somebody who hasn't worked on it (wishlist-whale's watch.py)
watch() {
  say "somebody else's look at it"
  "$TOOLS/py/bin/python" -u lab/watch.py "$OUT" > /dev/null 2> "$OUT/watch-errors.txt" || tail -5 "$OUT/watch-errors.txt"
  cp -R "$OUT/watch" "$UP/"
}
