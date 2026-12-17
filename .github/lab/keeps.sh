#!/usr/bin/env bash
# Somebody keeps the door of a song for two minutes. Where it is goes to door.txt. On Windows a second one has its
# folder where everybody may go, as a control.
set -eu
keep() {
  echo 'C4:1' > "$RUNNER_TEMP/$1.song"
  sleep 120 | PATINA_DOOR_SONG="$RUNNER_TEMP/$1.song" cargo test --no-default-features --test live_door \
    another_process -- --exact --nocapture > "$RUNNER_TEMP/$1.txt" 2>&1 &
  for _ in $(seq 60); do grep -q '<mine>' "$RUNNER_TEMP/$1.txt" && break; sleep 1; done
  grep '<mine>' "$RUNNER_TEMP/$1.txt"
}
where() { find "$1" ! -name '*.*' ! -name moment ! -name doors; }
case "$RUNNER_OS" in
  Linux) keep y; where "$HOME/.local/state/patina/doors" > "$RUNNER_TEMP/door.txt" ;;
  macOS) keep y; where "$HOME/Library/Application Support/Patina/doors" > "$RUNNER_TEMP/door.txt" ;;
  Windows)
    keep y; where "$LOCALAPPDATA/Patina/doors" > "$RUNNER_TEMP/door.txt"
    mkdir -p /c/Users/Public/open
    LOCALAPPDATA='C:\Users\Public\open' keep z; where /c/Users/Public/open/Patina/doors > "$RUNNER_TEMP/open.txt" ;;
esac
cat "$RUNNER_TEMP/door.txt"; [ "$(wc -l < "$RUNNER_TEMP/door.txt")" -eq 1 ]
