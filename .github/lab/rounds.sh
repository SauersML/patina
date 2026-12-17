#!/usr/bin/env bash
# The door's tests again and again. On Windows also the commit before the last one of the branch, to compare.
one() {
  exe=$(cargo test --no-default-features --test live_door --no-run 2>&1 | sed -n 's/.*(\(.*\)).*/\1/p' | tail -1 | tr '\\' '/')
  bad=0
  for i in $(seq "$2"); do
    "$exe" "$3" > "$RUNNER_TEMP/again.txt" 2>&1 || { bad=$((bad+1)); grep -A3 panicked "$RUNNER_TEMP/again.txt" | cut -c1-300; }
  done
  echo "$1: $bad of $2 rounds failed"; tail -3 "$RUNNER_TEMP/again.txt"
}
if [ "$RUNNER_OS" = Windows ]; then
  cp src/live/door.rs "$RUNNER_TEMP/new.rs"; git show HEAD~2:src/live/door.rs > src/live/door.rs
  one "before" 60 ten_at_once; cp "$RUNNER_TEMP/new.rs" src/live/door.rs; touch src/live/door.rs; git status --short
  one "after" 60 ten_at_once
fi
one "all of them" 15 ""
exit $bad
