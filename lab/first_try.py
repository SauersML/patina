"""first_try.py: lab only, run in a checkout on GitHub's Mac. The app as a second try beside the released Patina: opened
without a word it shows its song as a surface, says in one line where that lies, and keeps no settings.

(A start script in the bundle would do the same, but the signature of a script is an extended attribute, which a zip
loses, and macOS may ask for Rosetta to run one.)"""
from pathlib import Path

path = Path("src/main.rs")
text = path.read_text()
for old, new in [
    (
        "    let mut args: Vec<String> = std::env::args().collect();\n\n",
        '''    let mut args: Vec<String> = std::env::args().collect();
    args.retain(|a| !a.starts_with("-psn_"));
    if args.len() == 1 {
        args.extend([first_try()?, "--surface".to_string()]);
    }

''',
    ),
    (
        "fn main() -> Result<(), Box<dyn std::error::Error>> {\n",
        '''/// The song beside the app. Where nothing can be written there, or macOS runs the app
/// from a hidden copy: the app's own, put into its folder once and never over one that
/// is there.
fn first_try() -> Result<String, Box<dyn std::error::Error>> {
    const SONG: &str = "The Long Way Home.song";
    let app = std::env::current_exe()?;
    let contents = app.ancestors().nth(2).ok_or("this is not an app")?;
    let beside = contents.parent().ok_or("this is not an app")?.with_file_name(SONG);
    if std::fs::OpenOptions::new().write(true).open(&beside).is_ok() {
        return Ok(beside.to_string_lossy().into_owned());
    }
    let folder = std::path::Path::new(&std::env::var("HOME")?).join("Library/Application Support/Patina second try");
    std::fs::create_dir_all(&folder)?;
    let song = folder.join(SONG);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&song) {
        Ok(mut new) => std::io::Write::write_all(&mut new, &std::fs::read(contents.join("Resources").join(SONG))?)?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    Ok(song.to_string_lossy().into_owned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
''',
    ),
    ("    ui.remember_in(patina::settings::file());\n", ""),
    ('    eframe::run_native(\n        "Patina",\n', '    eframe::run_native(\n        "Patina, second try",\n'),
]:
    assert text.count(old) == 1, old
    text = text.replace(old, new)
path.write_text(text)

# Until the first Space the line at the lower edge says how to play, and from then on where the song lies
path = Path("src/surface.rs")
text = path.read_text()
for old, new in [
    (
        '''            painter.text(at, Align2::CENTER_CENTER, "Space to play", FontId::proportional(16.0), TXT_LOW);
        }
''',
        '''            painter.text(at, Align2::CENTER_CENTER, "Space to play", FontId::proportional(16.0), TXT_LOW);
        } else {
            let home = std::env::var("HOME").unwrap_or_default();
            let file = self.path.to_string_lossy().replacen(&home, "~", 1);
            let text = painter.layout_no_wrap(format!("The song is the file {file}"), FontId::proportional(14.0), TXT_LOW);
            let at = pos2(view.field.center().x, view.field.bottom() - 0.5 * UNDER);
            let place = Rect::from_center_size(at, text.size());
            painter.rect_filled(place.expand2(vec2(10.0, 4.0)), CornerRadius::same(8), Color32::from_black_alpha(150));
            painter.galley(place.min, text, TXT_LOW);
        }
''',
    ),
]:
    assert text.count(old) == 1, old
    text = text.replace(old, new)
path.write_text(text)
print("main.rs and surface.rs are the second try's")
