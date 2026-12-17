"""red.py for bench/one-song-10: the time and the length alone decide, as before, to see that the test notices."""
from pathlib import Path

path = Path("src/surface.rs")
text = path.read_text()
new = "        } else if self.sure {\n"
assert text.count(new) == 1
path.write_text(text.replace(new, "        } else if self.sure || !self.sure {\n"))
