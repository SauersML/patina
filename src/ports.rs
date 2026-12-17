//! What a Mac's sound output can do, read without opening it.
//!
//! cpal opens an output to say that. If the output has inputs too, macOS may ask its owner
//! for the microphone then, and nothing comes back before they have answered: the window
//! stood behind that question. The system says the same without anybody being asked.
//!
//! But while such a question stands there, even this waits for the answer. So whoever has an
//! output that may still wait (`Outlet::is_late`) doesn't read here on the window's thread.

use cpal::{SampleFormat, SampleRate, SupportedBufferSize, SupportedStreamConfigRange};
use std::ffi::c_void;

/// `AudioObjectPropertyAddress`
#[repr(C)]
struct Address {
    what: u32,
    side: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(of: u32, at: *const Address, n: u32, its: *const c_void, size: *mut u32) -> i32;
    fn AudioObjectGetPropertyData(
        of: u32,
        at: *const Address,
        n: u32,
        its: *const c_void,
        size: *mut u32,
        to: *mut c_void,
    ) -> i32;
}

/// `kAudioObjectSystemObject`
const SYSTEM: u32 = 1;
const EITHER: &[u8; 4] = b"glob";
const OUT: &[u8; 4] = b"outp";
const IN: &[u8; 4] = b"inpt";

/// A property in pieces of eight bytes, which is what all of these fit into, and how many
/// bytes of them are filled.
fn read(of: u32, what: &[u8; 4], side: &[u8; 4]) -> Option<(Vec<u64>, usize)> {
    let at = Address { what: u32::from_be_bytes(*what), side: u32::from_be_bytes(*side), element: 0 };
    let (none, mut size) = (std::ptr::null(), 0);
    // SAFETY: `at` lives through both calls, and `to` has room for `size` bytes.
    unsafe {
        if AudioObjectGetPropertyDataSize(of, &at, 0, none, &mut size) != 0 {
            return None;
        }
        let mut to = vec![0u64; (size as usize).div_ceil(8)];
        let done = AudioObjectGetPropertyData(of, &at, 0, none, &mut size, to.as_mut_ptr().cast());
        (done == 0).then_some((to, size as usize))
    }
}

/// The channels of an `AudioBufferList`: how many buffers there are, and then two pieces for
/// each, the first of which begins with its channels.
fn channels(list: &[u64]) -> u16 {
    let Some((buffers, each)) = list.split_first() else { return 0 };
    each.chunks(2).take(*buffers as u32 as usize).map(|buffer| buffer[0] as u32 as u16).sum()
}

/// The output that the system plays on.
fn output() -> Option<u32> {
    let (id, size) = read(SYSTEM, b"dOut", EITHER)?;
    (size == 4).then(|| id[0] as u32).filter(|id| *id != 0)
}

/// What it takes, as `supported_output_configs` would say it.
pub fn takes() -> Option<Vec<SupportedStreamConfigRange>> {
    let output = output()?;
    let channels = channels(&read(output, b"slay", OUT)?.0);
    let (rates, size) = read(output, b"nsr#", OUT)?;
    let rate = |bits: u64| SampleRate(f64::from_bits(bits) as u32);
    let range = |ends: &[u64]| {
        let (from, to) = (rate(ends[0]), rate(ends[1]));
        SupportedStreamConfigRange::new(channels, from, to, SupportedBufferSize::Unknown, SampleFormat::F32)
    };
    Some(rates[..size / 8].chunks_exact(2).map(range).filter(|_| channels > 0).collect())
}

/// Whether it hears as well, like an interface with a microphone on it.
pub fn hears() -> bool {
    output().and_then(|output| read(output, b"slay", IN)).is_some_and(|(list, _)| channels(&list) > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two buffers, of one and of seven channels, each with its size and its place.
    #[test]
    fn channels_are_counted_over_all_buffers() {
        let list = [2, (4096 << 32) | 1, 0xdead_beef, (4096 << 32) | 7, 0xdead_beef];
        assert_eq!(channels(&list), 8);
        assert_eq!((channels(&[0]), channels(&[])), (0, 0));
    }

    /// (a computer without an output has nothing to say here)
    #[test]
    fn an_output_says_what_it_takes_without_being_opened() {
        for range in takes().into_iter().flatten() {
            assert!((1..=512).contains(&range.channels()), "{range:?}");
            assert!((8_000..=768_000).contains(&range.min_sample_rate().0), "{range:?}");
            assert!(range.min_sample_rate() <= range.max_sample_rate(), "{range:?}");
        }
    }
}
