// Renders a section straight from the model for measurement:
// section_eval OUT.f32 FAMILY PLAYERS VEL VIB SECS SR NOTE[,NOTE..]  (one note after another, SECS on, 0.6 s off)
use patina::strings::{family::Family, section::*, violin::*, HumanSeed};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let fam = Family::from_name(&a[1]).unwrap();
    let f = |i: usize| a[i].parse::<f32>().unwrap();
    let sr = f(6);
    let spec = SectionSpec { family: fam, players: f(2) as usize, tuning: fam.tuning(), human: HumanSeed::for_track("t"), body_size: 1.0, width: 0.6, long_ring: false, light_stroke: false, hollow_body: false };
    let mut s = Section::new(&spec, sr);
    let mut out: Vec<u8> = Vec::new();
    let t0 = std::time::Instant::now();
    let mut n = 0usize;
    for note in a[7].split(',') {
        let ev = VlnEvent::Desks {
            notes: note.split('+').map(|m| DeskNote { midi: m.parse().unwrap(), to: None, string: None }).collect(),
            secs: f(5) as f64, vel: f(3), vel_to: None, dir: 0, slur: false, spiccato: false, pizz: false,
            pos: std::env::var("POS").ok().map(|p| p.parse().unwrap()), vib: Some(f(4)), vib_delay: None, harmonic: None, trem: None,
        };
        s.event_song(&ev, 0.0, 0.0);
        for (k, on) in [(f(5), true), (0.6, false)] {
            if !on { s.event_song(&VlnEvent::BowLift, 0.0, 0.0); }
            for _ in 0..(k * sr) as usize {
                let (l, r) = s.render();
                out.extend(l.to_le_bytes());
                out.extend(r.to_le_bytes());
                n += 1;
            }
        }
    }
    eprintln!("{:.1}x realtime", n as f32 / sr / t0.elapsed().as_secs_f32());
    std::fs::write(&a[0], out).unwrap();
}
