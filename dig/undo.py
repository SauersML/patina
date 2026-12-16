"""Take three cures back out of the tree in argv[1]; each has a test that must notice."""
import sys
from pathlib import Path

for name, old, new in [
    ("src/piano/instrument.rs", "        self.todo.clear();\n        self.todo.extend(", "        self.todo.extend("),
    ("src/voice_manager.rs", ".for_each(|x| x.stop());", ".for_each(|_| {});"),
    ("src/inserts.rs", "if low.is_finite() {", "if low.is_finite() || true {"),
]:
    p = Path(sys.argv[1]) / name
    t = p.read_text(encoding="utf-8")
    assert t.count(old) == 1, (name, t.count(old))
    p.write_text(t.replace(old, new), encoding="utf-8")
print("three cures out")
