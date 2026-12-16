use super::snare::{SNARE_SHELL_BASE_HZ, SNARE_SHELL_RATIO};
use super::*;

const SR: f32 = 48000.0;

fn render(dm: &mut DrumMachine, n: usize) -> Vec<f32> {
    (0..n).map(|_| dm.render_next().0).collect()
}

/// Energy of a hit as heard: ITU-R BS.1770 K-weighting (the LUFS
/// filter: a +4 dB shelf above 1.5 kHz and a 38 Hz high-pass, the
/// published 48 kHz coefficients), summed over the first 100 ms, in dB.
fn hit_db(x: &[f32]) -> f64 {
    let biquad = |x: &[f64], b: [f64; 3], a: [f64; 3]| {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        x.iter()
            .map(|&v| {
                let y = b[0] * v + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
                (x2, x1, y2, y1) = (x1, v, y1, y);
                y
            })
            .collect::<Vec<f64>>()
    };
    let x: Vec<f64> = x[..4800].iter().map(|&v| v as f64).collect();
    let s = biquad(&x, [1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585]);
    let k = biquad(&s, [1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621]);
    10.0 * k.iter().map(|v| v * v).sum::<f64>().log10()
}

/// The hats' level reaches a default kick to the ear (K-weighted
/// energy of the hit), where the other voices' +12 dB left a closed
/// hat 13 dB under it; and the level is a plain gain all the way up.
#[test]
fn hats_level_reaches_the_kick() {
    let hit = |voice: DrumVoice, hh: Option<f32>| {
        let mut dm = DrumMachine::new(SR);
        if let Some(l) = hh {
            dm.set_hh_level(l);
        }
        dm.trigger(voice, 1.0);
        render(&mut dm, 4800)
    };
    let kick = hit_db(&hit(DrumVoice::Kick, None));
    let ch_max = hit(DrumVoice::ClosedHat, Some(HH_LEVEL_MAX));
    let ch_four = hit(DrumVoice::ClosedHat, Some(LEVEL_MAX));
    let (top, four) = (hit_db(&ch_max) - kick, hit_db(&ch_four) - kick);
    assert!(top.abs() < 2.0, "closed hat at {HH_LEVEL_MAX} sits {top:.1} dB from the kick");
    assert!(four < -9.0, "closed hat at {LEVEL_MAX} sits {four:.1} dB from the kick");
    let open = hit_db(&hit(DrumVoice::OpenHat, Some(HH_LEVEL_MAX))) - kick;
    assert!(open > top, "open hat at the top {open:.1} dB, closed {top:.1} dB");
    // a gain, not a drive: 16 is the 4 hit times four, sample for sample
    for (a, b) in ch_max.iter().zip(&ch_four) {
        assert_eq!(*a, b * 4.0);
    }
    let mut dm = DrumMachine::new(SR);
    dm.set_hh_level(100.0);
    assert_eq!(dm.hats.level, HH_LEVEL_MAX);
    dm.set_bd_level(100.0);
    assert_eq!(dm.kick.level, LEVEL_MAX);
}

/// Each kit board has one channel, the block collides with nothing
/// else reserved, and board 0 is the live board's channel.
#[test]
fn kit_channels_round_trip_inside_their_own_block() {
    assert_eq!(kit_channel(0), DRUM_CHANNEL);
    for i in 0..MAX_KITS {
        let ch = kit_channel(i);
        assert_eq!(kit_for_channel(ch), Some(i));
        assert_eq!(crate::sampler::slot_for_channel(ch), None);
        assert_ne!(ch, crate::vox::VOX_CHANNEL);
    }
    assert_eq!(kit_for_channel(KIT_CHANNEL_BASE - 1), None);
    assert_eq!(kit_for_channel(crate::sampler::SAMPLER_CHANNEL_BASE), None);
    assert_eq!(kit_for_channel(crate::vox::VOX_CHANNEL), None);
    assert_eq!(kit_for_channel(0), None);
}

/// Board 0 is the stock board sample for sample; a further board
/// draws different noise, so the same snare on two boards differs.
#[test]
fn extra_boards_draw_their_own_noise() {
    let snare = |index: usize| {
        let mut dm = DrumMachine::board(SR, index);
        dm.trigger(DrumVoice::Snare, 1.0);
        render(&mut dm, 4800)
    };
    let mut stock = DrumMachine::new(SR);
    stock.trigger(DrumVoice::Snare, 1.0);
    assert_eq!(snare(0), render(&mut stock, 4800));
    assert_ne!(snare(1), snare(0));
    assert_ne!(snare(2), snare(1));
}

fn goertzel(samples: &[f32], freq: f32) -> f32 {
    let (mut re, mut im) = (0.0f32, 0.0f32);
    for (i, &s) in samples.iter().enumerate() {
        let a = std::f32::consts::TAU * freq * i as f32 / SR;
        re += s * a.cos();
        im += s * a.sin();
    }
    (re * re + im * im).sqrt()
}

/// Rising zero crossings in a window — a crude frequency probe.
fn crossings(samples: &[f32]) -> usize {
    let mut count = 0;
    for w in samples.windows(2) {
        if w[0] <= 0.0 && w[1] > 0.0 {
            count += 1;
        }
    }
    count
}

#[test]
fn kick_pitch_sweeps_down_to_the_tuned_fundamental() {
    let mut dm = DrumMachine::new(SR);
    dm.set_bd_tune(0.35);
    dm.set_bd_drive(0.0);
    dm.trigger_note(36, 1.0);
    let out = render(&mut dm, (0.6 * SR) as usize);
    // Early window (first 15 ms) must run much faster than the tail
    let early = crossings(&out[..(0.015 * SR) as usize]);
    let tail = &out[(0.3 * SR) as usize..(0.5 * SR) as usize];
    let tail_hz = crossings(tail) as f32 / 0.2;
    let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
    assert!(
        (tail_hz - f0).abs() < f0 * 0.15,
        "tail should ring near the tuned fundamental {f0:.0} Hz, got {tail_hz:.0}"
    );
    // 15 ms at f0 would give ~1 crossing; the sweep packs in several
    assert!(
        early >= 2,
        "onset should be swept sharply up: {early} crossings"
    );
}

