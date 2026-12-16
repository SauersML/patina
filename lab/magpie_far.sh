set -u
bad=0
cargo test --lib -- a_send macros:: || bad=1
# the fault: a send lands at once, whatever sounds
python3 - <<'PY'
import pathlib
p = pathlib.Path("src/voice_manager.rs")
t = p.read_text()
old = "if self.fresh || self.strokes || since"
assert t.count(old) == 1
p.write_text(t.replace(old, "if true || self.fresh || self.strokes || since"))
PY
# (the track comes first in the test: let only the macro's half run)
python3 - <<'PY'
import pathlib
p = pathlib.Path("src/voice_manager/tests.rs")
t = p.read_text()
assert t.count("for channel in [TRACK, 0] {") == 1
p.write_text(t.replace("for channel in [TRACK, 0] {", "for channel in [0] {"))
PY
if cargo test --lib -- a_send_glides_under_a_note; then echo "FAULT NOT SEEN"; bad=1; else echo "fault seen"; fi
exit $bad
