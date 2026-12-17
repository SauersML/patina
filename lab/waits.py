"""waits.py EXAMPLE: lab only. Gives a copy of looking_glass.rs one more scene: with WAITS=a MIDI file it draws only that, as the
window has it when somebody has just opened it, and again after Space."""
import sys
from pathlib import Path

SCENE = '''
/// Lab only: a MIDI file that was opened by a double-click, before Space and two seconds after it.
fn waits(dir: &Path, camera: &mut dyn Camera, gpu: bool, file: &str) {
    for (name, size, last) in [("waits", WINDOW, 60), ("waits-small", WINDOW_MIN, 60), ("plays", WINDOW, 150)] {
        let (booth, speaker) = booth::open(RATE, Default::default());
        let mut speaker = speaker;
        let mut engine = VoiceManager::new(RATE, 20);
        let mut read = patina::song::load_song_with_patch(file, None).expect("a file that loads");
        let ours = read.copy_to_play();
        patina::watch::at_rest(&mut read);
        let mut relay = patina::watch::follow(file, None, None, &read, &[], RATE, 20);
        let mut player = patina::song::Player::new(&mut engine, read);
        let vm = Arc::new(Mutex::new(engine));
        let mut ui = SynthUI::over_a_song(vm.clone());
        ui.set_gpu_available(gpu);
        ui.set_space(patina::ui::space::Space::new(relay.line(), booth, ours, true));
        let events = |n: usize| match n {
            90 | 92 => {
                let modifiers = egui::Modifiers::NONE;
                vec![egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: n == 90, repeat: false, modifiers }]
            }
            _ => vec![],
        };
        photograph(&dir.join(format!("{name}.png")), camera, size, 1.0, last, events, |ctx| {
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
        println!("{name}: the file is at {:.2} s", player.place());
    }
}

fn main() {'''

where = Path(sys.argv[1])
text = where.read_text()
assert text.count("\nfn main() {") == 1
text = text.replace("\nfn main() {", SCENE)
old = "    let playing = Scene {\n"
assert text.count(old) == 1
where.write_text(text.replace(old, '''    if let Ok(file) = std::env::var("WAITS") {
        return waits(dir, camera.as_mut(), live, &file);
    }
''' + old))