#[test]
fn kick_decay_knob_spans_punch_to_rumble() {
    let tail_energy = |decay: f32| -> f32 {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_decay(decay);
        dm.trigger_note(36, 1.0);
        let out = render(&mut dm, SR as usize);
        out[(0.5 * SR) as usize..].iter().map(|s| s * s).sum()
    };
    let short = tail_energy(0.0);
    let long = tail_energy(1.0);
    assert!(
        long > short * 100.0,
        "decay range should be dramatic: short={short:.4}, long={long:.4}"
    );
}

#[test]
fn kick_drive_moves_from_clean_sub_to_grit() {
    let h3_ratio = |drive: f32| -> f32 {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_drive(drive);
        dm.set_bd_sweep(0.0); // hold pitch still so bins are clean
        dm.set_bd_attack(0.0);
        dm.set_bd_decay(0.8);
        dm.trigger_note(36, 1.0);
        let out = render(&mut dm, SR as usize);
        let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
        let win = &out[(0.1 * SR) as usize..(0.6 * SR) as usize];
        goertzel(win, 3.0 * f0) / goertzel(win, f0).max(1e-9)
    };
    let clean = h3_ratio(0.0);
    let stock = h3_ratio(0.25);
    let hot = h3_ratio(1.0);
    assert!(
        clean < stock && stock < hot,
        "drive should widen clean->grit monotonically: {clean:.4} / {stock:.4} / {hot:.4}"
    );
    assert!(
        hot > 10.0 * clean.max(1e-6),
        "full drive should be properly dirty"
    );
}

#[test]
fn snare_carries_both_shell_modes_and_snappy_noise() {
    let mut dm = DrumMachine::new(SR);
    dm.set_sd_snappy(0.0); // shells only
    dm.set_sd_tune(0.4);
    dm.trigger_note(38, 1.0);
    let out = render(&mut dm, (0.25 * SR) as usize);
    let win = &out[(0.02 * SR) as usize..]; // past the onset bend
    let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * 0.4);
    let m1 = goertzel(win, f1);
    let m2 = goertzel(win, f1 * SNARE_SHELL_RATIO);
    let off = goertzel(win, f1 * 0.7); // below the lower mode
    assert!(
        m1 > 3.0 * off && m2 > 2.0 * off,
        "both shell modes should stand above the floor: m1={m1:.2} m2={m2:.2} off={off:.2}"
    );

    // Snappy adds broadband top the shells don't have
    let hf = |snappy: f32| -> f32 {
        let mut dm = DrumMachine::new(SR);
        dm.set_sd_snappy(snappy);
        dm.trigger_note(38, 1.0);
        let out = render(&mut dm, (0.2 * SR) as usize);
        goertzel(&out, 5000.0)
    };
    assert!(
        hf(1.0) > 4.0 * hf(0.0),
        "snappy should gate the noise path in"
    );
}

#[test]
fn snare_shell_pair_sits_at_the_cap_ratio() {
    // The upper shell must land at the 1.47 cap-ratio (C69/C71), not the
    // old 1.78. Render shells only and compare energy at both ratios.
    assert!((SNARE_SHELL_RATIO - 1.47).abs() < 0.01);
    let mut dm = DrumMachine::new(SR);
    dm.set_sd_snappy(0.0);
    dm.set_sd_tune(0.4);
    dm.trigger_note(38, 1.0);
    let out = render(&mut dm, (0.25 * SR) as usize);
    let win = &out[(0.02 * SR) as usize..]; // past the onset bend
    let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * 0.4);
    let at_ratio = goertzel(win, f1 * SNARE_SHELL_RATIO);
    let at_178 = goertzel(win, f1 * 1.78);
    assert!(
        at_ratio > 3.0 * at_178,
        "upper shell should sit at the 1.47 cap ratio, not 1.78: {at_ratio:.2} vs {at_178:.2}"
    );
}

#[test]
fn clap_flams_then_tails() {
    let mut dm = DrumMachine::new(SR);
    dm.set_cp_decay(0.5);
    dm.trigger_note(39, 1.0);
    let out = render(&mut dm, (0.4 * SR) as usize);
    // Bin the first 32 ms into 2 ms RMS windows: the palms at ~0, 10,
    // and 20 ms stand as separated local maxima (an envelope follower
    // is too sluggish to resolve the 10 ms gaps under flat noise)
    let bin = (0.002 * SR) as usize;
    let rms: Vec<f32> = out[..(0.032 * SR) as usize]
        .chunks(bin)
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let mut reattacks = 0;
    for i in 1..rms.len() - 1 {
        // A re-attack: this window rises clearly above the previous
        // (the burst envelope decays ~4x over each 10 ms gap)
        if rms[i] > rms[i - 1] * 1.5 && rms[i] > rms[i + 1] {
            reattacks += 1;
        }
    }
    assert!(
        reattacks >= 2,
        "the flam should retrigger, got {reattacks} re-attacks"
    );
    // And the tail must outlive the flam window
    let tail_rms: f32 = out[(0.1 * SR) as usize..(0.2 * SR) as usize]
        .iter()
        .map(|s| s * s)
        .sum::<f32>()
        .sqrt();
    assert!(tail_rms > 1e-3, "the room tail should ring past the flam");
}

#[test]
fn hats_live_above_five_kilohertz_and_choke() {
    let mut dm = DrumMachine::new(SR);
    dm.trigger_note(46, 1.0); // open
    let out = render(&mut dm, (0.3 * SR) as usize);
    let high = goertzel(&out, 8000.0);
    let low = goertzel(&out, 800.0);
    assert!(
        high > 6.0 * low,
        "hat energy should sit high: 8k={high:.2} 800={low:.2}"
    );

    // Choke: open hat, then closed 100 ms later — the ring must die
    let ring_with = |choke: bool| -> f32 {
        let mut dm = DrumMachine::new(SR);
        dm.set_oh_decay(1.0);
        dm.trigger_note(46, 1.0);
        for _ in 0..(0.1 * SR) as usize {
            dm.render_next();
        }
        if choke {
            dm.trigger_note(42, 0.8);
        }
        // measure 60..160 ms after the (possible) choke
        for _ in 0..(0.06 * SR) as usize {
            dm.render_next();
        }
        let mut e = 0.0;
        for _ in 0..(0.1 * SR) as usize {
            let (l, _) = dm.render_next();
            e += l * l;
        }
        e
    };
    let open_ring = ring_with(false);
    let choked = ring_with(true);
    assert!(
        choked < 0.3 * open_ring,
        "closed hat must choke the open hat: open={open_ring:.4}, choked={choked:.4}"
    );
}

