# magpie_glass.py: lab only, run in a checkout at GitHub: looking_glass.rs takes pictures of wishes and of nothing else.
# (Made-up notes, no real song.)
from pathlib import Path

p = Path("examples/looking_glass.rs")
s = p.read_text()
i = s.index("fn main() {")
p.write_text(s[:i] + r'''
const EIGHT: &str = "bpm 100\nsection VERSE m1..m5\nsection LIFT m5..m9\n\
    track keys patch=aurora\n(R:0.5 [C4 E4 G4]:1 [C4 E4 G4]:0.5 R:2)x2 (R:0.5 [A3 C4 E4]:1 [A3 C4 E4]:0.5 R:2)x2\n\
    (R:0.5 [F3 A3 C4]:1 [F3 A3 C4]:0.5 R:2)x2 (R:0.5 [G3 B3 D4]:1 [G3 B3 D4]:0.5 R:2)x2\n\
    track bass patch=aurora\n(C2:0.5 C2:0.5 G2:0.5 C3:0.5)x4 (A1:0.5 A1:0.5 E2:0.5 A2:0.5)x4\n\
    (F1:0.5 F1:0.5 C2:0.5 F2:0.5)x4 (G1:0.5 G1:0.5 D2:0.5 G2:0.5)x4\n\
    track lead patch=aurora\nR:16 C5:1.5 D5:0.5 E5:2 R:4 D5:1.5 C5:0.5 B4:2 R:4\n\
    track beat kit=909\n(BD:0.5 CH:0.5 SD:0.5 CH:0.5)x16\n";

/// The window with a song of eight bars. `files` are what others save, by frame; `hand`
/// is what the person does.
fn wish(
    out: &Path,
    camera: &mut dyn Camera,
    gpu: bool,
    files: &[(usize, String)],
    frames: usize,
    hand: impl Fn(usize) -> Vec<egui::Event>,
) {
    let dir = std::env::temp_dir().join("patina-looking-glass");
    std::fs::create_dir_all(&dir).expect("create the song's folder");
    let file = dir.join("eight.song");
    std::fs::write(&file, &files[0].1).expect("write the song");
    let (booth, _speaker) = booth::open(RATE, Default::default());
    let mut engine = VoiceManager::new(RATE, 10);
    let mut read = patina::song::load_song_with_patch(&file.to_string_lossy(), None).expect("a song that loads");
    patina::watch::at_rest(&mut read);
    let relay = patina::watch::follow(&file.to_string_lossy(), None, None, &read, &[], RATE, 10);
    let _player = patina::song::Player::new(&mut engine, read);
    let page = surface::Page::open(&file.to_string_lossy(), booth, relay.line()).expect("a song that loads");
    let mut ui = SynthUI::new(Arc::new(Mutex::new(engine)));
    ui.set_gpu_available(gpu);
    ui.set_surface(page);
    let events = |n: usize| {
        if let Some((_, text)) = files[1..].iter().find(|file| file.0 == n) {
            std::fs::write(&file, text).expect("write the song");
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        hand(n)
    };
    photograph(out, camera, WINDOW, 1.5, frames, events, |ctx| ui.update(ctx));
    println!("--- {}\n{}", out.display(), std::fs::read_to_string(&file).expect("the song"));
}

fn main() {
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton::Primary};
    let dir = std::env::args().nth(1).expect("where to");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).expect("create the picture folder");
    let mut camera: Box<dyn Camera> = Box::new(Raster::new());
    let gpu = Gpu::new();
    let live = gpu.is_some();
    if let Some(gpu) = gpu {
        camera = Box::new(gpu);
    }
    let [wide, high] = WINDOW;
    let lanes = ((high - 128.0) / 4.0).min(112.0);
    let at = |lane: f32, beat: f32| {
        pos2(92.0 + beat * (wide - 132.0) / 32.0, 0.5 * (92.0 + high - 36.0 - 4.0 * lanes) + (lane + 0.5) * lanes)
    };
    let top = |beat: f32| pos2(at(0.0, beat).x, 30.0);
    let go = |pos| vec![Event::PointerMoved(pos)];
    let button = |pos, pressed| vec![Event::PointerButton { pos, button: Primary, pressed, modifiers: Modifiers::NONE }];
    let letter = |words: &str, k: usize| words.chars().nth(k).map_or(vec![], |c| vec![Event::Text(c.to_string())]);
    let enter = || vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];

    // Others have said two things, and the hand types a third one over the bass (lane 2
    // from above: lead, bass, keys, drums)
    let over = |text: &str, above: &str, line: &str| text.replace(above, &format!("{line}\n{above}"));
    let said = over(&over(EIGHT, "track lead", "#? 5-8 a longer last note?"), "section LIFT", "#? 5-8 bigger, everybody");
    let files = [(0, EIGHT.to_string()), (10, said.clone())];
    wish(&dir.join("say-1-typing.png"), camera.as_mut(), live, &files, 60, |n| match n {
        25 => go(at(1.0, 9.0)),
        30..=38 => letter("less busy", n - 30),
        _ => vec![],
    });
    // Enter, then some bars are held along the upper edge
    wish(&dir.join("say-2-said-and-held.png"), camera.as_mut(), live, &files, 90, |n| match n {
        25 => go(at(1.0, 9.0)),
        30..=38 => letter("less busy", n - 30),
        40 => enter(),
        55 => go(top(17.0)),
        56 => button(top(17.0), true),
        57..=64 => go(top(17.0 + (n - 56) as f32)),
        65 => button(top(25.0), false),
        _ => vec![],
    });
    // Somebody has done it, and the pointer is there
    let wished = over(EIGHT, "(C2:0.5 C2", "#? 1-4 less busy");
    let done = EIGHT.replace("(C2:0.5 C2:0.5 G2:0.5 C3:0.5)x4 (A1:0.5 A1:0.5 E2:0.5 A2:0.5)x4", "C2:3 G2:1 C2:4 A1:3 E2:1 A1:4");
    let files = [(0, wished.clone()), (15, done.clone())];
    wish(&dir.join("say-3-done.png"), camera.as_mut(), live, &files, 60, |n| if n == 40 { go(at(1.0, 5.0)) } else { vec![] });
    // Thrown back
    let back = |pressed| vec![Event::Key { key: egui::Key::Backspace, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }];
    wish(&dir.join("say-4-thrown-back.png"), camera.as_mut(), live, &files, 80, |n| match n {
        40 => go(at(1.0, 5.0)),
        50 => back(true),
        51 => back(false),
        _ => vec![],
    });
    // Close up
    let near = over(EIGHT, "(C2:0.5 C2", "#? 2 less busy, and let the last note ring into the next bar, please");
    let notch = || vec![Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, 1.0), modifiers: Modifiers::NONE }];
    wish(&dir.join("say-5-close.png"), camera.as_mut(), live, &[(0, near)], 90, |n| match n {
        5 => go(at(1.0, 5.0)),
        10..=14 => notch(),
        _ => vec![],
    });
}
''')
