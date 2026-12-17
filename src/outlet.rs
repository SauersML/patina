//! A sound output, opened and held by a thread of its own.
//!
//! An audio interface has inputs too, and before a Mac lets a program play on one it may ask
//! its owner for the microphone. What waits for their answer is the making of an audio unit,
//! whatever it is for: cpal makes one to play, and another only to say which rates an output
//! has. The window came after both, and so it never came at all. Nothing that draws waits
//! for an output: it is opened here, and what it takes is read in src/ports.rs, which makes
//! no unit.

use parking_lot::Mutex;
use std::error::Error;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Each block holds this while it's made. Once it says true, there are no more of them.
pub type Over = Arc<Mutex<bool>>;

pub struct Outlet {
    word: Receiver<Result<String, String>>,
    plays: bool,
    asked_at: Instant,
    over: Over,
    held: Option<(Sender<()>, JoinHandle<()>)>,
}

/// What an output says when it's asked.
#[derive(Debug, PartialEq)]
pub enum Word {
    /// The system hasn't answered yet.
    Waits,
    /// It has begun to play since it was last asked, on the output with this name.
    Begins(String),
    Plays,
    Fails(String),
}

impl Outlet {
    /// So long an output may take to open before the window says that there is no sound.
    pub const PATIENCE: Duration = Duration::from_secs(2);

    /// `begin` opens the stream, starts it, and says what it plays on. The stream stays on the
    /// thread that opened it.
    pub fn open<S>(begin: impl FnOnce(Over) -> Result<(S, String), Box<dyn Error>> + Send + 'static) -> Self {
        let ((say, word), (hold, held)) = (channel(), channel::<()>());
        let over = Over::default();
        let its = Arc::clone(&over);
        let thread = std::thread::spawn(move || {
            let stream = match begin(its) {
                Ok((stream, on)) => {
                    let _ = say.send(Ok(on));
                    stream
                }
                Err(e) => {
                    let _ = say.send(Err(e.to_string()));
                    return;
                }
            };
            // (nobody ever sends anything: this ends when the other end is gone)
            let _ = held.recv();
            drop(stream);
        });
        Outlet { word, plays: false, asked_at: Instant::now(), over, held: Some((hold, thread)) }
    }

    pub fn word(&mut self) -> Word {
        if self.plays {
            return Word::Plays;
        }
        match self.word.try_recv() {
            Ok(Ok(on)) => {
                self.plays = true;
                Word::Begins(on)
            }
            Ok(Err(e)) => Word::Fails(e),
            Err(TryRecvError::Empty) => Word::Waits,
            Err(TryRecvError::Disconnected) => Word::Fails("the output can't be opened".to_string()),
        }
    }

    pub fn is_late(&self) -> bool {
        !self.plays && self.asked_at.elapsed() > Self::PATIENCE
    }
}

impl Drop for Outlet {
    /// From here on it's silent. One that plays has let go of its device as well, since some
    /// can be opened only once; one that still waits for its answer lets go when that comes.
    fn drop(&mut self) {
        *self.over.lock() = true;
        let opened = matches!(self.word(), Word::Plays | Word::Begins(_));
        if let Some((hold, thread)) = self.held.take() {
            drop(hold);
            if opened {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Device(Arc<AtomicBool>);

    impl Drop for Device {
        fn drop(&mut self) {
            // (a real one takes its time)
            std::thread::sleep(Duration::from_millis(50));
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// An output that opens once somebody has answered, who that is, and whether its device
    /// is free again.
    fn asks() -> (Outlet, Sender<Result<(), &'static str>>, Arc<AtomicBool>) {
        let (answer, answered) = channel::<Result<(), &str>>();
        let free = Arc::new(AtomicBool::new(false));
        let device = Device(Arc::clone(&free));
        let outlet = Outlet::open(move |_| {
            answered.recv().unwrap()?;
            Ok((device, "an interface".to_string()))
        });
        (outlet, answer, free)
    }

    fn within_ten_seconds(mut done: impl FnMut() -> bool) -> bool {
        (0..1000).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            done()
        })
    }

    #[test]
    fn an_output_begins_once_the_question_is_answered() {
        let (mut outlet, answer, free) = asks();
        assert_eq!(outlet.word(), Word::Waits);
        assert!(!outlet.is_late());
        answer.send(Ok(())).unwrap();
        let mut said = Word::Waits;
        assert!(within_ten_seconds(|| {
            said = outlet.word();
            said != Word::Waits
        }));
        assert_eq!(said, Word::Begins("an interface".to_string()));
        assert_eq!(outlet.word(), Word::Plays);
        assert!(!free.load(Ordering::SeqCst));
        drop(outlet);
        assert!(free.load(Ordering::SeqCst), "the next one may find it taken");
    }

    #[test]
    fn one_that_can_not_be_opened_says_why() {
        let (mut outlet, answer, _) = asks();
        answer.send(Err("it's taken")).unwrap();
        let mut said = Word::Waits;
        assert!(within_ten_seconds(|| {
            said = outlet.word();
            said != Word::Waits
        }));
        assert_eq!(said, Word::Fails("it's taken".to_string()));
    }

    /// Another song is opened, or the window closed, while the question is on the screen.
    #[test]
    fn nobody_waits_for_an_answer_to_let_go() {
        let (outlet, answer, free) = asks();
        let over = Arc::clone(&outlet.over);
        drop(outlet);
        assert!(*over.lock(), "it would play when the answer comes");
        assert!(!free.load(Ordering::SeqCst));
        answer.send(Ok(())).unwrap();
        assert!(within_ten_seconds(|| free.load(Ordering::SeqCst)), "the device stays taken");
    }
}
