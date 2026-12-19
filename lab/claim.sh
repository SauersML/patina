#!/bin/bash
# claim.sh: lab only. Several kinds of Mac wait for the same work, and the first that comes does it. This one says `mine=yes` if it can
# draw Patina's window (Metal) and none of the others has begun before it; else it goes home at once.
no() { echo "$*"; echo "mine=no" >> "$GITHUB_OUTPUT"; exit 0; }
sw_vers -productVersion; uname -m; sysctl -n hw.ncpu
cd "$RUNNER_TEMP" || exit 1
echo 'import Metal
print(MTLCreateSystemDefaultDevice()?.name ?? "none")' > gpu.swift
gpu=$(swiftc gpu.swift -o gpu 2> gpu.txt && ./gpu || tail -3 gpu.txt)
echo "graphics: $gpu"
[ -n "$gpu" ] && [ "$gpu" != none ] || no "no graphics here, so no window"

runs() { gh api "repos/$GITHUB_REPOSITORY/actions/runs?status=in_progress&per_page=100" --jq \
  '.workflow_runs[]|select(.name|startswith("lab shop"))|.id'; }
began() { gh api "repos/$GITHUB_REPOSITORY/actions/runs/$1/jobs" --jq '[.jobs[]|select(.status=="in_progress")|.started_at]|min // empty'; }
# (looked at twice: one that goes home at once is not in the way)
for look in 1 2; do
  mine=$(began "$GITHUB_RUN_ID"); first=
  for id in $(runs); do
    [ "$id" = "$GITHUB_RUN_ID" ] && continue
    theirs=$(began "$id")
    [ -n "$theirs" ] || continue
    if [[ "$theirs" < "$mine" ]] || { [ "$theirs" = "$mine" ] && [ "$id" -lt "$GITHUB_RUN_ID" ]; }; then first=$id; fi
  done
  [ -z "$first" ] && break
  [ $look = 1 ] && sleep 45
done
[ -z "$first" ] || no "run $first has begun before this one"
echo "this Mac takes it"
echo "mine=yes" >> "$GITHUB_OUTPUT"
