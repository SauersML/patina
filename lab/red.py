"""red.py: lab only. The three places as they were before their repair, to see that their tests notice."""
from pathlib import Path

path = Path("src/surface.rs")
text = path.read_text()
for new, old in [
    (
        "Some((beat, lane, high, self.score.bands.get(lane)?))",
        "Some((beat, lane, high, &self.score.bands[lane.min(self.score.bands.len() - 1)]))",
    ),
    ("        let Some(splices) = from.last() else", "        let popped = from.pop();\n        let Some(splices) = &popped else"),
    ("            course: Course::Silent,\n", "            course: Course::From { beat: 0.0, secs: 0.0, ends: 1e9 },\n"),
]:
    assert text.count(new) == 1, new
    text = text.replace(new, old)
path.write_text(text)
