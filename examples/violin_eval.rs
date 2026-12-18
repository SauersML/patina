use patina::render::{render_to_wav, SampleFormat};
use patina::song::parse_song_text;

fn render_case(out_dir: &str, name: &str, song_text: &str) {
    let song = parse_song_text(song_text).unwrap_or_else(|e| panic!("{name}: {e}"));
    let out = format!("{out_dir}/{name}.wav");
    render_to_wav(&song, &out, false, SampleFormat::Float32)
        .unwrap_or_else(|e| panic!("render {name}: {e}"));
    println!("rendered {out}");
}

fn main() {
    let out_dir = std::env::var("GPUJOB_OUT").unwrap_or_else(|_| "out".into());
    std::fs::create_dir_all(&out_dir).unwrap();

    render_case(&out_dir, "strings_4", "
        bpm 60
        track v violin=strad vel=0.72
        G3:2d R:0.5 D4:2d R:0.5 A4:2d R:0.5 E5:2d R:0.5
    ");

    render_case(&out_dir, "timbre_sweep", "
        bpm 60
        track v violin=strad vel=0.72
        A4:2dt R:0.5 A4:2d R:0.5 A4:2dP R:0.5 A4:2d R:0.5
        automate vln_mute
        0.0 0.0:7.45 0.85:0.05 0.85:2.5
    ");

    for preset in ["strad", "guarneri", "chamber"] {
        render_case(&out_dir, &format!("e5_{preset}"), &format!("
            bpm 60
            track v violin={preset} vel=0.74
            E5:2.5dv0.18 R:0.5
        "));
    }

    render_case(&out_dir, "bow_lane", "
        bpm 60
        track v violin=guarneri
        A4:4v0.25
        automate vln_pos
        0.11
        automate vln_bow
        0.04 0.32:2 0.05:2
        automate vln_force
        0.35 1.15:2 0.35:2
    ");

    render_case(&out_dir, "bow_turns", "
        bpm 60
        track v violin=strad vel=0.74
        A4:1d A4:1u A4:1d A4:1u R:0.5
    ");

    render_case(&out_dir, "bach_etude", "
        bpm 76
        track v violin=strad vel=0.76
        D4:1d F4:0.5L A4:0.5L D5:1.5uv0.24 C#5:0.5L
        D5:1d A4:0.5L F4:0.5L [D4 A4]:1.5u G4:0.5L
        F4:1d E4:0.5L D4:0.5L C#4>E4:1.5uv0.22 A3:0.5L
        [G3 D4]:1.5d [A3 E4]:1.5u [D4 A4]:2dv0.26 R:1
        automate reverb_wet
        0.24
        automate reverb_decay
        1.8
    ");
}
