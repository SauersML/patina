// A synth block (src/synth) chosen from the shelf. Its own knobs stand on the
// page "Synth", with their names and ranges, in the place of the panel's
// oscillators, filter and envelopes, which it doesn't have. The first is the
// large one, and the mod wheel turns it: it is the way of the sound. The pages
// with the effects, the drums and the mix are what they always are.
//
// A block is compiled and tried out on a thread of its own, which takes up to a
// second or two; until it is ready the sound before it plays on. So it does when
// the block has a mistake, and the window says which.

use super::*;
use crate::panel::{knob, Dial, HERO_DIAL, LARGE_DIAL, MEDIUM_DIAL, SMALL_DIAL, TXT_LOW};
use crate::stand::Block;
use crate::synth::Knob;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// A block that is ready, and what there is to say about it.
type Read = Result<(Box<Block>, Vec<String>), String>;

/// A block on its way from its text to the keys.
pub(super) struct Coming {
    pub name: String,
    pub text: String,
    ready: Receiver<Read>,
}

impl Coming {
    pub fn read(name: &str, text: &str, rate: f32) -> Self {
        let (tell, ready) = channel();
        let whole = text.to_string();
        std::thread::spawn(move || {
            let front = crate::patch::check(crate::patch::before_the_block(&whole));
            // (if nobody waits any more, it is freed here)
            let _ = tell.send(front.and_then(|_| Block::read(&whole, rate)));
        });
        Self { name: name.to_string(), text: text.to_string(), ready }
    }

    /// What came of it, once it is there.
    pub fn look(&self) -> Option<Read> {
        match self.ready.try_recv() {
            Ok(read) => Some(read),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("reading it broke off".into())),
        }
    }
}

/// What the page knows of the block that plays.
pub(super) struct Face {
    pub knobs: Vec<Knob>,
    /// Where the hand has put them, and where they are: the mod wheel may have
    /// taken the first one further.
    pub hand: Vec<f32>,
    at: Vec<f32>,
    name: String,
    about: String,
    warnings: Vec<String>,
}

impl Face {
    pub fn of(block: &Block, text: &str, warnings: Vec<String>) -> Self {
        let synth = block.synth();
        let start: Vec<f32> = synth.knobs.iter().map(|k| k.value).collect();
        // the lines of comment the file begins with, without those for the shelf
        let about = text.lines().map_while(|l| l.trim().strip_prefix('#')).map(str::trim);
        let about = about.filter(|l| !l.is_empty() && crate::patches::label(l).is_none());
        let about = about.collect::<Vec<_>>().join(" ");
        Self { knobs: synth.knobs.clone(), hand: start.clone(), at: start, name: synth.name.clone(), about, warnings }
    }

    pub fn look(&mut self, block: &Block) {
        for i in 0..self.knobs.len() {
            if let (Some(hand), Some(at)) = (block.knob_set(i), block.knob(i)) {
                (self.hand[i], self.at[i]) = (hand, at);
            }
        }
    }

    /// Does every knob stand where the text has it?
    pub fn is_set(&self) -> bool {
        self.knobs.iter().zip(&self.hand).all(|(k, v)| k.value == *v)
    }

    /// The text has them where they stand from now on.
    pub fn is_now_set(&mut self) {
        self.knobs.iter_mut().zip(&self.hand).for_each(|(k, v)| k.value = *v);
    }

    /// Draw the page into `rect`. Returns the knob a hand has turned, and to what.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect) -> Option<(usize, f32)> {
        let mut turned = None;
        let painter = ui.painter().clone();
        let head = painter.text(rect.min + vec2(4.0, 6.0), Align2::LEFT_TOP, &self.name, FontId::proportional(24.0), TXT);
        let mut top = head.bottom() + 6.0;
        let warnings = self.warnings.iter().map(|w| (w, TOUCH_TXT));
        for (words, color) in std::iter::once((&self.about, TXT_LOW)).chain(warnings) {
            if words.is_empty() {
                continue;
            }
            let font = FontId::proportional(14.0);
            let text = painter.layout(words.clone(), font, color, (rect.width() - 8.0).min(760.0));
            painter.galley(pos2(rect.left() + 4.0, top), text.clone(), color);
            top += text.size().y + 6.0;
        }
        let rest = Rect::from_min_max(pos2(rect.left(), top + 10.0), rect.max);
        for (i, (cell, dial)) in places(rest, self.knobs.len()).into_iter().enumerate() {
            let k = &self.knobs[i];
            let (lo, hi) = k.way();
            // (a pitch or a time that goes a long way is turned by its ratio)
            let wide = lo > 0.0 && hi / lo >= 20.0;
            let mut value = self.at[i];
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(cell).id_salt(("block", i)));
            let answer = knob(&mut ui, &k.name, &mut value, lo, hi, k.value, wide, |v| reading(v, k.power), &dial);
            if answer.changed() {
                (self.hand[i], self.at[i]) = (value, value);
                turned = Some((i, value));
            }
        }
        turned
    }
}

