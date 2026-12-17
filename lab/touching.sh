# touching.sh: lab only, read by touch.sh and mac_touch.sh, which say how their machine moves a hand: go X Y, down X Y,
# up X Y, pull X Y TO_Y, closer X Y, farther X Y, space, only, undo, shot NAME. It needs $O, $S (the song's file) and the window at $X $Y,
# $WIDE by $HIGH, on a screen $SCREEN points wide.
#
# The song stands still while somebody saves its file; a hand holds a note; Space plays; close up a note is pulled and
# let go; Space plays from there again; it is taken back, and changed by somebody else; Space stops, and plays again.
# Then the song has two tracks, and with Shift Space plays only the upper one, and both again.
song() {
  # (a chorus hisses by itself, and nobody may hear that before the first hand)
  printf 'bpm 120\nautomate chorus_mix\n0.3\ntrack a additive release=0.05\n(A3:4)x16\n' > "$S"
}
now() { python3 -c 'import time; print(time.time())'; }
mark() { echo "$(now) $*" | tee -a "$O/marks.txt"; }
says() { mark "$1, the file says: $(sed -n 5p "$S")"; }
others() { sed "$1" "$S" > "$S.new" && mv "$S.new" "$S"; }
touching() {
  shot 1-opened
  mark "somebody else writes C4"
  others 's/A3/C4/'
  sleep 2
  mark "somebody else writes A3 again"
  others 's/C4/A3/'
  sleep 2

  # the beat 9 of 64, in the third A3, and the middle of the only band (LEFT, RIGHT, OVER, UNDER in surface/paint.rs)
  local px=$((X + 92 + 9 * (WIDE - 132) / 64)) py=$((Y + (92 + HIGH - 36) / 2)) to
  echo "the note should be at $px $py"
  py=$(python3 "$LAB/aim.py" "$O/1-opened.png" $px $py $SCREEN) || { echo "no hand: $py"; return 1; }
  echo "the hand goes to $px $py"
  go $px $py
  sleep 0.5
  mark "hand: it holds the A3"
  down $px $py
  sleep 1
  mark "hand: off"
  up $px $py
  sleep 3

  mark "Space: from the pointer"
  space
  sleep 3
  shot 2-plays
  closer $px $py
  sleep 1.5
  shot 3-close
  py=$(python3 "$LAB/aim.py" "$O/3-close.png" $px $py $SCREEN) || { echo "no hand: $py"; return 1; }
  to=$((py - 60))
  echo "close up the hand goes to $px $py"
  says "before the pull"
  down $px $py
  pull $px $py $to
  sleep 0.5
  shot 4-in-the-hand
  says "in the hand"
  mark "let go"
  up $px $to
  sleep 2.5
  says "after the pull"
  shot 5-let-go
  space
  sleep 1.5
  mark "Space: from the pulled note"
  space
  sleep 2.5
  mark "undo"
  undo
  sleep 2.5
  says "after the undo"

  mark "somebody else writes C4 while it plays"
  others 's/A3/C4/'
  sleep 3
  shot 6-somebody-else
  mark "Space: stop"
  space
  sleep 2.5
  shot 7-stopped
  mark "Space: again"
  space
  sleep 2.5

  mark "Space: stop before the two"
  space
  printf 'bpm 120\nautomate chorus_mix\n0.3\ntrack a additive release=0.05\n(A3:4)x16\ntrack b additive release=0.05\n(E5:4)x16\n' > "$S"
  farther $px $py
  sleep 2.5
  shot 8-two-tracks
  # (the last track of the file is the upper one; lanes are 112 points apart at most: MOST_LANE)
  local lane=$(((HIGH - 128) / 2))
  [ $lane -gt 112 ] && lane=112
  py=$((Y + (92 + HIGH - 36) / 2 - lane / 2))
  py=$(python3 "$LAB/aim.py" "$O/8-two-tracks.png" $px $py $SCREEN) || { echo "no hand: $py"; return 1; }
  go $px $py
  sleep 0.5
  mark "Shift-Space: only the upper track"
  only
  sleep 3
  shot 9-one-of-two
  mark "Shift-Space: both again"
  only
  sleep 3
  mark end
}
