# The macros on the third push: the library's tests, the plug-in's, and one deliberate fault for each new place, which has to turn its test red.
set -u
mkdir -p out; bad=0
git rev-parse HEAD~1
cargo test --lib --no-fail-fast > out/tests.txt 2>&1 || bad=1
grep -E "^error|^warning: unused|^test result|FAILED|panicked at" -A5 out/tests.txt | head -120
grep -qE "^error" out/tests.txt && exit 1
cargo test --test doc_songs > out/doc.txt 2>&1 || bad=1
grep -E "^error|^test result|FAILED|panicked at" -A3 out/doc.txt | head -20
fault() { # NAME FILE TEST OLD NEW
  cp "$2" /tmp/kept.rs
  python3 - "$2" "$4" "$5" <<'P' || exit 9
import sys
p, old, new = sys.argv[1:]; s = open(p).read(); assert s.count(old) == 1, (s.count(old), old)
open(p, "w").write(s.replace(old, new))
P
  if cargo test --lib "$3" > out/fault-$1.txt 2>&1; then echo "FAULT $1: green, not noticed"; bad=1; else echo "FAULT $1:"; grep -E "^error|panicked at|^test result" -A2 out/fault-$1.txt | cut -c1-300 | head -8; fi
  cp /tmp/kept.rs "$2"
}
fault jumps src/host_params.rs a_macro_comes_in_without_a_click "if is_macro || !glides(param) {" "if is_macro || !glides(param) || param != Param::Cutoff {"
fault wheel src/host_params.rs a_macro_comes_in_without_a_click "        vm.macros_come_in();
" ""
fault shelf src/shelf.rs shelf "wiring.text(&wiring.starts())" "wiring.macros().count()"
fault lane src/song.rs synth "param.macro_slot().is_none() && param.apply_to_params(" "param.apply_to_params("
fault room src/logic.rs a_recording_leaves_its_macros_room_behind "!is_send(p) && !(*channel == 0 && is_over_all(p))" "*channel < u16::MAX || is_send(p)"
fault state src/logic.rs a_macro_comes_along "own && is_voice(p) && in_a_patch(p)" "own && in_a_patch(p)"
cargo test --no-default-features --features plugin --lib --no-fail-fast > out/plugin.txt 2>&1 || bad=1
grep -E "^error|^test result|FAILED|panicked at" -A3 out/plugin.txt | head -30
exit $bad