/// Where `n` knobs stand in `rect`, and how large: the first one alone on the
/// left, the others in rows beside it.
fn places(rect: Rect, n: usize) -> Vec<(Rect, Dial)> {
    if n == 0 {
        return Vec::new();
    }
    let by = (rect.height() / HERO_DIAL.cell.y).clamp(0.4, 1.0);
    let hero = HERO_DIAL.scaled(by);
    let mut all = vec![(Rect::from_min_size(rect.min, hero.cell), hero)];
    let left = rect.min + vec2(HERO_DIAL.cell.x * by + 28.0, 0.0);
    let room = Rect::from_min_max(left, rect.max);
    let first = if n <= 9 { LARGE_DIAL } else if n <= 25 { MEDIUM_DIAL } else { SMALL_DIAL };
    // (as large as they fit)
    let mut by = 1.0;
    let (cell, across) = loop {
        let cell = first.cell * by + vec2(8.0, 6.0);
        let across = ((room.width() / cell.x) as usize).max(1);
        let down = (room.height() / cell.y) as usize;
        if across * down >= n - 1 || by < 0.3 {
            break (cell, across);
        }
        by *= 0.95;
    };
    for i in 0..n - 1 {
        let corner = room.min + vec2((i % across) as f32 * cell.x, (i / across) as f32 * cell.y);
        let dial = first.scaled(by);
        all.push((Rect::from_min_size(corner, dial.cell), dial));
    }
    all
}

