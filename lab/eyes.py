"""eyes.py: lab only, run in a checkout of Patina on GitHub's Mac. With PATINA_EYES=FILE the surface writes down what is where:
a line for every picture it draws (when, and on which beat the song is), and one with every note's place when that has
changed. It changes nothing that one sees or hears. The hand of the film aims with it, and it says when sound and picture
belong together. Without the variable it does nothing."""
from pathlib import Path

path = Path("src/surface.rs")
text = path.read_text()
CALL = "        self.point(ui, view, pointer);\n"
assert text.count(CALL) == 1, "the surface draws differently now"
text = text.replace(CALL, CALL + "        self.eyes(ui, view, now);\n")
HERE = "    /// What is new gets older while it is in view"
assert text.count(HERE) == 1, "the surface has changed"
text = text.replace(HERE, '''    /// Lab only: what is where, for the film's hand.
    fn eyes(&self, ui: &egui::Ui, view: &View, now: Option<f64>) {
        use std::fmt::Write as _;
        use std::io::Write as _;
        #[cfg(target_os = "macos")]
        fn clock() -> f64 {
            extern "C" {
                fn clock_gettime_nsec_np(clock: u32) -> u64;
            }
            // SAFETY: it reads a clock (8: the one that Python and the camera have too)
            unsafe { clock_gettime_nsec_np(8) as f64 * 1e-9 }
        }
        #[cfg(not(target_os = "macos"))]
        fn clock() -> f64 {
            extern "C" {
                fn clock_gettime(clock: i32, to: *mut [i64; 2]) -> i32;
            }
            let mut at = [0_i64; 2];
            // SAFETY: Linux on 64 bits: it writes seconds and billionths there (1: the clock that Python has too)
            unsafe { clock_gettime(1, &mut at) };
            at[0] as f64 + at[1] as f64 * 1e-9
        }
        static EYES: std::sync::OnceLock<Option<std::sync::Mutex<(std::fs::File, String)>>> = std::sync::OnceLock::new();
        let eyes = EYES.get_or_init(|| {
            let path = std::env::var("PATINA_EYES").ok()?;
            Some(std::sync::Mutex::new((std::fs::File::create(path).ok()?, String::new())))
        });
        let Some(eyes) = eyes else { return };
        let mut eyes = eyes.lock().unwrap();
        let (file, before) = &mut *eyes;
        let at = clock();
        let f = view.field;
        let mut all = format!(
            "\\"zoom\\": {}, \\"field\\": [{}, {}, {}, {}], \\"from\\": {}, \\"beat\\": {}, \\"lane\\": {}, \\"note\\": {}, \\"end\\": {}, \\"held\\": {}, \\"enter\\": {}, \\"bands\\": [",
            ui.ctx().zoom_factor(), f.left(), f.top(), f.right(), f.bottom(), view.from, view.zoom, view.lane, view.note,
            self.score.end, self.drag.is_some(), self.others.again().is_some()
        );
        for (lane, _) in self.score.bands.iter().enumerate() {
            let band = self.band(lane);
            let comma = if lane > 0 { ", " } else { "" };
            let _ = write!(
                all, "{comma}{{\\"name\\": {:?}, \\"drums\\": {}, \\"y\\": {}, \\"semi\\": {}, \\"middle\\": {}, \\"notes\\": [",
                band.name, band.drums, view.lane_y(lane), view.semi_of(band), band.middle
            );
            for (i, b) in band.bodies.iter().enumerate() {
                let (r, key) = (view.around(band, lane, b), b.key.unwrap_or(-1.0));
                let comma = if i > 0 { ", " } else { "" };
                let _ = write!(
                    all, "{comma}[{:.3}, {:.3}, {key}, {:.1}, {:.1}, {:.1}, {:.1}]",
                    b.beat, b.end, r.left(), r.top(), r.right(), r.bottom()
                );
            }
            all.push_str("]}");
        }
        all.push(']');
        if all != *before {
            let _ = writeln!(file, "{{\\"at\\": {at:.4}, {all}}}");
            *before = all;
        }
        let _ = match now {
            Some(now) => writeln!(file, "{{\\"at\\": {at:.4}, \\"now\\": {now:.4}}}"),
            None => writeln!(file, "{{\\"at\\": {at:.4}, \\"now\\": null}}"),
        };
    }

''' + HERE)
path.write_text(text)
print("the surface has eyes")
