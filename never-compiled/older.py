"""older.py: on the branch my worktree is on (repair 1 is there), of two who have only the song's file neither takes out what
it hasn't read, and what somebody has read they can take out. One commit with its tests."""
import re
import subprocess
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
assert git("branch", "--show-current").startswith("turner/")
change("src/live/past.rs", [
    ("    pub fn last(&self) -> Option<&Knew> {\n",
     "    /// All of them, the oldest first.\n    pub fn all(&self) -> impl Iterator<Item = (Knew, String)> + '_ {\n"
     "        self.texts.iter().map(move |(knew, text)| (knew.clone(), self.text(text)))\n    }\n\n"
     "    pub fn last(&self) -> Option<&Knew> {\n"),
])
change("src/live.rs", [
    ("""    /// What it was last changed to from outside, and what I have written there
    /// since.
    past: Past,
""", """    /// What it was last changed to from outside, and what I have written there
    /// since.
    past: Past,
    /// What stood there before that. Two who have nothing but the file are one and the same
    /// here, so each of these knew all that has been saved there since.
    older: Past,
    /// The same with what has been saved since in it. None of these ever stood there: who
    /// saves something like it has read what was saved, and has taken out something else.
    mixed: Past,
"""),
    ("            past: Past::default(),\n            before: Vec::new(),\n",
     "            past: Past::default(),\n            older: Past::default(),\n            mixed: Past::default(),\n            before: Vec::new(),\n"),
    ("""        if !late {
            self.past = Past::default();
""", """        if !late {
            // (whoever goes on from what stood there before hasn't read this)
            let before = std::mem::take(&mut self.past);
            before.all().for_each(|(knew, text)| self.older.add(knew, &text));
"""),
    ("""            let now = std::mem::replace(&mut self.past, past.clone());
            made = self.found(file);
            let read = std::mem::replace(&mut self.past, now);
""", """            let now = std::mem::replace(&mut self.past, past.clone());
            let before = (std::mem::take(&mut self.older), std::mem::take(&mut self.mixed));
            made = self.found(file);
            (self.older, self.mixed) = before;
            let read = std::mem::replace(&mut self.past, now);
"""),
    ("        let ((version, mut also), old) = self.past.closest(file).filter(stood).unwrap_or_else(now);\n",
     "        let read = self.read_for(file).filter(stood);\n        let is_known = read.is_some();\n"
     "        let ((version, mut also), old) = read.unwrap_or_else(now);\n"),
    ("""            also.push(made);
            self.past = Past::default();
            self.past.add((version, also), file);
""", """            also.push(made);
            let knew = (version, also);
            // (another song, and nobody goes on from what stood there before)
            (self.older, self.mixed) = if is_known { self.older_with(made, &knew) } else { Default::default() };
            self.past = Past::default();
            self.past.add(knew, file);
"""),
    ("""    /// The versions that are quick to go back to.
    fn lately(""", """    /// The text from which somebody has made this: the closest that has stood in the file.
    /// Only if one that never did is closer, they had read the last save.
    fn read_for(&self, file: &str) -> Option<(Knew, String)> {
        let mut stood = Past::default();
        self.older.all().chain(self.past.all()).for_each(|(knew, text)| stood.add(knew, &text));
        let best = stood.closest(file)?;
        let Some((knew, text)) = self.mixed.closest(file) else { return Some(best) };
        // (of two that are as close it takes the last)
        let mut both = Past::default();
        both.add(knew, &text);
        both.add(best.0, &best.1);
        both.closest(file)
    }

    /// What is `older` once this edit was made in the file, and what is `mixed`: whoever
    /// saves something like that knew what the file says now.
    fn older_with(&self, made: usize, now: &Knew) -> (Past, Past) {
        let (mut older, mut mixed) = (Past::default(), Past::default());
        let all: Vec<_> = self.older.all().chain(self.past.all()).collect();
        for ((version, mut also), text) in all.into_iter().rev().take(LATELY).rev() {
            // (what was only asked never stood in the song)
            if !self.lately().contains(&version) || also.iter().any(|edit| self.edits[*edit].asks) {
                continue;
            }
            also.push(made);
            mixed.add(now.clone(), &self.page_in(version, &also).text(&self.edits));
            older.add((version, also), &text);
        }
        (older, mixed)
    }

    /// The versions that are quick to go back to.
    fn lately("""),
])
tests = (W / "src/live/hands.rs").read_text()
assert "of_two_in_the_file" not in tests
files["src/live/hands.rs"] = tests.rstrip("\n") + """

/// The song's file with somebody else in the song, who changes `old` to `new` there. It's
/// written, and the file says it.
fn others_write(old: &str, new: &str) -> Song {
    let (mut song, mut lark) = (Song::open("file.aaaaa", SONG).unwrap(), Song::join("lark.aaaaa"));
    let mut way = Way::between(&mut song, &mut lark);
    way.arrive(&mut song, &mut lark);
    let splice = crate::hand::Splice { at: 0, old: SONG.to_string(), new: SONG.replace(old, new) };
    lark.edit(lark.version(), &[splice]).unwrap().unwrap();
    way.arrive(&mut song, &mut lark);
    song.save().unwrap();
    song
}

/// Two have nothing but the file open. One of them has read it before lark's line came,
/// and saves after the other one, who had it.
#[test]
fn of_two_in_the_file_neither_takes_out_what_it_has_not_read() {
    let mut song = others_write("# one\\n", "# one\\n# lark\\n");
    let read = song.text().to_string();
    song.outside(&with(&read, "# two\\n", "# first\\n")).unwrap();
    song.outside(&with(SONG, "# three\\n", "# second\\n")).unwrap();
    all_there(&song, &["# lark\\n", "# second\\n"]);

    // What came from the file can be taken out there again, whoever put it in
    song.save().unwrap();
    song.outside(&read).unwrap().unwrap();
    assert_eq!(song.text(), read);
}

/// The same within one line. The second one changes the note that the first one has
/// changed too, and lark's stays.
#[test]
fn of_two_in_one_line_neither_takes_back_what_it_has_not_read() {
    let mut song = others_write("C4:1 D4", "E4:1 D4");
    song.outside(&SONG.replace("C4:1 D4", "E4:1 F4")).unwrap().unwrap();
    song.outside(&SONG.replace("C4:1 D4", "C4:1 A4")).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (&SONG.replace("C4:1 D4", "E4:1 A4")[..], 0));
}

/// The file is emptied, and the song comes back into it. Later whoever did that writes what
/// they had read before lark's line came, with one line more.
#[test]
fn who_empties_the_file_and_writes_later_takes_nothing_out() {
    let mut song = others_write("# one\\n", "# one\\n# lark\\n");
    song.ask("", false).unwrap().unwrap();
    song.save().unwrap();
    song.outside(&with(SONG, "# three\\n", "# editor\\n")).unwrap().unwrap();
    all_there(&song, &["# lark\\n", "# editor\\n"]);
}

/// But whoever has read lark's line and saved something else can take it out then. That
/// isn't an old text with the other change in it: nobody ever had one like that.
#[test]
fn what_was_read_can_be_taken_out_after_another_save() {
    for more in ["# more\\n", "# a few words more than lark's\\n", "#\\n"] {
        for is_written in [false, true] {
            let mut song = others_write("# one\\n", "# one\\n# lark\\n");
            let text = with(song.text(), "# two\\n", more);
            song.outside(&text).unwrap().unwrap();
            if is_written {
                song.save();
            }
            let without = text.replace("# lark\\n", "");
            song.outside(&without).unwrap().unwrap();
            assert_eq!(song.text(), without, "{more:?}");
            // And with one more change in the same save
            let again = without.replace("# three\\n", "# lark\\n# three\\n");
            song.outside(&again).unwrap().unwrap();
            assert_eq!(song.text(), again, "{more:?}");
        }
    }
}
"""
# the test for it, as it stands on live/all-steps
theirs = git("show", "origin/live/all-steps:tests/live_songs.rs")
name = "fn whoever_has_read_a_line_in_the_file_can_take_it_out() {"
start = theirs.rindex("\n\n", 0, theirs.index(name)) + 2
block = theirs[start:theirs.index("\n}\n", start) + 3]
songs = (W / "tests/live_songs.rs").read_text()
if name not in songs:
    after = re.search(r"\n\n(?:/// [^\n]*\n)+#\[test\]\nfn what_never_stood_in_the_file_was_read_by_nobody\(\)", songs)
    assert after, "no place for their test"
    files["tests/live_songs.rs"] = songs[:after.start() + 2] + block + "\n" + songs[after.start() + 2:]
for file, text in files.items():
    (W / file).write_text(text)
git("add", *files)
git("commit", "-q", "-m", """live: of two in the song's file neither takes out what it hasn't read

The trial of every order found it. Two have only the file open. One reads it, lark's line
comes from a window, the other one reads that and saves. After a save the song forgot what
had stood in the file before, so when the first one saved, lark's line went out as well.

Now it keeps those texts, as they stood there. Two who have nothing but the file still count
as one: the last save decides about what came from there. But what the others wrote stays, if
it wasn't in what had been read.

It keeps them as well when somebody empties the file and writes in it later.

Whoever has read lark's line, saves something else and then takes the line out has a text that
is an old one with the new change in it. Nobody can have read that, so the line goes.""" + END)
print(git("log", "--stat", "--format=%h %s", "-1"))
