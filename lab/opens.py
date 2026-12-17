"""opens.py EXAMPLE: lab only. Gives a copy of looking_glass.rs one more scene: with OPENS=a song it draws "Opening ..." over the
panel and over that song's picture."""
import sys
from pathlib import Path

SCENE = '''
/// Lab only: a long song is being read, over an empty panel and over the picture of another song.
fn opens(dir: &Path, camera: &mut dyn Camera, gpu: bool, file: &str) {
    for (name, size) in [("opens-panel", WINDOW), ("opens-song", WINDOW), ("opens-song-small", WINDOW_MIN)] {
        let vm = Arc::new(Mutex::new(VoiceManager::new(RATE, 20)));
        let mut ui = if name == "opens-panel" { SynthUI::new(vm) } else { SynthUI::over_a_song(vm) };
        ui.set_gpu_available(gpu);
        let (booth, _speaker) = booth::open(RATE, Default::default());
        let text = std::fs::read_to_string(file).expect("a song");
        let mut read = patina::song::read_song(file, &text).expect("a song that plays");
        let mut song = read.copy_to_play();
        patina::watch::at_rest(&mut song);
        let relay = patina::watch::follow(file, Some(patina::watch::look(file)), None, &song, &[], RATE, 20);
        if name != "opens-panel" {
            relay.line().has_read(text, read);
            ui.set_surface(patina::surface::Page::open(file, booth, relay.line()).expect("a picture"));
        }
        ui.set_opening(Some("/somewhere/the-long-way-home.song"));
        photograph(&dir.join(format!("{name}.png")), camera, size, 1.0, 40, |_: usize| vec![], |ctx| ui.update(ctx));
    }
}

fn main() {'''

where = Path(sys.argv[1])
text = where.read_text()
assert text.count("\nfn main() {") == 1
text = text.replace("\nfn main() {", SCENE)
old = "    let playing = Scene {\n"
assert text.count(old) == 1
where.write_text(text.replace(old, '''    if let Ok(file) = std::env::var("OPENS") {
        return opens(dir, camera.as_mut(), live, &file);
    }
''' + old))
