//! One who has a song open (src/live/house.rs), with a real file: what is
//! changed in the window gets into the file, what an editor saves gets into the
//! window, and nothing is lost if both happen at once.

use patina::hand::Splice;
use patina::live::house::House;
use patina::live::{called, hash, note_of, Song};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
const SOON: Duration = Duration::from_secs(5);

/// A song in a folder of its own, which goes when the test is over.
struct File(PathBuf);

impl File {
    fn new(name: &str, text: &str) -> Self {
        // (two tests may choose the same name)
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("patina-house-{name}-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.song"), text).unwrap();
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("x.song")
    }

    /// (On some disks it is gone for an instant while the House writes it.)
    fn text(&self) -> String {
        let since = Instant::now();
        loop {
            match std::fs::read_to_string(self.path()) {
                Ok(text) => return text,
                Err(e) => assert!(since.elapsed() < Duration::from_secs(1), "{e}"),
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn save(&self, text: &str) {
        std::fs::write(self.path(), text).unwrap();
    }

    /// What is in the folder. (Some disks keep what is deleted under a name of their own,
    /// for an instant or for good.)
    fn names(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.0).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
        let is_the_disks = |name: &String| name.starts_with(".fuse_hidden") || name.starts_with(".nfs");
        let mut all: Vec<_> = files.filter(|name| !is_the_disks(name)).collect();
        all.sort();
        all
    }

    /// Soon these are in the folder, and nothing else.
    fn has_only(&self, names: &[&str]) {
        let since = Instant::now();
        while self.names() != names {
            assert!(since.elapsed() < Duration::from_secs(10), "in the folder: {:?}", self.names());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Long enough for whoever saves next to have read what stands there: two seconds. A disk
    /// that counts whole ones doesn't say it so exactly, and there it's up to four more.
    fn can_be_read(&self) {
        let when = std::fs::metadata(self.path()).unwrap().modified().unwrap();
        let is_coarse = when.duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() == 0;
        std::thread::sleep(Duration::from_millis(if is_coarse { 6000 } else { 2100 }));
    }

    /// As an editor does that puts a new file in the old one's place.
    fn replace(&self, text: &str) {
        std::fs::write(self.0.join("new"), text).unwrap();
        std::fs::rename(self.0.join("new"), self.path()).unwrap();
    }
}

/// What is there beside the song after a program was killed: a file that had this text
/// and was to be replaced by one with the text `new`.
fn leave(file: &File, number: usize, had: &str, new: &str, says: impl AsRef<[u8]>) {
    leave_of("x.song", file, number, had, new, says);
}

/// The same beside a file of one's own.
fn leave_of(own: &str, file: &File, number: usize, had: &str, new: &str, says: impl AsRef<[u8]>) {
    let [had, new] = [had, new].map(|text| hash(text.as_bytes()));
    std::fs::write(file.0.join(format!(".{own}.{number}-{had:016x}-{new:016x}.was")), says).unwrap();
}

/// A file that was to come with the text `new`, and says this so far.
fn begin(own: &str, file: &File, new: &str, says: &str) {
    std::fs::write(file.0.join(format!(".{own}.1-{:016x}.tmp", hash(new.as_bytes()))), says).unwrap();
}

/// Somebody's program is killed now: their file stays as it is, and so does what is written down
/// of it.
fn kill(house: House, own: &Path) {
    let files = [own.to_path_buf(), note_of(own).unwrap()];
    let left = files.clone().map(|file| std::fs::read(file).unwrap());
    drop(house);
    wait("that it has gone", || !own.exists());
    files.iter().zip(left).for_each(|(file, text)| std::fs::write(file, text).unwrap());
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn change(house: &House, old: &str, new: &str) -> usize {
    let news = house.news(0);
    assert_eq!(news.text.matches(old).count(), 1, "{old:?} in {:?}", news.text);
    let splice = Splice { at: news.text.find(old).unwrap(), old: old.to_string(), new: new.to_string() };
    house.edit(news.version, &[splice]).unwrap().unwrap()
}

#[test]
fn the_window_and_the_file_are_two_who_have_the_song_open() {
    let file = File::new("two", BASS);
    let house = House::open(&file.path(), Some("ada")).unwrap();
    assert_eq!((house.news(0).text.as_str(), house.news(0).here), (BASS, Vec::new()));
    let rung = Arc::new(AtomicUsize::new(0));
    let bell = Arc::clone(&rung);
    house.on_news(move || {
        bell.fetch_add(1, Ordering::Relaxed);
    });

    // A hand pulls a note, and the file has it
    let mine = change(&house, "C4", "E4");
    wait("the hand's note in the file", || file.text() == BASS.replace("C4", "E4"));

    // Somebody saves the file in an editor, and the window has it
    let before = house.version();
    file.save(&file.text().replace("D4", "F4"));
    wait("the editor's note in the window", || house.version() > before);
    assert!(rung.load(Ordering::Relaxed) > 0, "nobody rang");
    let news = house.news(before);
    let [theirs] = &news.changes[..] else { panic!("{:?}", news.changes) };
    assert_eq!((called(&theirs.who), theirs.yours), ("file", false));
    assert_eq!(theirs.at.iter().map(|at| &news.text[at.clone()]).collect::<Vec<_>>(), ["F4"]);

    // One step back is the hand's own last change, not the last change
    let back = house.undo().unwrap();
    let news = house.news(back);
    assert_eq!(news.text, BASS.replace("D4", "F4"));
    let [undone] = &news.changes[..] else { panic!("{:?}", news.changes) };
    assert!(undone.yours && undone.edit == back && back > mine);
    assert_eq!(&news.text[undone.at[0].clone()], "C4");
    wait("the step back in the file", || file.text() == news.text);

    // Somebody reads that and changes the same note: nobody was faster. (That takes them
    // more than two seconds, or they can't have read it)
    file.can_be_read();
    file.save(&news.text.replace("C4", "A3"));
    wait("the editor's note in the window", || house.news(0).text == news.text.replace("C4", "A3"));
    assert!(house.news(0).aside.is_empty());
}

/// Whoever is told what somebody else has done looks into their own file at once. So the news
/// says whether it's in there by now.
#[test]
fn what_is_there_by_the_news_is_in_my_own_file() {
    let file = File::new("there", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    let not_yet = AtomicUsize::new(0);
    for n in 0..20 {
        let line = format!("# {n}\n");
        change(&window, "C4:1 D4\n", &format!("C4:1 D4\n{line}"));
        wait("the new line in lark's file", || {
            let news = lark.news(0);
            if !news.text.contains(&line) {
                return false;
            }
            // (on some disks there is no file for an instant)
            let says = std::fs::read_to_string(&own).ok().filter(|_| news.is_there);
            assert!(says.is_none_or(|text| text.contains(&line)), "{n}: it isn't there yet");
            not_yet.fetch_add(usize::from(!news.is_there), Ordering::Relaxed);
            news.is_there
        });
    }
    assert!(not_yet.load(Ordering::Relaxed) > 0, "nobody ever asked in time");
}

/// Somebody has the song's file open in an editor and hasn't seen a new line in it. When
/// they save, as it was or with something new, the line stays: the text without it is one
/// that stood there before. It doesn't matter whether it came from the window or from a file
/// of one's own, how the editor saves, or who has the song's file by then.
#[test]
fn an_editor_takes_out_nothing_that_it_has_not_seen() {
    for by in ["ada", "lark"] {
        for is_new_file in [false, true] {
            let file = File::new(&format!("unseen-{by}-{is_new_file}"), BASS);
            let window = House::open(&file.path(), Some("ada")).unwrap();
            let (lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
            let save = |text: &str| if is_new_file { file.replace(text) } else { file.save(text) };
            let with = |text: &str| text.replace("D4\n", "D4\nE4 F4\n");
            let all_have = |text: String| {
                let all = || [file.text(), says(&own), lark.news(0).text];
                let since = Instant::now();
                while !all().iter().all(|it| *it == text) {
                    assert!(since.elapsed() < 2 * SOON, "{by} {is_new_file}: {:?} and not {text:?}", all());
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            if by == "ada" {
                change(&window, "D4\n", "D4\nE4 F4\n");
            } else {
                std::fs::write(&own, with(BASS)).unwrap();
            }
            all_have(with(BASS));
            let version = window.version();
            save(BASS);
            all_have(with(BASS));
            assert_eq!(window.version(), version, "an old copy is no change");
            // The same editor, with something new, and once more without having looked
            let faster = BASS.replace("120", "90");
            save(&faster);
            all_have(with(&faster));
            save(&faster);
            all_have(with(&faster));
            assert_eq!(window.news(0).text, with(&faster));
            // Whoever has the file next knows the old text too, and that the tempo was changed there:
            // it's the same one who puts it back, whoever has the file by then
            if is_new_file == (by == "ada") {
                drop(window);
            }
            let slower = BASS.replace("C4", "A3");
            save(&slower);
            all_have(with(&slower));
        }
    }
}

/// The editor's copy has stood in the song's file, but the song itself never said that:
/// there was a line more in it. Whoever has the file next has to know it all the same.
#[test]
fn whoever_has_the_file_next_knows_the_editors_copy() {
    let file = File::new("next-copy", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (lark, _) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    change(&window, "D4\n", "D4\nE4 F4\n");
    wait("the line in the file", || file.text().ends_with("E4 F4\n"));
    let copy = BASS.replace("120", "90");
    file.save(&copy);
    let both = copy.replace("D4\n", "D4\nE4 F4\n");
    wait("both", || file.text() == both && lark.news(0).text == both);
    drop(window);
    file.save(&copy.replace("C4", "A3"));
    wait("what the editor saved", || lark.news(0).text.contains("A3"));
    assert_eq!(lark.news(0).text, both.replace("C4", "A3"));
}

/// Whoever has no file of their own but the song's is `file`, and two of them are one:
/// whoever saves last takes out what the other has saved since. Everyone hears that.
#[test]
fn two_who_have_only_the_songs_file_are_one() {
    let file = File::new("alike", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    file.save(&format!("{BASS}E4 F4\n"));
    wait("the first one's line", || window.news(0).text.ends_with("E4 F4\n"));
    let version = window.version();
    file.save(&BASS.replace("120", "90"));
    wait("the second one's save", || window.news(0).text == BASS.replace("120", "90"));
    let news = window.news(version);
    let [change] = &news.changes[..] else { panic!("{:?}", news.changes) };
    assert_eq!(called(&change.who), "file");
    assert!(change.gone.iter().any(|gone| gone.contains("E4 F4")), "{:?}", change.gone);
}

/// The window changes a note, and at once an editor saves another one there. It can't have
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
    file.can_be_read();
    let theirs = BASS.replace("C4", "A4");
    file.save(&theirs);
    wait("their A4", || window.news(0).text == theirs);
}

/// Two lines come into the file, and at once an editor takes the first of them out. It has the
/// second one, so it had read both, and nobody puts the first one back.
#[test]
fn who_takes_a_line_out_as_the_next_one_comes_has_read_both() {
    let file = File::new("as-one-comes", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    change(&window, "C4:1 D4\n", "C4:1 D4\n# one\n");
    wait("the first line in the file", || file.text().contains("# one\n"));
    change(&window, "# one\n", "# one\n# two\n");
    wait("the second one", || file.text().contains("# two\n"));
    let theirs = file.text().replace("# one\n", "");
    file.save(&theirs);
    wait("the first one to go", || window.news(0).text == theirs);
    assert_eq!(file.text(), theirs);
}

/// What the hand has taken back is nobody's beginning any more.
#[test]
fn a_save_after_a_step_back_counts() {
    let file = File::new("back", BASS);
    let house = House::open(&file.path(), Some("ada")).unwrap();
    change(&house, "C4", "E4");
    wait("the E4 in the file", || file.text() == BASS.replace("C4", "E4"));
    house.undo().unwrap();
    wait("the step back in the file", || file.text() == BASS);
    let theirs = BASS.replace("C4", "E5");
    file.save(&theirs);
    wait("their E5", || house.news(0).text == theirs);
    assert!(house.news(0).aside.is_empty());
}

#[test]
fn a_file_that_cannot_be_read_is_nobody_elses_problem() {
    let file = File::new("broken", BASS);
    let house = House::open(&file.path(), None).unwrap();
    let before = house.version();
    let torn = BASS.replace("D4", "D4:x");
    file.save(&torn);
    wait("word that it can't be read", || house.news(0).broken.is_some());
    let why = house.news(0).broken.unwrap();
    assert!(why.starts_with("line 3: "), "{why}");
    assert_eq!((house.version(), house.news(0).text.as_str()), (before, BASS));

    // What others do waits, and nothing is written over what is there
    change(&house, "C4", "E4");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(file.text(), torn);

    // Mended, both are in it
    file.replace(&BASS.replace("D4", "D4:2"));
    let both = BASS.replace("C4", "E4").replace("D4", "D4:2");
    wait("both in the file", || file.text() == both);
    assert_eq!((house.news(0).text, house.news(0).broken), (both, None));
}

/// Other songs than `BASS`, with nothing in common.
const OTHERS: [&str; 3] = [
    "# Rain\nbpm 90\n\ntrack keys\nR:3 A5:2 B5:2 R C6:4\n",
    "# Snow\nbpm 61\ntrack bells\n(F#6:3 G#5:5)x2\n",
    "# Hail\nbpm 177\ntrack plates\n[A2 E3]:0.5 [Bb1 F2]:7.5\n",
];

/// An editor that empties the file and dies, or one that found nothing there and
/// saves that: the song comes back, and nobody has lost it. Saved again it's meant.
#[test]
fn an_empty_file_takes_the_song_from_nobody() {
    let file = File::new("empty", BASS);
    let house = House::open(&file.path(), None).unwrap();
    for text in ["", "\n"] {
        file.save(text);
        wait("the song in its file again", || file.text() == BASS);
        assert_eq!((house.news(0).text.as_str(), house.news(0).broken), (BASS, None));
        change(&house, "C4", "E4");
        wait("the hand's note", || file.text() == BASS.replace("C4", "E4"));
        house.undo().unwrap();
        wait("the step back", || file.text() == BASS);
    }
    assert!(house.news(0).aside.iter().all(|aside| aside.asks));

    // Closed right after such a save, there is a song in the file all the same
    file.save(" ");
    drop(house);
    assert_eq!(file.text(), BASS);

    let house = House::open(&file.path(), None).unwrap();
    file.save("");
    wait("word of it", || house.news(0).aside.len() == 1 && file.text() == BASS);
    file.save("");
    wait("an empty song", || house.news(0).text.is_empty());
}

/// The same if it is emptied just after a save that nobody could read, and before anyone
/// has been told of that one.
#[test]
fn a_file_emptied_after_a_save_that_cannot_be_read_gets_the_song_back() {
    for ms in [100, 150, 200] {
        let file = File::new("emptied", BASS);
        let house = House::open(&file.path(), None).unwrap();
        file.save(&BASS.replace("D4", "what"));
        std::thread::sleep(Duration::from_millis(ms));
        file.save("");
        wait("the song in its file again", || file.text() == BASS);
        assert_eq!((house.news(0).text.as_str(), house.news(0).broken), (BASS, None), "{ms} ms");
    }
}

/// An editor empties the file and takes a while before it writes. That is one save.
#[test]
fn a_slow_editor_is_given_time_to_write() {
    let file = File::new("slow", BASS);
    let house = House::open(&file.path(), None).unwrap();
    let mut editor = std::fs::File::create(file.path()).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let text = BASS.replace("D4", "F4");
    editor.write_all(text.as_bytes()).unwrap();
    drop(editor);
    wait("what it wrote", || house.news(0).text == text && file.text() == text);
    assert!(house.news(0).aside.is_empty());
}

/// Alone in a song, one save is enough for another one. With somebody else in it the
/// first is set aside, whole, and the song's file and theirs stay as they are.
#[test]
fn another_song_in_the_file_has_to_be_meant_if_somebody_is_here() {
    let file = File::new("another", BASS);
    let window = House::open(&file.path(), None).unwrap();
    file.save(OTHERS[0]);
    wait("the other song", || window.news(0).text == OTHERS[0]);
    file.save(BASS);
    wait("this one again", || window.news(0).text == BASS);
    assert!(window.news(0).aside.is_empty());

    let (lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    for (paper, other) in [(&file.path(), OTHERS[0]), (&own, OTHERS[1])] {
        let before = lark.news(0).aside.len();
        std::fs::write(paper, other).unwrap();
        wait("word of it", || [&window, &lark].iter().all(|house| house.news(0).aside.len() == before + 1));
        let aside = window.news(0).aside.pop().unwrap();
        assert_eq!((aside.wanted.as_str(), aside.asks), (other, true));
        wait("the song in both files", || file.text() == BASS && says(&own) == BASS);
        assert_eq!(window.news(0).text, BASS);
        std::fs::write(paper, other).unwrap();
        wait("the other song everywhere", || {
            [window.news(0).text, lark.news(0).text, file.text(), says(&own)].iter().all(|text| text == other)
        });
        window.edit(window.version(), &[Splice { at: 0, old: other.into(), new: BASS.into() }]).unwrap().unwrap();
        wait("this one again", || file.text() == BASS && says(&own) == BASS);
    }

    // The window has gone, and lark's program has the song's file: whoever writes there
    // is not alone
    drop(window);
    wait("that the window has gone", || lark.news(0).here.is_empty());
    let before = lark.news(0).aside.len();
    file.save(OTHERS[2]);
    wait("word of it", || lark.news(0).aside.len() == before + 1 && file.text() == BASS);
}

/// The first notes in a song that has none are nobody's loss, whoever is here.
#[test]
fn the_first_notes_need_no_second_save() {
    let file = File::new("first", "bpm 100\n");
    let window = House::open(&file.path(), None).unwrap();
    let (_lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    std::fs::write(&own, OTHERS[0]).unwrap();
    wait("lark's song", || window.news(0).text == OTHERS[0] && file.text() == OTHERS[0]);
    assert!(window.news(0).aside.is_empty());
}

/// The last change is in the file when the window is closed, and what was saved
/// just before that isn't written over.
#[test]
fn who_leaves_leaves_a_whole_file() {
    let file = File::new("leaves", BASS);
    let house = House::open(&file.path(), None).unwrap();
    file.save(&BASS.replace("D4", "F4"));
    change(&house, "C4", "E4");
    drop(house);
    assert_eq!(file.text(), BASS.replace("C4", "E4").replace("D4", "F4"));
    assert_eq!(file.names(), ["x.song"]);
}

/// On a network drive a file can be gone for an instant while it is replaced.
/// Nobody needs to hear of that. If it stays away, everyone does.
#[test]
fn a_file_that_is_gone_for_an_instant_is_no_trouble() {
    let file = File::new("instant", BASS);
    let (path, away) = (file.path(), file.0.join("away"));
    let house = House::open(&path, None).unwrap();
    let line = |n: usize| {
        let splice = Splice { at: 0, old: String::new(), new: format!("# {n}\n") };
        house.edit(house.news(0).version, &[splice]).unwrap().unwrap()
    };
    let mut in_time = 0;
    for n in 0..10 {
        let since = Instant::now();
        std::fs::rename(&path, &away).unwrap();
        line(n);
        std::thread::sleep(Duration::from_millis(120));
        let news = house.news(0);
        // (a busy machine may have slept much longer than that)
        if since.elapsed() < Duration::from_millis(200) {
            assert_eq!((news.trouble, news.broken), (None, None));
            in_time += 1;
        }
        std::fs::rename(&away, &path).unwrap();
        wait("the line in the file", || file.text() == house.news(0).text);
    }
    assert!(in_time > 0, "this machine is too busy for this test");

    std::fs::rename(&path, &away).unwrap();
    line(10);
    wait("word that the file is gone", || house.news(0).trouble.is_some());
    std::fs::rename(&away, &path).unwrap();
    wait("the last line too", || house.news(0).trouble.is_none() && file.text() == house.news(0).text);
    let all: String = (0..11).rev().map(|n| format!("# {n}\n")).collect();
    assert_eq!(file.text(), all + BASS);
}

/// Something couldn't be written, and by the time it can somebody else has written
/// there. Song and file end up the same, and whoever came second is told.
#[test]
fn what_could_not_be_written_is_not_written_over_somebody() {
    let file = File::new("late", BASS);
    let (path, away) = (file.path(), file.0.join("away"));
    let house = House::open(&path, None).unwrap();
    std::fs::rename(&path, &away).unwrap();
    change(&house, "C4", "A3");
    std::thread::sleep(Duration::from_millis(120));
    file.save(&BASS.replace("C4", "C6").replace("D4", "D4 E4"));
    wait("the other's change", || house.news(0).aside.len() == 1);
    wait("the song in the file", || file.text() == house.news(0).text);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((file.text(), house.news(0).text), (BASS.replace("C4", "A3"), BASS.replace("C4", "A3")));
    assert!(house.news(0).trouble.is_none());
}

/// A thousand frames, mono, 48 kHz, 32-bit float.
fn write_tone(path: &Path) {
    let mut wav = b"RIFF\xc4\x0f\0\0WAVEfmt \x10\0\0\0\x03\0\x01\0".to_vec();
    wav.extend([48_000u32, 192_000].iter().flat_map(|n| n.to_le_bytes()));
    wav.extend(b"\x04\0\x20\0data\xa0\x0f\0\0");
    wav.extend((0..1000).flat_map(|i| ((i as f32 * 0.03).sin() * 0.5).to_le_bytes()));
    std::fs::write(path, wav).unwrap();
}

/// The same with a recording that a song names. If it comes later, the song is
/// read then, and nobody has to save it once more.
#[test]
fn a_recording_may_come_after_the_song_that_names_it() {
    let file = File::new("recording", BASS);
    let house = House::open(&file.path(), None).unwrap();
    let with = |n: usize| BASS.replace("track bass", &format!("track bass sample=tone{n}.wav root=C3"));
    let is_read = |n: usize| house.news(0).broken.is_none() && house.news(0).text == with(n);
    let mut in_time = 0;
    for n in 0..5 {
        let since = Instant::now();
        file.save(&with(n));
        std::thread::sleep(Duration::from_millis(150));
        let broken = house.news(0).broken;
        if since.elapsed() < Duration::from_millis(200) {
            assert_eq!(broken, None);
            in_time += 1;
        }
        write_tone(&file.0.join(format!("tone{n}.wav")));
        wait("the song with its recording", || is_read(n));
    }
    assert!(in_time > 0, "this machine is too busy for this test");

    file.save(&with(5));
    wait("word that it isn't there", || house.news(0).broken.is_some_and(|why| why.contains("tone5.wav")));
    write_tone(&file.0.join("tone5.wav"));
    wait("the song with its recording", || is_read(5));
}

fn says(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Whoever has nothing but an editor has a file of their own. When the window is
/// closed, the song's file is theirs too.
#[test]
fn an_agent_has_a_file_of_its_own_and_is_next() {
    let file = File::new("lark", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    assert_eq!((own.file_name().unwrap().to_str(), says(&own).as_str()), (Some("x.lark.song"), BASS));
    assert!(House::join(&file.path(), Some("lark"), SOON).is_err(), "two of one name");

    let before = window.version();
    std::fs::write(&own, BASS.replace("D4", "F4")).unwrap();
    wait("lark's note in the window", || window.version() > before);
    let news = window.news(before);
    assert_eq!((called(&news.changes[0].who), news.changes[0].yours), ("lark", false));
    assert_eq!(news.here.iter().map(|who| called(who)).collect::<Vec<_>>(), ["lark"]);
    change(&window, "C4", "E4");
    let both = BASS.replace("C4", "E4").replace("D4", "F4");
    wait("both in both files", || file.text() == both && says(&own) == both);

    // What it said before may be an old copy. Saved twice, lark wants it back
    let old = both.replace("E4", "C4");
    std::fs::write(&own, &old).unwrap();
    wait("word that this is old", || lark.news(0).stale == 1 && says(&own) == both);
    assert_eq!(window.news(0).text, both);
    std::fs::write(&own, &old).unwrap();
    wait("the older note", || file.text() == old && window.news(0).text == old);
    assert_eq!((lark.news(0).stale, window.news(0).stale), (1, 0));
    window.edit(window.version(), &[Splice { at: 0, old, new: both.clone() }]).unwrap().unwrap();
    wait("both again", || file.text() == both && says(&own) == both);

    // What can't be read, only lark is told
    let before = window.version();
    std::fs::write(&own, both.replace("F4", "F4:x")).unwrap();
    wait("word that it can't be read", || lark.news(0).broken.is_some());
    assert!(window.version() == before && window.news(0).broken.is_none());
    std::fs::write(&own, &both).unwrap();
    wait("that it can again", || lark.news(0).broken.is_none());

    drop(window);
    assert_eq!(file.text(), both);
    let slow = both.replace("120", "90");
    std::fs::write(&own, &slow).unwrap();
    wait("lark's change in the song's file", || file.text() == slow);
    drop(lark);
    assert!(file.text() == slow && !own.exists());
}

/// An editor has the song's file open, something new comes there, and whoever kept the
/// file leaves before the editor writes. The next one hears it.
#[test]
fn what_is_saved_while_the_file_changes_hands_is_heard() {
    let file = File::new("hands", BASS);
    let first = House::open(&file.path(), Some("ada")).unwrap();
    let next = House::open(&file.path(), Some("lark")).unwrap();
    let mut editor = std::fs::File::options().write(true).open(file.path()).unwrap();
    change(&next, "C4", "E4");
    wait("the new note in the file", || file.text().contains("E4"));
    drop(first);
    editor.write_all(BASS.replace("D4", "F4").as_bytes()).unwrap();
    drop(editor);
    let both = BASS.replace("C4", "E4").replace("D4", "F4");
    wait("what the editor wrote", || next.news(0).text == both && file.text() == both);
}

/// One's own file goes with its owner. An editor that has it open by then is heard.
#[test]
fn what_is_saved_in_ones_own_file_while_it_goes_is_heard() {
    let file = File::new("own", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (lark, own) = House::join(&file.path(), Some("lark"), SOON).unwrap();
    let mut editor = std::fs::File::options().write(true).open(&own).unwrap();
    let gone = own.clone();
    std::thread::scope(|all| {
        all.spawn(move || {
            wait("that it has gone", || !gone.exists());
            editor.write_all(BASS.replace("D4", "F4").as_bytes()).unwrap();
        });
        drop(lark);
    });
    let new = BASS.replace("D4", "F4");
    wait("what the editor wrote", || window.news(0).text == new && file.text() == new);
    let names = file.names();
    assert!(!names.iter().any(|name| name.contains("lark")), "{names:?}");
}

/// Everyone has left, and then an editor saves, in both ways editors have. It opens the
/// file only now, so the next one finds it. It's the whole song then, as with any file: the
/// editor had read it before the last change, and that one is gone.
#[test]
fn what_an_editor_saves_after_everyone_has_left_is_the_song() {
    for name in ["saved", "replaced"] {
        let file = File::new(name, BASS);
        let last = House::open(&file.path(), None).unwrap();
        change(&last, "C4", "E4");
        wait("the new note in the file", || file.text().contains("E4"));
        drop(last);
        let new = BASS.replace("D4", "F4");
        if name == "saved" { file.save(&new) } else { file.replace(&new) }
        let next = House::open(&file.path(), None).unwrap();
        wait("what the editor saved", || next.news(0).text == new && file.text() == new);
        assert_eq!(file.names(), ["x.song"]);
    }
}

/// Nobody else is there, and the editor writes a second after the last one has begun to
/// leave. Whoever opens the song next has it, and nothing stays beside it.
#[test]
fn what_is_saved_while_the_last_one_leaves_is_heard() {
    let file = File::new("nobody", BASS);
    let last = House::open(&file.path(), None).unwrap();
    let mut editor = std::fs::File::options().write(true).open(file.path()).unwrap();
    change(&last, "C4", "E4");
    wait("the new note in the file", || file.text().contains("E4"));
    std::thread::scope(|all| {
        all.spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            editor.write_all(BASS.replace("D4", "F4").as_bytes()).unwrap();
        });
        drop(last);
    });
    let files = file.names();
    let next = House::open(&file.path(), None).unwrap();
    let both = BASS.replace("C4", "E4").replace("D4", "F4");
    wait("what the editor wrote", || next.news(0).text == both && file.text() == both);
    assert_eq!(files, ["x.song"]);
}

/// Something was left there yesterday, and the song has gone on since without it. It
/// takes nothing back: it gets a name that everybody sees, and somebody says so.
#[test]
fn what_was_left_long_ago_is_set_aside_and_said() {
    let file = File::new("yesterday", BASS);
    let old = BASS.replace("120", "90");
    leave(&file, 1000, &old, BASS, &old);
    leave(&file, 2000, &old, BASS, old.replace("D4", "A2"));
    let house = House::open(&file.path(), None).unwrap();
    wait("word of it", || house.news(0).left.is_some());
    let said = house.news(0).left.unwrap();
    assert!(said.ends_with(" x.before.song"), "{said}");
    assert_eq!(says(&file.0.join("x.before.song")), old.replace("D4", "A2"));
    file.has_only(&["x.before.song", "x.song"]);
    assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (BASS, BASS));
}

/// What can't be read as a text is nobody's to delete, and neither is a file that somebody
/// has emptied.
#[test]
fn what_is_no_text_where_the_file_stood_is_set_aside_and_said() {
    let file = File::new("bytes", BASS);
    let odd = [BASS.as_bytes(), &[b'#', 0xe4, b'\n']].concat();
    leave(&file, 1000, BASS, BASS, &odd);
    leave(&file, 2000, BASS, BASS, "");
    let house = House::open(&file.path(), None).unwrap();
    wait("word of both", || house.news(0).left.is_some_and(|said| said.ends_with("x.before-2.song")));
    let read = |name: &str| std::fs::read(file.0.join(name)).unwrap();
    assert!(read("x.before.song") == odd && read("x.before-2.song").is_empty());
    assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (BASS, BASS));
    assert_eq!(file.names(), ["x.before-2.song", "x.before.song", "x.song"]);
}

/// Whoever kept the file was killed just before a text got there that has two changes
/// more, or before it had even left its first name. The next one has them already, from
/// those who made them.
#[test]
fn what_never_got_into_the_file_comes_once() {
    for has_come in [true, false] {
        let file = File::new("once", BASS);
        let first = House::open(&file.path(), Some("ada")).unwrap();
        let next = House::open(&file.path(), Some("lark")).unwrap();
        change(&next, "C4:1", "# one\nC4:1");
        change(&next, "track bass\n", "track bass\n# two\n");
        let two = next.news(0).text;
        change(&next, "bpm 120\n", "bpm 120\n# three\n");
        let all = next.news(0).text;
        wait("all three in the file", || file.text() == all);
        if has_come {
            leave(&file, 1, BASS, &two, &two);
        } else {
            begin("x.song", &file, &two, &two);
        }
        drop(first);
        file.has_only(&["x.song"]);
        assert!(next.news(0).text == all && file.text() == all, "{}", file.text());
    }
}

/// The same if nobody else had the song: only that file still has the changes.
#[test]
fn what_never_got_into_the_file_is_not_lost() {
    let file = File::new("alone", BASS);
    let two = BASS.replace("120", "90").replace("D4", "D4\n# two");
    leave(&file, 1, BASS, &two, &two);
    let house = House::open(&file.path(), None).unwrap();
    wait("both changes", || house.news(0).text == two && file.text() == two);
}

/// Newt's program was killed before it had read what Newt saved. The others have gone on
/// since. Whoever comes back as Newt brings it, and nothing is taken back.
#[test]
fn what_was_saved_before_a_kill_comes_in_with_the_next_of_that_name() {
    let file = File::new("newt", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    change(&window, "C4", "E4");
    let read = BASS.replace("C4", "E4");
    std::fs::write(file.0.join("x.newt.song"), read.replace("D4", "F4")).unwrap();
    leave_of("x.newt.song", &file, 1000, BASS, &read, BASS);
    change(&window, "120", "90");

    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let all = read.replace("D4", "F4").replace("120", "90");
    wait("what Newt saved", || window.news(0).text == all);
    wait("all of it in both files", || says(&own) == all && file.text() == all);
    file.has_only(&["x.newt.song", "x.song"]);
    assert!(newt.news(0).left.is_none() && window.news(0).text == all);
}

/// Newt's program was killed just before a new text got there. That one lies beside the
/// file, which still says what stood there, or by now what Newt has saved on top of that.
/// The song keeps what is new in either of them. The same if the old one had gone already,
/// and Newt has saved where no file was for an instant.
#[test]
fn what_never_got_there_before_a_kill_is_not_taken_back() {
    for name in ["stood", "saved", "between"] {
        let file = File::new(name, BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        change(&window, "120", "100");
        let read = BASS.replace("120", "100");
        change(&window, "C4", "E4");
        let now = window.news(0).text;
        let own = if name == "stood" { read.clone() } else { read.replace("D4", "F4") };
        std::fs::write(file.0.join("x.newt.song"), &own).unwrap();
        if name == "between" {
            leave_of("x.newt.song", &file, 1000, &read, &now, &read);
            begin("x.newt.song", &file, &now, &now);
        } else {
            leave_of("x.newt.song", &file, 1000, &read, &now, &now);
        }
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let all = if name == "stood" { now } else { now.replace("D4", "F4") };
        wait("what is new", || window.news(0).text == all && says(&own) == all && file.text() == all);
        file.has_only(&["x.newt.song", "x.song"]);
        assert!(newt.news(0).left.is_none() && window.news(0).text == all, "{}", window.news(0).text);
    }
}

/// Newt's program was killed just as its file had got a new text, on a disk where that takes
/// several steps. So the text lies there twice. Newt's program wrote it, with a line of
/// Newt's own, before it had heard of Ada's note. Nobody has saved it a second time, and
/// what the others have done since stays.
#[test]
fn what_lies_there_twice_after_a_kill_is_no_second_save() {
    let file = File::new("twice", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    change(&window, "C4", "E4");
    let heard = window.news(0).text;
    wait("Ada's note in Newt's file", || says(&own) == heard);
    std::fs::write(&own, format!("{heard}# newt\n")).unwrap();
    wait("Newt's line", || window.news(0).text.contains("# newt"));
    drop(newt);
    file.has_only(&["x.song"]);
    change(&window, "120", "90");

    let came = format!("{BASS}# newt\n");
    std::fs::write(&own, &came).unwrap();
    leave_of("x.newt.song", &file, 1000, BASS, &came, BASS);
    begin("x.newt.song", &file, &came, &came);
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let all = format!("{}# newt\n", heard.replace("120", "90"));
    file.has_only(&["x.newt.song", "x.song"]);
    assert_eq!((window.news(0).text, says(&own), file.text()), (all.clone(), all.clone(), all));
    assert_eq!((newt.news(0).left, newt.news(0).stale), (None, 0), "Newt has done nothing wrong");
}

/// Newt's program is killed, and then Wren writes a line and Ada changes a note. Newt's file has
/// neither, or Newt has saved something else in it by then. Nobody has taken those out.
#[test]
fn what_newt_had_not_heard_before_a_kill_stays() {
    for has_saved in [false, true] {
        let file = File::new("unheard", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (wren, _) = House::join(&file.path(), Some("wren"), SOON).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        std::fs::write(&own, format!("{BASS}# newt\n")).unwrap();
        wait("Newt's line", || wren.news(0).text.contains("# newt"));
        kill(newt, &own);
        change(&wren, "bpm 120\n", "bpm 120\n# wren\n");
        wait("Wren's line", || window.news(0).text.contains("# wren"));
        change(&window, "C4", "E4");
        let save = |text: &str| if has_saved { text.replace("D4", "F4") } else { text.to_string() };
        std::fs::write(&own, save(&says(&own))).unwrap();

        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        file.has_only(&["x.newt.song", "x.song", "x.wren.song"]);
        let all = save(&format!("{}# newt\n", BASS.replace("120\n", "120\n# wren\n").replace("C4", "E4")));
        assert_eq!((window.news(0).text, says(&own), file.text()), (all.clone(), all.clone(), all));
        assert!(newt.news(0).left.is_none(), "{:?}", newt.news(0).left);
    }
}

/// Newt's file says what it did before Ada's line came, and Newt's program was killed before
/// anybody heard of that. An editor may have saved an old copy, so Ada's line stays, as it does
/// when nobody is killed. But it had come to that file, so Newt hears of it, and not of what came
/// later. If Newt has saved something else with it, that comes in.
#[test]
fn a_line_that_newt_took_out_before_a_kill_is_named() {
    for new in ["", "# late\n"] {
        let file = File::new("out", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        change(&window, "bpm 120\n", "bpm 120\n# ada\n");
        wait("Ada's line in Newt's file", || says(&own).contains("# ada"));
        kill(newt, &own);
        change(&window, "C4", "E4");
        std::fs::write(&own, BASS.to_string() + new).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let all = BASS.replace("C4", "E4").replace("120\n", "120\n# ada\n") + new;
        wait("all of it", || window.news(0).text == all && says(&own) == all && file.text() == all);
        wait("word of it", || !newt.news(0).unheard.is_empty());
        file.has_only(&["x.newt.song", "x.song"]);
        let news = newt.news(0);
        let said: Vec<_> = news.unheard.iter().map(|(who, line)| (called(who), line.as_str())).collect();
        assert!(news.left.is_none() && said == [("ada", "# ada")], "{:?} {said:?}", news.left);
    }
}

/// The same without that note, for somebody has put the file there. It says what the song has
/// said before Ada's line came, and nobody can tell that Newt has taken it out. So it stands,
/// and the next Newt says so.
#[test]
fn a_line_that_is_not_in_a_file_from_nowhere_stands() {
    let file = File::new("taken", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    change(&window, "bpm 120\n", "bpm 120\n# ada\n");
    let now = window.news(0).text;
    std::fs::write(file.0.join("x.newt.song"), BASS).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    wait("word of it", || !newt.news(0).unheard.is_empty());
    let said = newt.news(0).unheard;
    let said: Vec<_> = said.iter().map(|(who, line)| (called(who), line.as_str())).collect();
    assert_eq!(said, [("ada", "# ada")]);
    wait("all of it", || window.news(0).text == now && says(&own) == now && file.text() == now);
    file.has_only(&["x.newt.song", "x.song"]);
}

/// The note is cut off, or empty, or it's gone. So it says nothing, and nobody can tell what Newt
/// has changed. Nothing is taken out, and the file lies beside the song.
#[test]
fn a_file_whose_note_is_not_whole_is_set_aside() {
    for part in [0.0, 0.5, 0.99] {
        let file = File::new("half", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        change(&window, "bpm 120\n", "bpm 120\n# ada\n");
        change(&window, "C4", "E4");
        let now = window.news(0).text;
        wait("all of it in Newt's file", || says(&own) == now);
        kill(newt, &own);
        let old = now.replace("# ada\n", "") + "# late\n";
        std::fs::write(&own, &old).unwrap();
        let (note, says_all) = (note_of(&own).unwrap(), says(&note_of(&own).unwrap()));
        std::fs::write(&note, &says_all[..(part * says_all.len() as f64) as usize]).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        wait("word of it", || newt.news(0).left.is_some_and(|said| said.ends_with(" x.newt.before.song")));
        assert_eq!(says(&file.0.join("x.newt.before.song")), old);
        assert_eq!((window.news(0).text, says(&own), file.text()), (now.clone(), now.clone(), now), "{part}");
    }
}

/// Nobody can write the note: here a folder has its name. So nothing new comes into the file
/// either, and that is said. Once it can be written again, all of it comes.
#[test]
fn what_cannot_be_noted_is_not_written_and_that_is_said() {
    let file = File::new("unwritten", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (_newt, _) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let note = note_of(&file.path()).unwrap();
    wait("the note", || note.is_file());
    std::fs::remove_file(&note).unwrap();
    std::fs::create_dir(&note).unwrap();
    change(&window, "C4", "E4");
    change(&window, "120", "90");
    wait("word of it", || window.news(0).trouble.is_some());
    let said = window.news(0).trouble.unwrap();
    assert!(said.contains("can't be written down") && said.contains("patina-read"), "{said}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(file.text(), BASS);
    // (it's tried again and again, and every time the new text lies there for a moment)
    wait("nothing beside it", || file.names() == ["x.newt.song", "x.song"]);
    std::fs::remove_dir(&note).unwrap();
    let now = window.news(0).text;
    wait("both in the file", || file.text() == now && window.news(0).trouble.is_none());
    file.has_only(&["x.newt.song", "x.song"]);
}

/// Whoever is alone with a song needs no note. So it's saved as ever, and nothing is said. The note
/// comes as soon as it can.
#[test]
fn who_is_alone_is_saved_without_a_note() {
    let file = File::new("alone", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let note = note_of(&file.path()).unwrap();
    wait("the note", || note.is_file());
    std::fs::remove_file(&note).unwrap();
    std::fs::create_dir(&note).unwrap();
    for new in ["E4", "F4", "G4"] {
        change(&window, "D4", &format!("{new} D4"));
        let now = window.news(0).text;
        wait("it in the file", || file.text() == now);
        assert_eq!(window.news(0).trouble, None);
    }
    file.has_only(&["x.song"]);
    std::fs::remove_dir(&note).unwrap();
    wait("the note again", || note.is_file());
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    wait("the song for Newt", || says(&own) == file.text() && newt.news(0).text == file.text());
}

/// Newt's program had read what Newt saved, and written it back with Ada's note in it. Then
/// it was killed, before anybody had heard of it. So the file says what that program put
/// there itself, but the song doesn't know Newt's line. It comes in, or if nobody can tell
/// what Newt had read, everybody can see where it is.
#[test]
fn what_nobody_has_heard_before_a_kill_is_not_lost() {
    for is_known in [true, false] {
        let file = File::new("untold", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        if is_known {
            let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
            std::fs::write(&own, format!("{BASS}# newt\n")).unwrap();
            wait("Newt's line", || window.news(0).text.contains("# newt"));
            kill(newt, &own);
        }
        let read = format!("{}# late\n", window.news(0).text);
        change(&window, "C4", "E4");
        let (now, came) = (window.news(0).text, read.replace("C4", "E4"));
        std::fs::write(file.0.join("x.newt.song"), &came).unwrap();
        leave_of("x.newt.song", &file, 1000, &read, &came, &read);

        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        if is_known {
            wait("Newt's last line", || window.news(0).text == came && says(&own) == came && file.text() == came);
            file.has_only(&["x.newt.song", "x.song"]);
            assert!(newt.news(0).left.is_none() && window.news(0).text == came);
        } else {
            let is_there = |said: String| said.ends_with(" x.newt.before.song");
            wait("word of it", || newt.news(0).left.is_some_and(is_there));
            file.has_only(&["x.newt.before.song", "x.newt.song", "x.song"]);
            assert_eq!(says(&file.0.join("x.newt.before.song")), came);
            assert_eq!((window.news(0).text, says(&own)), (now.clone(), now));
            assert!(newt.news(0).unheard.is_empty(), "that file lies beside the song");
        }
    }
}

/// It had been quiet for a while when Newt saved something and the program was killed. So
/// nothing beside the file says what Newt had read, but it's written down. Ada's changes from
/// after the kill stay.
#[test]
fn what_was_saved_in_the_quiet_before_a_kill_comes_in() {
    let file = File::new("quiet", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    std::fs::write(&own, format!("{BASS}# newt\n")).unwrap();
    wait("Newt's line", || window.news(0).text.contains("# newt"));
    change(&window, "C4", "E4");
    let read = window.news(0).text;
    wait("Ada's note in Newt's file", || says(&own) == read);
    kill(newt, &own);
    std::fs::write(&own, read.replace("D4", "F4")).unwrap();
    change(&window, "120", "90");
    change(&window, "track bass\n", "track bass\n# ada\n");

    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let all = "bpm 90\ntrack bass\n# ada\nE4:1 F4\n# newt\n";
    wait("what Newt saved", || window.news(0).text == all && says(&own) == all && file.text() == all);
    file.has_only(&["x.newt.song", "x.song"]);
    assert!(newt.news(0).left.is_none() && window.news(0).text == all);
}

/// Something of Newt's was set aside, and the program was killed before anybody was told.
/// The next Newt says so, however often one comes, as long as it's there. So does whoever has the
/// song's file next, of what lies beside that.
#[test]
fn what_was_set_aside_and_not_said_is_said_by_the_next() {
    let file = File::new("unsaid", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    for name in ["x.newt.before.song", "x.newt.before-2.song", "x.newt.before.that.song", "x.before.song"] {
        std::fs::write(file.0.join(name), BASS).unwrap();
    }
    for _ in 0..2 {
        let (newt, _) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        wait("word of both", || newt.news(0).left.is_some_and(|said| said.contains("before-2.song")));
        let said = newt.news(0).left.unwrap();
        assert!(said.ends_with(" x.newt.before-2.song and x.newt.before.song"), "{said}");
    }
    drop(window);
    for _ in 0..2 {
        let next = House::open(&file.path(), Some("ada")).unwrap();
        wait("word of the song's", || next.news(0).left.is_some_and(|said| said.ends_with(" It's in x.before.song")));
    }
}

/// Newt's old file says something, and nobody can tell what Newt had read by then. So it
/// changes nothing. It gets a name that everybody sees, and Newt is told.
#[test]
fn what_nobody_can_place_after_a_kill_is_set_aside_and_said() {
    let file = File::new("unknown", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let old = BASS.replace("120", "77").replace("D4", "A2");
    std::fs::write(file.0.join("x.newt.song"), &old).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    wait("word of it", || newt.news(0).left.is_some());
    let said = newt.news(0).left.unwrap();
    assert!(said.ends_with(" x.newt.before.song"), "{said}");
    file.has_only(&["x.newt.before.song", "x.newt.song", "x.song"]);
    assert_eq!(says(&file.0.join("x.newt.before.song")), old);
    assert_eq!((window.news(0).text.as_str(), says(&own).as_str(), file.text().as_str()), (BASS, BASS, BASS));
}

/// Newt never comes back. After a minute what lay hidden is gone if it says nothing new,
/// and otherwise there for everybody to see. It doesn't go into the song by itself.
#[test]
#[ignore = "takes a minute"]
fn what_newt_left_is_shown_after_a_minute() {
    let file = File::new("never", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    leave_of("x.newt.song", &file, 1000, BASS, BASS, BASS);
    leave_of("x.newt.song", &file, 2000, BASS, BASS, BASS.replace("D4", "F4"));
    std::thread::sleep(Duration::from_secs(55));
    assert_eq!(file.names().len(), 3, "too early: {:?}", file.names());
    wait("word of it", || window.news(0).left.is_some());
    assert!(window.news(0).left.unwrap().ends_with(" x.newt.before.song"));
    file.has_only(&["x.newt.before.song", "x.song"]);
    assert_eq!(says(&file.0.join("x.newt.before.song")), BASS.replace("D4", "F4"));
    assert_eq!((window.news(0).text.as_str(), file.text().as_str()), (BASS, BASS));
}

/// If Newt's old file says nothing that the song hasn't said, it goes and changes nothing.
#[test]
fn a_file_that_says_nothing_new_after_a_kill_goes() {
    let file = File::new("nothing", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    change(&window, "C4", "E4");
    std::fs::write(file.0.join("x.newt.song"), BASS).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    file.has_only(&["x.newt.song", "x.song"]);
    let now = BASS.replace("C4", "E4");
    assert!(newt.news(0).left.is_none(), "{:?}", newt.news(0).left);
    assert_eq!((window.news(0).text, says(&own), file.text()), (now.clone(), now.clone(), now));
}

/// A program was stopped just as the song's file had gone and the new one hadn't come.
/// Whoever opens the song next has it all the same: as it was to be, or as it was if
/// the new one isn't whole.
#[test]
fn a_song_whose_file_had_just_gone_comes_back() {
    let new = BASS.replace("D4", "F4");
    for (came, is) in [(Some(new.as_str()), new.as_str()), (Some("bpm 120\ntr"), BASS), (None, BASS)] {
        for has_own in [false, true] {
            let file = File::new("stopped", BASS);
            std::fs::remove_file(file.path()).unwrap();
            leave(&file, 1, "bpm 1\n", BASS, "bpm 1\n");
            leave(&file, 2, BASS, &new, BASS);
            came.into_iter().for_each(|text| begin("x.song", &file, &new, text));
            let house = match has_own {
                true => House::join(&file.path(), None, SOON).unwrap().0,
                false => House::open(&file.path(), None).unwrap(),
            };
            assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (is, is), "{came:?}");
            drop(house);
            let files = std::fs::read_dir(&file.0).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
            let left: Vec<_> = files.filter(|name| name.starts_with(".x.song.")).collect();
            assert!(left.is_empty(), "{left:?}");
        }
    }
    // One that was never there doesn't come from anywhere
    let file = File::new("never", BASS);
    std::fs::remove_file(file.path()).unwrap();
    assert!(House::open(&file.path(), None).is_err() && !file.path().exists());
}

/// The same, but somebody has saved before anyone opened it. Theirs is the song, and what
/// was to come gets a name that everybody sees, also if nothing had given its place to it
/// yet. If the song says it already, nothing is left. It isn't enough that the song begins
/// with it: then somebody has deleted the end.
#[test]
fn what_was_to_come_is_kept_if_somebody_was_quicker() {
    let new = BASS.replace("D4", "F4");
    let quicker = BASS.replace("120", "90");
    let (longer, bass) = (format!("{BASS}# the end\n"), BASS.to_string());
    for (song, new, had, is) in [
        (&quicker, &new, Some(BASS), &quicker),
        (&quicker, &new, None, &quicker),
        (&new, &new, Some(BASS), &new),
        (&longer, &bass, None, &longer),
        // (they saved what had been read there before, so that's no change)
        (&longer, &bass, Some(longer.as_str()), &bass),
    ] {
        let file = File::new("quicker", song);
        if let Some(had) = had {
            leave(&file, 2, had, new, had);
        }
        begin("x.song", &file, new, new);
        let house = House::open(&file.path(), None).unwrap();
        wait("the song", || house.news(0).text == *is && file.text() == *is);
        let is_kept = is != new;
        if is_kept {
            wait("word of it", || house.news(0).left.is_some_and(|said| said.ends_with("x.before.song")));
            assert_eq!(std::fs::read_to_string(file.0.join("x.before.song")).unwrap(), *new);
        }
        file.has_only(if is_kept { &["x.before.song", "x.song"] } else { &["x.song"] });
        assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (is.as_str(), is.as_str()));
    }
}

/// Nothing can be written, because the song's file says something that nobody can read. Then
/// somebody writes where it stood before, and that stays there until the song has it. (Or
/// the other way round: then the song's file has had it, and what has it is what stays.)
/// What can't be read stays in the song's file as well, for its writer to mend, whichever
/// of the two is found first.
#[test]
fn an_old_file_stays_until_the_song_is_written() {
    for is_known in [false, true] {
        let file = File::new("needed", BASS);
        let house = House::open(&file.path(), Some("ada")).unwrap();
        let mut editor = std::fs::File::options().write(true).open(file.path()).unwrap();
        change(&house, "120", "90");
        wait("the new one", || file.text().contains("bpm 90"));
        let odd = "bpm 90\ntrack bass\nC4:1 what\n";
        file.replace(odd);
        if is_known {
            wait("word that nobody can read it", || house.news(0).broken.is_some());
        }
        std::io::Write::write_all(&mut editor, BASS.replace("D4", "F4").as_bytes()).unwrap();
        drop(editor);
        let both = BASS.replace("120", "90").replace("D4", "F4");
        wait("the late one in the song", || house.news(0).text == both);
        std::thread::sleep(Duration::from_secs(4));
        let late = [&both, &BASS.replace("D4", "F4")];
        let files: Vec<_> = std::fs::read_dir(&file.0).unwrap().map(|file| file.unwrap().path()).collect();
        let texts: Vec<_> = files.iter().filter_map(|path| std::fs::read_to_string(path).ok()).collect();
        assert!(texts.iter().any(|text| late.contains(&text)), "{:?} {texts:?}", file.names());
        assert!(file.text() == odd && house.news(0).broken.is_some(), "{:?} {:?}", file.text(), house.news(0).broken);
        file.replace(&BASS.replace("120", "90"));
        wait("both in the file", || file.text() == both);
        file.has_only(&["x.song"]);
    }
}

/// A cable from one to the other, as islandmail lays it.
fn cable(a: &File, b: &File) -> [House; 2] {
    let ((ear_a, mouth_b), (ear_b, mouth_a)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
    [House::cable(&a.path(), ear_a, mouth_a).unwrap(), House::cable(&b.path(), ear_b, mouth_b).unwrap()]
}

#[test]
fn a_song_goes_through_the_cable_and_so_does_what_happened_while_it_was_cut() {
    let (here, there) = (File::new("here", BASS), File::new("there", BASS));
    std::fs::remove_file(there.path()).unwrap();
    let window = House::open(&here.path(), Some("ada")).unwrap();
    let ends = cable(&here, &there);
    let (wren, own) = House::join(&there.path(), Some("wren"), SOON).unwrap();
    assert_eq!(says(&own), BASS);
    wait("the song's file on the other side", || says(&there.path()) == BASS);
    wait("who is here", || window.news(0).here.iter().any(|who| called(who) == "wren"));
    std::fs::write(&own, BASS.replace("D4", "F4")).unwrap();
    wait("wren's note", || here.text() == BASS.replace("D4", "F4"));

    // Cut. The end over there had the file, and wren has it now
    drop(ends);
    wait("that wren has gone", || window.news(0).here.is_empty());
    change(&window, "C4", "E4");
    std::fs::write(&own, BASS.replace("D4", "F4").replace("120", "90")).unwrap();
    wait("wren's change in the file there", || there.text().contains("90"));
    let ends = cable(&here, &there);
    let all = "bpm 90\ntrack bass\nE4:1 F4\n";
    wait("all of it on both sides", || [here.text(), there.text(), says(&own)].iter().all(|text| text == all));
    assert!(ends.iter().all(|end| end.ended().is_none() && end.trouble().is_none()));
    drop((window, wren, ends));
    assert_eq!((here.text().as_str(), there.text().as_str()), (all, all));
}

/// Both have the file from the last time, and one has worked on it since.
#[test]
fn two_ends_with_nothing_but_a_file_agree() {
    let (here, there) = (File::new("old", BASS), File::new("new", &BASS.replace("D4", "D4 E4 F4")));
    let ends = cable(&here, &there);
    wait("the same on both sides", || here.text() == there.text());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(here.text(), there.text());
    assert!(ends.iter().all(|end| end.ended().is_none() && end.trouble().is_none()));
}

/// A friend's computer was off while two wrote much here. Their file is as it was then, or has
/// one line more by now, from an editor or from working on it alone. They come again, nothing of
/// what was written here goes, and theirs comes in. If nobody has written down what they had
/// read, their file lies beside the song.
#[test]
fn who_comes_back_to_the_cable_after_long_takes_nothing_back() {
    for (many, new, alone) in [
        (20, "", false),
        (60, "", false),
        (200, "", false),
        (20, "# there\n", false),
        (60, "# there\n", false),
        (200, "# there\n", false),
        (60, "# there\n", true),
    ] {
        let (here, there) = (File::new("long", BASS), File::new("away", BASS));
        std::fs::remove_file(there.path()).unwrap();
        let window = House::open(&here.path(), Some("ada")).unwrap();
        let ends = cable(&here, &there);
        wait("the song's file on the other side", || says(&there.path()) == BASS);
        drop(ends);
        there.has_only(&["x.song"]);
        if alone {
            let house = House::open(&there.path(), Some("bob")).unwrap();
            change(&house, "D4\n", &format!("D4\n{new}"));
            wait("the line there", || there.text().contains(new));
        } else {
            there.save(&format!("{BASS}{new}"));
        }
        for n in 1..=many {
            change(&window, "track bass\n", &format!("track bass\n# {n}\n"));
        }
        let all = format!("{}{new}", window.news(0).text);
        let _ends = cable(&here, &there);
        wait("the same on both sides", || here.text() == all && there.text() == all);
        std::thread::sleep(Duration::from_millis(300));
        assert!(here.text() == all && there.text() == all, "{many}, {new:?}: {}", here.text());
        there.has_only(&["x.song"]);
    }

    let here = File::new("two", BASS);
    let two = ["ada", "bob"].map(|name| House::open(&here.path(), Some(name)).unwrap());
    for n in 0..300 {
        let after = ["track bass\n", "C4:1 D4\n"][n % 2];
        change(&two[n % 2], after, &format!("{after}# {} {n}\n", ["ada", "bob"][n % 2]));
    }
    wait("both of them", || two.iter().all(|house| house.news(0).text.lines().count() == 303));
    let all = two[0].news(0).text;
    let old: String = all.split_inclusive('\n').filter(|line| !line.contains("bob")).collect::<String>() + "# there\n";
    let there = File::new("unclear", &old);
    let ends = cable(&here, &there);
    wait("word of it", || ends[1].news(0).left.is_some_and(|said| said.ends_with(" x.before.song")));
    wait("the song on both sides", || here.text() == all && there.text() == all);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((here.text(), says(&there.0.join("x.before.song"))), (all.clone(), old.clone()));
    there.has_only(&["x.before.song", "x.song"]);

    // Somebody still has it open there, and saves it as it was and then with one line more
    there.save(&old);
    wait("the song again", || there.text() == all);
    there.has_only(&["x.before.song", "x.song"]);
    there.save(&(old.clone() + "# later\n"));
    wait("the song once more", || there.text() == all);
    there.has_only(&["x.before-2.song", "x.before.song", "x.song"]);
    assert_eq!((here.text(), says(&there.0.join("x.before-2.song"))), (all.clone(), old + "# later\n"));

    // But what is written in the song as it is now comes in
    there.save(&(all.clone() + "# now\n"));
    wait("what was written then", || here.text() == all.clone() + "# now\n");
}

/// Two songs that only have the name in common stay two, and both ends hear why.
#[test]
fn two_songs_of_one_name_stay_two() {
    let other = "bpm 77\nkey F minor\ntrack lead\nA5:4 B5:4 | R:8\n";
    let (here, there) = (File::new("one", BASS), File::new("other", other));
    let ends = cable(&here, &there);
    wait("that they are two", || ends.iter().any(|end| end.trouble().is_some()));
    drop(ends);
    assert_eq!((here.text().as_str(), there.text().as_str()), (BASS, other));

    let windows = [&here, &there].map(|file| House::open(&file.path(), None).unwrap());
    let ends = cable(&here, &there);
    wait("that they are two", || ends.iter().any(|end| end.ended().is_some_and(|why| why.contains("two songs"))));
    drop((ends, windows));
    assert_eq!((here.text().as_str(), there.text().as_str()), (BASS, other));
}

/// At the other end is another version of Patina, which puts changes together by other
/// rules. Both ends hear that, whatever is said after it, and neither song changes.
#[test]
fn another_version_is_told_apart() {
    let file = File::new("version", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let ((ear, mut say), (mut hear, mouth)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
    let end = House::cable(&file.path(), ear, mouth).unwrap();
    say.write_all(b"patina 1 old.1 has nothing\n").unwrap();
    let is_told = || end.ended().is_some_and(|why| why.contains("another version of Patina"));
    wait("that it is another version", is_told);
    say.write_all(b"ready\nedit 1 old.1/1 | start@19 \"C4\" => \"F4\"\n").unwrap();
    change(&window, "D4", "E4");
    wait("the change in the file", || file.text() == BASS.replace("D4", "E4"));
    wait("the change at this end", || end.news(0).text == BASS.replace("D4", "E4"));
    assert!(is_told(), "{:?}", end.ended());
    drop((end, window));
    let mut heard = String::new();
    hear.read_to_string(&mut heard).unwrap();
    assert!(heard.starts_with("patina 3 ") && heard.lines().count() == 1, "{heard}");
    assert_eq!(file.text(), BASS.replace("D4", "E4"));
}

/// Whoever is at the other end may say what they like, but no song here ever
/// names a file outside its folder because of them. And from here nothing goes
/// there that says where something lies.
#[test]
fn a_cable_passes_no_file_on_from_outside_the_folder() {
    let file = File::new("fence", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let far = |edit: &str| {
        let ((ear, mut to_us), (from_us, mouth)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
        let end = House::cable(&file.path(), ear, mouth).unwrap();
        let mut song = Song::join("stranger.1");
        let link = song.connect();
        let mut from_us = BufReader::new(from_us);
        while !song.is_told() {
            song.lines(link).iter().for_each(|line| writeln!(to_us, "{line}").unwrap());
            let mut line = String::new();
            from_us.read_line(&mut line).unwrap();
            song.hear(link, line.trim_end()).unwrap();
        }
        let old = "track bass";
        let splice = Splice { at: song.text().find(old).unwrap(), old: old.to_string(), new: format!("{old} {edit}") };
        song.edit(song.version(), &[splice]).unwrap().unwrap();
        song.lines(link).iter().for_each(|line| writeln!(to_us, "{line}").unwrap());
        (end, song, to_us, from_us)
    };
    let kept = far("sample=/etc/x.wav");
    wait("that the cable is cut", || kept.0.ended().is_some());
    assert!(kept.0.ended().unwrap().starts_with("line 2: /etc/x.wav is not in the song's folder"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((window.news(0).text.as_str(), file.text().as_str()), (BASS, BASS));
    drop(kept);

    // Anything else gets through
    let passed = far("pan=0.5");
    wait("a stranger's change", || file.text().contains("track bass pan=0.5\n"));
    // While they are here, what is saved here is looked at too
    file.save(&BASS.replace("track bass", "track bass scl=../../mine.scl"));
    wait("word that it can't be sent", || window.news(0).broken.is_some());
    let why = window.news(0).broken.unwrap();
    assert!(why.starts_with("line 2: ../../mine.scl is not in the song's folder"), "{why}");
    assert!(passed.0.ended().is_none() && !window.news(0).text.contains("mine"));
}

/// Newt's program kept its notes in another folder for a while, or on another computer. So the one
/// that is found here is from before Ada's lines, and Newt's file has them. Each of them stays,
/// once, and what Newt has saved since is in the song or beside it.
#[test]
fn a_note_that_is_older_than_the_file_doubles_nothing() {
    let mut bad = Vec::new();
    for (many, new, beside) in
        [(3, "", ""), (3, "# late\n", ""), (40, "# late\n", ""), (3, "", "# late\n"), (40, "", "# late\n")]
    {
        let file = File::new("older", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let note = note_of(&own).unwrap();
        wait("Newt's file and its note", || says(&own) == BASS && note.is_file());
        let old = std::fs::read(&note).unwrap();
        for n in 0..many {
            change(&window, "bpm 120\n", &format!("bpm 120\n# ada {n}\n"));
        }
        let now = window.news(0).text;
        wait("all of it in Newt's file", || says(&own) == now);
        kill(newt, &own);
        std::fs::write(&note, &old).unwrap();
        std::fs::write(&own, now.replace("120\n", &format!("120\n{beside}")) + new).unwrap();
        let (newt, _) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        let text = window.news(0).text;
        let twice = (0..many).filter(|n| text.matches(&format!("# ada {n}\n")).count() != 1).count();
        let has_new = !new.is_empty() || !beside.is_empty();
        let is_there = !has_new || text.matches("# late\n").count() == 1 || newt.news(0).left.is_some();
        if twice > 0 || !is_there {
            bad.push(format!("{many} lines, {new:?}, {beside:?}: {twice} not there once, the new one there: {is_there}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Ada changes the song in the window a dozen times while nothing can be written in its file, and
/// then her program ends. Newt has heard them all. They stay, once, whoever comes next.
#[test]
fn what_the_window_said_and_could_not_write_stays() {
    for name in ["ada", "robin"] {
        let file = File::new("told", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let note = note_of(&file.path()).unwrap();
        wait("the note", || note.is_file() && says(&own) == BASS);
        let away = note.with_extension("away");
        std::fs::rename(&note, &away).unwrap();
        std::fs::create_dir(&note).unwrap();
        for n in 0..12 {
            change(&window, "bpm 120\n", &format!("bpm 120\n# ada {n}\n"));
        }
        let now = window.news(0).text;
        wait("Newt has heard them", || newt.news(0).text == now);
        assert_eq!(file.text(), BASS);
        drop(window);
        std::fs::remove_dir(&note).unwrap();
        std::fs::rename(&away, &note).unwrap();
        let window = House::open(&file.path(), Some(name)).unwrap();
        let all = || [window.news(0).text, newt.news(0).text, says(&own), file.text()];
        let since = Instant::now();
        while !all().iter().all(|text| *text == now) {
            assert!(since.elapsed() < 2 * SOON, "{name}: {:?} and not {now:?}", all());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Newt's editor has had the file open since long before Newt's program was killed, and Ada has
/// changed much since then. It saves before the next Newt comes, or after that. Nobody knows what
/// Newt had read, so none of Ada's lines goes, and what Newt saved lies beside the song. But if the
/// editor has read the file just now it comes in as ever.
#[test]
fn an_editor_from_long_before_a_kill_takes_nothing_out() {
    for (is_late, is_new) in [(false, false), (true, false), (false, true), (true, true)] {
        let file = File::new("ago", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let mut read = BASS.to_string();
        for n in 0..50 {
            change(&window, "bpm 120\n", &format!("bpm 120\n# ada {n}\n"));
            let now = window.news(0).text;
            wait("Ada's line in Newt's file", || says(&own) == now);
            if n == 5 || is_new {
                read = now;
            }
        }
        let now = window.news(0).text;
        kill(newt, &own);
        let saved = read + "# newt\n";
        if !is_late {
            std::fs::write(&own, &saved).unwrap();
        }
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        if is_late {
            wait("Newt's new file", || says(&own) == now);
            std::fs::write(&own, &saved).unwrap();
        }
        let what = format!("late {is_late}, new {is_new}");
        if is_new {
            wait(&what, || window.news(0).text == saved && says(&own) == saved && file.text() == saved);
            assert!(newt.news(0).left.is_none(), "{what}: {:?}", newt.news(0).left);
        } else {
            wait(&what, || newt.news(0).left.is_some_and(|said| said.ends_with(" x.newt.before.song")));
            assert_eq!(says(&file.0.join("x.newt.before.song")), saved, "{what}");
            wait(&what, || window.news(0).text == now && says(&own) == now && file.text() == now);
        }
    }
}
