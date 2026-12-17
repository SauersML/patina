// src/plate/export.rs
//
//! What a picture of the plate needs, from the plate that sounds: the shapes
//! of its modes, and how much each one rings through a song.
//!
//! `patina plate-modes --out modes.bin`, little-endian:
//!   bytes 0-31   "PLTM", u32 version (1), u32 modes N, u32 grid G,
//!                f32 aspect (x side / y side), f32 Poisson's ratio,
//!                f32 fundamental Hz, u32 0
//!   then N x     f32 frequency / fundamental, f32 lambda (omega a^2 sqrt(rho
//!                h / D)), f32 loss (1/s of amplitude), u32 kind (0-3 odd
//!                across x + 2 odd across y; 4 the sum, 5 the difference of a
//!                degenerate pair)
//!   then N x     G x G f32: the shape, mean square 1, rows from y = 0, x
//!                along a row, sampled at the cells' centres
//!
//! `patina --plate-energy song.song out.bin`, little-endian:
//!   bytes 0-31   "PLTE", u32 version (1), u32 modes N, u32 frames T,
//!                f32 frames a second, f32 fundamental Hz (0: the notes'),
//!                u32 0, u32 0
//!   then T x     N f32: how far each mode swings at that moment (the envelope,
//!                not the wave), in plate thicknesses, for a shape of mean
//!                square 1. Times (2 pi f)^2 it is an acceleration, which is
//!                what throws sand.
//! Mode k of one file is mode k of the other.

use super::{ritz::Kind, Metal, PlateInstrument, PlateSpec};
use crate::physical::InstrumentKind;
use crate::song::{dispatch, lead_in, register_part, Part, Song};
use crate::voice_manager::VoiceManager;
use std::io::{BufWriter, Write};

const USAGE: &str = "\
patina plate-modes [--out modes.bin] [--sheet figures.png] [--modes N] [--grid G]
                   [--root NOTE] [--aspect A] [--plate METAL]
patina --plate-energy song.song out.bin [--track NAME] [--fps F]";

fn flag<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, String> {
    match args.iter().position(|a| a == name) {
        None => Ok(None),
        Some(i) => args.get(i + 1).map(|s| Some(s.as_str())).ok_or_else(|| format!("{} needs a value\n{}", name, USAGE)),
    }
}

fn number<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    flag(args, name)?.map_or(Ok(default), |v| v.parse().map_err(|_| format!("{} {}: not a number", name, v)))
}

/// The plate tools' command line (`plate-modes ...` or `--plate-energy ...`).
pub fn cli(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("plate-modes") => modes_cli(&args[1..]),
        Some("--plate-energy") => match (args.get(1), args.get(2)) {
            (Some(song), Some(out)) => {
                let fps = number(args, "--fps", 60.0f64)?;
                if !(fps > 0.0 && fps <= 1000.0) {
                    return Err(format!("--fps {}: 0-1000", fps));
                }
                energy(&crate::song::load_song(song)?, flag(args, "--track")?, fps, out)
            }
            _ => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    }
}

fn modes_cli(args: &[String]) -> Result<(), String> {
    let root = match flag(args, "--root")? {
        None => 65.406,
        Some(v) => crate::song::pitch_hz(v)?,
    };
    let metal = flag(args, "--plate")?.unwrap_or("bronze");
    let spec = PlateSpec {
        metal: Metal::from_name(metal).ok_or_else(|| format!("--plate {}: {}", metal, Metal::NAMES))?,
        aspect: number(args, "--aspect", 1.0)?,
        root: Some(root),
        modes: super::ritz::PLATE_MODES,
    };
    if !(0.25..=4.0).contains(&spec.aspect) {
        return Err(format!("--aspect {}: 0.25-4", spec.aspect));
    }
    let inst = PlateInstrument::new(&spec, 48000.0);
    let count = number(args, "--modes", 256usize)?.min(inst.modes.len());
    let grid = number(args, "--grid", 256usize)?;
    let (out, sheet) = (flag(args, "--out")?, flag(args, "--sheet")?);
    if out.is_none() && sheet.is_none() {
        return Err(USAGE.into());
    }
    if let Some(path) = out {
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {}", path, e))?;
        write_modes(&mut BufWriter::new(file), &inst, root, count, grid).map_err(|e| format!("{}: {}", path, e))?;
        println!("Wrote {} ({} modes, {} x {})", path, count, grid, grid);
    }
    if let Some(path) = sheet {
        std::fs::write(path, figures(&inst, count.min(64))).map_err(|e| format!("{}: {}", path, e))?;
        println!("Wrote {}", path);
    }
    Ok(())
}

fn write_modes(w: &mut impl Write, inst: &PlateInstrument, root: f64, count: usize, grid: usize) -> std::io::Result<()> {
    w.write_all(b"PLTM")?;
    for v in [1, count as u32, grid as u32] {
        w.write_all(&v.to_le_bytes())?;
    }
    for v in [inst.spec.aspect, super::NU, root] {
        w.write_all(&(v as f32).to_le_bytes())?;
    }
    w.write_all(&0u32.to_le_bytes())?;
    for m in 0..count {
        let ratio = inst.ratio(m);
        for v in [ratio, inst.modes.modes[m].lambda, inst.loss(m, root * ratio)] {
            w.write_all(&(v as f32).to_le_bytes())?;
        }
        let kind = match inst.modes.modes[m].kind {
            Kind::Single(c) => c as u32,
            Kind::Sum => 4,
            Kind::Difference => 5,
        };
        w.write_all(&kind.to_le_bytes())?;
    }
    for m in 0..count {
        for v in inst.modes.grid(m, grid) {
            w.write_all(&v.to_le_bytes())?;
        }
    }
    w.flush()
}

