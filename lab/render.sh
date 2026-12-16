#!/bin/bash
# The bar at 156 BPM, the same bar dry, through a bounced reel and slices, and every drum alone.
set -uo pipefail
OUT=$PWD/out; mkdir -p "$OUT"; W=$(mktemp -d)
cargo build --release --no-default-features --example bounce 2>&1 | tee "$OUT/build.txt" | grep -E '^(error|warning)' -A12 | head -200
B=target/release/examples/bounce
[ -x $B ] || { tail -5 "$OUT/build.txt"; echo "does not build"; exit 1; }
bad=0
play() { # NAME SONG [options]
  local name=$1 song=$2; shift 2
  if "$B" "$song" "$OUT/$name.wav" "$@" > "$OUT/$name.txt" 2>&1; then echo "$name: ok"; else echo "$name: FAILED"; tail -5 "$OUT/$name.txt"; bad=1; fi
}
play bar lab/bar.song
{ cat lab/bar.song; printf 'automate beat.br_room\n0\nautomate beat.br_dust\n0\n'; } > $W/dry.song; play bar-dry $W/dry.song
{ cat lab/bar.song; printf 'automate beat.br_room\n0.45\nautomate beat.br_dust\n0.4\n'; } > $W/worn.song; play bar-room45-dust40 $W/worn.song
play slice lab/slice.song
sed 's/kit=break/kit=909/' lab/slice.song > $W/slice909.song; play slice-909 $W/slice909.song
for d in BD SD CH OH RD CR; do
  { echo 'bpm 120'; echo 'tail 1'; echo 'automate reverb_wet'; echo 0; echo 'track b kit=break gain=0.3'
    for v in 1 2 3 4 5 6 7 8 9; do echo ">$(( (v-1)*4 )) $d@$(awk "BEGIN{print $v/9}")"; done
    printf 'automate b.br_room\n0\nautomate b.br_dust\n0\n'; } > $W/$d.song
  play solo-$d $W/$d.song
done
grep -h -i warning "$OUT"/*.txt | sort | uniq -c | head -20
exit $bad
