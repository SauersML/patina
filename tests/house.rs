//! One who has a song open (src/live/house.rs), with a real file: what is
//! changed in the window gets into the file, what an editor saves gets into the
//! window, and nothing is lost if both happen at once.

use patina::hand::Splice;
use patina::live::called;
use patina::live::house::House;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";

/// A song in a folder of its own, which goes when the test is over.
struct File(PathBuf);

impl File {
    fn new(name: &str, text: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("patina-house-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.song"), text).unwrap();
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("x.song")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.path()).unwrap()
    }

    fn save(&self, text: &str) {
        std::fs::write(self.path(), text).unwrap();
    }

    /// As an editor does that puts a new file in the old one's place.
    fn replace(&self, text: &str) {
        std::fs::write(self.0.join("new"), text).unwrap();
        std::fs::rename(self.0.join("new"), self.path()).unwrap();
    }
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
    let left = std::fs::read_dir(&file.0).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>();
    assert_eq!(left, ["x.song"]);
}

/// Somebody saves the whole file again and again, in both ways editors have,
/// while just as many changes come from the window.
#[test]
fn a_save_at_the_very_moment_something_new_is_written_is_not_lost() {
    const MANY: usize = 300;
    let file = File::new("moment", &format!("{BASS}# the end\n"));
    let house = House::open(&file.path(), None).unwrap();
    std::thread::scope(|all| {
        all.spawn(|| {
            for n in 0..MANY {
                let news = house.news(0);
                let new = format!("# hand {n}\n");
                house.edit(news.version, &[Splice { at: 0, old: String::new(), new }]).unwrap().unwrap();
                std::thread::sleep(Duration::from_micros(n as u64 * 7919 % 17_000));
            }
        });
        all.spawn(|| {
            for n in 0..MANY {
                let text = file.text();
                assert!(text.ends_with("# the end\n"), "half a file: {text}");
                let text = text.replace("# the end\n", &format!("# editor {n}\n# the end\n"));
                if n % 2 == 0 { file.save(&text) } else { file.replace(&text) }
                // (the next save has to know this one: an editor that is faster
                // than a look has it in its own text, but here it reads anew)
                wait("the editor's line", || house.news(0).text.contains(&format!("# editor {n}\n")));
                std::thread::sleep(Duration::from_micros(n as u64 * 104_729 % 9_000));
            }
        });
    });
    let text = house.news(0).text;
    let count = |what: &str| text.lines().filter(|line| line.starts_with(what)).count();
    assert_eq!((count("# hand"), count("# editor")), (MANY, MANY), "{text}");
    assert!(house.news(0).aside.is_empty());
    wait("all of it in the file", || file.text() == text);
}
