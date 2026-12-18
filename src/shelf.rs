// What a modelled instrument played last time, kept on disk.
//
// An instrument with no `excite=` is rendered ahead of the desk (pipeline.rs)
// and hears nothing but its own events: its samples follow from its spec,
// those events, the sample rate, this program and the kind of processor, and
// from nothing else. So they are kept in a file named by a hash of all of that.
// (And from the system's sine: an update of its math library may change a last
// bit.) Change a note of the cello, and only the cello is played again; the
// guitars come from here, bit for bit what they would play. A track's fader,
// EQ and sends sit on the desk, behind this: turning them plays nothing again.
// No spec names a file: a tuning read from one (`scl=`) is in it, or in the
// events, as numbers. One that did would need the file's size and date in the
// name.
// Voice cards and drums share a supply rail: each of them hears all the
// others, and they are always played.
//
// The files lie where the system keeps such things, or in `PATINA_CACHE`
// (`PATINA_CACHE=off`: nowhere). The ones not used for longest go when there
// is more than KEEP of them; all of them may be deleted at any time. The small
// notes on songs that are played together (live/) lie there too. They don't
// count for that, and stay for NOTED.

use crate::song::{dispatch, EventKind, Song};
use crate::voice_manager::VoiceManager;
use std::fs::{self, File};
use std::hash::Hasher;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Bytes on disk, at most: three quarters of an hour of one instrument.
const KEEP: u64 = 1 << 30;
const ENDING: &str = "patina-played";
/// So long a note stays that nobody has changed: 90 days.
const NOTED: Duration = Duration::from_secs(90 * 24 * 3600);
/// What the last ones who had a song open have changed in it (live/since.rs).
const LEFT: &str = "patina-left";
/// An instrument asleep, whose strip is skipped.
const ASLEEP: [u8; 8] = [0xff; 8];

type Frame = Option<(f32, f32)>;

pub(crate) struct Shelf(PathBuf);

/// One instrument's samples, coming from the shelf or going there.
pub(crate) enum Kept {
    No,
    Here(BufReader<File>),
    Going(Going),
}

/// A file being written; it gets its name when the last sample is in it.
pub(crate) struct Going {
    file: BufWriter<File>,
    path: PathBuf,
    name: PathBuf,
    frames: usize,
}

impl Shelf {
    /// What the texts in somebody's file held (live/noted.rs).
    pub const READ: &str = "patina-read";

    pub fn open() -> Option<Self> {
        Self::at(Self::folder()?)
    }

    fn folder() -> Option<PathBuf> {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        Some(match var("PATINA_CACHE") {
            Some(off) if off.as_os_str() == "off" => return None,
            Some(dir) => dir,
            None if cfg!(target_os = "macos") => var("HOME")?.join("Library/Caches/Patina"),
            None if cfg!(windows) => var("LOCALAPPDATA")?.join("Patina").join("cache"),
            None => var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?.join("patina"),
        })
    }

    pub fn at(dir: PathBuf) -> Option<Self> {
        fs::create_dir_all(&dir).ok()?;
        Some(Self(dir))
    }

    /// Where that is written down for this song.
    pub fn note(&self, song: u64) -> PathBuf {
        self.0.join(format!("{song:016x}.{LEFT}"))
    }

    /// And what had been read in this file, also if the folder isn't there yet.
    pub fn read(file: u64) -> Option<PathBuf> {
        Some(Self::folder()?.join(format!("{file:016x}.{}", Self::READ)))
    }

    /// `frames` samples of instrument `index`: from here, or on their way.
    pub fn find(&self, song: &Song, index: usize, open: bool, rate: f32, frames: usize) -> Kept {
        let Some(name) = name(song, index, open, rate) else { return Kept::No };
        let name = self.0.join(name);
        if let Ok(file) = File::options().read(true).write(true).open(&name) {
            // (a longer song with the same notes begins with the same samples)
            if file.metadata().is_ok_and(|m| m.len() >= 8 * frames as u64) {
                // (used now: the last to go)
                let _ = file.set_modified(SystemTime::now());
                return Kept::Here(BufReader::with_capacity(1 << 16, file));
            }
        }
        // (two programs may be at it at once)
        let path = name.with_extension(format!("{}-{index}.{ENDING}", std::process::id()));
        match File::create(&path) {
            Ok(file) => Kept::Going(Going { file: BufWriter::with_capacity(1 << 16, file), path, name, frames }),
            Err(_) => Kept::No,
        }
    }

