#!/usr/bin/env bash
# What is left after dig/wheel.sh's songs: the time over the limit, and grid-runner track by track, for golden-ears.
#   bash dig/wheel_after.sh WORKDIR     needs WORKDIR/{old,new,target-old,target-new,keep} from dig/wheel.sh; two minutes
# Adds to WORKDIR/wheel.txt; leaves WORKDIR/keep/grid-runner-{stems-old,stems-new,events.json}. Exit code 0 if everything ran.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); W=$(cd "$1" && pwd) || exit 1
OUT="$W/wheel.txt"; BAD=0
export PATINA_CACHE=off
python3 "$HERE/wheel_over.py" "$W/keep" 2> "$W/over.err" | tee -a "$OUT"
[ "${PIPESTATUS[0]}" = 0 ] || { echo "DID NOT RUN: the time over the limit" | tee -a "$OUT"; tail -5 "$W/over.err"; BAD=1; }
for t in old new; do
  D="$W/keep/grid-runner-stems-$t"; mkdir -p "$D"
  (cd "$W/$t" && "$W/target-$t/release/examples/bounce" songs/grid-runner.song --render-stems "$D" --threads 4) > "$W/stems-$t.log" 2>&1
  [ -s "$D/acid.wav" ] && [ -s "$D/stabs.wav" ] || { echo "DID NOT RUN: grid-runner's stems, $t" | tee -a "$OUT"; tail -5 "$W/stems-$t.log"; BAD=1; }
done
(cd "$W/new" && "$W/target-new/release/examples/bounce" songs/grid-runner.song --export-events "$W/keep/grid-runner-events.json") > "$W/events.log" 2>&1
[ -s "$W/keep/grid-runner-events.json" ] || { echo "DID NOT RUN: grid-runner's events" | tee -a "$OUT"; BAD=1; }
echo "=== after the songs: exit $BAD" | tee -a "$OUT"
exit $BAD
