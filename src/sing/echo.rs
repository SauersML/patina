// Takes out of the microphone what the loudspeakers played.
//
// Whoever sings along without headphones has the song in the take. But Patina knows to the
// sample what it played, and only not what the room made of it: that is a filter from each
// loudspeaker to the microphone. It is found as the one that explains most of the take,
//
//   take = left * room + right * room' + voice
//
// and a voice must not get in its way: where the take is far from what the filter says,
// somebody is singing, and that moment counts less in that band (a few rounds of weighted
// least squares). What the filter explains only by chance is taken off it again, so with
// headphones on nothing happens at all.
//
// A song with few notes says nothing about the room between them, and a filter that is cut
// to the room's length carries what was guessed there over to the notes. So what the first
// filter leaves is explained by a second one, and so on: each time less is left to guess.

use crate::spectral::{fft, FFT_MAX};

/// The room answers for this long, and it may begin this much before the loudest path.
const ROOM_S: f64 = 0.16;
const BEFORE_S: f64 = 0.006;
/// So many filters, one after the other, each for what the ones before it left; and for each
/// the rounds of looking where the voice is. (After the first one that is nearly known.)
const FILTERS: [usize; 4] = [6, 2, 2, 2];
/// Only for this trial: 0 the finished one, 1 as on main, 2 four full ones.
pub static WAY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Under this share of a band's power everything is equally quiet.
const QUIET: f64 = 1e-3;
/// How much two loudspeakers that play the same are kept apart.
const APART: f64 = 1e-3;

#[derive(Clone, Copy, Default)]
struct C {
    re: f64,
    im: f64,
}

