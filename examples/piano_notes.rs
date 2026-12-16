//! One piano, no desk: `piano_notes OUT.wav SECONDS key:vel:on:off ... [pno_x=v] [felt]`
//! writes the instrument's raw output (volts / 5) and prints each blow and the
//! cost, for measuring the model against recordings (src/piano).
use patina::{piano, song::Param};
use std::io::Write;

fn knob(k: &str) -> Option<Param> {
    Some(match k {
        "pno_tone" => Param::PnoTone,
        "pno_lid" => Param::PnoLid,
        "pno_detune" => Param::PnoDetune,
        "pno_pedal" => Param::PnoPedal,
        "pno_corda" => Param::PnoCorda,
        "pno_res" => Param::PnoRes,
        "pno_noise" => Param::PnoNoise,
        "pno_width" => Param::PnoWidth,
        "pno_mic" => Param::PnoMic,
        "pno_decay" => Param::PnoDecay,
        "pno_stretch" => Param::PnoStretch,
        _ => return None,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (sr, secs) = (48000.0f32, a[1].parse::<f64>()?);
    let preset = if a.iter().any(|x| x == "felt") { piano::Preset::Felt } else { piano::Preset::Grand };
    let t0 = std::time::Instant::now();
    let mut p = piano::PianoInstrument::new(&piano::PianoSpec { preset, temper: None }, sr);
    eprintln!("built in {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
    let mut ev: Vec<(usize, u8, f32)> = Vec::new();
    for x in &a[2..] {
        if let Some((k, v)) = x.split_once('=') {
            p.set_param(knob(k).ok_or("no such knob")?, v.parse()?);
        } else if x.contains(':') {
            let q: Vec<f64> = x.split(':').map(|v| v.parse()).collect::<Result<_, _>>()?;
            ev.push(((q[2] * sr as f64) as usize, q[0] as u8, q[1] as f32));
            ev.push(((q[3] * sr as f64) as usize, q[0] as u8, 0.0));
        }
    }
    ev.sort_by_key(|e| e.0);
    let n = (secs * sr as f64) as usize;
    let mut out: Vec<f32> = Vec::with_capacity(2 * n);
    let (mut e, mut most) = (0, 0);
    let t0 = std::time::Instant::now();
    for i in 0..n {
        while e < ev.len() && ev[e].0 <= i {
            if ev[e].2 > 0.0 { p.note_on(ev[e].1, 0.0, ev[e].2) } else { p.note_off(ev[e].1) }
            e += 1;
        }
        let (l, r) = p.render();
        if i % 4800 == 0 {
            most = most.max(p.modes_live());
        }
        out.push(l / 5.0);
        out.push(r / 5.0);
    }
    eprintln!("{:.1}x realtime, at most {} modes", secs / t0.elapsed().as_secs_f64(), most);
    let mut seen = std::collections::BTreeSet::new();
    for x in ev.iter().filter(|x| x.2 > 0.0 && seen.insert(x.1)) {
        let b = p.last_blow(x.1 as usize);
        eprintln!("key {} vel {:.2}: peak {:.1} N, contact {:.2} ms", x.1, x.2, b.peak, b.contact * 1e3);
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[0])?);
    let bytes = (out.len() * 4) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&3u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&(sr as u32).to_le_bytes())?;
    f.write_all(&(sr as u32 * 8).to_le_bytes())?;
    f.write_all(&8u16.to_le_bytes())?;
    f.write_all(&32u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for v in out {
        f.write_all(&v.to_le_bytes())?;
    }
    Ok(())
}
