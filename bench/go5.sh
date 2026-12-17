#!/bin/bash
# the real takes, today's build against the branch
here="$(cd "$(dirname "$0")" && pwd)"
began=$(date +%s)
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
W=${WORK:-$PWD/w}; mkdir -p $W; O=${OUT:-$W/out}; mkdir -p $O
[ -d $W/patina ] || git clone -q https://github.com/SauersML/patina $W/patina
cd $W/patina
git fetch -q origin
for side in base:57da2757 head:${HEAD_AT:-origin/glottis/read-head}; do
  n=${side%%:*}
  git checkout -q ${side#*:}
  git log -1 --format="$n %h %s"
  CARGO_TARGET_DIR=$W/t-$n cargo build -q --release --no-default-features --example tune 2>&1 | tail -5
  [ $n = head ] && CARGO_TARGET_DIR=$W/t-$n cargo test -q --release --no-default-features --lib tune:: 2>&1 | grep -v '^$' | tail -14
done
if [ ! -s $W/voc/ok ]; then
  mkdir -p $W/voc; cd $W/voc
  curl -sSfL --retry 5 --retry-all-errors -o v.zip "https://zenodo.org/api/records/5578807/files/vocadito.zip/content" && unzip -q -o v.zip && echo ok > ok
fi
V=$(dirname "$(find $W/voc -type d -name Audio -not -path '*__MACOSX*' | head -1)")
cd $here
[ -z "$LIMIT" ] || export UNTIL=$((began + LIMIT))
echo "built after $(($(date +%s) - began)) s"
uv run -q --no-project --python 3.12 --with numpy,scipy,numba,soundfile python takes.py \
  $W/t-base/release/examples/tune $W/t-head/release/examples/tune "$V" $O ${TAKES:-16}