    /// Delete the notes that are too old, and of the rest what was not used for longest, down to
    /// `keep` bytes.
    pub fn tidy(&self, keep: u64) {
        let Ok(all) = fs::read_dir(&self.0) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = all
            .filter_map(|e| {
                let (path, about) = (e.as_ref().ok()?.path(), e.as_ref().ok()?.metadata().ok()?);
                let (ending, when) = (path.extension()?, about.modified().ok()?);
                if [LEFT, Self::READ].iter().any(|note| ending == *note) {
                    if when.elapsed().is_ok_and(|age| age > NOTED) {
                        let _ = fs::remove_file(&path);
                    }
                    return None;
                }
                (ending == ENDING).then_some((when, about.len(), path))
            })
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let mut sum = 0;
        for (_, bytes, path) in files {
            sum += bytes;
            if sum > keep {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub fn tidy_up(&self) {
        self.tidy(KEEP);
    }
}

impl Kept {
    /// The next `n` samples, when they are here.
    pub fn read(&mut self, n: usize, out: &mut Vec<Frame>) -> bool {
        let Kept::Here(file) = self else { return false };
        for _ in 0..n {
            let mut b = [0; 8];
            file.read_exact(&mut b).expect("the cache of played instruments broke off");
            let half = |k: usize| f32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
            out.push((b != ASLEEP).then(|| (half(0), half(4))));
        }
        true
    }

    /// Put these on the shelf (a full disk only means they are not).
    pub fn write(&mut self, played: &[Frame]) {
        let Kept::Going(g) = self else { return };
        let mut ok = true;
        for f in played {
            let b = f.map_or(ASLEEP, |(l, r)| {
                let (l, r) = (l.to_le_bytes(), r.to_le_bytes());
                [l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]]
            });
            ok &= g.file.write_all(&b).is_ok();
        }
        g.frames -= played.len();
        if ok && g.frames == 0 && g.file.flush().is_ok() {
            let _ = fs::rename(&g.path, &g.name);
        }
        if !ok || g.frames == 0 {
            *self = Kept::No;
        }
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        // (gone already when it was finished)
        let _ = fs::remove_file(&self.path);
    }
}

/// The file for all that instrument `index` plays.
fn name(song: &Song, index: usize, open: bool, rate: f32) -> Option<String> {
    // Another build may play it differently
    let program = fs::metadata(std::env::current_exe().ok()?).ok()?;
    let built = program.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let mut hashes = [0u8, 1].map(|k| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write_u8(k);
        h
    });
    let mut say = |text: String| {
        for h in &mut hashes {
            h.write(text.as_bytes());
            h.write_u8(0xff);
        }
    };
    say(format!("{} {built:?} {} {open} {rate}", program.len(), processor()));
    say(format!("{:?}", song.instruments[index]));
    let channel = crate::physical::INSTRUMENT_CHANNEL_BASE + index as u16;
    // What a macro moves is not among the events. (With one of its own, the
    // strip may be part of that, so all that is said to it counts.)
    for (on, wiring) in song.mix.macros.iter().filter(|m| m.0 == channel || m.0 == 0) {
        say(format!("{} {}", *on == 0, wiring.text(&wiring.starts())));
    }
    let moved = song.mix.macros.iter().any(|m| m.0 == channel);
    // Its strip is not heard here, but one with an insert has the instrument
    // go on through its silences: from when to when counts, not the settings
    let mut strip = VoiceManager::new(rate, 0);
    let mut rings = false;
    for e in song.events.iter().filter(|e| e.kind.is_for_instrument(channel)) {
        match e.kind {
            EventKind::Param { param, channel: c, .. } if !moved && c == channel && param.is_on_the_strip() => {
                dispatch(&mut strip, &e.kind);
                if strip.strip_rings(channel) != rings {
                    rings = !rings;
                    say(format!("{rings} {}", e.time));
                }
            }
            // (which of the song's instruments it is does not matter)
            _ => say(format!("{e:?}").replace(&format!("channel: {channel}"), "")),
        }
    }
    Some(format!("{:016x}{:016x}.{ENDING}", hashes[0].finish(), hashes[1].finish()))
}

/// Which of the plate's kernels runs here (plate/kernel.rs): they round
/// differently.
fn processor() -> u8 {
    #[cfg(target_arch = "x86_64")]
    return [
        std::is_x86_feature_detected!("avx512f"),
        std::is_x86_feature_detected!("avx2"),
        std::is_x86_feature_detected!("fma"),
    ]
    .iter()
    .fold(0, |bits, has| 2 * bits + *has as u8);
    #[cfg(not(target_arch = "x86_64"))]
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::Pipeline;

    const SONG: &str = "bpm 150\ntail 0.5\ntrack gtr guitar=steel vel=0.7\nC:2=d.du G:2=d.du\n\
        track vln violin=strad\nD4:1d A4:1u\ntrack pad\n[C3 E3 G3]:4\n";

    /// The song through the shelf, and the names of what is on it after.
    fn play(text: &str, shelf: &Shelf) -> (Vec<(f32, f32)>, Vec<String>) {
        let song = crate::song::parse_song_text(text).unwrap();
        let frames = crate::song::offline_frames(&song, 48000.0);
        let mut render = Pipeline::listening(&song, 48000.0, frames, 3, None, &[], Some(shelf));
        let mut out = Vec::new();
        while render.next_heard(|_, o, _| out.extend_from_slice(o)) {}
        drop(render);
        let mut names: Vec<String> =
            fs::read_dir(&shelf.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        (out, names)
    }

    #[test]
    fn only_the_instrument_that_changed_is_played_again() {
        let dir = std::env::temp_dir().join(format!("patina-shelf-{}", std::process::id()));
        let shelf = Shelf::at(dir.clone()).unwrap();
        let song = crate::song::parse_song_text(SONG).unwrap();
        let plain: Vec<_> = crate::song::render_offline(&song, 48000.0).collect();
        let bits = |x: &[(f32, f32)]| x.iter().map(|s| (s.0.to_bits(), s.1.to_bits())).collect::<Vec<_>>();
        let (first, one) = play(SONG, &shelf);
        let (again, two) = play(SONG, &shelf);
        assert!(bits(&first) == bits(&plain) && bits(&again) == bits(&plain));
        assert!(one.len() == 2 && one == two, "{one:?} {two:?}");
        // another note on the violin: the guitar's file still serves
        let (_, three) = play(&SONG.replace("A4:1u", "B4:1u"), &shelf);
        assert!(three.len() == 3 && one.iter().all(|n| three.contains(n)), "{three:?}");
        // faders, pans, sends and another track's knobs leave them all as they
        // are; the desk still hears the fader
        let turned = SONG.replace("vel=0.7", "vel=0.7 gain=0.5 pan=0.3 reverb_send=0.4 comp=-20");
        let turned = turned + "automate pad.cutoff\n900\n";
        let (quiet, same) = play(&turned, &shelf);
        assert!(same == three, "{same:?}");
        let fresh = crate::song::parse_song_text(&turned).unwrap();
        assert!(bits(&quiet) == bits(&crate::song::render_offline(&fresh, 48000.0).collect::<Vec<_>>()));
        assert!(bits(&quiet) != bits(&plain));
        // an EQ keeps the instrument running: played once, whatever it is set to
        let with_eq = |db: &str| turned.replace("pan=0.3", &format!("eq_low={db}"));
        let (low, more) = play(&with_eq("-3"), &shelf);
        let fresh = crate::song::parse_song_text(&with_eq("-3")).unwrap();
        assert!(bits(&low) == bits(&crate::song::render_offline(&fresh, 48000.0).collect::<Vec<_>>()));
        assert!(more.len() == 4 && play(&with_eq("-6"), &shelf).1 == more, "{more:?}");
        // a longer song with the same notes: longer files under the same names,
        // and they serve the short one
        let (_, four) = play(&SONG.replace("tail 0.5", "tail 0.8"), &shelf);
        assert!(four == more && bits(&play(SONG, &shelf).0) == bits(&plain));
        // a macro that takes the guitar elsewhere is another guitar, though its
        // lane is the same
        let far = |wire: &str| format!("{SONG}macro gtr.far {wire}\nautomate gtr.far\n0 1:4\n");
        for (n, wire) in ["gtr_edge=0..1", "gtr_edge=0..0.5", "dist=0..0.5"].into_iter().enumerate() {
            let (heard, names) = play(&far(wire), &shelf);
            assert_eq!(names.len(), four.len() + n + 1, "{wire}");
            let fresh = crate::song::parse_song_text(&far(wire)).unwrap();
            assert!(bits(&heard) == bits(&crate::song::render_offline(&fresh, 48000.0).collect::<Vec<_>>()), "{wire}");
        }
        // what is on the shelf is what is played: a guitar put to sleep there
        // is silent
        for name in &one {
            let bytes = fs::metadata(dir.join(name)).unwrap().len() as usize;
            fs::write(dir.join(name), vec![0xff; bytes]).unwrap();
        }
        assert!(bits(&play(SONG, &shelf).0) != bits(&plain));
        shelf.tidy(0);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(dir).unwrap();
    }

    /// Large songs are rendered for an hour, and nothing changes in the one that two are writing.
    /// Its note is the oldest file here by then, and it stays. One from last winter goes.
    #[test]
    fn a_note_does_not_make_way_for_played_instruments() {
        let dir = std::env::temp_dir().join(format!("patina-notes-{}", std::process::id()));
        let shelf = Shelf::at(dir.clone()).unwrap();
        let file = |name: &str, days: u64| {
            fs::write(dir.join(name), [0; 100]).unwrap();
            let when = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
            File::options().write(true).open(dir.join(name)).unwrap().set_modified(when).unwrap();
        };
        for (name, days) in [("a", 89), ("b", 91)] {
            [LEFT, Shelf::READ].iter().for_each(|note| file(&format!("{name}.{note}"), days));
        }
        (0..4).for_each(|n| file(&format!("{n}.{ENDING}"), n));
        shelf.tidy(250);
        let names = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        assert_eq!(names, ["0.patina-played", "1.patina-played", "a.patina-left", "a.patina-read"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