#[test]
fn closed_hat_is_shorter_than_open() {
    let length = |note: u8| -> usize {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(note, 1.0);
        let out = render(&mut dm, SR as usize);
        let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        out.iter().rposition(|s| s.abs() > peak * 0.05).unwrap_or(0)
    };
    let ch = length(42);
    let oh = length(46);
    assert!(
        oh > 2 * ch,
        "open hat should ring far longer: ch={ch}, oh={oh}"
    );
}

#[test]
fn rim_is_a_fast_bright_knock() {
    let mut dm = DrumMachine::new(SR);
    dm.trigger_note(37, 1.0);
    let out = render(&mut dm, (0.3 * SR) as usize);
    let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
    assert!(peak > 0.5, "rim should crack, peak={peak}");
    // Gone within 120 ms
    let tail = out[(0.12 * SR) as usize..]
        .iter()
        .fold(0.0f32, |a, &s| a.max(s.abs()));
    assert!(tail < peak * 0.02, "rim must be all transient, tail={tail}");
}

#[test]
fn kick_beater_changes_grain_without_moving_the_sub() {
    let mut dm = DrumMachine::new(SR);
    dm.trigger(DrumVoice::Kick, 1.0);
    let first = render(&mut dm, 48000);
    dm.trigger(DrumVoice::Kick, 1.0);
    let second = render(&mut dm, 48000);
    let difference = |a: usize, b: usize| -> f32 {
        (a..b).map(|i| (first[i] - second[i]).abs()).sum::<f32>() / (b - a) as f32
    };
    assert!(difference(0, 240) > 0.01);
    assert!(difference(4800, 9600) < 1e-5);
}

#[test]
fn every_pad_has_a_real_ghost_note() {
    let mut min_gap = f64::INFINITY;
    for voice in DrumVoice::ALL.into_iter().filter(|&v| v != DrumVoice::CrashChoke) {
        let measure = |vel| {
            let mut dm = DrumMachine::new(SR);
            dm.trigger(voice, vel);
            hit_db(&render(&mut dm, 4800))
        };
        let (ghost, mid, full) = (measure(0.22), measure(0.6), measure(1.0));
        println!("{voice:?} ghost {:+.2} dB, medium {:+.2} dB relative to accent", ghost-full, mid-full);
        assert!(ghost < mid && mid < full);
        min_gap = min_gap.min(full - ghost);
    }
    assert!(min_gap > 10.0, "the flattest pad only spans {min_gap:.2} dB");
}

#[test]
fn zero_velocity_neither_sounds_nor_chokes() {
    let mut dm = DrumMachine::new(SR);
    for voice in DrumVoice::ALL {
        dm.trigger(voice, 0.0);
    }
    assert!(!dm.is_active());
    assert!(render(&mut dm, 4800).iter().all(|&x| x == 0.0));
    dm.trigger(DrumVoice::OpenHat, 1.0);
    let decay = dm.hats.oh_coef;
    dm.trigger(DrumVoice::ClosedHat, 0.0);
    assert_eq!(dm.hats.oh_coef, decay);
}

#[test]
fn spent_open_hat_does_not_brighten_closed_stick() {
    let mut a = DrumMachine::new(SR);
    a.trigger(DrumVoice::OpenHat, 1.0);
    render(&mut a, (2.0 * SR) as usize);
    // Same oscillator/noise state, different remembered velocity.
    a.hats.oh_env = 0.0;
    let mut b = DrumMachine::new(SR);
    b.trigger(DrumVoice::OpenHat, 1.0);
    render(&mut b, (2.0 * SR) as usize);
    b.hats.oh_env = 0.0;
    b.hats.accent_oh = 0.0;
    for kit in [&mut a, &mut b] {
        kit.trigger(DrumVoice::ClosedHat, 0.22);
    }
    assert_eq!(render(&mut a, 4800), render(&mut b, 4800));
}

#[test]
fn accent_hits_harder_and_dirtier() {
    let measure = |vel: f32| -> (f32, f32) {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_sweep(0.0);
        dm.set_bd_attack(0.0);
        dm.trigger_note(36, vel);
        let out = render(&mut dm, (0.5 * SR) as usize);
        let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
        // Measure while the envelope still holds the shell inside the
        // shaper's knee — that is where the accent bite lives
        let win = &out[(0.01 * SR) as usize..(0.15 * SR) as usize];
        (peak, goertzel(win, 3.0 * f0) / goertzel(win, f0).max(1e-9))
    };
    let (soft_peak, soft_h3) = measure(0.2);
    let (hard_peak, hard_h3) = measure(1.0);
    assert!(
        hard_peak > soft_peak * 1.3,
        "accent should raise the VCA peak"
    );
    assert!(
        hard_h3 > soft_h3,
        "accent should push the shaper harder too: {soft_h3:.4} vs {hard_h3:.4}"
    );
}

#[test]
fn board_goes_quiet_and_reports_it() {
    let mut dm = DrumMachine::new(SR);
    dm.trigger_note(36, 1.0);
    dm.trigger_note(38, 1.0);
    dm.trigger_note(46, 1.0);
    assert!(dm.is_active());
    let mut peak = 0.0f32;
    for _ in 0..(4.0 * SR) as usize {
        let (l, r) = dm.render_next();
        assert!(l.is_finite() && r.is_finite());
        peak = peak.max(l.abs());
    }
    assert!(peak > 1.0, "the board speaks in volts and should be hot");
    assert!(!dm.is_active(), "everything decays to silence");
}

