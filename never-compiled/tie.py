"""tie.py BASE BRANCH: if two texts are as close to what was saved, one that has only just come into the file hasn't been read;
one commit with its tests."""
import subprocess
import sys
from pathlib import Path

D = Path(__file__).resolve().parent
W = D.parent.parent / "worktree"
END = ("\n\nCo-Authored-By: Claude Code <noreply@anthropic.com>\n"
       "Claude-Session: https://claude.ai/code/session_012rnwkFo4uyLwryCAB9d8mo\n")


def git(*a):
    r = subprocess.run(["git", "-C", str(W), "-c", "maintenance.auto=false", "-c", "gc.auto=0", "-c", "user.name=SauersML",
                        "-c", "user.email=123714540+SauersML@users.noreply.github.com", *a], capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"{a[:4]}: {r.stdout[-600:]} {r.stderr[-900:]}")
    return r.stdout


files = {}


def change(name, pairs):
    text = files.get(name) or (W / name).read_text()
    for old, new in pairs:
        assert text.count(old) == 1, (name, text.count(old), old)
        text = text.replace(old, new)
    files[name] = text


assert git("status", "--porcelain", "--untracked-files=no") == "", "something is not committed"
assert sys.argv[2].startswith("turner/")
git("checkout", "-q", "-B", sys.argv[2], sys.argv[1])
change("src/live/past.rs", [
    ("""    pub fn closest(&self, file: &str) -> Option<(Knew, String)> {
""", """    pub fn closest(&self, file: &str) -> Option<(Knew, String)> {
        self.closest_before(file, usize::MAX)
    }

    /// The same, but what the song has said from this version on is too new to have been
    /// read. If it's no closer than an older text, it was that one, and if all of them are
    /// too new, the oldest: then nothing is taken out that wasn't seen.
    pub fn closest_before(&self, file: &str, new: usize) -> Option<(Knew, String)> {
"""),
    ("""        let near = self.texts.iter().zip(&far).rev().filter(|(_, far)| **far == least).map(|(text, _)| text);
""", """        let near = self.texts.iter().zip(&far).filter(|(_, far)| **far == least).map(|(text, _)| text);
        let (new, read): (Vec<_>, Vec<_>) = near.partition(|((version, _), _)| *version >= new);
        let near = read.into_iter().rev().chain(new);
"""),
])
change("src/live.rs", [
    ("    mixed: Past,\n    /// What the song's file may have known", "    mixed: Past,\n    /// From this version on, what stands there is too new to have been read.\n"
     "    new: usize,\n    /// What the song's file may have known"),
    ("            past: Past::default(),\n            older: Past::default(),\n", "            past: Past::default(),\n            new: usize::MAX,\n            older: Past::default(),\n"),
    ("let best = stood.closest(file)?;", "let best = stood.closest_before(file, self.new)?;"),
    ("""    /// The file, as it was found on disk, and not half written.""",
     """    /// What the song has said from this version on has only just come into its file. Whoever
    /// saves there now can hardly have read it.
    pub fn is_new_from(&mut self, version: usize) {
        self.new = version;
    }

    /// The file, as it was found on disk, and not half written."""),
])
change("src/live/house.rs", [
    ("/// How often a file is looked at.", "/// Nobody reads a file, thinks and saves it again in less than this.\n"
     "const READ_IN: Duration = Duration::from_secs(2);\n/// How often a file is looked at."),
    ("    late: Option<(String, u64)>,\n", "    late: Option<(String, u64)>,\n"
     "    /// Which versions have come into the file, and when: those of the last moments (`READ_IN`).\n"
     "    wrote: Vec<(usize, Instant)>,\n"),
    ("            late: None,\n", "            late: None,\n            wrote: Vec::new(),\n"),
    ("            let mut room = self.inner.room.lock();\n            let was = room.broken.take();\n",
     "            let new = self.wrote.iter().find(|(_, since)| since.elapsed() < READ_IN);\n"
     "            let mut room = self.inner.room.lock();\n"
     "            room.song.is_new_from(new.map_or(usize::MAX, |(version, _)| *version));\n"
     "            let was = room.broken.take();\n"),
    ("            self.inner.room.lock().song.saved(version, text);\n",
     "            self.inner.room.lock().song.saved(version, text);\n            self.wrote.retain(|(_, since)| since.elapsed() < READ_IN);\n            self.wrote.push((version, Instant::now()));\n"),
    ("        self.paper = Paper::Open(sheet);\n        self.inner.ring();\n        Ok(())\n",
     "        self.paper = Paper::Open(sheet);\n        // (how long the text has stood there, only whoever had the file before could say)\n"
     "        self.wrote.push((0, Instant::now()));\n        self.inner.ring();\n        Ok(())\n"),
])
change("docs/live.md", [
    ("- Two at the same note: the first stands. The other one is told, and can write it again.",
     "- Two at the same note: the first stands. The other one is told, and can write it again. Whoever saves the same note within two seconds counts as the other one too, for nobody has read a file, thought and saved it by then."),
])
tests = (W / "src/live/hands.rs").read_text()
assert "too_new" not in tests
files["src/live/hands.rs"] = tests.rstrip("\n") + """

/// Two change the same note, and lark's has only just come into the file when the other one
/// is saved there. So they hadn't read it: lark's stands, and theirs lies beside it. If it
/// has stood there for a while they had, and theirs takes its place.
#[test]
fn who_saves_the_same_note_at_once_has_not_read_the_new_one() {
    for (new, says, aside) in [(2, "E4", 1), (usize::MAX, "G4", 0)] {
        let mut song = Song::open("file.aaaaa", SONG).unwrap();
        let splice = crate::hand::Splice { at: 0, old: SONG.to_string(), new: SONG.replace("C4", "E4") };
        song.edit(song.version(), &[splice]).unwrap().unwrap();
        song.save().unwrap();
        song.is_new_from(new);
        song.outside(&SONG.replace("C4", "G4")).unwrap();
        assert_eq!((song.text(), song.aside().len()), (&SONG.replace("C4", says)[..], aside));
    }
}
"""
change("tests/house.rs", [
    ("/// What the hand has taken back is nobody's beginning any more.\n", """/// The window changes a note, and at once an editor saves another one there. It can't have
/// read the new one, so that stands, and the editor's lies beside it. Later it has.
#[test]
fn who_saves_the_same_note_at_once_takes_nothing_out() {
    let file = File::new("at-once", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    change(&window, "C4", "E4");
    let hers = BASS.replace("C4", "E4");
    wait("the E4 in the file", || file.text() == hers);
    file.save(&BASS.replace("C4", "G4"));
    wait("the G4 beside it", || window.news(0).aside.len() == 1);
    wait("the E4 in the file again", || file.text() == hers);
    assert_eq!(window.news(0).text, hers);
    std::thread::sleep(Duration::from_millis(2100));
    let theirs = BASS.replace("C4", "A4");
    file.save(&theirs);
    wait("their A4", || window.news(0).text == theirs);
}

/// What the hand has taken back is nobody's beginning any more.
"""),
])
for name, text in files.items():
    (W / name).write_text(text)
git("add", *files)
git("commit", "-q", "-m", """live: whoever saves the same note at once hasn't read the new one

The trial of every order found it. lark changes a line from a window, and while that comes
into the file somebody saves the same line there, changed from the old text. The old and
the new one are as close to what they saved, and then the new one counted as read: lark's
change went out, though nobody had seen it.

A text that has stood in the file for less than two seconds doesn't count as read any more
if an older one explains the save as well. So the first one at a note stands, as anywhere
else, and the other one lies beside it for everyone to see.""" + END)
print(git("log", "--stat", "--format=%h %s", "-1"))
