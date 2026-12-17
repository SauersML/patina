"""ten.py glass EXAMPLE | sheet DIR: lab only. The first ten seconds of somebody new, drawn by Patina's own window.
glass: gives a copy of looking_glass.rs a scene of its own (with TEN=a song file it draws only that). sheet: one picture of three."""
import sys
from pathlib import Path

SCENE = '''
/// Lab only: somebody opens `song` and presses Space after five seconds. The same ten seconds, three times.
fn ten(dir: &Path, camera: &mut dyn Camera, gpu: bool, song: &str) {
    let text = std::fs::read_to_string(song).expect("the song");
    let folder = std::env::temp_dir().join("patina-ten-seconds");
    std::fs::create_dir_all(&folder).expect("create the song's folder");
    let file = folder.join("first.song");
    std::fs::write(&file, &text).expect("write the song");
    let file = file.to_string_lossy().into_owned();
    for (name, last) in [("ten-01", 31), ("ten-06", 181), ("ten-10", 301)] {
        let (booth, speaker) = booth::open(RATE, Default::default());
        let mut speaker = speaker;
        let mut engine = VoiceManager::new(RATE, 20);
        let mut read = patina::song::load_song_with_patch(&file, None).expect("a song that loads");
        patina::watch::at_rest(&mut read);
        let mut relay = patina::watch::follow(&file, None, None, &read, &[], RATE, 20);
        let mut player = patina::song::Player::new(&mut engine, read);
        let page = surface::Page::open(&file, booth, relay.line()).expect("a song that loads");
        let vm = Arc::new(Mutex::new(engine));
        let mut ui = SynthUI::over_a_song(vm.clone());
        ui.set_gpu_available(gpu);
        ui.set_surface(page);
        let events = |n: usize| match n {
            150 | 152 => {
                let modifiers = egui::Modifiers::NONE;
                vec![egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: n == 150, repeat: false, modifiers }]
            }
            _ => vec![],
        };
        photograph(&dir.join(format!("{name}.png")), camera, WINDOW, 2.0, last, events, |ctx| {
            // (the thread that makes the song ready has the time that it has in a window)
            std::thread::sleep(std::time::Duration::from_millis(25));
            {
                let mut vm = vm.lock();
                for _ in 0..(RATE / FPS) as usize {
                    player.step(&mut vm);
                    let out = vm.render_next();
                    relay.cross(&mut player, &mut vm, out);
                }
                speaker.meet(&mut vm, &mut player);
            }
            ui.update(ctx);
        });
        println!("{name}: the song is at {:.2} s", player.place());
    }
}

fn main() {'''

what, where = sys.argv[1], Path(sys.argv[2])
if what == "glass":
    text = where.read_text()
    assert text.count("\nfn main() {") == 1
    text = text.replace("\nfn main() {", SCENE)
    old = "    let playing = Scene {\n"
    assert text.count(old) == 1
    text = text.replace(old, '''    if let Ok(song) = std::env::var("TEN") {
        return ten(dir, camera.as_mut(), live, &song);
    }
''' + old)
    where.write_text(text)
else:
    from PIL import Image, ImageDraw, ImageFont

    said = [("ten-01", "1 second", "first.song is open. It waits."), ("ten-06", "6 seconds", "Space, and it plays."),
            ("ten-10", "10 seconds", "It goes round until Space stops it.")]
    fonts = sorted(Path("assets/fonts").rglob("*.ttf")) + sorted(Path("assets/fonts").rglob("*.otf"))
    font = ImageFont.truetype(str(next((f for f in fonts if "Medium" in f.name or "Semi" in f.name), fonts[0])), 44)
    wide, high, gap, line = 1840, 1200, 36, 84
    sheet = Image.new("RGB", (wide + 2 * gap, 3 * (high + line) + 2 * gap), (15, 23, 20))
    draw = ImageDraw.Draw(sheet)
    for i, (name, when, words) in enumerate(said):
        top = gap + i * (high + line)
        draw.text((gap + 4, top + 12), when, font=font, fill=(240, 192, 96))
        draw.text((gap + 260, top + 12), words, font=font, fill=(243, 234, 210))
        sheet.paste(Image.open(where / f"{name}.png").convert("RGB").resize((wide, high), Image.LANCZOS), (gap, top + line - 12))
    sheet.save(where / "ten-seconds.png")
