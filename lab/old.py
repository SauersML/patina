"""Takes the repair out again (the tests stay): the code as it was."""
from pathlib import Path
p = Path("src/vox.rs")
t = p.read_text()
old, new = '            // A new syllable interrupts whatever was still queued (fast\n            // passages drop their codas, like a hurried singer)\n            self.queue.clear();\n            if let Some(cur) = &mut self.cur {\n                if cur.dur == SUSTAIN {\n                    cur.dur = self.pos; // end the old vowel now\n                }\n            }\n', '            // A new syllable interrupts whatever still sounds or waits\n            // (fast passages drop their codas, like a hurried singer).\n            // An offglide or a coda has a length of its own and would play\n            // it out first, and this vowel would miss its beat by the rest\n            self.queue.clear();\n            if let Some(cur) = &mut self.cur {\n                cur.dur = cur.dur.min(self.pos);\n            }\n'
assert t.count(new) == 1
p.write_text(t.replace(new, old))
