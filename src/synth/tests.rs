use super::*;
use std::f64::consts::TAU;

const SR: f32 = 48000.0;

fn read(lines: &str) -> Result<Blocks, String> {
    Blocks::read(&format!("synth it\n{lines}\ntrack a\n"), &["track"])
}

/// The block at the level its lines give, so that numbers can be compared.
fn synth(lines: &str) -> SynthInstrument {
    let mut s = read(lines).unwrap_or_else(|m| panic!("{m}\n{lines}")).synths.remove(0);
    Arc::get_mut(&mut s).unwrap().level = 1.0;
    SynthInstrument::new(s, SR)
}

/// `seconds` of one key at 120 bpm, held for the first `held` of them.
fn play(s: &mut SynthInstrument, hz: f64, held: f64, seconds: f64) -> Vec<[f64; 2]> {
    s.note_on(60, hz, 1.0);
    let off = (held * SR as f64) as usize;
    (0..(seconds * SR as f64) as usize)
        .map(|i| {
            if i == off {
                s.note_off(60);
            }
            let (l, r) = s.render();
            [l as f64, r as f64]
        })
        .collect()
}

fn hear(lines: &str, hz: f64, seconds: f64) -> Vec<f64> {
    play(&mut synth(lines), hz, 1e9, seconds).iter().map(|x| x[0]).collect()
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64).sqrt()
}

/// The amplitude of the sine at `hz` in `x` (Blackman-Harris window).
fn level(x: &[f64], hz: f64) -> f64 {
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    // (both circles by turning, not by a sine a sample: there are thousands)
    let (window, tone) = ((TAU / x.len() as f64).sin_cos(), (TAU * hz / SR as f64).sin_cos());
    let turn = |(s, c): (f64, f64), by: (f64, f64)| (s * by.1 + c * by.0, c * by.1 - s * by.0);
    let (mut u, mut p) = ((0.0, 1.0), (0.0, 1.0));
    for &x in x {
        let c = u.1;
        let w = 0.35875 - 0.48829 * c + 0.14128 * (2.0 * c * c - 1.0) - 0.01168 * (4.0 * c * c - 3.0) * c;
        (re, im, sum) = (re + w * x * p.1, im + w * x * p.0, sum + w);
        (u, p) = (turn(u, window), turn(p, tone));
    }
    2.0 * re.hypot(im) / sum
}

/// An organ pipe whose overtones breathe.
const PIPE: &str = "
  speed = 1
  bright = path(0.5 + 0.5*sine(b*speed), 2, 9)
  out = harmonics(pitch, k % 2 * exp(-k/bright)) + 0.03*hiss(side) | wide(0.5, 300hz)
  attack = 40ms
";
const TIN_MOON: &str = "
  out = sum(7, sine(pitch*i^1.3)*exp(-t*i/1.2s)/i) | pan(rand(1) - 0.5)
  release = 2s
";
const KNOCK: &str = "
  ring(at, long) = sine(pitch*at)*exp(-t/long)
  out = ring(1, 70ms) + 0.6*ring(2.7, 30ms) + 0.2*hiss()*exp(-t/2ms)
  release = 150ms
";

/// Every block of the manual's page that has a synth in it is a song, and each of
/// its synths sounds.
#[test]
fn the_manual_plays() {
    let page = include_str!("../../docs/own-synth.md");
    let mut heard = 0;
    for text in page.split("```").skip(1).step_by(2).map(|t| t.trim_start_matches("song")).filter(|t| is_block(t)) {
        let song = crate::song::parse_song_text(&format!("{text}\ntrack last additive\nC4\n"));
        let song = song.unwrap_or_else(|m| panic!("{m}\n{text}"));
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        for s in Blocks::read(text, &["track", "automate"]).unwrap().synths {
            let x = play(&mut SynthInstrument::new(s.clone(), SR), 65.4, 0.4, 0.5);
            let loud = rms(&x[..9600].iter().map(|x| x[0]).collect::<Vec<_>>());
            assert!((0.1..5.0).contains(&loud), "{}: {loud} V", s.name);
            heard += 1;
        }
    }
    assert!(heard >= 3, "{heard}");
}

#[test]
fn a_pipe_a_bell_and_a_wood_block() {
    for text in [PIPE, TIN_MOON, KNOCK] {
        let x = play(&mut synth(text), 82.4, 0.4, 0.5);
        let left: Vec<f64> = x.iter().map(|x| x[0]).collect();
        let loud = rms(&left[..9600]);
        assert!((0.1..5.0).contains(&loud), "{loud} V\n{text}");
        assert!(left.iter().all(|x| x.abs() < 16.0), "{text}");
    }
}

#[test]
fn a_sine_is_a_sine_at_the_notes_pitch() {
    let x = hear("out = sine(pitch)", 440.0, 0.6);
    let x = &x[4800..];
    let one = level(x, 440.0);
    assert!((one - 0.4 * 5.0).abs() < 0.02, "{one} V");
    for hz in [220.0, 880.0, 1320.0, 5000.0] {
        assert!(level(x, hz) < 1e-4 * one, "{hz} Hz: {}", level(x, hz) / one);
    }
}

/// The overtones a saw has above the fast rate come back down as tones of
/// their own; they stay 70 dB under it. The same through a hard drive.
#[test]
fn nothing_folds_back() {
    let hz = 2217.46;
    for (text, floor) in [
        ("out = saw(pitch)", -70.0),
        ("out = square(pitch, 0.3)", -70.0),
        ("out = tri(pitch)", -70.0),
        ("out = sine(pitch) | drive(8)", -70.0),
        ("out = harmonics(pitch, 1/k)", -80.0),
    ] {
        let x = hear(text, hz, 0.6);
        let x = &x[9600..];
        let one = level(x, hz);
        for k in 1..200 {
            // where harmonic k lands when it is folded at any of the rates
            for rate in [48_000.0, 96_000.0, 192_000.0] {
                let f = k as f64 * hz;
                let alias = (f - rate * (f / rate).round()).abs();
                let nearest = (alias / hz).round().max(1.0) * hz;
                if alias > 20_000.0 || (alias - nearest).abs() < 40.0 || alias < 40.0 {
                    continue;
                }
                let db = 20.0 * (level(x, alias) / one).log10();
                assert!(db < floor, "{text}: {db:.1} dB at {alias:.0} Hz");
            }
        }
    }
}

