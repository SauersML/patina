#!/bin/bash
# All of examples/humming.rs on a Linux machine: made-up singers, real mouths, the fit.
#   examples/humming.sh FOLDER      the public recordings are downloaded into it once
set -euo pipefail
cd "$(dirname "$0")/.."
data=$1
mkdir -p "$data"
if [ ! -d "$data/avp" ]; then
  curl -sSfL --retry 5 --retry-all-errors -o "$data/avp.zip" "https://zenodo.org/api/records/5036529/files/AVP_Dataset.zip/content"
  unzip -q "$data/avp.zip" -d "$data/avp.part"
  mv "$data/avp.part" "$data/avp"
fi
cargo build --release --no-default-features --example humming
target/release/examples/humming
target/release/examples/humming "$data/avp"
target/release/examples/humming --sounds "$data/avp" > "$data/sounds.csv"
python3 examples/fit_drums.py "$data/sounds.csv"