/// Velocity reaches the trigger bus straight off the song parser
/// (`BD@NaN` is a legal token) and off any host that hands us a bad
/// float. f32::clamp returns NaN unchanged, so an unguarded accent
/// latches: the voice's early-out compares NaN < 1e-5 (false) and
/// renders forever, `is_active` compares NaN > 1e-4 (false) and
/// reports silence, and the board emits NaN until it is rebuilt.
#[test]
fn a_non_finite_velocity_cannot_latch_the_board() {
    for note in [0u8, 1, 2, 3, 4, 5, 36, 38, 37, 39, 42, 46, 49, 51, 53] {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(note, f32::NAN);
        for _ in 0..(0.2 * SR) as usize {
            let (l, r) = dm.render_next();
            assert!(
                l.is_finite() && r.is_finite(),
                "note {note} poisoned the board"
            );
        }
        // And a good hit afterwards must still speak
        dm.trigger_note(note, 1.0);
        let mut peak = 0.0f32;
        for _ in 0..(0.2 * SR) as usize {
            let (l, r) = dm.render_next();
            assert!(
                l.is_finite() && r.is_finite(),
                "note {note} poisoned the board"
            );
            peak = peak.max(l.abs());
        }
        assert!(peak > 0.01, "note {note} stayed dead after a NaN trigger");
    }
}

/// Out-of-range velocities behave like their nearest legal accent
/// rather than driving the resonators past their trigger voltage.
#[test]
fn velocity_outside_zero_to_one_is_bounded() {
    for vel in [-3.0f32, 0.0, 1.0, 9.0, f32::INFINITY, f32::NEG_INFINITY] {
        let mut dm = DrumMachine::new(SR);
        for note in [36u8, 38, 37, 39, 42, 46, 43, 47, 50, 49, 51, 53] {
            dm.trigger_note(note, vel);
        }
        let mut peak = 0.0f32;
        for _ in 0..(1.0 * SR) as usize {
            let (l, r) = dm.render_next();
            assert!(
                l.is_finite() && r.is_finite(),
                "velocity {vel} broke the board"
            );
            peak = peak.max(l.abs());
        }
        assert!(peak < 60.0, "velocity {vel} blew the rail, peak={peak}");
    }
}

/// Every voice level reaches +12 dB over the panel's full level (a
/// linear 4), the hats +24 dB (16), and the stock 0..1 positions are
/// where they were.
#[test]
fn voice_levels_reach_twelve_db_over_full() {
    type Knob = fn(&mut DrumMachine, f32);
    let voices: [(Knob, u8, f32); 5] = [
        (DrumMachine::set_bd_level, 36, LEVEL_MAX),
        (DrumMachine::set_sd_level, 38, LEVEL_MAX),
        (DrumMachine::set_rs_level, 37, LEVEL_MAX),
        (DrumMachine::set_cp_level, 39, LEVEL_MAX),
        (DrumMachine::set_hh_level, 42, HH_LEVEL_MAX),
    ];
    for (set, note, top) in voices {
        let peak = |level: f32| {
            let mut dm = DrumMachine::new(SR);
            set(&mut dm, level);
            dm.trigger_note(note, 1.0);
            (0..(0.3 * SR) as usize).fold(0f32, |m, _| m.max(dm.render_next().0.abs()))
        };
        let ratio = 20.0 * (peak(4.0) / peak(1.0)).log10();
        assert!((ratio - 12.04).abs() < 0.01, "note {note}: {ratio:.3} dB");
        let ratio = 20.0 * (peak(top) / peak(1.0)).log10();
        let want = 20.0 * top.log10();
        assert!((ratio - want).abs() < 0.01, "note {note}: {ratio:.3} dB at the top, want {want:.2}");
        assert_eq!(peak(top + 5.0), peak(top), "note {note}: the top stops at {top}");
    }
}

/// Panel knobs are automation lanes and automation values are parsed
/// floats — `automate bd_tune NaN` is a song the parser accepts.
/// clamp() passes NaN through, and a NaN knob is permanent: it either
/// poisons its voice for the life of the plugin or silently deletes a
/// bus stage (NaN fails every `if`). Every knob, one hit each.
#[test]
fn a_non_finite_knob_cannot_poison_the_board() {
    type Knob = fn(&mut DrumMachine, f32);
    let knobs: [(&str, Knob); 32] = [
        ("bd_level", DrumMachine::set_bd_level),
        ("bd_tune", DrumMachine::set_bd_tune),
        ("bd_attack", DrumMachine::set_bd_attack),
        ("bd_decay", DrumMachine::set_bd_decay),
        ("bd_sweep", DrumMachine::set_bd_sweep),
        ("bd_sweep_time", DrumMachine::set_bd_sweep_time),
        ("bd_sweep_curve", DrumMachine::set_bd_sweep_curve),
        ("bd_drive", DrumMachine::set_bd_drive),
        ("sd_level", DrumMachine::set_sd_level),
        ("sd_tune", DrumMachine::set_sd_tune),
        ("sd_tone", DrumMachine::set_sd_tone),
        ("sd_snappy", DrumMachine::set_sd_snappy),
        ("sd_decay", DrumMachine::set_sd_decay),
        ("rs_level", DrumMachine::set_rs_level),
        ("rs_tune", DrumMachine::set_rs_tune),
        ("cp_level", DrumMachine::set_cp_level),
        ("cp_decay", DrumMachine::set_cp_decay),
        ("hh_level", DrumMachine::set_hh_level),
        ("hh_tune", DrumMachine::set_hh_tune),
        ("hh_metal", DrumMachine::set_hh_metal),
        ("ch_decay", DrumMachine::set_ch_decay),
        ("oh_decay", DrumMachine::set_oh_decay),
        ("tm_level", DrumMachine::set_tom_level),
        ("tm_decay", DrumMachine::set_tom_decay),
        ("lt_tune", |dm, v| dm.set_tom_tune(0, v)),
        ("mt_tune", |dm, v| dm.set_tom_tune(1, v)),
        ("ht_tune", |dm, v| dm.set_tom_tune(2, v)),
        ("drive", DrumMachine::set_drive),
        ("tone", DrumMachine::set_tone),
        ("kit", DrumMachine::set_kit),
        ("br_room", DrumMachine::set_br_room),
        ("br_dust", DrumMachine::set_br_dust),
    ];
    for (name, set) in knobs {
        let mut dm = DrumMachine::new(SR);
        set(&mut dm, f32::NAN);
        for note in [36u8, 38, 37, 39, 42, 46, 43, 47, 50, 49, 51, 53] {
            dm.trigger_note(note, 1.0);
        }
        let mut peak = 0.0f32;
        for _ in 0..(0.5 * SR) as usize {
            let (l, r) = dm.render_next();
            assert!(
                l.is_finite() && r.is_finite(),
                "{name} = NaN poisoned the board"
            );
            peak = peak.max(l.abs());
        }
        assert!(peak > 0.01, "{name} = NaN silenced the board");
    }
}

