#!/bin/bash
# the engines' own code on made-up singers and real takes
began=$(date +%s)
cd "$(dirname "$0")"
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 UNTIL=$((began + ${LIMIT:-740}))
W=${WORK:-$PWD/w}; mkdir -p $W/voc
(cd eng && CARGO_TARGET_DIR=$W/t cargo build -q --release 2>&1 | grep -A8 '^error' | head -40)
echo "built after $(($(date +%s) - began)) s"
for i in $(seq 14); do
  [ -s $W/voc/v.zip ] && unzip -tqq $W/voc/v.zip && break
  curl -sSfL -m 100 -o $W/voc/v.zip "https://zenodo.org/api/records/5578807/files/vocadito.zip/content" \
    || curl -sSfL -m 100 -o $W/voc/v.zip "https://zenodo.org/records/5578807/files/vocadito.zip?download=1" || sleep 10
done
(cd $W/voc && unzip -q -o v.zip)
V=$(dirname "$(find $W/voc -type d -name Audio -not -path '*__MACOSX*' | head -1)")
echo "takes after $(($(date +%s) - began)) s"
uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python both.py $W/t/release/eng "$V" $TAKES
echo "all after $(($(date +%s) - began)) s"
