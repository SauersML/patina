#!/usr/bin/env bash
# The glide repair on drums + lanes: how long the 15 loudest changed songs stay over the output stage's limit, before and after.
#   JOBS=8 bash dig/over.sh WORKDIR     in a full clone; two release builds, 15 songs twice
# Leaves WORKDIR/over.txt. Exit code 0 if everything ran, whatever the verdicts.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(git -C "$HERE" rev-parse --show-toplevel)
W=${1:-$REPO/../over-work}; mkdir -p "$W/keep"; W=$(cd "$W" && pwd)
OUT="$W/over.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
OLD=f29ec9e339c44903f1195cd93f1e857e943f176d
NEW=a61644f70a63f9607d99214cd9b752fa25327e2c
export CARGO_BUILD_JOBS=${JOBS:-8} PATINA_CACHE=off
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
BAD=0
say "$OLD against $NEW"
for t in before after; do
  c=$OLD; [ $t = before ] || c=$NEW
  [ -d "$W/$t" ] || git -C "$REPO" worktree add -q --detach --force "$W/$t" "$c" || { say "DID NOT RUN: no commit $c"; exit 1; }
  (cd "$W/$t" && CARGO_TARGET_DIR="$W/target-$t" cargo build --release --no-default-features --example bounce) > "$W/build-$t.log" 2>&1
  B="$W/target-$t/release/examples/bounce"
  [ -x "$B" ] || { say "DID NOT RUN: $t does not build"; grep -A12 '^error' "$W/build-$t.log" | head -40 | tee -a "$OUT"; exit 1; }
  for s in compound-eyes drums-for-laurie drums-for-steve faster-higher hold-on human-after-all just-and-otherwise kokoro-dream \
    machine-heart perihelion prodigal-program spectral-lead strobe-engine talkbox-duet the-carrying; do
    (cd "$W/$t" && "$B" "songs/$s.song" "$W/keep/$s-$t.wav" --no-normalize --threads "$CARGO_BUILD_JOBS") > "$W/$s-$t.log" 2>&1
    [ -s "$W/keep/$s-$t.wav" ] || { say "DID NOT RUN: $s, $t"; tail -5 "$W/$s-$t.log" | tee -a "$OUT"; BAD=1; }
  done
done
python3 "$HERE/over.py" "$W/keep" 2> "$W/over.err" | tee -a "$OUT"
[ "${PIPESTATUS[0]}" = 0 ] || { say "DID NOT RUN: the time over the limit"; tail -5 "$W/over.err" | tee -a "$OUT"; BAD=1; }
[ "$(grep -c '^    PASSES\|^    TOO LOUD' "$OUT")" = 15 ] || { say "DID NOT RUN: not 15 verdicts"; BAD=1; }
say "=== done, too loud: $(grep -c '^    TOO LOUD' "$OUT"), exit $BAD"
exit $BAD
