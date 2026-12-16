# The library's tests, then the same two tests with the repair taken out in two places (both have to be red), then sounds loaded under a held note.
set -u
mkdir -p out; bad=0
git rev-parse HEAD~1
cargo test --lib --no-fail-fast > out/tests.txt 2>&1 || bad=1
grep -E "^error|^test result|FAILED|panicked at" -A3 out/tests.txt | head -60
fault() { # NAME OLD NEW
  cp src/host_params.rs /tmp/kept.rs
  python3 - "$2" "$3" <<'P' || exit 9
import sys
p = "src/host_params.rs"; s = open(p).read(); assert s.count(sys.argv[1]) == 1, sys.argv[1]
open(p, "w").write(s.replace(sys.argv[1], sys.argv[2]))
P
  if cargo test --lib a_macro_comes_in_without_a_click > out/fault-$1.txt 2>&1; then echo "FAULT $1: green, not noticed"; bad=1; else echo "FAULT $1:"; grep -E "^error|panicked at" -A2 out/fault-$1.txt | head -6; fi
  cp /tmp/kept.rs src/host_params.rs
}
fault jumps "if is_macro || !glides(param) {" "if is_macro || !glides(param) || param != Param::Cutoff {"
fault wheel "        vm.macros_come_in();
" ""
cp lab/macro_jump.rs examples/
cargo build --release --no-default-features --features plugin --example macro_jump > out/build-jump.txt 2>&1 || { grep -E '^error' -A8 out/build-jump.txt | head -40; bad=1; }
target/release/examples/macro_jump 4 > out/macro_jump.tsv || bad=1
grep -E "^(macro|plain)" out/macro_jump.tsv
exit $bad