#[test]
fn partial_phase_steers_one_harmonic_per_ear() {
    let mut s = synth("out = harmonics(pitch, k <= 2, 0, k == 2 ? side*tau/4 : 0)");
    let x = play(&mut s, 250.0, 1.0, 0.3);
    let mid: Vec<_> = x[2400..].iter().map(|a| a[0] + a[1]).collect();
    let side: Vec<_> = x[2400..].iter().map(|a| a[0] - a[1]).collect();
    assert!(level(&mid, 250.0) > 0.5 && level(&mid, 500.0) < 1e-4);
    assert!(level(&side, 500.0) > 0.5 && level(&side, 250.0) < 1e-4);
    assert!(read("out = harmonics(pitch, 1/k, 0, f)").is_err());
}

#[test]
fn zero_partial_phase_keeps_scatter_and_spectrum() {
    let a = hear("out = harmonics(pitch, 1/k, 0.3)", 312.0, 0.15);
    let b = hear("out = harmonics(pitch, 1/k, 0.3, 0)", 312.0, 0.15);
    assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5));
}

#[test]
fn partial_phase_alone_wakes_a_cached_spectrum() {
    for phase in ["tau*0.5*(t > 90ms)", "(f > 350hz)*(t > 90ms)*tau*0.5"] {
        let a = hear("out = harmonics(pitch, k == 1)", 400.0, 0.18);
        let b = hear(&format!("out = harmonics(pitch, k == 1, 0, {phase})"), 400.0, 0.18);
        assert!(a[2000..3500].iter().zip(&b[2000..3500]).all(|(x, y)| (x - y).abs() < 1e-5));
        let err: f64 = a[7200..].iter().zip(&b[7200..]).map(|(x, y)| (x + y).abs()).sum();
        assert!(err < 12.0, "phase expression {phase}: {err}");
    }
}

#[test]
fn harmonics_follow_their_formula() {
    let hz = 200.0;
    let x = hear("out = harmonics(pitch, k < 40 ? 1/k : 0)", hz, 0.6);
    let x = &x[4800..];
    let one = level(x, hz);
    for k in [2.0, 3.0, 10.0, 39.0] {
        let got = level(x, k * hz) / one;
        assert!((got * k - 1.0).abs() < 0.02, "harmonic {k}: {got}");
    }
    assert!(level(x, 40.0 * hz) < 1e-4 * one);
    // as strong as a full sine, whatever the curve
    let sine = rms(&hear("out = sine(pitch)", hz, 0.6)[4800..]);
    assert!((rms(x) / sine - 1.0).abs() < 0.02);
}

#[test]
fn a_note_knows_its_length_and_the_beat() {
    // half way through a second it is half as loud
    let mut s = synth("out = sine(pitch)*line(p, 0, 1)");
    s.set_length(1.0);
    let x: Vec<f64> = play(&mut s, 1000.0, 1e9, 1.2).iter().map(|x| x[0]).collect();
    let peak = |at: f64| level(&x[(at * 48000.0) as usize - 480..][..960], 1000.0) / 2.0;
    assert!((peak(0.5) - 0.5).abs() < 0.03 && (peak(1.1) - 1.0).abs() < 0.03, "{} {}", peak(0.5), peak(1.1));
    // 120 bpm: a beat is half a second; `beat` says so too
    for text in ["out = sine(pitch)*(s < 1)", "out = sine(pitch)*(t < beat)"] {
        let x = hear(text, 1000.0, 0.8);
        assert!(rms(&x[19200..23000]) > 1.0 && rms(&x[28000..]) < 3e-3, "{text}");
    }
    // `b` is the song's beat, not the note's
    let mut s = synth("out = sine(pitch)*(b >= 8 && b < 9)");
    s.set_clock(7.5, 2.0 / 48000.0);
    let x: Vec<f64> = play(&mut s, 1000.0, 1e9, 1.0).iter().map(|x| x[0]).collect();
    assert!(rms(&x[..11000]) < 1e-3 && rms(&x[14000..34000]) > 1.0 && rms(&x[38000..]) < 3e-3);
}

/// `idle` counts from the track's last key, for every note that sounds: here
/// a note falls silent after a while and any new key wakes it.
#[test]
fn a_new_key_reaches_the_notes_before_it() {
    let mut s = synth("out = sine(pitch)*(idle < 100ms)");
    let mut ring = |key, hz, seconds: f64| -> Vec<f64> {
        s.note_on(key, hz, 1.0);
        (0..(seconds * SR as f64) as usize).map(|_| s.render().0 as f64).collect()
    };
    let (alone, both) = (ring(60, 300.0, 0.5), ring(67, 500.0, 0.5));
    let awake = level(&alone[480..4320], 300.0);
    let asleep = |x: &[f64]| [300.0, 500.0].iter().all(|&hz| level(&x[7200..], hz) < 1e-3 * awake);
    assert!(asleep(&alone), "after 100 ms");
    let again = level(&both[480..4320], 300.0);
    assert!((again / awake - 1.0).abs() < 0.02, "{again} of {awake}");
    assert!(asleep(&both), "and once more");
}

