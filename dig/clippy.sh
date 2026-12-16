#!/usr/bin/env bash
# Where clippy ends with an error, on the commit under this one: only the errors, for three choices of features, on every target.
#   JOBS=4 bash dig/clippy.sh WORKDIR     in a clone of this branch; it checks, builds no program and runs none
# Leaves WORKDIR/clippy.txt and the raw logs. Exit code 0 if clippy had its say for all three, whatever it said; 1 if one never got to patina.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE/.." || exit 1
W=${1:-../clippy-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target" CARGO_TERM_COLOR=never
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
OUT="$W/clippy.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
cargo clippy -V > "$W/version.txt" 2>&1 || { say "DID NOT RUN: no clippy here"; cat "$W/version.txt" | tee -a "$OUT"; exit 1; }
say "$(uname -srm), $(rustc -V), $(cat "$W/version.txt"), 0ce0d6a4 under $(git rev-parse HEAD)"
BAD=0
look() { # name | title | features | what goes to clippy itself
  local name=$1 title=$2 features=$3 code more=()
  shift 3
  [ "$#" -gt 0 ] && more=("clippy::")
  # (so that patina itself is looked at afresh and says everything again)
  touch src/lib.rs src/main.rs
  cargo clippy --keep-going --all-targets --no-default-features --features "$features" --message-format=json ${1:+-- "$@"} > "$W/$name.json" 2> "$W/$name.err"
  code=$?
  python3 "$HERE/clippy_errors.py" "$W" "$title" "$code" ${more[@]+"${more[@]}"} < "$W/$name.json" | tee -a "$OUT"
  # an error that isn't clippy's: a library the machine lacks, a build script that stopped
  if [ "$code" -ne 0 ]; then grep -v '^ *\(Compiling\|Checking\|Downloaded\|Downloading\|Finished\|Blocking\|Updating\|Locking\|Adding\) ' "$W/$name.err" | grep -v '^ *$' | tail -25 | cut -c1-300 | sed 's/^/    | /' | tee -a "$OUT"; fi
  if ! grep -q '"package_id": *"[^"]*patina[^"]*"' "$W/$name.json"; then say "    CLIPPY NEVER GOT TO PATINA with $features"; BAD=1; fi
}
for f in app plugin,editor au,editor; do
  n=${f/,/-}
  look "$n" "$f, as anybody would call it" "$f"
  # an error in the library hides what depends on it: once more with clippy's errors as warnings, so that every target has its turn
  look "$n-all" "$f, clippy's error lints everywhere" "$f" -A clippy::all -W clippy::correctness
done
say "=== done, exit $BAD"
exit $BAD
