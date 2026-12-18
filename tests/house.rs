//! One who has a song open (src/live/house.rs), with a real file: what is
//! changed in the window gets into the file, what an editor saves gets into the
//! window, and nothing is lost if both happen at once.

use patina::hand::Splice;
use patina::live::house::House;
use patina::live::{called, hash, journal_of, Song};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";
const SOON: Duration = Duration::from_secs(5);

fn state() -> PathBuf {
    std::env::temp_dir().join(format!("patina-house-state-{}", std::process::id()))
}

/// A song in a folder of its own, which goes when the test is over.
struct File(PathBuf);

impl File {
    fn new(name: &str, text: &str) -> Self {
        // (two tests may choose the same name)
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        static STATE: std::sync::Once = std::sync::Once::new();
        // (what is written down goes to no folder of whoever runs this)
        STATE.call_once(|| std::env::set_var("PATINA_STATE", state()));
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

/// Somebody's program is killed now: their file stays as it is, and so does what is written down
/// of it.
fn kill(house: House, own: &Path) {
    let files = [own.to_path_buf(), journal_of(own).unwrap()];
    let left = files.clone().map(|file| std::fs::read(file).unwrap());
    drop(house);
    wait("that it has gone", || !own.exists() || own.ends_with("x.song"));
    files.iter().zip(left).for_each(|(file, text)| std::fs::write(file, text).unwrap());
}

/// Beside this file lies the one that made way for the text that came there as number `number`, from
/// the last program that had it, and it says this.
fn lies_aside(own: &Path, number: usize, says: impl AsRef<[u8]>) {
    let journal = std::fs::read_to_string(journal_of(own).unwrap()).unwrap();
    let mark = journal.lines().filter_map(|line| line.split_once(" by ")).last().unwrap().1;
    let name = own.file_name().unwrap().to_string_lossy();
    std::fs::write(own.with_file_name(format!(".{name}.{mark}-{number}.was")), says).unwrap();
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

/// What can't be read as a text is nobody's to delete, and neither is a file that somebody
/// has emptied.
#[test]
fn what_is_no_text_where_the_file_stood_is_set_aside_and_said() {
    let file = File::new("bytes", BASS);
    drop(House::open(&file.path(), None).unwrap());
    let odd = [BASS.as_bytes(), &[b'#', 0xe4, b'\n']].concat();
    lies_aside(&file.path(), 1, &odd);
    lies_aside(&file.path(), 2, "");
    let house = House::open(&file.path(), None).unwrap();
    wait("word of both", || house.news(0).left.is_some_and(|said| said.contains("x.before-2.song")));
    let read = |name: &str| std::fs::read(file.0.join(name)).unwrap();
    assert!(read("x.before.song") == odd && read("x.before-2.song").is_empty());
    assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (BASS, BASS));
    assert_eq!(file.names(), ["x.before-2.song", "x.before.song", "x.song"]);
}

/// A program was killed as it moved the song's file aside, and a network drive does that only now, while
/// the next one works. The song is there again, and nothing of it is missing.
#[test]
fn a_song_that_is_moved_away_late_comes_back() {
    let file = File::new("late-move", BASS);
    kill(House::open(&file.path(), Some("ada")).unwrap(), &file.path());
    lies_aside(&file.path(), 9, "");
    let hidden = file.names().into_iter().find(|name| name.ends_with("-9.was")).unwrap();
    std::fs::remove_file(file.0.join(&hidden)).unwrap();
    let house = House::open(&file.path(), Some("ada")).unwrap();
    change(&house, "D4", "F4");
    let now = house.news(0).text;
    wait("it in the file", || file.text() == now);
    std::fs::rename(file.path(), file.0.join(hidden)).unwrap();
    wait("the song's file", || file.path().exists());
    assert_eq!((file.text(), house.news(0).text), (now.clone(), now));
    file.has_only(&["x.song"]);
}

/// A Patina from before there were journals was stopped here, or somebody saved in the file that it had
/// moved aside. What nobody else has lies beside the song then, where everybody sees it, and what is in
/// the song goes. If the song's file is missing it's there again, as it was to be or as it was.
#[test]
fn what_an_older_patina_left_is_not_lost() {
    let (new, late) = (BASS.replace("D4", "F4"), BASS.replace("D4", "A2"));
    let is = |text: &str| hash(text.as_bytes());
    let was = |number: usize, says: &str| (format!(".x.song.{number}-{:016x}-{:016x}.was", is(BASS), is(&new)), says.to_string());
    let tmp = |says: &str| (format!(".x.song.1-{:016x}.tmp", is(&new)), says.to_string());
    let (has, none) = (Some(BASS), None);
    for (song, left, text, beside) in [
        (has, vec![was(1, BASS), was(2, &late)], BASS, vec![&late]),
        (has, vec![was(1, BASS), tmp(&new)], BASS, vec![&new]),
        (Some(new.as_str()), vec![was(1, BASS), tmp(&new)], &new, vec![]),
        (has, vec![tmp("bpm 120\ntr")], BASS, vec![]),
        (none, vec![was(1, BASS), tmp(&new)], &new, vec![]),
        (none, vec![was(1, BASS), tmp("bpm 120\ntr")], BASS, vec![]),
        (none, vec![was(1, BASS), was(2, &late)], &late, vec![]),
    ] {
        let what = format!("{song:?} {left:?}");
        let file = File::new("older", BASS);
        song.map_or_else(|| std::fs::remove_file(file.path()).unwrap(), |song| file.save(song));
        left.iter().for_each(|(name, says)| std::fs::write(file.0.join(name), says).unwrap());
        let house = House::open(&file.path(), None).unwrap();
        assert_eq!((house.news(0).text.as_str(), file.text().as_str()), (text, text), "{what}");
        let said = house.news(0).left;
        assert_eq!(said.is_some(), song.is_none() || !beside.is_empty(), "{what}: {said:?}");
        file.has_only(if beside.is_empty() { &["x.song"] } else { &["x.before.song", "x.song"] });
        beside.iter().for_each(|text| assert_eq!(says(&file.0.join("x.before.song")), **text, "{what}"));
    }
}

/// Newt saved where the file had stood before, and the program was killed. The next one heard that and
/// one line more, and was killed as well before the old file had gone. To the one after that it's no
/// news: Newt's later line stays, what somebody has changed since does too, and nobody is told of a
/// save that came too late.
#[test]
fn a_late_save_is_heard_once_however_many_programs_are_killed() {
    let file = File::new("thrice", BASS);
    let window = House::open(&file.path(), Some("ada")).unwrap();
    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    wait("Newt's file", || says(&own) == BASS);
    change(&window, "C4", "E4");
    let read = BASS.replace("C4", "E4");
    wait("ada's note", || says(&own) == read);
    kill(newt, &own);
    let lies_there = |number| lies_aside(&own, number, format!("{BASS}# late\n"));
    lies_there(1);

    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let all = format!("{read}# late\n");
    wait("the late line", || window.news(0).text == all && says(&own) == all);
    let all = format!("{all}# newt\n");
    std::fs::write(&own, &all).unwrap();
    wait("Newt's next line", || window.news(0).text == all && file.text() == all);
    kill(newt, &own);
    lies_there(2);
    change(&window, "# late\n", "# later\n");

    let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
    let all = all.replace("# late\n", "# later\n");
    file.has_only(&["x.newt.song", "x.song"]);
    wait("the same in both files", || says(&own) == all && file.text() == all);
    assert_eq!((window.news(0).text, newt.news(0).left), (all, None));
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
/// when nobody is killed. If Newt has saved something else with it, that comes in.
#[test]
fn an_old_copy_saved_after_a_kill_takes_nothing_out() {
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
        file.has_only(&["x.newt.song", "x.song"]);
        assert!(newt.news(0).went.is_empty());
    }
}

/// Newt's journal is gone, or cut off. Then nobody can tell what Newt has changed, or not all of it.
/// Nothing that others wrote is taken out, and what Newt wrote is in the song or lies beside it.
#[test]
fn a_file_whose_journal_is_not_whole_takes_nothing_out() {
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
        let (journal, says_all) = (journal_of(&own).unwrap(), says(&journal_of(&own).unwrap()));
        std::fs::write(&journal, &says_all[..(part * says_all.len() as f64) as usize]).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let beside = file.0.join("x.newt.before.song");
        let is_there = || window.news(0).text == format!("{now}# late\n") || beside.exists() && says(&beside) == old;
        wait("what Newt wrote", is_there);
        wait("the same everywhere", || {
            let text = window.news(0).text;
            says(&own) == text && file.text() == text
        });
        assert_eq!(window.news(0).text.replace("# late\n", ""), now, "{part}");
        assert!(part > 0.0 || beside.exists() && newt.news(0).left.is_some(), "{part}");
    }
}

/// Nothing can be written down: here a folder has the journal's name. With somebody else there nothing
/// new comes into the song's file then, and that is said. Whoever is alone goes on as ever, and hears
/// of it too. Newt has all that Ada did, so it's there once somebody can write it down.
#[test]
fn what_cannot_be_written_down_is_said_and_stays() {
    for name in ["ada", "robin"] {
        let file = File::new("unwritten", BASS);
        let journal = journal_of(&file.path()).unwrap();
        std::fs::create_dir_all(&journal).unwrap();
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let said = window.news(0).trouble.unwrap();
        assert!(said.contains("can't be written down"), "{said}");
        change(&window, "C4", "E4");
        let alone = window.news(0).text;
        wait("it in the file", || file.text() == alone);
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        for n in 0..12 {
            change(&window, "bpm 120\n", &format!("bpm 120\n# ada {n}\n"));
        }
        let now = window.news(0).text;
        wait("Newt has heard them", || newt.news(0).text == now);
        std::thread::sleep(Duration::from_millis(500));
        assert!(file.text() == alone && window.news(0).trouble.is_some_and(|said| said.contains("written down")));
        drop(window);
        std::fs::remove_dir(&journal).unwrap();
        let window = House::open(&file.path(), Some(name)).unwrap();
        agree(name, &now, || vec![window.news(0).text, newt.news(0).text, says(&own), file.text()]);
        assert_eq!(window.news(0).trouble, None);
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

/// A program was stopped just as the song's file had gone and the new one hadn't come. Whoever opens
/// the song next has it all the same, with what was written down by then, and says so once.
#[test]
fn a_song_whose_file_had_just_gone_comes_back() {
    for has_own in [false, true] {
        let file = File::new("stopped", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        change(&window, "D4", "F4");
        let new = window.news(0).text;
        wait("it in the file", || file.text() == new);
        kill(window, &file.path());
        lies_aside(&file.path(), 1, BASS);
        let hidden = file.names().into_iter().find(|name| name.ends_with("-1.was")).unwrap();
        let mark = hidden.strip_prefix(".x.song.").and_then(|rest| rest.strip_suffix("-1.was")).unwrap();
        std::fs::rename(file.path(), file.0.join(format!("x.was-{mark}-2.song"))).unwrap();
        let house = match has_own {
            true => House::join(&file.path(), None, SOON).unwrap().0,
            false => House::open(&file.path(), None).unwrap(),
        };
        assert_eq!((house.news(0).text, file.text()), (new.clone(), new));
        let said = house.news(0).left.unwrap();
        assert!(said.contains(&format!("from x.was-{mark}-2.song")), "{said}");
        drop(house);
        file.has_only(&["x.song"]);
    }
    // One that was never there doesn't come from anywhere
    let file = File::new("never", BASS);
    std::fs::remove_file(file.path()).unwrap();
    assert!(House::open(&file.path(), None).is_err() && !file.path().exists());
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
    assert!(heard.starts_with("patina 4 ") && heard.lines().count() == 1, "{heard}");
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

/// Newt's program kept its journal in another folder for a while, or on another computer. So the one
/// that is found here is from before Ada's lines, and Newt's file has them. Each of them stays,
/// once, and what Newt has saved since is in the song or beside it.
#[test]
fn a_journal_that_is_older_than_the_file_doubles_nothing() {
    let mut bad = Vec::new();
    for (many, new, beside) in
        [(3, "", ""), (3, "# late\n", ""), (40, "# late\n", ""), (3, "", "# late\n"), (40, "", "# late\n")]
    {
        let file = File::new("older", BASS);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let journal = journal_of(&own).unwrap();
        wait("Newt's file and its journal", || says(&own) == BASS && journal.is_file());
        let old = std::fs::read(&journal).unwrap();
        for n in 0..many {
            change(&window, "bpm 120\n", &format!("bpm 120\n# ada {n}\n"));
        }
        let now = window.news(0).text;
        wait("all of it in Newt's file", || says(&own) == now);
        kill(newt, &own);
        std::fs::write(&journal, &old).unwrap();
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

/// Newt's editor has had the file open since long before Newt's program was killed, and Ada has
/// changed much since then. It saves before the next Newt comes, or after that. The journal goes
/// back that far, so none of Ada's lines goes, and what Newt saved comes in.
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
        let (what, all) = (format!("late {is_late}, new {is_new}"), now + "# newt\n");
        let is_all = || [window.news(0).text, says(&own), file.text()].iter().all(|text| *text == all);
        let since = Instant::now();
        while !is_all() {
            let left = newt.news(0).left;
            assert!(since.elapsed() < 2 * SOON, "{what}: {left:?} {:?}", [window.news(0).text, says(&own), file.text()]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(newt.news(0).left.is_none(), "{what}: {:?}", newt.news(0).left);
    }
}

/// Soon all of these say the same, and they go on saying it.
fn agree(what: &str, all: &str, texts: impl Fn() -> Vec<String>) {
    let since = Instant::now();
    while texts().iter().any(|text| text != all) {
        assert!(since.elapsed() < 2 * SOON, "{what}: {:?} and not {all:?}", texts());
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(texts().iter().all(|text| text == all), "{what}: {:?} and no longer {all:?}", texts());
}

/// Newt's program is killed, and Newt writes a line. Ada has written the same one meanwhile, in
/// another place or behind another one, or has taken out what Newt takes out too. It looks as if
/// Newt had read that, but nobody can have. Newt's line comes in, and Ada's stays.
#[test]
fn who_wrote_the_same_line_elsewhere_after_a_kill_is_heard() {
    let (song, line) = (format!("{BASS}# one\n# two\n# three\n"), "C4:1 D4\n");
    let cases = [
        (format!("{song}{line}"), vec![("# one\n", "# one\nC4:1 D4\n")], line),
        (format!("{song}{line}"), vec![("# three\n", "# three\nE4 F4\n"), ("E4 F4\n", "E4 F4\nC4:1 D4\n")], line),
        (song.replace("# two\n", "") + "# newt\n", vec![("# two\n", "")], "# newt\n"),
    ];
    let open = |_| {
        let file = File::new("same", &song);
        let window = House::open(&file.path(), Some("ada")).unwrap();
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        wait("Newt's file and its journal", || says(&own) == song && journal_of(&own).unwrap().is_file());
        (file, window, newt, own)
    };
    let all: Vec<_> = cases.iter().map(open).collect();
    all.last().unwrap().0.can_be_read();
    for ((saved, adas, new), (file, window, newt, own)) in cases.into_iter().zip(all) {
        kill(newt, &own);
        std::fs::write(&own, &saved).unwrap();
        for (old, new) in adas {
            change(&window, old, new);
        }
        // (where two write at one place, either of them may come first)
        let sorted = |text: String| {
            let mut lines: Vec<_> = text.lines().collect();
            lines.sort();
            lines.join("\n")
        };
        let whole = sorted(window.news(0).text + new);
        let (newt, own) = House::join(&file.path(), Some("newt"), SOON).unwrap();
        let texts = || vec![window.news(0).text, newt.news(0).text, says(&own), file.text()];
        agree(&saved, &whole, || texts().into_iter().map(sorted).collect());
        assert!(texts().iter().all(|text| *text == texts()[0]), "{saved:?}: {:?}", texts());
        assert_eq!(newt.news(0).left, None, "{saved:?}");
    }
}

/// Without a cable Bob works on the song alone, evening after evening. (If it `breaks` while both are
/// at it, Bob first goes on in the same program.) Ada goes on too, in one that never ends. Then there
/// is a cable again: all that either has written is on both sides, once, and nothing lies beside it.
fn comes_back_after(evenings: usize, saves: usize, breaks: bool) {
    let what = format!("{evenings} evenings with {saves} saves, the cable breaks: {breaks}");
    let (here, there) = (File::new("evenings", BASS), File::new("evenings-there", BASS));
    std::fs::remove_file(there.path()).unwrap();
    let window = House::open(&here.path(), Some("ada")).unwrap();
    let ends = cable(&here, &there);
    wait("the song's file on the other side", || says(&there.path()) == BASS);
    let bob = breaks.then(|| House::open(&there.path(), Some("bob")).unwrap());
    change(&window, "track bass\n", "track bass\n# both\n");
    let both = window.news(0).text;
    agree(&what, &both, || vec![here.text(), there.text()]);
    drop(ends);
    let writes = |house: &House, old: &str, new: &str| {
        change(house, old, new);
        let now = house.news(0).text;
        wait("it in Bob's file", || there.text() == now);
    };
    if let Some(bob) = bob {
        wait("that Ada has gone", || bob.news(0).here.is_empty());
        for n in 0..10 {
            writes(&bob, "D4\n", &format!("D4\n# broken {n}\n"));
        }
    }
    there.has_only(&["x.song"]);
    for n in 0..30 {
        change(&window, "track bass\n", &format!("track bass\n# ada {n}\n"));
    }
    for evening in 0..evenings {
        let bob = House::open(&there.path(), Some("bob")).unwrap();
        let first = if evening == 0 { "# take 0\n" } else { "" };
        writes(&bob, "D4\n", &format!("D4\n# evening {evening}\n{first}"));
        for take in evening * saves..(evening + 1) * saves {
            writes(&bob, &format!("# take {take}\n"), &format!("# take {}\n", take + 1));
        }
    }
    there.has_only(&["x.song"]);
    let theirs = there.text();
    let from = theirs.find("C4:1 D4\n").unwrap();
    let all = window.news(0).text.replace("C4:1 D4\n", &theirs[from..]);
    let ends = cable(&here, &there);
    agree(&what, &all, || vec![window.news(0).text, here.text(), there.text()]);
    there.has_only(&["x.song"]);
    assert!(ends.iter().all(|end| end.news(0).left.is_none()), "{what}: {:?}", ends[1].news(0).left);
}

#[test]
fn what_somebody_did_alone_for_many_evenings_comes_in() {
    comes_back_after(1, 10, false);
    comes_back_after(20, 10, false);
}

#[test]
fn what_was_done_after_the_cable_broke_comes_in() {
    comes_back_after(0, 0, true);
    comes_back_after(20, 10, true);
}

/// Nearly five thousand saves.
#[test]
#[ignore = "takes minutes"]
fn what_somebody_did_alone_for_months_comes_in() {
    comes_back_after(120, 40, false);
    comes_back_after(120, 40, true);
}