/// The board is modeled at fixed frequencies in Hz (the hat bank's
/// 5.2 kHz high-pass, the clap's 1.1 kHz band-pass). Across the whole
/// supported rate band every one of them must stay in band and stay
/// bounded — a resonator above Nyquist diverges rather than detuning.
#[test]
fn every_voice_is_stable_across_the_supported_rate_band() {
    for sr in [
        crate::MIN_SAMPLE_RATE as f32,
        11025.0,
        16000.0,
        22050.0,
        44100.0,
        48000.0,
        96000.0,
        192000.0,
    ] {
        for note in [36u8, 38, 37, 39, 42, 46, 43, 47, 50, 49, 51, 53] {
            let mut dm = DrumMachine::new(sr);
            dm.trigger_note(note, 1.0);
            let mut peak = 0.0f32;
            for k in 0..(sr as usize) {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite(),
                    "sr {sr} note {note} non-finite at {k}"
                );
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(peak < 1e3, "sr {sr} note {note} blew up, peak {peak}");
            assert!(peak > 0.05, "sr {sr} note {note} fell silent, peak {peak}");
        }
    }
}

#[test]
fn drum_names_map() {
    assert_eq!(note_from_name("BD"), Some(36));
    assert_eq!(note_from_name("sd"), Some(38));
    assert_eq!(note_from_name("Oh"), Some(46));
    assert_eq!(note_from_name("C4"), None);
}

/// The board is reachable by three routes — the GM map, the reserved
/// low sliver, and the DSL names — and they must all name the same
/// voices. Every derived table is checked against `DrumVoice`,
/// which is the only place the mapping is written down.
#[test]
fn every_route_to_a_voice_agrees() {
    use DrumVoice::*;
    // Both orderings are permutations of the same voices
    for v in DrumVoice::ALL {
        assert_eq!(
            DrumVoice::ALL.iter().filter(|&&x| x == v).count(),
            1,
            "{v:?} appears more than once in the panel order"
        );
        assert!(
            DrumVoice::LOW_SLIVER.contains(&v),
            "{v:?} has no sliver note"
        );
        assert_eq!(DrumVoice::ALL[v.pad_index()], v, "{v:?} pad index is wrong");
        assert_eq!(DrumVoice::for_note(v.gm_note()), Some(v), "{v:?} GM note");
    }
    // The low sliver: exactly notes 0..=LOW_DRUM_LAST, in its own
    // chromatic order, and the constant is read off the array
    assert_eq!(LOW_DRUM_LAST, 12);
    for (i, v) in DrumVoice::LOW_SLIVER.iter().enumerate() {
        let note = i as u8;
        assert!(is_low_drum_note(note));
        assert_eq!(DrumVoice::for_note(note), Some(*v), "sliver note {note}");
    }
    assert!(!is_low_drum_note(LOW_DRUM_LAST + 1));
    assert_eq!(DrumVoice::for_note(LOW_DRUM_LAST + 1), None);
    // The documented sliver layout, spelled out
    assert_eq!(
        DrumVoice::LOW_SLIVER,
        [
            Kick, Rim, Snare, Clap, ClosedHat, OpenHat, LowTom, MidTom, HighTom, Crash, Ride, RideBell, CrashChoke
        ],
        "C-2 kick · C#-2 rim · D-2 snare · D#-2 clap · E-2 closed · F-2 open · \
         F#-2 low tom · G-2 mid tom · G#-2 high tom · A-2 crash · A#-2 ride · B-2 ride bell · \
         C-1 crash choke"
    );
    // Names resolve to notes that resolve back to the same voice
    for (name, want) in [
        ("BD", Kick),
        ("KICK", Kick),
        ("SD", Snare),
        ("SNARE", Snare),
        ("RS", Rim),
        ("RIM", Rim),
        ("CP", Clap),
        ("CLAP", Clap),
        ("CH", ClosedHat),
        ("HH", ClosedHat),
        ("OH", OpenHat),
        ("LT", LowTom),
        ("LOWTOM", LowTom),
        ("MT", MidTom),
        ("MIDTOM", MidTom),
        ("HT", HighTom),
        ("HIGHTOM", HighTom),
        ("CR", Crash),
        ("CRASH", Crash),
        ("RD", Ride),
        ("RIDE", Ride),
        ("RB", RideBell),
        ("BELL", RideBell),
        ("CX", CrashChoke),
        ("CHOKE", CrashChoke),
    ] {
        assert_eq!(DrumVoice::from_name(name), Some(want), "name {name}");
        let note = note_from_name(name).unwrap();
        assert_eq!(DrumVoice::for_note(note), Some(want), "{name} -> {note}");
    }
    // The GM aliases the map accepts but no name emits
    let aliases = [
        (35u8, Kick),
        (40, Snare),
        (44, ClosedHat),
        (41, LowTom),
        (45, MidTom),
        (48, HighTom),
        (52, Crash),
        (55, Crash),
        (57, Crash),
        (59, Ride),
    ];
    for (note, want) in aliases {
        assert_eq!(DrumVoice::for_note(note), Some(want), "GM alias {note}");
    }
    // Nothing else on the keyboard belongs to the board
    for note in 13u8..=127 {
        let owned = matches!(note, 34..=53 | 55 | 57 | 59);
        assert_eq!(DrumVoice::for_note(note).is_some(), owned, "note {note}");
    }
}