#[test]
fn a_knob_turns_and_stops_at_its_ends() {
    let mut s = synth("loud = 0.5 0..1\nout = sine(pitch)*loud");
    assert_eq!(s.synth().knobs, [Knob { name: "loud".into(), value: 0.5, lo: 0.0, hi: 1.0, power: 0 }]);
    let half = rms(&play(&mut s, 500.0, 1e9, 0.2).iter().map(|x| x[0]).collect::<Vec<_>>()[4800..]);
    assert!(s.set_knob(0, 7.0) && !s.set_knob(1, 0.0));
    for _ in 0..9600 {
        s.render();
    }
    let full: Vec<f64> = (0..4800).map(|_| s.render().0 as f64).collect();
    assert!((rms(&full) / half - 2.0).abs() < 0.01, "{} {}", rms(&full), half);
}

#[test]
fn both_ears_can_differ() {
    let x = play(&mut synth("out = sine(pitch*(1 + side*0.5))"), 400.0, 1e9, 0.5);
    let ear = |e: usize| x[4800..].iter().map(|x| x[e]).collect::<Vec<f64>>();
    let (l, r) = (ear(0), ear(1));
    assert!(level(&l, 200.0) > 1.9 && level(&l, 600.0) < 1e-3);
    assert!(level(&r, 600.0) > 1.9 && level(&r, 200.0) < 1e-3);
    // hiss() is the same in both, hiss(side) is not
    let same = |text: &str| play(&mut synth(text), 400.0, 1e9, 0.1).iter().all(|x| x[0] == x[1]);
    assert!(same("out = hiss()") && !same("out = hiss(side)"));
}

