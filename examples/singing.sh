#!/bin/bash
# All of examples/singing.rs on a Linux machine: made-up singers, real mouths, the fit.
#   examples/singing.sh FOLDER      the public recordings are downloaded into it once
set -euo pipefail
cd "$(dirname "$0")/.."
data=$1
mkdir -p "$data"
if [ ! -d "$data/avp" ]; then
  curl -sSfL --retry 5 --retry-all-errors -o "$data/avp.zip" "https://zenodo.org/api/records/5036529/files/AVP_Dataset.zip/content"
  unzip -q "$data/avp.zip" -d "$data/avp.part"
  mv "$data/avp.part" "$data/avp"
fi
cargo build --release --no-default-features --example singing
target/release/examples/singing
target/release/examples/singing "$data/avp"
target/release/examples/singing --sounds "$data/avp" > "$data/sounds.csv"
python3 examples/fit_drums.py "$data/sounds.csv"