/// `activity()` is what the panel pads read, and it must be indexed by
/// `pad_index` — a pad glowing with another voice's VCA is the same
/// class of split-brain bug as the duck missing the sliver kick.
#[test]
fn activity_is_indexed_by_pad_index() {
    for v in DrumVoice::ALL.into_iter().filter(|&v| v != DrumVoice::CrashChoke) {
        let mut dm = DrumMachine::new(SR);
        dm.trigger(v, 1.0);
        dm.render_next();
        let act = dm.activity();
        assert!(act[v.pad_index()] > 0.1, "{v:?} pad did not light");
        for other in DrumVoice::ALL {
            // The two hats are one pair of cymbals, ride and bell one more
            let metal = |x: DrumVoice| match x {
                DrumVoice::ClosedHat | DrumVoice::OpenHat => 1,
                DrumVoice::Ride | DrumVoice::RideBell => 2,
                _ => 0,
            };
            if other != v && (metal(v) == 0 || metal(v) != metal(other)) {
                assert!(
                    act[other.pad_index()] < 0.05,
                    "triggering {v:?} lit {other:?}'s pad"
                );
            }
        }
    }
}

/// Both routes to the kick are the same kick — including for anything
/// downstream that listens for one (the mixer's sidechain duck).
#[test]
fn the_sliver_kick_is_the_gm_kick() {
    for note in [0u8, 35, 36] {
        assert_eq!(
            DrumVoice::for_note(note),
            Some(DrumVoice::Kick),
            "note {note}"
        );
    }
    // and they sound the same
    let render_note = |note: u8| -> Vec<f32> {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(note, 0.9);
        render(&mut dm, (0.3 * SR) as usize)
    };
    let sliver = render_note(0);
    let gm = render_note(36);
    assert_eq!(sliver.len(), gm.len());
    for (a, b) in sliver.iter().zip(&gm) {
        assert!((a - b).abs() < 1e-6, "sliver kick differs from GM kick");
    }
}

/// Default kick sweep settings (`bd_sweep_time = 0.0`) preserve the legacy
/// 909 dual-RC pitch envelope bit-for-bit, independent of `bd_sweep_curve`,
/// and settle rapidly to the tuned fundamental.
#[test]
fn kick_default_sweep_matches_legacy_909_bit_for_bit() {
    let render_kick = |sweep_time: f32, sweep_curve: f32| -> Vec<u32> {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_sweep_time(sweep_time);
        dm.set_bd_sweep_curve(sweep_curve);
        dm.trigger(DrumVoice::Kick, 1.0);
        render(&mut dm, (0.5 * SR) as usize)
            .into_iter()
            .map(f32::to_bits)
            .collect()
    };
    let mut stock = DrumMachine::new(SR);
    stock.trigger(DrumVoice::Kick, 1.0);
    let stock_bits: Vec<u32> = render(&mut stock, (0.5 * SR) as usize)
        .into_iter()
        .map(f32::to_bits)
        .collect();
    assert_eq!(stock_bits, render_kick(0.0, 0.0));
    // When sweep_time == 0.0 (stock 909), sweep_curve has no effect.
    assert_eq!(stock_bits, render_kick(0.0, 0.75));
    assert_eq!(stock_bits, render_kick(0.0, -0.5));

    // Verify the stock 909 dual-RC time constants (4 ms / 45 ms): by 150 ms
    // the shell has already settled near f0.
    let mut clean = DrumMachine::new(SR);
    clean.set_bd_attack(0.0);
    clean.set_bd_drive(0.0);
    clean.trigger(DrumVoice::Kick, 1.0);
    let out = render(&mut clean, (0.4 * SR) as usize);
    let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
    let mid_hz = crossings(&out[(0.15 * SR) as usize..(0.35 * SR) as usize]) as f32 / 0.2;
    assert!(
        (mid_hz - f0).abs() < f0 * 0.1,
        "legacy 909 should settle near {f0:.1} Hz by 150 ms, got {mid_hz:.1} Hz"
    );
}

/// Estimate mean instantaneous frequency in a clean-sine window using
/// linearly interpolated rising zero crossings.
fn interp_hz(samples: &[f32], sr: f32) -> f32 {
    let mut xs = Vec::new();
    for (i, w) in samples.windows(2).enumerate() {
        if w[0] <= 0.0 && w[1] > 0.0 {
            let frac = -w[0] / (w[1] - w[0]);
            xs.push(i as f32 + frac);
        }
    }
    assert!(xs.len() >= 2, "need at least 2 rising crossings, got {}", xs.len());
    let cycles = (xs.len() - 1) as f32;
    let span_s = (xs[xs.len() - 1] - xs[0]) / sr;
    cycles / span_s
}

