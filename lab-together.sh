#!/bin/bash
# two speakers of CMU ARCTIC, the same sentences, and vocadito's sung takes
set -u
B=$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/release/examples/together
mkdir -p public && cd public
U=http://festvox.org/cmu_arctic/cmu_arctic
get() { [ -s "$2" ] || curl -sSfL --retry 2 -o "$2" "$1" || echo "could not fetch $1"; }
P=()
for i in $(seq -w ${SAID:-1 40}); do
  for s in bdl slt rms; do
    get $U/cmu_us_${s}_arctic/wav/arctic_a00$i.wav $s$i.wav
    get $U/cmu_us_${s}_arctic/lab/arctic_a00$i.lab $s$i.lab
  done
  P+=(bdl$i slt$i slt$i rms$i rms$i bdl$i)
done
if [ -z "${NO_SUNG:-}" ] && ! [ -s 40.wav ]; then
  curl -sSfL --retry 2 -o v.zip "https://zenodo.org/api/records/5578807/files/vocadito.zip/content" && unzip -q v.zip -d v || echo "could not fetch vocadito"
  for i in $(seq 40); do
    [ -s "v/Audio/vocadito_$i.wav" ] || continue
    mv "v/Audio/vocadito_$i.wav" "$i.wav"
    mv "v/Annotations/Notes/vocadito_${i}_notesA1.csv" "$i.notes.csv"
  done
fi
[ -s 20.wav ] && $B sung $(seq -f %g.wav ${SUNG:-1 20}) > sung.txt 2>&1 &
$B said "${P[@]}"
wait
cat sung.txt 2>/dev/null || echo 'no sung takes here'
