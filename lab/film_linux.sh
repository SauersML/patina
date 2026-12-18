#!/bin/bash
# film_linux.sh trial 0 UP | wire N | take N UP: lab only. One real take on a Linux screen. `wire` brings up the window's end and waits until the other side is
# there. `take` waits for the players' sign, films, takes the wire down, and puts what may be seen into UP.
# The sign is "RUN N" in the file `go` on the branch lab/rack-ranger-go: the players have read their page.
N=$2; UP=$3; O=$RUNNER_TEMP/out/$N; WIRE=$RUNNER_TEMP/wire
export WIRE_WORK=$WIRE/work
say() { echo "$(date -u +%H:%M:%S) == $*"; }
wire() { "$RUNNER_TEMP/venv/bin/python" lab/wire.py "$@"; }
# (a fault in the choreography must not cost the machine: newer scripts come from a branch of their own. Nothing that touches the key is among them)
newest() {
  if git fetch -q --depth 1 origin lab/render-rocket-scripts 2> /dev/null; then
    git checkout -q FETCH_HEAD -- lab/minute.py lab/stage.py lab/cut.py lab/heard.py lab/fits.py lab/clap.py lab/puppet_x.py lab/linux.sh && say "scripts of $(git rev-parse --short FETCH_HEAD)"
  else
    say "scripts of $(git rev-parse --short HEAD)"
  fi
}
if [ "$1" = trial ]; then
  mkdir -p "$O" "$UP"; newest
  bash lab/linux.sh "$O"
  cp -R "$O"/patina-film.mp4 "$O"/stills "$O"/*.txt "$O"/*.json "$O"/*.song "$UP/"
  say "the trial is over"; exit 0
fi
if [ "$1" = wire ]; then
  # (both machines come out of the queue when they like, so the first time it waits for 50 minutes)
  if [ "$N" = 1 ]; then
    wire up "$WIRE_WORK" --key "$WIRE/key" --wait 3000 && exit 0
  else
    # (the other side throws the last take's files away once this one has been gone for half a minute)
    sleep 65
    wire up "$WIRE_WORK" --key "$WIRE/key" --wait 75 && exit 0
    wire down "$WIRE_WORK"; sleep 65
    wire up "$WIRE_WORK" --key "$WIRE/key" --wait 600 && exit 0
  fi
  say "THE OTHER SIDE ISN'T THERE, so no take $N"; wire down "$WIRE_WORK"; exit 1
fi
mkdir -p "$O" "$UP"
say "take $N: ready, waits for the players' sign: $GITHUB_RUN_ID $N"
for i in $(seq 1 "${WAITS:-360}"); do
  git fetch -q origin lab/rack-ranger-go 2> /dev/null && [ "$(git show FETCH_HEAD:go)" = "$GITHUB_RUN_ID $N" ] && break
  [ "$i" = "${WAITS:-360}" ] && { say "NO SIGN, so no take"; wire down "$WIRE_WORK"; exit 1; }
  sleep 5
done
say "the sign is there"
newest
PLAYERS=real PRESET=medium LINE="Lark and Wren are two AI agents on another machine.|A script moves the hand." bash lab/linux.sh "$O"
wire down "$WIRE_WORK"
# (two checks by somebody who hasn't worked on it: of the raw sound, and of the finished film)
if [ -s "$O/film.mov" ]; then
  say "somebody else's ruler on the raw sound"; own=; [ "$N" = 1 ] && own=--self
  timeout -k 5 600 python3 -u lab/ruler.py "$O/film.mov" $own > "$O/ruler.txt" 2>&1 || echo "the ruler broke off"
  cat "$O/ruler.txt"
fi
[ -s "$O/patina-film.mp4" ] && { say "somebody else's look at it"; python3 -u lab/watch.py "$O" > /dev/null 2> "$O/watch-errors.txt" || tail -5 "$O/watch-errors.txt"; cp -R "$O/watch" "$UP/"; }
cp -R "$O"/patina-film.mp4 "$O"/stills "$O"/*.txt "$O"/*.json "$O"/*.song "$O"/*.csv.gz "$O"/*.flac "$UP/"
[ -s "$O/patina-film.mp4" ] || { say "NO FILM"; exit 1; }
[ -s "$O/blocks.csv.gz" ] && [ -s "$O/samples.f32" ] || { say "NO SOUND LOG, so this take doesn't count"; exit 1; }
say "done"
