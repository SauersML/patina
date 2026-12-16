"""Take cures back out of the tree in argv[1]; each has a test that must notice.
argv[2]: `cures` for four single ones, `panic` for the panic and all-notes-off as they were before this line."""
import sys
from pathlib import Path

CURES = [
    ("src/piano/instrument.rs", "        self.todo.clear();\n        self.todo.extend(", "        self.todo.extend("),
    ("src/voice_manager.rs", ".for_each(|x| x.stop());", ".for_each(|_| {});"),
    ("src/inserts.rs", "if low.is_finite() {", "if low.is_finite() || true {"),
    ("src/xmod.rs", "        self.known = 0;\n        self.lp", "        self.known = self.buf.len();\n        self.lp"),
]
PANIC = [
    ("src/voice_manager.rs", """        self.set_sustain_pedal(false);
        for note in 0..128 {
            self.note_off(note);
        }
""", """        self.set_sustain_pedal(false);
        self.set_song_pedal(false);
        for note in 0..128 {
            if self.hands.holds(note) {
                self.note_off(note);
            }
            if !self.key_up(note, 0) {
                self.release_note(note, |ch| !is_osc_channel(ch));
            }
        }
"""),
    ("src/voice_manager.rs", """    pub fn panic(&mut self) {
        self.all_notes_off();
""", """    pub fn panic(&mut self) {
        self.all_notes_off();
        if !self.voices.is_empty() {
            return;
        }
"""),
]
for name, old, new in {"cures": CURES, "panic": PANIC}[sys.argv[2]]:
    p = Path(sys.argv[1]) / name
    t = p.read_text(encoding="utf-8")
    assert t.count(old) == 1, (name, t.count(old))
    p.write_text(t.replace(old, new), encoding="utf-8")
print(sys.argv[2], "out")
