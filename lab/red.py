"""red.py for bench/one-song-9: a band gets its middle anew after each edit, as before, to see that the test notices."""
from pathlib import Path

path = Path("src/surface/band.rs")
text = path.read_text()
new = "stays.map_or((middle, reach), |was| (was.middle, was.reach))"
assert text.count(new) == 1
path.write_text(text.replace(new, "stays.filter(|_| false).map_or((middle, reach), |was| (was.middle, was.reach))"))
