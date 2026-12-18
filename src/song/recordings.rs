// The recordings a song names, each opened once.
//
// hand.rs reads a song again after every edit, and to open a minute of sound,
// or to play it through old converters (`bits=12 rate=26040`), takes longer
// than all the rest. So a recording stays here from one reading to the next,
// as long as the song names it and its file has the same time and length.

use crate::sampler::{crunch, load_wav_stereo, SampleData};
use crate::vox::{load_wav_mono, load_wav_mono_float};
use std::sync::Arc;
use std::time::SystemTime;

/// One channel, and its rate.
pub type Mono = (Vec<f32>, u32);

/// What is kept, what it was made from, and whether this reading named it.
type Kept<K, T> = Vec<(K, Arc<T>, bool)>;

#[derive(Clone, Default)]
pub(crate) struct Recordings {
    tapes: Kept<File, SampleData>,
    voices: Kept<File, Mono>,
    pitches: Kept<File, Mono>,
    crunched: Kept<Crunch, SampleData>,
}

/// A file as it was when it was opened.
#[derive(Clone, PartialEq)]
struct File {
    path: String,
    time: SystemTime,
    bytes: u64,
}

/// A tape through `bits=` and `rate=`.
#[derive(Clone)]
struct Crunch {
    tape: Arc<SampleData>,
    bits: Option<u32>,
    rate: Option<u32>,
}

impl PartialEq for Crunch {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.tape, &other.tape) && (self.bits, self.rate) == (other.bits, other.rate)
    }
}

impl Recordings {
    pub fn tape(&mut self, path: &str) -> Result<Arc<SampleData>, String> {
        opened(&mut self.tapes, path, load_wav_stereo)
    }

    /// What the vocoder listens to, `wav=`.
    pub fn voice(&mut self, path: &str) -> Result<Arc<Mono>, String> {
        opened(&mut self.voices, path, load_wav_mono)
    }

    /// The line it sings, `pitch=`.
    pub fn pitches(&mut self, path: &str) -> Result<Arc<Mono>, String> {
        opened(&mut self.pitches, path, load_wav_mono_float)
    }

    pub fn crunched(&mut self, tape: &Arc<SampleData>, bits: Option<u32>, rate: Option<u32>) -> Arc<SampleData> {
        let key = Crunch { tape: Arc::clone(tape), bits, rate };
        kept(&mut self.crunched, &key).unwrap_or_else(|| {
            let sound = Arc::new(crunch(tape, bits, rate));
            self.crunched.push((key, Arc::clone(&sound), true));
            sound
        })
    }

    /// The song is read: what it doesn't name any more goes.
    pub fn tidy(&mut self) {
        fn named<K, T>(all: &mut Kept<K, T>) {
            all.retain_mut(|(.., named)| std::mem::take(named));
        }
        named(&mut self.tapes);
        named(&mut self.voices);
        named(&mut self.pitches);
        named(&mut self.crunched);
    }
}

fn kept<K: PartialEq, T>(all: &mut Kept<K, T>, key: &K) -> Option<Arc<T>> {
    let (_, sound, named) = all.iter_mut().find(|(k, ..)| k == key)?;
    *named = true;
    Some(Arc::clone(sound))
}

fn opened<T>(
    all: &mut Kept<File, T>,
    path: &str,
    open: fn(&str) -> Result<T, String>,
) -> Result<Arc<T>, String> {
    // (asked before it is opened: if somebody is just writing it, the next
    // reading sees another time)
    let file = std::fs::metadata(path).and_then(|m| {
        Ok(File { path: path.to_string(), time: m.modified()?, bytes: m.len() })
    });
    if let Some(sound) = file.as_ref().ok().and_then(|file| kept(all, file)) {
        return Ok(sound);
    }
    let sound = Arc::new(open(path)?);
    if let Ok(file) = file {
        all.push((file, Arc::clone(&sound), true));
    }
    Ok(sound)
}
