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

# minute TITLE LINE: film lab/minute.py, cut it, put it up
minute() {
  say "the minute"
  python3 -u lab/minute.py "$OUT" "$APP"
  if [ ! -s "$OUT/film.mov" ]; then
    say "NO FILM of it; what Patina said:"; tail -20 "$OUT/app.txt"
    say "so the first minute, with a song that is known"
    python3 -u lab/first.py "$OUT" "$APP"
  fi
  say "the cut"
  "$TOOLS/py/bin/python" -u lab/cut.py "$OUT" "$1" "$2" assets/fonts/BarlowSemiCondensed-Medium.ttf
  cp -R "$OUT/patina-film.mp4" "$OUT/stills" "$OUT/marks.json" "$OUT/app.txt" "$OUT"/sheet-*.jpg "$UP/"
  gzip -c "$OUT/eyes.txt" > "$UP/eyes.txt.gz"
  cp "$OUT"/*.song "$UP/"
  say "done"
}