#[test]
fn a_note_ends_and_an_envelope_ends_it_later() {
    let mut s = synth("out = saw(pitch)\nrelease = 50ms");
    play(&mut s, 200.0, 0.2, 0.24);
    assert_eq!(s.active_voices(), 1);
    play(&mut s, 200.0, 0.0, 0.1);
    assert_eq!(s.active_voices(), 0);
    // env's own release goes to its end
    let mut s = synth("out = saw(pitch)*env(5ms, 50ms, 0.5, 400ms)");
    let x: Vec<f64> = play(&mut s, 200.0, 0.2, 0.5).iter().map(|x| x[0]).collect();
    assert!(rms(&x[12000..14000]) > 0.02, "{}", rms(&x[12000..14000]));
    for _ in 0..48000 {
        s.render();
    }
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn one_voice_slurs_and_returns() {
    let mut s = synth("out = sine(pitch)\nvoices = 1");
    s.note_on(60, 300.0, 1.0);
    let hear = |s: &mut SynthInstrument| -> Vec<f64> {
        (0..12000).map(|_| s.render().0 as f64).collect::<Vec<_>>()[2400..].to_vec()
    };
    assert!(level(&hear(&mut s), 300.0) > 1.9);
    s.note_on(64, 500.0, 1.0);
    assert_eq!(s.active_voices(), 1);
    assert!(level(&hear(&mut s), 500.0) > 1.9);
    s.note_off(64);
    assert!(level(&hear(&mut s), 300.0) > 1.9);
    s.note_off(60);
    hear(&mut s);
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn more_notes_than_voices() {
    let mut s = synth("out = saw(pitch) | lowpass(900hz, 0.5)\nvoices = 3");
    for key in 40..60 {
        s.note_on(key, 100.0 + key as f64, 0.8);
        for _ in 0..77 {
            let (l, r) = s.render();
            assert!(l.is_finite() && r.is_finite() && l.abs() < 16.0);
        }
    }
}

/// With every place taken, a chord of new notes cuts off more of the old
/// ones than there are places to fade in: they still end without a jump.
#[test]
fn a_full_house_never_clicks() {
    let mut s = synth("out = sine(pitch)\nvoices = 3");
    let (mut before, mut jump) = (0.0f32, 0.0f32);
    for round in 0..8u8 {
        for i in 0..3 {
            s.note_on(20 + 3 * round + i, 41.0 + (3 * round + i) as f64, 1.0);
        }
        for _ in 0..1777 {
            let x = s.render().0;
            jump = jump.max((x - before).abs());
            before = x;
        }
    }
    // (the sines themselves and their fades come to 0.16 V at most)
    assert!(jump < 0.3, "{jump} V from one sample to the next");
}

#[test]
fn an_envelope_rings_on_in_either_ear() {
    for (text, ear) in [("side > 0 ? 500ms : 20ms", 1), ("side < 0 ? 500ms : 20ms", 0)] {
        let mut s = synth(&format!("out = saw(pitch)*env(1ms, 10ms, 1, {text})"));
        let x = play(&mut s, 200.0, 0.1, 0.35);
        let left = rms(&x[12_000..].iter().map(|x| x[ear]).collect::<Vec<_>>());
        assert!(left > 0.1, "{left} V, {text}");
    }
}

/// However long its `env` takes, a note that was let go ends some day.
#[test]
fn no_note_lasts_for_ever() {
    let x = play(&mut synth("out = sine(pitch)*env(1ms, 1ms, 1, 1000000s)"), 200.0, 0.1, 3.3);
    let at = |s: f64| rms(&x[(s * 48_000.0) as usize..][..4800].iter().map(|x| x[0]).collect::<Vec<_>>());
    // (30 s to 1 %: a factor of e^(-4.6 * 2/30) in two seconds)
    let fell = at(3.1) / at(1.1);
    assert!((fell - 0.736).abs() < 0.02, "{fell}");
}

/// What no machine could play is refused before it is tried, and what can
/// only be rendered says so.
#[test]
fn a_synth_has_a_price() {
    for text in [PIPE, TIN_MOON, KNOCK] {
        assert!(read(text).unwrap().warnings.is_empty(), "{text}");
    }
    let heavy = read("out = sum(12, saw(pitch*i) | ladder(900hz*i, 0.5))").unwrap().warnings;
    assert!(heavy.len() == 1 && heavy[0].contains("8 notes at once") && heavy[0].contains("live"), "{heavy:?}");
    for (lines, says) in [
        ("few(n) = sum(4, saw(pitch*(n + i)) | ladder(900hz*i, 0.5))\nout = sum(32, few(i*9))", "one note of it"),
        ("out = sum(32, delay(saw(pitch*i), 240ms + i*0.1ms))", "MB of memory"),
    ] {
        let Err(m) = read(lines).map(|_| ()) else { panic!("this should be refused:\n{lines}") };
        assert!(m.starts_with("line 1: ") && m.contains(says), "{m}");
    }
}

/// Every synth starts at one strength, however loud its lines are.
#[test]
fn a_block_is_brought_to_level() {
    for (text, seconds) in [
        ("out = 0.01*sine(pitch)", 0.5),
        ("out = 300*sine(pitch)", 0.5),
        ("out = saw(pitch) | lowpass(200hz)", 0.5),
        // a tap on something narrow is very quiet, a swell is quiet at first
        ("out = hiss()*exp(-t/1ms) | bandpass(pitch, 30)", 0.5),
        ("out = sine(pitch)*line(t/2s, 0, 1)", 2.5),
        (PIPE, 0.5),
    ] {
        let found = read(text).unwrap();
        let mut both = 1.0;
        for hz in [65.406, 261.626] {
            let x = play(&mut SynthInstrument::new(found.synths[0].clone(), SR), hz, 1e9, seconds);
            both *= x.chunks(2400).map(|x| rms(&x.iter().map(|x| x[0]).collect::<Vec<_>>())).fold(0.0, f64::max);
        }
        let volts = both.sqrt();
        assert!((0.7..1.3).contains(&volts), "{volts} V\n{text}");
    }
    // next to nothing is left as it is, and said so
    for text in ["out = 0*saw(pitch)", "out = 0.000001*saw(pitch)", "out = saw(pitch)*(t > 5)"] {
        let quiet = read(text).unwrap();
        assert!(quiet.warnings[0].starts_with("line 1: ") && quiet.warnings[0].contains("makes no sound"), "{text}");
        assert_eq!(quiet.synths[0].level, 1.0, "{text}");
    }
}

/// Whatever is written, a voice ends in silence or at the ceiling: never in
/// a NaN on the bus and never louder.
#[test]
fn a_wild_line_never_gets_loud() {
    for text in [
        "saw(pitch)/(pitch - pitch)",
        "saw(pitch)*1000000",
        "drive(saw(pitch), 1000000)",
        "fold(saw(pitch), 1000000)",
        "saw(pitch)*exp(exp(exp(t*9)))",
        "saw(pitch) % 0",
        "saw(pitch)*log(-1)*sqrt(-1)",
        "saw(pitch) + 1/sin(0)",
        "saw(pitch)*(0 - 1)^0.5",
        "sine(pitch*exp(t*1000))",
        "saw(0 - pitch*1000000)",
        "square(pitch, 9)",
        "sine(pitch, 1000000*saw(pitch))",
        "delay(saw(pitch), 1/pitch, 50)",
        "delay(saw(pitch), 0 - t, 1)",
        "ladder(saw(pitch), 99khz, 40)",
        "ladder(1000000*saw(pitch), 0hz, -40)",
        "lowpass(saw(pitch), 0 - pitch, 40)",
        "lowpass(saw(pitch), 1000000hz*sine(3hz), 1)",
        "bandpass(saw(pitch), pitch, 1000000)",
        "harmonics(pitch*0, 1/k)",
        "harmonics(pitch, exp(exp(k)))",
        "harmonics(pitch, 1/(k - k), 1000000)",
        "harmonics(pitch*1000000, 1/k)",
        "saw(pitch)*env(0s, 0s, 9, 0s)",
        "smooth(saw(pitch), 0s)",
        "metal(pitch*1000000, 1, 99)",
        "metal(pitch - pitch, 1000*saw(pitch), 0 - 1)",
        "metal(pitch*exp(t*1000), 1/(t - t))",
        "saw(pitch)*noise(t*1000000000000)",
        "hiss(t*1000000)*rand(t*1000000000000)",
    ] {
        let found = read(&format!("out = {text}")).unwrap_or_else(|m| panic!("{m}: {text}"));
        let mut s = SynthInstrument::new(found.synths[0].clone(), SR);
        for hz in [30.0, 440.0, 12_000.0] {
            for x in play(&mut s, hz, 0.1, 0.2) {
                // (one voice, and the one it takes over from)
                assert!(x[0].abs() <= 16.01 && x[1].abs() <= 16.01, "{text} at {hz} Hz: {x:?}");
            }
        }
    }
}

#[test]
fn the_same_note_twice_is_the_same_sound() {
    let text = "out = saw(pitch*(1 + 0.01*noise(t*5))) + 0.2*hiss() | delay(3ms, 0.5) | ladder(900hz, 0.7)";
    assert_eq!(play(&mut synth(text), 220.0, 0.1, 0.3), play(&mut synth(text), 220.0, 0.1, 0.3));
}

/// Filters, delays and the rest do what their names say.
#[test]
fn the_machines_work() {
    let tone = |text: &str, hz: f64, at: f64| level(&hear(text, hz, 0.6)[9600..], at) / 2.0;
    let near = |got: f64, want: f64| assert!((got / want - 1.0).abs() < 0.05, "{got} for {want}");
    near(tone("out = sine(pitch) | lowpass(1khz)", 4000.0, 4000.0), 1.0 / 16.0);
    near(tone("out = sine(pitch) | highpass(1khz)", 250.0, 250.0), 1.0 / 16.0);
    near(tone("out = sine(pitch) | bandpass(1khz, 5)", 1000.0, 1000.0), 1.0);
    near(tone("out = sine(pitch) | ladder(5khz)", 100.0, 100.0), 1.0);
    assert!(tone("out = sine(pitch) | ladder(500hz)", 4000.0, 4000.0) < 0.001);
    // a comb: two paths half a period apart cancel
    assert!(tone("out = sine(pitch) + delay(sine(pitch), 0.5/pitch)", 500.0, 500.0) < 0.001);
    // FM: index 1 puts J1(1) / J0(1) into the first sideband
    let x = hear("out = sine(pitch, 1*sine(100hz))", 2000.0, 0.6);
    near(level(&x[9600..], 2100.0) / level(&x[9600..], 2000.0), 0.44005 / 0.76520);
    // 6 dB, an octave, in words
    near(tone("out = sine(pitch*12st) * -6db", 500.0, 1000.0), 0.50119);
}

/// How much of a sound, up to 2 kHz, stands on the overtones of `hz` (8 cents
/// to each side and what the window spreads), 0..1.
fn on_overtones(x: &[f64], hz: f64) -> f64 {
    let bin = SR as f64 / x.len() as f64;
    let (mut on, mut all) = (0.0, 0.0);
    for f in (1..).map(|i| i as f64 * bin).skip_while(|f| *f < 30.0).take_while(|f| *f < 2000.0) {
        let home = (f / hz).round().max(1.0) * hz;
        let e = level(x, f).powi(2);
        all += e;
        if (f - home).abs() <= 0.0046 * home + 2.0 * bin {
            on += e;
        }
    }
    on / all
}

/// Struck metal knows nothing of the key: it stands on the key's overtones no
/// more than on those of a key it was not struck with. (One blow has a few
/// loud tones, and one of them may sit on an overtone: so 120 blows, each with
/// luck of its own, and every key as often its own as the other one.)
#[test]
fn metal_knows_no_key() {
    let keys: Vec<f64> = (0..40).map(|i| 55.0 * (i as f64 / 12.0).exp2()).collect();
    let mut s = synth("out = metal(pitch, 0)\nrelease = 10ms");
    let (mut own, mut more) = (0.0, Vec::new());
    for i in 0..120 {
        let x: Vec<f64> = play(&mut s, keys[i % 40], 1.5, 1.7).iter().map(|x| x[0]).collect();
        let [mine, other] = [i, i + 17].map(|i| on_overtones(&x[48_000..72_000], keys[i % 40]));
        own += mine / 120.0;
        more.push(mine - other);
    }
    let mean = more.iter().sum::<f64>() / 120.0;
    let error = (more.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / 119.0 / 120.0).sqrt();
    println!("on overtones: struck {own:.4}, {mean:+.4} more than on another key's, standard error {error:.4}");
    assert!(mean.abs() < 3.0 * error && error < 0.02, "{own} {mean} {error}");
}

/// Pulled all the way it is the key's own overtones and in tune, and it moves
/// with the key.
#[test]
fn metal_falls_into_step_with_the_key() {
    let way = [55.0, 110.0, 220.0, 329.63, 440.0, 523.25].map(|hz| {
        let part = |lock: f64| on_overtones(&hear(&format!("out = metal(pitch, {lock})"), hz, 1.5)[48_000..], hz);
        (hz, [0.0, 0.5, 1.0].map(part))
    });
    let x = hear("out = metal(pitch*(t < 0.5s ? 1 : 1.5), 1)", 220.0, 1.5);
    let (before, after) = (on_overtones(&x[4800..24_000], 220.0), on_overtones(&x[48_000..], 330.0));
    println!("on overtones: struck, half way, standing {way:.3?}");
    println!("on overtones: {before:.3}, a fifth up {after:.3}");
    for (hz, [metal, half, chord]) in way {
        assert!(metal < half && half < chord && chord > 0.85, "{hz} Hz: {metal} {half} {chord}");
    }
    assert!(before > 0.85 && after > 0.85, "{before} {after}");
}

/// On the way from metal to chord no hole opens and nothing jumps out.
#[test]
fn metal_stays_as_loud_on_its_way() {
    for hz in [55.0, 110.0, 220.0, 440.0, 523.25] {
        let x = hear("out = metal(pitch, (t/3s)^2)", hz, 5.0);
        let db: Vec<f64> = x[38_400..].chunks_exact(24_000).map(|x| 20.0 * rms(x).log10()).collect();
        let (low, high) = db.iter().fold((f64::MAX, f64::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        println!("loudness, {hz} Hz: {db:.1?} dB");
        assert!(high - low < 6.0, "{hz} Hz: {db:.1?} dB");
    }
}

/// Two plates that rub: leaned on, one equal slip a period, a note; not
/// leaned on, as many slips and nearly all of the sound in a few of them.
#[test]
fn creaking_turns_into_a_note() {
    let hear = |lean: &str| hear(&format!("out = creak(pitch, {lean})"), 110.0, 6.0);
    let even = |x: &[f64]| {
        // how loud the loudest twentieth of a second is over the middle one, dB
        let mut parts: Vec<f64> = x[24000..].chunks_exact(2400).map(rms).collect();
        parts.sort_by(f64::total_cmp);
        20.0 * (parts[parts.len() - 1] / parts[parts.len() / 2]).log10()
    };
    let (creaks, sings) = (hear("0"), hear("1"));
    assert!(even(&creaks) > 9.0, "{:.1} dB", even(&creaks));
    assert!(even(&sings) < 0.5, "{:.1} dB", even(&sings));
    // the note is the key's, to a cent, in the last two seconds as in the first
    for x in [&sings[24000..120000], &sings[192000..]] {
        // (the tenth overtone, where a pitch that is off shows ten times as much)
        for (hz, clear) in [(110.0, 0.02), (1100.0, 0.1)] {
            let (on, off) = (level(x, hz), level(x, hz + 3.0));
            assert!(on > 0.02 && off < clear * on, "{hz} Hz: {on} {off}");
        }
    }
    // creaking, it has no more of the key than of any other pitch near it
    let key = level(&creaks[24000..], 110.0);
    assert!(key < 0.2 * level(&sings[24000..], 110.0), "{key}");
}

/// Load that came in while the plates stuck lets go at once when one leans.
#[test]
fn leaning_lets_go_of_what_was_stored() {
    let x = hear("out = creak(pitch, t < 2s ? 0 : 1)", 55.0, 4.0);
    let peak = |a: usize, b: usize| x[a..b].iter().fold(0.0f64, |m, x| m.max(x.abs()));
    assert!(peak(96000, 97000) > peak(144000, 192000), "{} {}", peak(96000, 97000), peak(144000, 192000));
    // and it starts out of nothing
    assert!(x[0].abs() < 0.02, "{}", x[0]);
}

/// `drops`: one stroke in one instant, or rain that stays in tune with it; and
/// a dry stroke comes down when the knob is turned long after.
#[test]
fn a_stroke_falls_apart_into_rain() {
    const RAIN: &str = "burst = 0 0..1\nout = drops(pitch, burst, 2s, 3khz)\nrelease = 9s";
    let sr = SR as usize;
    let one = |burst: f32| {
        let mut s = synth(RAIN);
        s.set_knob(0, burst);
        play(&mut s, 110.0, 0.1, 3.0)
    };
    let left = |x: &[[f64; 2]]| x.iter().map(|x| x[0]).collect::<Vec<_>>();
    let (dry, wet) = (one(0.0), one(1.0));
    let power = |x: &[[f64; 2]]| x.iter().map(|[l, r]| l * l + r * r).sum::<f64>();
    let early = |x: &[[f64; 2]]| power(&x[..sr / 5]) / power(x);
    assert!(early(&dry) > 0.8 && early(&wet) < 0.4, "{} {}", early(&dry), early(&wet));
    assert!(dry.iter().all(|[l, r]| l == r) && wet.iter().any(|[l, r]| l != r));
    // the rain neither swells nor sags in its first two seconds. The key is
    // held, because a release fades, and the stroke's own drops are over by
    // then. (The mean of 32 strokes: where a drop falls is chance.)
    let mut s = synth(&RAIN.replace("9s", "10ms"));
    s.set_knob(0, 1.0);
    let many: Vec<_> = (0..32).map(|_| play(&mut s, 110.0, 2.4, 2.5)).collect();
    let half = |i: usize| many.iter().map(|x| power(&x[sr / 4 + i * sr / 2..sr / 4 + (i + 1) * sr / 2])).sum::<f64>();
    let all: Vec<f64> = (0..4).map(|i| 10.0 * half(i).log10()).collect();
    let (low, high) = all.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(high - low < 5.0, "{all:?}");
    // root, fifth and ninth, and next to nothing between them
    let rain: Vec<_> = many.iter().map(|x| left(&x[sr / 2..2 * sr])).collect();
    let at = |semitones: f64| {
        let hz = |o: i32| 110.0 * 2f64.powf(o as f64 + semitones / 12.0);
        rain.iter().flat_map(|x| (2..5).map(move |o| level(x, hz(o)).powi(2))).sum::<f64>()
    };
    assert!(at(0.0) + at(7.02) > 20.0 * (at(1.0) + at(6.0)), "{} {} {} {}", at(0.0), at(7.02), at(1.0), at(6.0));
    // struck dry, silent, and then the knob
    let mut s = synth(RAIN);
    play(&mut s, 110.0, 0.1, 1.5);
    let silent = (0..sr / 10).map(|_| s.render().0.abs()).fold(0.0, f32::max);
    s.set_knob(0, 1.0);
    let after = (0..sr / 2).map(|_| s.render().0.abs()).fold(0.0, f32::max);
    assert!(silent < 0.02 * after && after > 0.0, "{silent} {after}");
}

/// A drop may be heard, but none is louder than the stroke it came from,
/// wherever the knobs are.
#[test]
fn no_drop_is_louder_than_its_stroke() {
    let text = crate::patch::BUILT_IN.iter().find(|(n, _)| *n == "cloudburst").unwrap().1;
    // the drum without its drops, and the drops alone
    let (rest, drops) = ("+ slap\n", "*tops + slap\n");
    assert_eq!(text.matches(drops).count(), 1);
    let line = text.lines().find(|l| l.trim_start().starts_with("out ")).unwrap();
    let (stroke, rain) = line.trim_end_matches("*tops + slap").rsplit_once(" + (").unwrap();
    let part = |out: String| {
        let text = text.replace(line, &out);
        let mut s = Blocks::read(&format!("{text}\ntrack a\n"), &["track"]).unwrap().synths.remove(0);
        Arc::get_mut(&mut s).unwrap().level = 1.0;
        s
    };
    let parts = [part(format!("{stroke} {}", rest.trim_end())), part(format!("  out = ({rain}*tops"))];
    let knob = |name: &str| parts[0].knobs.iter().position(|k| k.name == name).unwrap();
    let (burst, tone) = (knob("burst"), knob("tone"));
    // as heard: the two filters of BS.1770, at 48 kHz
    let heard = |x: &mut [f64]| {
        for (b, a) in [
            ([1.53512485958697, -2.69169618940638, 1.19839281085285], [-1.69065929318241, 0.73248077421585]),
            ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]),
        ] {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
            for v in x.iter_mut() {
                let y = b[0] * *v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                (x2, x1, y2, y1) = (x1, *v, y1, y);
                *v = y;
            }
        }
    };
    let hundredth = SR as usize / 100;
    let mut worst = (f64::MIN, String::new());
    for (b, t) in [(0.25, 1.0), (0.5, 1.0), (0.75, 1.0), (1.0, 1.0), (1.0, 0.5), (1.0, 0.0)] {
        for hz in [32.7, 41.2, 55.0, 73.4] {
            // the loudest quarter of a second that begins after `from` hundredths
            let loudest = |part: &Arc<Synth>, from: usize| {
                let mut s = SynthInstrument::new(part.clone(), SR);
                s.set_knob(burst, b);
                s.set_knob(tone, t);
                let x = play(&mut s, hz, 0.1, 4.0);
                let mut e = vec![0.0; x.len() / hundredth];
                for ear in 0..2 {
                    let mut x: Vec<f64> = x.iter().map(|x| x[ear]).collect();
                    heard(&mut x);
                    e.iter_mut().zip(x.chunks(hundredth)).for_each(|(e, x)| *e += x.iter().map(|v| v * v).sum::<f64>());
                }
                let most = e[from..].windows(25).map(|w| w.iter().sum::<f64>()).fold(0.0, f64::max);
                10.0 * most.log10()
            };
            let over = loudest(&parts[1], 15) - loudest(&parts[0], 0);
            if over > worst.0 {
                worst = (over, format!("{hz} Hz, burst {b}, tone {t}"));
            }
        }
    }
    println!("the loudest drop is {:.1} dB over its stroke ({})", worst.0, worst.1);
    assert!(worst.0 < 0.0, "a drop is {:.1} dB louder than its stroke: {}", worst.0, worst.1);
}

/// The same key again leaves the last stroke's rain in the air.
#[test]
fn a_new_stroke_does_not_end_the_rain() {
    let voices = |text: &str| {
        let mut s = synth(text);
        play(&mut s, 110.0, 0.1, 0.3);
        play(&mut s, 110.0, 0.1, 0.3);
        s.active_voices()
    };
    assert_eq!(voices("out = drops(pitch, 1, 2s, 3khz)\nrelease = 4s"), 2);
    assert_eq!(voices("out = sine(pitch)\nrelease = 4s"), 1);
}

#[test]
fn errors_name_the_line_and_the_cure() {
    for (lines, line, says) in [
        ("x = saw(pitch)", 1, "has no `out = ...` line"),
        ("out = saw(pich)", 2, "unknown name 'pich'"),
        ("out = saw(freq)", 2, "`pitch`"),
        ("out = lpf(saw(pitch), 800hz)", 2, "lowpass(sound, 800hz"),
        ("out = saw(3)", 2, "saw(3hz)"),
        ("out = saw(pitch)*sine(t*3)", 2, "sine(3hz)"),
        ("out = saw(pitch + 9ms)", 2, "a frequency and a time"),
        ("a = 3\nout = saw(pitch)*v", 3, "`vel`"),
        ("out = b*2", 2, "nothing in `out` makes a tone"),
        ("out = low\nlow = saw(pitch)", 2, "comes further down, on line 3"),
        ("w = f/100\nout = saw(pitch)*w", 3, "it says k or f"),
        ("out = saw(pitch)*k", 2, "it says k or f"),
        ("out = saw(pitch)*sum(2, i) + i", 2, "`i` counts the copies"),
        ("out = saw(pitch) | lowpass()", 2, "lowpass(sound, 800hz, resonance)"),
        ("out = metal(pitch)", 2, "metal(pitch, how far it has locked"),
        ("out = delay(saw(pitch), 2s)", 2, "echo_send="),
        ("out = drops(pitch, 1)", 2, "how long it rains"),
        ("out saw(pitch)", 2, "`name = sound`"),
        ("gain = 3\nout = saw(pitch)", 2, "every track has"),
        ("pitch = 3\nout = saw(pitch)", 2, "a meaning of its own"),
        ("voices = 99\nout = saw(pitch)", 2, "1 to 32"),
        ("cut = 4 9..12\nout = saw(pitch)", 2, "outside its own range"),
        ("out = sum(99, saw(pitch*i))", 2, "1 to 32"),
        ("out = saw(pitch)*lorenz(b)", 2, "run in lanes"),
        ("out = atan(saw(pitch))", 2, "drive(sound, 3)"),
        ("out = saw(pitch) | ott(0.5)", 2, "ott=0.5"),
        ("table = 3\nout = saw(pitch)", 2, "a meaning of its own"),
        ("out = (saw(pitch)\n", 2, ""),
    ] {
        let Err(m) = read(lines).map(|_| ()) else { panic!("this should not compile:\n{lines}") };
        assert!(m.starts_with(&format!("line {line}: ")) && m.contains(says), "{lines}\ngave: {m}");
    }
}

#[test]
fn what_nothing_uses_is_a_warning() {
    let found = read("knob = 3\nspare = saw(pitch)\nout = sine(pitch)").unwrap();
    assert_eq!(found.warnings.len(), 2, "{:?}", found.warnings);
    assert!(found.warnings[1].starts_with("line 3: ") && found.warnings[1].contains("never uses `spare`"));
}

#[test]
fn a_line_goes_on_while_it_is_not_over() {
    let one = "out = (saw(pitch) + sine(pitch/2)) | drive(3) | lowpass(2khz, 0.2)";
    let more = "out = (saw(pitch) +   # two of them\n  sine(pitch/2))\n\n  | drive(3)\n  | lowpass(2khz,\n  0.2)";
    let play = |text: &str| hear(text, 110.0, 0.1);
    assert_eq!(play(one), play(more));
    // `f(x, a)` is `x | f(a)`
    assert_eq!(play("out = drive(saw(pitch), 3)"), play("out = saw(pitch) | drive(3)"));
}

/// What notes cost next to the panel's synth: microseconds for 64 frames, and
/// how long the song takes to load.
/// `cargo test --release synth_cost -- --ignored --nocapture`, with
/// `COST=FILE.song` for the synths of another song.
#[test]
#[ignore]
fn synth_cost() {
    const BLOCKS: usize = 3000; // 4 s
    let tell = |what: &str, mut took: Vec<f64>| {
        took.sort_by(f64::total_cmp);
        let [middle, most, slowest] = [took.len() / 2, took.len() * 99 / 100, took.len() - 1].map(|i| took[i]);
        println!("{what}: middle {middle:.1} us, 99 of 100 under {most:.1}, slowest {slowest:.1}");
    };
    let show = |what: &str, render: &mut dyn FnMut() -> (f32, f32)| {
        let took = (0..BLOCKS)
            .map(|_| {
                let start = std::time::Instant::now();
                for _ in 0..64 {
                    std::hint::black_box(render());
                }
                start.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        tell(what, took);
    };
    println!("64 frames last {:.0} us", 64e6 / SR);
    for notes in [0, 1, 8] {
        let mut vm = crate::voice_manager::VoiceManager::new(SR, 8);
        for key in 0..notes {
            vm.note_on(40 + key, 0.8);
        }
        show(&format!("the whole engine, {notes} notes of the panel's synth"), &mut || vm.render_next());
    }
    let text = match std::env::var("COST") {
        Ok(path) => std::fs::read_to_string(path).unwrap(),
        Err(_) => include_str!("../../songs/clay.song").to_string(),
    };
    let start = std::time::Instant::now();
    let song = crate::song::parse_song_text(&text).unwrap_or_else(|m| panic!("{m}"));
    println!("the song loads in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    // The whole song on one thread, as the audio callback plays it. Of three
    // goes every block keeps its fastest: that leaves out the machine's own
    // hiccups, and what is slow every time stays.
    let mut took: Vec<f64> = Vec::new();
    for _ in 0..3 {
        let mut engine = crate::song::render_offline(&song, SR);
        for i in 0.. {
            let start = std::time::Instant::now();
            let ended = (0..64).any(|_| std::hint::black_box(engine.next()).is_none());
            let us = start.elapsed().as_secs_f64() * 1e6;
            if ended {
                break;
            }
            match took.get_mut(i) {
                Some(t) => *t = us.min(*t),
                None => took.push(us),
            }
        }
    }
    tell("the whole song, block by block", took);
    for found in Blocks::read(&text, crate::song::DIRECTIVES).unwrap().synths {
        for notes in [1, 8] {
            let mut s = SynthInstrument::new(found.clone(), SR);
            for key in 0..notes {
                s.set_length(4.0);
                s.note_on(40 + key, 55.0 * (key as f64 / 7.0).exp2(), 0.8);
            }
            show(&format!("{}, {notes} notes", found.name), &mut || s.render());
        }
    }
}

/// Where the strokes of a drum begin, s: `strokes` starts again from 0.
fn begins(lines: &str, hz: f64, seconds: f64) -> Vec<f64> {
    let x = hear(lines, hz, seconds);
    let mut at: Vec<f64> = Vec::new();
    for i in 1..x.len() {
        let t = i as f64 / SR as f64;
        // (a fall takes two or three samples on its way down from the fast rate)
        if x[i] < x[i - 1] - 0.2 && at.last().is_none_or(|last| t - last > 0.005) {
            at.push(t);
        }
    }
    at
}

/// Slow strokes keep time: none is further from its moment than half a
/// swing, and they don't drift.
#[test]
fn slow_strokes_keep_time() {
    let at = begins("out = strokes(7hz, pitch)/10", 55.0, 3.0);
    assert!((19..=21).contains(&at.len()), "{at:?}");
    for (i, t) in at.iter().enumerate() {
        let late = t - (i + 1) as f64 / 7.0;
        assert!(late.abs() < 0.5 / 55.0 + 0.001, "stroke {i}: {late}");
    }
}

/// Fast ones wait a whole number of swings, always the same: together they
/// are a tone 1/n of the pitch, and at the pitch itself they are the note.
#[test]
fn fast_strokes_are_a_note_in_tune() {
    let drum = |rate: &str| format!("n = strokes({rate}, pitch)\n out = sine(n)*exp(-n/2)");
    for (rate, n) in [("400hz", 1.0), ("110hz", 1.0), ("53hz", 2.0), ("38hz", 3.0), ("21hz", 5.0)] {
        let x = hear(&drum(rate), 110.0, 1.2);
        let x = &x[9600..];
        let loudest = (1..40).map(|k| level(x, k as f64 * 110.0 / n)).fold(0.0, f64::max);
        assert!(loudest > 0.2, "{rate}: {loudest}");
        for k in 1..40 {
            let between = level(x, (k as f64 + 0.5) * 110.0 / n) / loudest;
            assert!(between < 1e-4, "{rate}: {between} between {k} and the next");
        }
    }
}

/// However the speed moves, no stroke clicks: each begins where the one
/// before crosses zero.
#[test]
fn strokes_that_get_faster_do_not_click() {
    let x = hear("n = strokes(2hz*exp(t/700ms), pitch)\n out = sine(n)*exp(-n/9)", 55.0, 3.0);
    // (after the ramp every note begins with)
    let step = x[480..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    let steepest = 2.0 * std::f64::consts::TAU * 55.0 / SR as f64;
    // (A stroke that began in the middle of a swing would jump by about the
    // drum's whole height, some hundred times the usual step. This is a bend in
    // the slope, and on the way down from the fast rate it overshoots by a sixth.)
    assert!(step < 1.25 * steepest, "{step} against {steepest}");
}