/// A knob's value for the eye: three digits that count, and the unit.
fn reading(v: f32, power: i8) -> String {
    let (v, unit) = match power {
        1 if v.abs() < 1.0 => (v * 1e3, " ms"),
        1 => (v, " s"),
        -1 if v.abs() >= 1e3 => (v * 1e-3, " kHz"),
        -1 => (v, " Hz"),
        _ => (v, ""),
    };
    let places = match v.abs() {
        a if a >= 99.95 => 0,
        a if a >= 9.995 => 1,
        _ => 2,
    };
    format!("{v:.places$}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: &str = "# A tone.\n# tags: lead plain\n#\n# It gets loud.\nsynth tone\n  loud = 0.25 0..1   # the way\n  cut = 800hz 100..5000\n  \
                        out = saw(pitch)*loud | lowpass(cut)\n  release = 20ms\n";

    struct Table {
        ui: SynthUI,
        vm: Arc<Mutex<VoiceManager>>,
        ctx: egui::Context,
        time: f64,
    }

    impl Table {
        fn new() -> Self {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48_000.0, 10)));
            Self { ui: SynthUI::new(Arc::clone(&vm)), vm, ctx: egui::Context::default(), time: 0.0 }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW_MIN.into())),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            self.ctx.run(input, |ctx| self.ui.update(ctx))
        }

        /// As a click on the shelf, and wait until it plays or is refused.
        fn choose(&mut self, name: &str, text: &str) {
            self.ui.select_patch(name, text);
            for _ in 0..6000 {
                self.frame(vec![]);
                if self.ui.coming.is_none() {
                    self.frame(vec![]);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{name} never came");
        }

        fn find(&mut self, word: &str) -> Option<Pos2> {
            let shapes = self.frame(vec![]).shapes;
            shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == word => Some(s.shape.visual_bounding_rect().center()),
                _ => None,
            })
        }

        /// Take hold below `word`, where its knob is, and pull `up` points.
        fn pull(&mut self, word: &str, up: f32) {
            let from = self.find(word).unwrap_or_else(|| panic!("no `{word}`")) + vec2(0.0, 40.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            for part in 1..=10 {
                self.frame(vec![egui::Event::PointerMoved(from - vec2(0.0, up * part as f32 / 10.0))]);
            }
            self.frame(vec![button(from - vec2(0.0, up), false)]);
            self.frame(vec![]);
        }

        fn hear(&self, seconds: f32) -> f32 {
            let mut vm = self.vm.lock();
            let n = (seconds * vm.sample_rate()) as usize;
            (0..n).map(|_| vm.render_next().0.abs()).fold(0.0, f32::max)
        }
    }

    #[test]
    fn a_block_brings_its_own_knobs() {
        let mut t = Table::new();
        assert!(t.find("Loudness").is_some());
        t.choose("tone", TONE);
        for word in ["tone", "loud", "cut", "0.25", "800 Hz", "A tone. It gets loud."] {
            assert!(t.find(word).is_some(), "no `{word}`");
        }
        assert!(t.find("Loudness").is_none(), "the panel's envelope is not its own");
        assert!(t.ui.patch_untouched() && t.ui.is_chosen("tone", TONE));

        t.vm.lock().note_on(57, 0.8);
        let quiet = t.hear(0.3);
        t.pull("loud", 60.0);
        let at = t.vm.lock().block().unwrap().knob_set(0).unwrap();
        assert!(at > 0.5, "{at}");
        assert!(t.hear(0.3) > 1.5 * quiet);
        assert!(!t.ui.patch_untouched());

        // the wheel moves the knob on the page, and the hand's place stays
        t.vm.lock().set_mod_wheel(1.0);
        t.hear(0.01);
        assert!(t.find("1.00").is_some());
        assert_eq!(t.vm.lock().block().unwrap().knob_set(0), Some(at));

        // an ordinary patch has the panel again
        let (name, text) = crate::patch::FACTORY[1];
        t.choose(name, text);
        assert!(t.vm.lock().block().is_none());
        assert!(t.find("Loudness").is_some());
    }

    /// Space holds a block's note as it holds the panel's, also while another
    /// sound takes the keys.
    #[test]
    fn space_holds_a_block() {
        let mut t = Table::new();
        t.choose("tone", TONE);
        let tap = |t: &mut Table, key| {
            for pressed in [true, false] {
                let modifiers = egui::Modifiers::NONE;
                t.frame(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
        };
        tap(&mut t, egui::Key::Space);
        tap(&mut t, egui::Key::Q);
        t.hear(2.0);
        let held = t.hear(0.3);
        assert!(held > 1e-3, "{held}");
        let (name, text) = crate::patch::FACTORY[1];
        t.choose(name, text);
        t.hear(2.0);
        assert!(t.hear(0.3) > 0.3 * held, "it stops when another sound is chosen");
        tap(&mut t, egui::Key::Space);
        t.hear(4.0);
        assert!(t.hear(0.3) < 0.1 * held, "it goes on without the pedal");
    }

    #[test]
    fn a_step_back_leads_to_the_block_as_it_was() {
        let mut t = Table::new();
        t.choose("tone", TONE);
        t.vm.lock().turn_block(0, 0.5);
        Param::ReverbWet.apply(&mut t.vm.lock(), 0.31);
        t.frame(vec![]);
        let (next, next_text) = crate::patch::FACTORY[2];
        t.choose(next, next_text);
        let kept = t.ui.patches().iter().find(|p| p.0.name == "your tone").map(|p| p.1.to_string());
        let kept = kept.expect("it is on the shelf");
        assert!(kept.contains("loud = 0.5 0..1   # the way\n") && kept.contains("reverb_wet 0.31\n"), "{kept}");
        t.choose("your tone", &kept);
        assert_eq!(t.vm.lock().block().unwrap().knob_set(0), Some(0.5));
        assert_eq!(t.vm.lock().params.reverb_wet, 0.31);
        assert!(t.ui.patch_untouched());
        // left as it is, it leaves nothing more behind
        t.choose(next, next_text);
        assert_eq!(t.ui.kept.len(), 1);
    }

    /// A block that somebody has turned is a file, with its knobs, before a song
    /// takes its place. One that nobody has touched is not.
    #[test]
    fn a_changed_block_is_saved_before_a_song_comes() {
        let dir = std::env::temp_dir().join(format!("patina-puts-a-block-away-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = Table::new();
        t.choose("tone", TONE);
        assert_eq!(t.ui.put_away(&dir), Ok(None));
        t.pull("loud", 60.0);
        let at = t.vm.lock().block().unwrap().knob_set(0).unwrap();
        assert!(at > 0.3, "{at}");
        assert_eq!(t.ui.put_away(&dir), Ok(Some("The sound you changed is saved as user-1.".into())));
        let saved = crate::patch::saved_patches(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved.len(), 1);
        let (name, text) = &saved[0];
        assert!(text.starts_with("# A tone.\n") && text.contains(" 0..1   # the way\n"), "{text}");
        // opened again, on another day, it stands where the hand had left it
        let mut later = Table::new();
        later.choose(name, text);
        let is = later.vm.lock().block().unwrap().knob_set(0).unwrap();
        assert!((is - at).abs() <= 2e-4 * at, "{is} for {at}");
        assert!(later.ui.patch_untouched());
    }

    #[test]
    fn a_mistake_is_said_and_the_sound_before_it_plays_on() {
        let mut t = Table::new();
        t.choose("tone", TONE);
        t.vm.lock().note_on(57, 0.8);
        t.choose("bad", "synth bad\nout = saw(pich)\n");
        let said = t.ui.block_error.clone().unwrap();
        assert!(said.starts_with("bad: line 2: ") && said.contains("pich"), "{said}");
        assert!(t.find(&said).is_some(), "the window says so");
        assert_eq!(t.vm.lock().block().unwrap().synth().name, "tone");
        assert!(t.ui.is_chosen("tone", TONE) && t.hear(0.2) > 0.001);
        t.choose("front", "reverb_wt 0.3\nsynth it\nout = sine(pitch)\n");
        assert!(t.ui.block_error.as_ref().unwrap().contains("reverb_wt"));
        t.choose("tone", TONE);
        assert!(t.ui.block_error.is_none());
    }

    /// Clicks faster than a block can be read: the last one counts.
    #[test]
    fn the_last_of_several_clicks_counts() {
        let mut t = Table::new();
        for name in ["one", "two", "three"] {
            t.ui.select_patch(name, &TONE.replace("synth tone", &format!("synth {name}")));
        }
        t.choose("four", &TONE.replace("synth tone", "synth four"));
        assert_eq!(t.vm.lock().block().unwrap().synth().name, "four");
        let (name, text) = crate::patch::FACTORY[1];
        t.ui.select_patch("five", TONE);
        t.choose(name, text);
        std::thread::sleep(Duration::from_millis(300));
        t.frame(vec![]);
        assert!(t.vm.lock().block().is_none() && t.ui.is_chosen(name, text));
    }

    /// Every block on the shelf: chosen, played, its first knob turned, and back
    /// to an ordinary patch.
    #[test]
    fn every_block_on_the_shelf_plays_in_the_window() {
        let mut t = Table::new();
        for &(name, text) in crate::patch::blocks() {
            assert!(t.ui.patches().iter().any(|p| p.1 == text), "{name} is not on the shelf");
            t.choose(name, text);
            assert!(t.ui.block_error.is_none(), "{:?}", t.ui.block_error);
            t.vm.lock().note_on(45, 0.8);
            assert!(t.hear(0.5) > 1e-4, "{name} is silent");
            let first = t.vm.lock().block().unwrap().synth().knobs.first().cloned();
            if let Some(k) = first {
                t.pull(&k.name, if k.value < k.way().1 { 80.0 } else { -80.0 });
                assert!(!t.ui.patch_untouched(), "{name}: {} did not turn", k.name);
            }
            t.vm.lock().note_off(45);
            let (init, init_text) = crate::patch::FACTORY[1];
            t.choose(init, init_text);
            assert!(t.vm.lock().block().is_none());
        }
    }

    #[test]
    fn sixty_four_knobs_find_room() {
        let page = Rect::from_min_size(pos2(24.0, 70.0), vec2(952.0, 330.0));
        for n in [1, 2, 5, 9, 10, 25, 26, 64] {
            let all = places(page, n);
            assert_eq!(all.len(), n);
            for (i, (a, _)) in all.iter().enumerate() {
                assert!(page.contains_rect(*a), "{n} knobs: number {i} at {a:?}");
                assert!(!all[..i].iter().any(|(b, _)| b.shrink(0.5).intersects(*a)), "{n} knobs: {i} on another");
            }
        }
    }

    #[test]
    fn a_reading_has_three_digits() {
        let all = [(0.02, 1), (3.0, 1), (800.0, -1), (12_500.0, -1), (0.75, 0), (31.4, 0), (-4.0, 0)];
        let read: Vec<String> = all.iter().map(|&(v, power)| reading(v, power)).collect();
        assert_eq!(read, ["20.0 ms", "3.00 s", "800 Hz", "12.5 kHz", "0.75", "31.4", "-4.00"]);
    }
}
