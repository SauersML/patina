#!/bin/bash
# night.sh KEY_FILE: the second machine, round after round until $UNTIL. Before each it takes its own scripts anew from
# $SCRIPTS_BRANCH, so that they can be mended while it runs.
export UNTIL="${UNTIL:-1797519000}"  # 17 December, 14:50 UTC
PY="$PWD/venv/bin/python3"
"$PY" lab_wire/wire.py up far --key "$1" --wait 30000 > up.txt 2>&1 &
until grep -q "node runs" up.txt; do sleep 1; if ! kill -0 $! 2>/dev/null; then cat up.txt; exit 1; fi; done
n=0
while [ "$(date +%s)" -lt "$UNTIL" ]; do
  n=$((n + 1))
  git fetch -q --depth 1 "https://github.com/$GITHUB_REPOSITORY" "$SCRIPTS_BRANCH" 2>/dev/null && git checkout -q FETCH_HEAD -- lab_wire
  "$PY" -u lab_wire/second.py far "$n"
  sleep 2
done
"$PY" lab_wire/wire.py down far
