#!/usr/bin/env bash
# Red main: how far off a loud bowed plate is after a bend, second by second, with three rulers; then the two tuning tests
# with the new ruler, on a player who undoes the bend (one must fail), and as they are on main.
#   JOBS=4 bash dig/red.sh WORKDIR     in a full clone; one debug test build and three rebuilds of patina alone, a few minutes
set -u
cd "$(dirname "$0")/.." || exit 1
W=${1:-../red-work}; mkdir -p "$W"; W=$(cd "$W" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-4} CARGO_TARGET_DIR="$W/target"
OUT="$W/result.txt"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
BAD=0
MAIN=5169b14b5d049fc8cb45e1e5c650ebd170c42998
T="a_loud_bowed_note_keeps_its_bend a_loud_low_note_is_bowed_in_tune"
# name | filters | the tests that must fail (`?`: whatever comes out)
check() {
  touch src/lib.rs src/plate/mod.rs
  cargo test --no-default-features --lib -- $2 --nocapture --test-threads 1 > "$W/$1.log" 2>&1
  if ! grep -q '^test result' "$W/$1.log"; then
    say "DID NOT RUN: $1"; grep -A12 '^error' "$W/$1.log" | head -60 | tee -a "$OUT"; BAD=1; return
  fi
  grep -o 'BEND .*' "$W/$1.log" | tee -a "$OUT"
  local got
  got=$(sed -n '/^failures:$/,$p' "$W/$1.log" | sed -n 's/^    plate::tests:://p' | sort -u | xargs)
  say "$1: $(grep '^test result' "$W/$1.log") | failing: ${got:-none}"
  grep '[0-9] cents$' "$W/$1.log" | grep -v BEND | sed 's/^/    /' | tee -a "$OUT"
  if [ "$3" != "?" ] && [ "$got" != "$3" ]; then say "    NOT AS EXPECTED, wanted: ${3:-none}"; BAD=1; fi
}
say "$(uname -srm), $(rustc -V)"
check new-ruler "how_the_bend_settles $T" ""
python3 - <<'EOF' || { say "DID NOT RUN: the line is not there"; BAD=1; }
p = "src/plate/mod.rs"
t = open(p, encoding="utf-8").read()
line = "                q.bows.iter_mut().for_each(|b| b.want *= hz / q.hz);\n"
assert t.count(line) == 1
open(p, "w", encoding="utf-8").write(t.replace(line, ""))
EOF
check new-ruler-old-player "$T" "a_loud_bowed_note_keeps_its_bend"
git show "$MAIN:src/plate/mod.rs" > src/plate/mod.rs
check as-on-main "$T" "?"
git checkout -q -- src/plate/mod.rs
say "for bug-badger: result.txt"
say "=== done, bad: $BAD"
exit $BAD
