#!/usr/bin/env bash
# The oscillator fix: does it pass every test, do its tests fail on the old code, and how does it sound? pairs.sh OUT
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); top=$(git rev-parse --show-toplevel); here=$top/lab/whiskers
before=e371226; after=edc3242
for side in before after; do
  [ -d "$out/$side" ] || git -C "$top" worktree add -q --detach "$out/$side" "${!side}"
done
# the new tests on the old oscillator: all three must fail
[ -d "$out/old" ] || git -C "$top" worktree add -q --detach "$out/old" $before
sed '/^#\[cfg(test)\]/,$d' "$out/before/src/oscillator.rs" > "$out/old/src/oscillator.rs"
sed -n '/^#\[cfg(test)\]/,$p' "$out/after/src/oscillator.rs" >> "$out/old/src/oscillator.rs"
# (one target folder for two checkouts: cargo takes them for the same package and rebuilds only what is newer than
# the last build, so without the touch the second run can test the first one's code)
run() { (cd "$out/$1" && shift && find . -name '*.rs' -exec touch {} + && CARGO_TARGET_DIR=$out/target cargo test --release --no-default-features "$@") 2>&1; }
{ run old --lib -- high_notes_do_not_whistle a_synced_pulse_rounds a_last_bit_does_not || true; } | tee "$out/tests-old.txt" | tail -40
{ run after || true; } | tee "$out/tests-after.txt" | tail -60
for side in before after; do
  (cd "$out/$side" && CARGO_TARGET_DIR=$out/target-$side cargo build --release --no-default-features --example bounce)
  play() { (cd "$out/$side" && "$out/target-$side/release/examples/bounce" "$1" "$out/$2-$side.wav" --no-normalize "${@:3}"); }
  for s in "$here"/*.song; do play "$s" "$(basename "$s" .song)"; done
  play songs/first-light.song 4-first-light --range 64..96
done
ls -l "$out"/*.wav