impl C {
    fn plus(self, o: C) -> C {
        C { re: self.re + o.re, im: self.im + o.im }
    }
    fn minus(self, o: C) -> C {
        C { re: self.re - o.re, im: self.im - o.im }
    }
    fn times(self, o: C) -> C {
        C { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn by(self, x: f64) -> C {
        C { re: self.re * x, im: self.im * x }
    }
    fn turned(self) -> C {
        C { re: self.re, im: -self.im }
    }
    fn power(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

/// The spectra of a sound, a window every quarter of one. `later`: read from so many
/// samples before.
struct Spectra {
    n: usize,
    all: Vec<(Vec<f32>, Vec<f32>)>,
}

impl Spectra {
    fn of(x: &[f32], later: isize, n: usize, count: usize) -> Spectra {
        let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
        let one = |k: usize| {
            let from = (k * n / 4) as isize - (3 * n / 4) as isize - later;
            let at = |(i, w): (usize, &f32)| read(x, from + i as isize) * w;
            let (mut re, mut im): (Vec<f32>, Vec<f32>) = (window.iter().enumerate().map(at).collect(), vec![0.0; n]);
            fft(&mut re, &mut im, false);
            re.truncate(n / 2 + 1);
            im.truncate(n / 2 + 1);
            (re, im)
        };
        Spectra { n, all: (0..count).map(one).collect() }
    }

    fn at(&self, k: usize, bin: usize) -> C {
        C { re: self.all[k].0[bin] as f64, im: self.all[k].1[bin] as f64 }
    }
}

fn read(x: &[f32], i: isize) -> f32 {
    usize::try_from(i).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0)
}

/// A real sound from half its spectrum.
fn sound(half: &[C], n: usize) -> Vec<f32> {
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    for (bin, c) in half.iter().enumerate() {
        (re[bin], im[bin]) = (c.re as f32, c.im as f32);
        if bin > 0 && bin < n / 2 {
            (re[n - bin], im[n - bin]) = (c.re as f32, -c.im as f32);
        }
    }
    fft(&mut re, &mut im, true);
    re
}

/// `take` without what was played, left and right, at the same time and the same rate.
pub fn without(take: &[f32], played: [&[f32]; 2], rate: u32) -> Vec<f32> {
    let n = ((rate as f64 * 2.0 * ROOM_S) as usize).next_power_of_two().min(FFT_MAX);
    let count = 4 * take.len().div_ceil(n) + 3;
    let mic = Spectra::of(take, 0, n, count);

    // How late the loudest path is
    let both: Vec<f32> = played[0].iter().zip(played[1]).map(|(l, r)| 0.5 * (l + r)).collect();
    let song = Spectra::of(&both, 0, n, count);
    let cross = |bin: usize| {
        let sum = (0..count).fold(C::default(), |sum, k| sum.plus(mic.at(k, bin).times(song.at(k, bin).turned())));
        sum.by(1.0 / (sum.power().sqrt() + f64::MIN_POSITIVE))
    };
    let answer = sound(&(0..=n / 2).map(cross).collect::<Vec<_>>(), n);
    let top = (0..n).max_by(|a, b| answer[*a].abs().total_cmp(&answer[*b].abs())).unwrap_or(0) as isize;
    let late = if top > (n / 2) as isize { top - n as isize } else { top };
    let later = late - (BEFORE_S * rate as f64) as isize;

    let heard = played.map(|x| Spectra::of(x, later, n, count));
    let long = ((ROOM_S * rate as f64) as usize).min(n / 2);
    let ease = (0.5 * BEFORE_S * rate as f64) as usize;
    let mut left = take.to_vec();
    let filters: &[usize] = [&FILTERS[..], &[6], &[6, 6, 6, 6]][WAY.load(std::sync::atomic::Ordering::Relaxed)];
    for (k, rounds) in filters.iter().copied().enumerate() {
        let rest = (k > 0).then(|| Spectra::of(&left, 0, n, count));
        for (x, room) in played.iter().zip(rooms(rest.as_ref().unwrap_or(&mic), &heard, rounds)) {
            let mut room = sound(&room, n);
            room.truncate(long);
            for i in 0..long {
                room[i] *= (i as f32 / ease as f32).min(1.0) * ((long - i) as f32 / (long / 4) as f32).min(1.0);
            }
            take_out(&mut left, x, later, &room, n);
        }
    }
    left
}

/// The filters from both loudspeakers to the microphone, band by band.
fn rooms(mic: &Spectra, heard: &[Spectra; 2], rounds: usize) -> [Vec<C>; 2] {
    let (bins, count) = (mic.n / 2 + 1, mic.all.len());
    let mut rooms = [vec![C::default(); bins], vec![C::default(); bins]];
    let rest = |rooms: &[Vec<C>; 2], k: usize, bin: usize| {
        let song = heard[0].at(k, bin).times(rooms[0][bin]).plus(heard[1].at(k, bin).times(rooms[1][bin]));
        mic.at(k, bin).minus(song)
    };
    // How much each moment counts in each band
    let mut counts = vec![0.0f64; bins * count];
    for round in 0..rounds {
        for bin in 0..bins {
            let quiet = QUIET * (0..count).map(|k| mic.at(k, bin).power()).sum::<f64>() / count as f64 + f64::MIN_POSITIVE;
            for k in 0..count {
                counts[bin * count + k] = 1.0 / (rest(&rooms, k, bin).power() + quiet);
            }
        }
        for bin in 0..bins {
            // (a voice is as wide as a window makes it)
            let near = bin.saturating_sub(1)..=(bin + 1).min(bins - 1);
            let count_of = |k: usize| near.clone().map(|b| counts[b * count + k]).fold(f64::INFINITY, f64::min);
            let (mut ll, mut rr, mut lr, mut ly, mut ry) = (0.0, 0.0, C::default(), C::default(), C::default());
            for k in 0..count {
                let w = count_of(k);
                let (l, r, y) = (heard[0].at(k, bin), heard[1].at(k, bin), mic.at(k, bin));
                ll += w * l.power();
                rr += w * r.power();
                lr = lr.plus(l.turned().times(r).by(w));
                ly = ly.plus(l.turned().times(y).by(w));
                ry = ry.plus(r.turned().times(y).by(w));
            }
            let least = APART * (ll + rr);
            let (ll, rr) = (ll + least, rr + least);
            let size = ll * rr - lr.power();
            if size <= f64::MIN_POSITIVE {
                continue;
            }
            let own = [
                ly.by(rr).minus(lr.times(ry)).by(1.0 / size),
                ry.by(ll).minus(lr.turned().times(ly)).by(1.0 / size),
            ];
            (rooms[0][bin], rooms[1][bin]) = (own[0], own[1]);
            if round + 1 < rounds {
                continue;
            }
            // What two filters explain by chance: that much is not the room's
            let (mut song, mut voice) = (0.0, 0.0);
            for k in 0..count {
                let w = count_of(k);
                let rest = rest(&rooms, k, bin);
                song += w * mic.at(k, bin).minus(rest).power();
                voice += w * rest.power();
            }
            // (windows that overlap say half as much each)
            let chance = 2.0 * 2.0 * voice / count as f64;
            let sure = (1.0 - chance / song.max(f64::MIN_POSITIVE)).max(0.0);
            rooms.iter_mut().for_each(|room| room[bin] = room[bin].by(sure));
        }
    }
    rooms
}

/// Take `x`, `later` samples later and through `room`, out of `left`.
fn take_out(left: &mut [f32], x: &[f32], later: isize, room: &[f32], n: usize) {
    let (mut hr, mut hi) = (room.to_vec(), vec![0.0f32; n]);
    hr.resize(n, 0.0);
    fft(&mut hr, &mut hi, false);
    let step = n - room.len();
    for (block, out) in left.chunks_mut(step).enumerate() {
        let from = (block * step) as isize - room.len() as isize - later;
        let mut re: Vec<f32> = (0..n).map(|i| read(x, from + i as isize)).collect();
        let mut im = vec![0.0f32; n];
        fft(&mut re, &mut im, false);
        for i in 0..n {
            (re[i], im[i]) = (re[i] * hr[i] - im[i] * hi[i], re[i] * hi[i] + im[i] * hr[i]);
        }
        fft(&mut re, &mut im, true);
        out.iter_mut().zip(&re[room.len()..]).for_each(|(out, song)| *out -= song);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;
    use std::f64::consts::TAU;

    const RATE: u32 = 24000;

    /// Chords with a beat, a little different on both sides.
    fn song(secs: usize) -> [Vec<f32>; 2] {
        let mut rng = Rng::new(11);
        let mut sides = [Vec::new(), Vec::new()];
        for i in 0..secs * RATE as usize {
            let t = i as f64 / RATE as f64;
            let root = [110.0, 146.8, 164.8, 130.8][(t / 1.0) as usize % 4];
            let chord = |shift: f64| [1.0, 1.26, 1.5, 2.0].iter().map(|r| ((root * r * t + shift) * TAU).sin() + 0.5 * ((3.0 * root * r * t + shift) * TAU).sin()).sum::<f64>();
            let hit = (-(t % 0.5) / 0.04).exp() * rng.bipolar() as f64;
            sides[0].push((0.08 * chord(0.0) + 0.5 * hit) as f32);
            sides[1].push((0.08 * chord(0.31) + 0.3 * hit) as f32);
        }
        sides
    }

    /// What the microphone has of a song, `late` seconds later, in a small room.
    fn room(sides: &[Vec<f32>; 2], late: f64) -> Vec<f32> {
        let mut rng = Rng::new(5);
        let mut out = vec![0.0f32; sides[0].len()];
        for side in sides {
            let paths: Vec<(usize, f32)> = (0..40)
                .map(|k| {
                    let t = 0.0021 * k as f64 + 0.001 * rng.unipolar() as f64;
                    (((late + t) * RATE as f64) as usize, (0.5 * (-t / 0.02).exp()) as f32 * if k == 0 { 1.0 } else { 0.6 * rng.bipolar() })
                })
                .collect();
            for (i, out) in out.iter_mut().enumerate() {
                *out += paths.iter().map(|(at, level)| level * read(side, i as isize - *at as isize)).sum::<f32>();
            }
        }
        out
    }

    fn voice(len: usize) -> Vec<f32> {
        let mut phase = 0.0;
        let sample = |i: usize| {
            let t = i as f64 / RATE as f64;
            let key = [57.0, 60.0, 62.0, 64.0, 60.0][(t / 0.6) as usize % 5];
            phase += 440.0 * 2f64.powf((key - 69.0 + 0.2 * (TAU * 5.0 * t).sin()) / 12.0) / RATE as f64;
            let on = if t % 0.6 < 0.5 { 0.1 } else { 0.0 };
            (on * (1..8).map(|h| (TAU * h as f64 * phase).sin() / h as f64).sum::<f64>()) as f32
        };
        (0..len).map(sample).collect()
    }

    fn power(x: impl Iterator<Item = f32>) -> f64 {
        x.map(|x| (x as f64).powi(2)).sum()
    }

    #[test]
    fn the_song_goes_and_the_voice_stays() {
        let sides = song(8);
        let echo = room(&sides, 0.043);
        let voice = voice(echo.len());
        let take: Vec<f32> = echo.iter().zip(&voice).map(|(e, v)| e + v).collect();
        let left = without(&take, [&sides[0], &sides[1]], RATE);
        let was = 10.0 * (power(voice.iter().copied()) / power(echo.iter().copied())).log10();
        let is = 10.0 * (power(voice.iter().copied()) / power(left.iter().zip(&voice).map(|(l, v)| l - v))).log10();
        println!("test: {was:.1} -> {is:.1} dB");
        assert!(is > was + 12.0, "the voice was {was:.1} dB over the song and is {is:.1}");
    }

    #[test]
    fn with_headphones_nothing_happens() {
        let sides = song(8);
        let voice = voice(sides[0].len());
        let left = without(&voice, [&sides[0], &sides[1]], RATE);
        let off = 10.0 * (power(left.iter().zip(&voice).map(|(l, v)| l - v)) / power(voice.iter().copied())).log10();
        println!("test headphones: {off:.1} dB");
        assert!(off < -15.0, "{off:.1} dB");
    }
}
