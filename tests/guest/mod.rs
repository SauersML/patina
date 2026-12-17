//! Somebody who has a song open and does everything by hand, so that a test
//! sees all that happens at the door and in the song.

use patina::live::door::{Door, Knock, Mouth};
use patina::live::{new_name, Song};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};

enum Event {
    Mine,
    Came(usize, Mouth),
    Heard(usize, String),
    Gone(usize),
}

pub struct Guest {
    me: String,
    pub song: Song,
    pub door: Option<Door>,
    events: Receiver<Event>,
    pub ways: BTreeMap<usize, (Mouth, usize)>,
    /// Everything that happened: `mine`, `came`, `gone`.
    pub diary: Vec<&'static str>,
    /// What was said about each edit.
    pub edits: BTreeMap<usize, String>,
    file: PathBuf,
    /// It never wants to be the next keeper.
    pub modest: bool,
}

impl Guest {
    pub fn at(file: &Path, name: &str) -> Self {
        let (tell, events) = channel();
        let next = AtomicUsize::new(0);
        let door = Door::at(file, move |knock| match knock {
            Knock::Mine => drop(tell.send(Event::Mine)),
            Knock::Came(ear, mouth) => {
                let (id, tell) = (next.fetch_add(1, Ordering::Relaxed), tell.clone());
                let _ = tell.send(Event::Came(id, mouth));
                std::thread::spawn(move || {
                    for line in BufReader::new(ear).lines().map_while(Result::ok) {
                        let _ = tell.send(Event::Heard(id, line));
                    }
                    let _ = tell.send(Event::Gone(id));
                });
            }
        });
        let me = new_name(name);
        Self {
            song: Song::join(&me),
            me,
            door: Some(door.unwrap()),
            events,
            ways: BTreeMap::new(),
            diary: Vec::new(),
            edits: BTreeMap::new(),
            file: file.to_path_buf(),
            modest: false,
        }
    }

    /// Whatever has happened by now, and what there is to say about it.
    pub fn look(&mut self) {
        let had = !self.song.text().is_empty();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Mine => {
                    self.diary.push("mine");
                    if self.song.text().is_empty() {
                        let text = std::fs::read_to_string(&self.file).unwrap();
                        self.song = Song::open(&self.me, &text).unwrap();
                    }
                }
                Event::Came(id, mouth) => {
                    self.diary.push("came");
                    self.ways.insert(id, (mouth, self.song.connect()));
                }
                Event::Heard(id, line) => {
                    let Some((_, link)) = self.ways.get(&id) else { continue };
                    let edit = self.song.version();
                    self.song.hear(*link, &line).unwrap();
                    if self.song.version() > edit {
                        self.edits.insert(edit, line);
                    }
                }
                Event::Gone(id) => {
                    self.diary.push("gone");
                    let (_, link) = self.ways.remove(&id).expect("once for everyone");
                    self.song.leave(link);
                }
            }
        }
        if !had && !self.song.text().is_empty() && !self.modest {
            self.door.iter().for_each(Door::have_song);
        }
        for (mouth, link) in self.ways.values_mut() {
            for line in self.song.lines(*link) {
                // (they may be gone already)
                let _ = writeln!(mouth, "{line}");
            }
        }
    }
}