/// The song's plate track `track` (the first one when not named), its modes'
/// swings `fps` times a second.
pub fn energy(song: &Song, track: Option<&str>, fps: f64, path: &str) -> Result<(), String> {
    let plates: Vec<(&str, u16, &PlateSpec)> = song
        .tracks
        .iter()
        .filter_map(|(name, ch)| {
            let i = crate::physical::instrument_for_channel(*ch)?;
            match &song.instruments.get(i)?.kind {
                InstrumentKind::Plate(spec) => Some((name.as_str(), *ch, spec)),
                _ => None,
            }
        })
        .collect();
    let names = || plates.iter().map(|p| p.0).collect::<Vec<_>>().join(" ");
    let (name, channel, spec) = match track {
        None => plates.first().copied().ok_or("the song has no plate track")?,
        Some(t) => plates
            .iter()
            .find(|p| p.0 == t)
            .copied()
            .ok_or_else(|| format!("--track {}: the song's plate tracks are: {}", t, names()))?,
    };
    if track.is_none() && plates.len() > 1 {
        println!("(of {}: --track picks another)", names());
    }
    // The track's own part of the render (what `--render-stems` runs ahead of
    // the desk), looked into as it goes; all of it if another track excites it
    let sr = 48000.0f32;
    let index = crate::physical::instrument_for_channel(channel).unwrap();
    let alone = song.instruments[index].excite.is_none();
    let mut vm = VoiceManager::new(sr, if alone { 0 } else { crate::song::OFFLINE_CARDS });
    vm.warm_up();
    let part = if alone { Part::Ahead { index, open: false } } else { Part::Whole };
    register_part(&mut vm, song, part);
    lead_in(&mut vm, song, sr as f64, part);
    let total = crate::song::offline_frames(song, sr);
    let frames = (total as f64 / sr as f64 * fps).ceil() as usize;
    let mut next = 0;
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {}", path, e))?;
    let mut w = BufWriter::new(file);
    let count = super::ritz::PlateModes::get(spec.aspect, spec.modes).len();
    let mut write = |b: &[u8]| w.write_all(b).map_err(|e| format!("{}: {}", path, e));
    write(b"PLTE")?;
    for v in [1, count as u32, frames as u32] {
        write(&v.to_le_bytes())?;
    }
    for v in [fps, spec.root.unwrap_or(0.0), 0.0, 0.0] {
        write(&(v as f32).to_le_bytes())?;
    }
    let mut at = 0usize;
    for t in 0..frames {
        // frame t is the plate at t / fps seconds
        let due = (t as f64 / fps * sr as f64).round() as usize;
        while at < due.min(total) {
            while next < song.events.len() && song.events[next].time <= at as f64 / sr as f64 {
                let kind = &song.events[next].kind;
                if !alone || kind.is_for_instrument(channel) {
                    dispatch(&mut vm, kind);
                }
                next += 1;
            }
            if alone {
                vm.instrument_next(index);
            } else {
                vm.render_next();
            }
            at += 1;
        }
        for v in vm.plate_amplitudes(channel).unwrap_or_else(|| vec![0.0; count]) {
            write(&v.to_le_bytes())?;
        }
    }
    drop(write);
    w.flush().map_err(|e| format!("{}: {}", path, e))?;
    println!("Wrote {} (track '{}', {} modes, {} frames at {} a second)", path, name, count, frames, fps);
    Ok(())
}

/// A contact sheet of the figures sand would draw, eight to a row: bright
/// where the plate is still. A grey PNG.
fn figures(inst: &PlateInstrument, count: usize) -> Vec<u8> {
    const CELL: usize = 120;
    const GAP: usize = 8;
    let (cols, rows) = (8, (count + 7) / 8);
    let (w, h) = (cols * (CELL + GAP) + GAP, rows * (CELL + GAP) + GAP);
    let mut px = vec![40u8; w * h];
    for m in 0..count {
        let shape = inst.modes.grid(m, CELL);
        let (x0, y0) = (GAP + m % 8 * (CELL + GAP), GAP + m / 8 * (CELL + GAP));
        for (k, v) in shape.iter().enumerate() {
            let sand = (-(v / 0.12).powi(2)).exp();
            px[(y0 + k / CELL) * w + x0 + k % CELL] = (255.0 * sand) as u8;
        }
    }
    png(&px, w, h)
}

/// An 8-bit grey PNG, stored rather than compressed: no dependency for one
/// diagnostic picture.
fn png(px: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w + 1) * h);
    for row in px.chunks_exact(w) {
        raw.push(0); // (no filter)
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65535).count();
    for (i, c) in raw.chunks(65535).enumerate() {
        z.push((i + 1 == blocks) as u8);
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc = !0u32;
        for &x in &out[start..] {
            crc ^= x as u32;
            for _ in 0..8 {
                crc = if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&(w as u32).to_be_bytes());
    head.extend_from_slice(&(h as u32).to_be_bytes());
    head.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