/// A long kick pitch glide (~180 ms from ~350 Hz down to ~50 Hz) descends
/// smoothly and monotonically in instantaneous frequency, responds to
/// `bd_sweep_curve`, and lands on the tuned fundamental with a clean
/// low-distortion sine tail (H2 < -30 dB, H3 < -30 dB).
#[test]
fn kick_long_glide_descends_smoothly_with_clean_sub_tail() {
    let tune = 0.236f32; // ~50 Hz
    let f0 = 42.0 * (88.0f32 / 42.0).powf(tune);
    let sweep = 0.70f32; // 2.8 octaves -> ~348 Hz start
    let glide_s = 0.18f32;

    let run = |curve: f32| -> Vec<f32> {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_tune(tune);
        dm.set_bd_attack(0.0);
        dm.set_bd_drive(0.0);
        dm.set_bd_decay(0.75);
        dm.set_bd_sweep(sweep);
        dm.set_bd_sweep_time(glide_s);
        dm.set_bd_sweep_curve(curve);
        dm.trigger(DrumVoice::Kick, 1.0);
        render(&mut dm, (0.55 * SR) as usize)
    };

    let linear = run(0.0);
    // Probe consecutive windows across the 180 ms glide and the tail.
    let wins: [(f32, f32); 5] = [
        (0.002, 0.025),
        (0.040, 0.075),
        (0.085, 0.125),
        (0.135, 0.178),
        (0.220, 0.480),
    ];
    let freqs: Vec<f32> = wins
        .iter()
        .map(|&(a, b)| interp_hz(&linear[(a * SR) as usize..(b * SR) as usize], SR))
        .collect();
    // Onset window starts well up near ~350 Hz (mean over 2..25 ms ~270-335 Hz)
    assert!(
        freqs[0] > 240.0 && freqs[0] < 360.0,
        "expected onset near ~300 Hz, got {:?}",
        freqs
    );
    // Strictly descending across the entire glide into the sub tail
    for w in freqs.windows(2) {
        assert!(
            w[0] > w[1] * 1.15,
            "glide should descend monotonically across windows: {:?}",
            freqs
        );
    }
    // Tail locked onto f0
    let tail_hz = freqs[4];
    assert!(
        (tail_hz - f0).abs() < f0 * 0.02,
        "tail should hold f0={f0:.2} Hz within 2%, got {tail_hz:.2} Hz"
    );

    // Clean low-distortion sine tail: H2 < -30 dB and H3 < -30 dB
    let tail = &linear[(0.22 * SR) as usize..(0.48 * SR) as usize];
    let h1 = goertzel(tail, f0);
    let h2 = goertzel(tail, 2.0 * f0);
    let h3 = goertzel(tail, 3.0 * f0);
    let h2_db = 20.0 * (h2 / h1.max(1e-9)).log10();
    let h3_db = 20.0 * (h3 / h1.max(1e-9)).log10();
    assert!(
        h2_db < -30.0 && h3_db < -30.0,
        "tail should be a clean sine: H2={h2_db:.1} dB, H3={h3_db:.1} dB"
    );

    // Curve shapes the midpoint pitch: positive drops faster, negative lingers higher.
    let fast = run(0.4);
    let slow = run(-0.4);
    let mid_a = (0.075 * SR) as usize;
    let mid_b = (0.115 * SR) as usize;
    let f_fast = interp_hz(&fast[mid_a..mid_b], SR);
    let f_lin = interp_hz(&linear[mid_a..mid_b], SR);
    let f_slow = interp_hz(&slow[mid_a..mid_b], SR);
    assert!(
        f_fast < f_lin * 0.75 && f_lin < f_slow * 0.8,
        "curve should shape midpoint pitch: fast={f_fast:.1} < lin={f_lin:.1} < slow={f_slow:.1}"
    );
    // All curves still land cleanly on f0 in the tail.
    for (label, sig) in [("fast", &fast), ("slow", &slow)] {
        let hz = interp_hz(&sig[(0.22 * SR) as usize..(0.48 * SR) as usize], SR);
        assert!(
            (hz - f0).abs() < f0 * 0.02,
            "{label} curve tail should hold f0={f0:.2} Hz, got {hz:.2} Hz"
        );
    }
}

/// Extreme glide parameters and sample rates must stay finite and bounded.
#[test]
fn kick_glide_extreme_params_stay_finite_and_bounded() {
    let cases = [
        (0.0, 0.0, 0.0, 0.0, 0.0),
        (1.0, 1.0, 1e-9, -1.0, 1.0),
        (1.0, 1.0, 1e-4, 1.0, 1.0),
        (1.0, 1.0, 2.0, -1.0, 1.0),
        (1.0, 1.0, 100.0, 10.0, 1.0),
        (0.0, 1.0, -5.0, -10.0, 0.0),
        (1.0, 1.0, f32::INFINITY, f32::INFINITY, 1.0),
        (1.0, 1.0, f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0),
        (0.5, 0.5, f32::NAN, f32::NAN, 0.5),
    ];
    for sr in [crate::MIN_SAMPLE_RATE as f32, 44100.0, 48000.0, 192000.0] {
        for &(tune, sweep, time, curve, drive) in &cases {
            let mut dm = DrumMachine::new(sr);
            dm.set_bd_tune(tune);
            dm.set_bd_sweep(sweep);
            dm.set_bd_sweep_time(time);
            dm.set_bd_sweep_curve(curve);
            dm.set_bd_drive(drive);
            dm.set_bd_decay(1.0);
            dm.trigger(DrumVoice::Kick, 1.0);
            for n in 0..(0.15 * sr) as usize {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite() && l.abs() < 20.0 && r.abs() < 20.0,
                    "sr={sr} tune={tune} sweep={sweep} time={time} curve={curve} drive={drive} n={n}: ({l}, {r})"
                );
            }
        }
    }
}

const BREAK_PADS: [DrumVoice; 6] =
    [DrumVoice::Kick, DrumVoice::Snare, DrumVoice::ClosedHat, DrumVoice::OpenHat, DrumVoice::Ride, DrumVoice::Crash];

/// A break kit as close and as clean as it gets: no room, no dirt.
fn close_break_board(sr: f32) -> DrumMachine {
    let mut dm = DrumMachine::new(sr);
    dm.set_kit(1.0);
    dm.set_br_room(0.0);
    dm.set_br_dust(0.0);
    dm
}

/// Turning to the break kit and back leaves a 909 as it was, bit for bit.
#[test]
fn the_break_kit_leaves_the_909_alone() {
    let play = |kits: &[f32]| -> Vec<(u32, u32)> {
        let mut dm = DrumMachine::new(SR);
        kits.iter().for_each(|&kit| dm.set_kit(kit));
        for pad in [DrumVoice::Kick, DrumVoice::Snare, DrumVoice::OpenHat] {
            dm.trigger(pad, 0.9);
        }
        (0..9600).map(|_| dm.render_next()).map(|(l, r)| (l.to_bits(), r.to_bits())).collect()
    };
    assert!(play(&[]) == play(&[1.0, 0.0]));
    assert!(play(&[]) != play(&[1.0]));
}

/// A drum the break kit doesn't have stays silent, from any note.
#[test]
fn a_break_board_plays_no_drum_it_lacks() {
    for pad in DrumVoice::ALL {
        let mut dm = DrumMachine::new(SR);
        dm.set_kit(1.0);
        dm.trigger_note(pad.gm_note(), 1.0);
        assert_eq!(dm.is_active(), Kit::Break.has(pad), "{pad:?}");
    }
}

/// A ghost note is another sound, not a smaller one: against the head's own
/// note it has more of the wires after the hit, and less of the stick in it.
#[test]
fn a_ghost_note_is_wires_and_no_stick() {
    let band = |x: &[f32], from: usize, to: usize| -> f32 {
        (from..to).step_by(100).map(|hz| goertzel(x, hz as f32).powi(2)).sum()
    };
    // over a few hits, since no two are alike
    let (mut wires, mut stick) = ([0.0f32; 2], [0.0f32; 2]);
    for (i, vel) in [2.0 / 9.0, 1.0].into_iter().enumerate() {
        let mut dm = close_break_board(SR);
        for _ in 0..6 {
            dm.trigger(DrumVoice::Snare, vel);
            let x = render(&mut dm, 28800);
            let head = band(&x[..2400], 150, 300);
            wires[i] += band(&x[960..3840], 2000, 8000) / head;
            stick[i] += band(&x[..240], 2000, 8000) / head;
        }
    }
    let db = |x: [f32; 2]| 10.0 * (x[0] / x[1]).log10();
    assert!(db(wires) > 1.5, "a ghost's wires are only {:.1} dB up", db(wires));
    assert!(db(stick) < -1.5, "a ghost's stick is only {:.1} dB down", -db(stick));
}

/// From soft to hard the snare grows as a played one does: against the full
/// hit, a smooth line through sixteen recorded strengths.
#[test]
fn a_break_snare_grows_like_a_played_one() {
    // over twelve hits, since no two are alike
    let mean = |digit: u32| {
        let mut dm = close_break_board(SR);
        let mut hit = || {
            dm.trigger(DrumVoice::Snare, digit as f32 / 9.0);
            hit_db(&render(&mut dm, 28800)[..4800])
        };
        (0..12).map(|_| hit()).sum::<f64>() / 12.0
    };
    let full = mean(9);
    let over = [(2, -21.7), (3, -17.3), (4, -13.6), (5, -10.1), (6, -7.2), (7, -4.6)]
        .map(|(digit, played)| mean(digit) - full - played);
    println!("over the played snare at 2 to 7: {over:+.1?} dB");
    assert!(over.iter().sum::<f64>().abs() / 6.0 < 1.6, "{over:+.1?}");
    assert!(over.iter().all(|x| x.abs() < 2.4), "{over:+.1?}");
}

/// A kick under a long snare leaves the wires their length.
#[test]
fn a_kick_does_not_cut_the_wires_off() {
    let wires = |kick: bool| -> f64 {
        let mut dm = close_break_board(SR);
        dm.set_sd_decay(1.0);
        dm.trigger(DrumVoice::Snare, 1.0);
        render(&mut dm, 4800);
        if kick {
            dm.trigger(DrumVoice::Kick, 1.0);
        }
        let late = render(&mut dm, 14400).split_off(9600);
        let band = (2000..5000).step_by(100).map(|hz| goertzel(&late, hz as f32).powi(2));
        10.0 * (band.sum::<f32>() as f64).log10()
    };
    let (alone, under) = (wires(false), wires(true));
    assert!((alone - under).abs() < 4.0, "{alone:.1} dB alone, {under:.1} with a kick");
}

/// No two hits are alike, and two bounces are.
#[test]
fn a_break_never_repeats_itself_but_a_bounce_does() {
    let play = || {
        let mut dm = close_break_board(SR);
        [0; 2].map(|_| {
            dm.trigger(DrumVoice::Snare, 0.7);
            render(&mut dm, 96000)
        })
    };
    let ([a, b], [c, d]) = (play(), play());
    assert!(a[..4800] != b[..4800], "two hits are the same");
    assert!(a == c && b == d, "two bounces differ");
}

/// Every drum of the break kit, at every rate and strength and with every
/// knob at its ends, is finite and bounded, louder when hit harder, and over
/// in time.
#[test]
fn break_hits_stay_bounded_and_end() {
    for pad in BREAK_PADS {
        let loudness = |vel: f32| {
            let mut dm = close_break_board(SR);
            dm.trigger(pad, vel);
            hit_db(&render(&mut dm, 4800))
        };
        let (ghost, mid, full) = (loudness(0.22), loudness(0.6), loudness(1.0));
        assert!(ghost < mid && mid < full && full - ghost > 10.0, "{pad:?} {ghost} {mid} {full}");
        for (sr, knob) in [(crate::MIN_SAMPLE_RATE as f32, 0.0), (48000.0, 1.0), (192000.0, 1.0)] {
            let mut dm = DrumMachine::new(sr);
            for def in crate::song::PARAM_DEFS {
                let (lo, hi, _) = def.param.range();
                let to = if def.name.ends_with("level") { 1.0 } else { lo + knob * (hi - lo) };
                crate::voice_manager::turn_knob(&mut dm, def.param, to);
            }
            dm.set_kit(1.0);
            // a roll, and then until it is quiet
            let (roll, step, longest) = ((0.2 * sr) as usize, (0.05 * sr) as usize, (12.0 * sr) as usize);
            let (mut peak, mut i) = (0f32, 0);
            while i < roll || dm.is_active() {
                if i < roll && i % step == 0 {
                    dm.trigger(pad, 1.0);
                }
                let (l, r) = dm.render_next();
                assert!(l.is_finite() && r.is_finite(), "{pad:?} at {sr} Hz, knobs at {knob}");
                peak = peak.max(l.abs()).max(r.abs());
                i += 1;
                assert!(i < longest, "{pad:?} at {sr} Hz, knobs at {knob}, rings on");
            }
            assert!((0.05..30.0).contains(&peak), "{pad:?} at {sr} Hz, knobs at {knob}: {peak} V");
        }
    }
}
