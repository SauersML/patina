//! Lab only: what a frame of the surface costs on a song, without a graphics card.
//! For each thing somebody does: the middle and the longest time for one frame (laying
//! it out, and turning it into triangles), and how many corners those have.

use eframe::egui::{self, pos2, vec2, Event, Modifiers, MouseWheelUnit, PointerButton::Primary, Pos2, Rect};
use patina::surface::Page;
use patina::tune::booth::{self, Speaker};
use patina::ui::{SynthUI, WINDOW};
use patina::voice_manager::VoiceManager;
use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: f32 = 48_000.0;

struct Watch {
    ctx: egui::Context,
    ui: SynthUI,
    n: usize,
    plays: Option<(VoiceManager, patina::song::Player, patina::watch::Relay, Speaker)>,
    grabs: bool,
}

impl Watch {
    /// One frame: its milliseconds, and its corners.
    fn frame(&mut self, events: Vec<Event>) -> (f64, usize) {
        if let Some((vm, player, relay, speaker)) = &mut self.plays {
            for _ in 0..1600 {
                player.step(vm);
                let out = vm.render_next();
                relay.cross(player, vm, out);
            }
            speaker.meet(vm, player);
        }
        self.n += 1;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW.into())),
            time: Some(self.n as f64 / 30.0),
            focused: true,
            events,
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(2.0);
        let at = Instant::now();
        let ui = &mut self.ui;
        let mut grabs = false;
        let frame = self.ctx.run(input, |ctx| {
            ui.update(ctx);
            grabs = ctx.output(|o| o.cursor_icon) == egui::CursorIcon::Grab;
        });
        self.grabs = grabs;
        let shapes = self.ctx.tessellate(frame.shapes, frame.pixels_per_point);
        let ms = at.elapsed().as_secs_f64() * 1e3;
        let corners = shapes.iter().map(|s| match &s.primitive {
            egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
            _ => 0,
        });
        (ms, corners.sum())
    }

    /// Space, and frames until the song has gone where that sends it.
    fn space(&mut self) {
        let place = |w: &Watch| w.plays.as_ref().map_or(0.0, |plays| plays.1.place());
        let mut was = place(self);
        self.frame(vec![Event::Key { key: egui::Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        let began = Instant::now();
        // (until it jumps: a frame is a thirtieth of a second)
        while (place(self) - was - 1.0 / 30.0).abs() < 1e-3 && began.elapsed().as_secs() < 60 {
            was = place(self);
            self.frame(vec![]);
        }
        (0..10).for_each(|_| drop(self.frame(vec![])));
    }

    fn clock(&mut self, what: &str, frames: usize, mut events: impl FnMut(usize) -> Vec<Event>) {
        let mut all: Vec<(f64, usize)> = (0..frames).map(|n| self.frame(events(n))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (middle, longest) = (all[frames / 2], all[frames - 1]);
        println!("clock:   {what:<34} middle {:>7.2} ms   longest {:>7.2} ms   {:>8} corners", middle.0, longest.0, middle.1);
    }
}

fn main() {
    for name in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&name).expect("the song");
        let dir = std::env::temp_dir().join("patina-surface-clock");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(Path::new(&name).file_name().unwrap());
        std::fs::write(&file, &text).unwrap();
        let (booth, speaker) = booth::open(RATE, Default::default());
        let at = Instant::now();
        let mut engine = VoiceManager::new(RATE, 10);
        let mut read = patina::song::load_song_with_patch(&file.to_string_lossy(), None).expect("a song");
        patina::watch::at_rest(&mut read);
        let mut relay = patina::watch::follow(&file.to_string_lossy(), None, None, &read, &[], RATE, 10);
        let player = patina::song::Player::new(&mut engine, read);
        let at_page = Instant::now();
        let page = Page::open(&file.to_string_lossy(), booth, relay.line()).expect("a song that loads");
        println!("clock: the page alone in {:.1} ms", at_page.elapsed().as_secs_f64() * 1e3);
        println!("clock: {name}, {} lines: opened in {:.1} ms", text.lines().count(), at.elapsed().as_secs_f64() * 1e3);
        let mut ui = SynthUI::new(Arc::new(Mutex::new(VoiceManager::new(RATE, 10))));
        ui.set_surface(page);
        let mut w = Watch { ctx: egui::Context::default(), ui, n: 0, plays: Some((engine, player, relay, speaker)), grabs: false };
        for _ in 0..20 {
            w.frame(vec![]);
        }
        w.clock("from afar, nothing moves", 60, |_| vec![]);
        w.clock("from afar, the pointer moves", 60, |n| vec![Event::PointerMoved(pos2(300.0 + 10.0 * n as f32, 400.0))]);

        w.space();
        w.clock("from afar, it plays", 60, |_| vec![]);
        w.space();
        w.plays = None;

        // a note to hold, from afar
        let mut held = None;
        'found: for x in (0..40).map(|i| 690.0 + 7.0 * i as f32) {
            for y in (0..260).map(|i| 95.0 + 3.0 * i as f32) {
                w.frame(vec![Event::PointerMoved(pos2(x, y))]);
                if w.grabs {
                    held = Some(pos2(x, y));
                    break 'found;
                }
            }
        }
        let Some(at) = held else {
            println!("clock:   no note to hold");
            continue;
        };
        let press = |pressed| Event::PointerButton { pos: at, button: Primary, pressed, modifiers: Modifiers::NONE };
        let pull = |n: usize| {
            if n == 0 {
                return vec![press(true)];
            }
            vec![Event::PointerMoved(at + vec2(0.0, if n % 12 < 6 { -20.0 } else { 20.0 } + (n % 5) as f32))]
        };
        w.clock("from afar, a note is pulled", 60, pull);
        w.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        w.frame(vec![press(false), Event::PointerMoved(at)]);

        let notch = || Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, 1.0), modifiers: Modifiers::NONE };
        w.clock("on the way closer", 40, |n| if n < 16 { vec![notch()] } else { vec![] });
        for _ in 0..30 {
            w.frame(vec![]);
        }
        w.clock("close up, nothing moves", 60, |_| vec![]);
        w.clock("close up, a note is pulled", 60, pull);
        // up, and let go
        w.frame(vec![Event::PointerMoved(at - vec2(0.0, 30.0))]);
        w.clock("it is let go and written", 1, |_| {
            vec![Event::PointerButton { pos: at - vec2(0.0, 30.0), button: Primary, pressed: false, modifiers: Modifiers::NONE }]
        });
        let (began, mut longest) = (Instant::now(), 0.0f64);
        let there = |text: &str| std::fs::read_to_string(&file).unwrap() != text;
        while !there(&text) && began.elapsed().as_secs() < 5 {
            longest = longest.max(w.frame(vec![]).0);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (ms, written) = (began.elapsed().as_millis(), if there(&text) { "written" } else { "NOTHING was written" });
        println!("clock:   {written} after {ms} ms, longest frame meanwhile {longest:.2} ms");
        w.clock("close up, what is new glows", 60, |_| vec![]);

        // (back to where the pointer is)
        let modifiers = Modifiers::COMMAND;
        w.frame(vec![Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers }]);
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(10));
            w.frame(vec![Event::PointerMoved(at)]);
        }
        println!("clock:   {}", if w.grabs { "(the note is under the pointer again)" } else { "NO NOTE under the pointer" });

        // Somebody else saves the file six times a second, in the time of a real window
        for (what, holds) in [("others write, nothing in the hand", false), ("others write, a note in the hand", true)] {
            let theirs = std::fs::read_to_string(&file).unwrap();
            w.clock(what, 90, |n| {
                std::thread::sleep(Duration::from_millis(25));
                if n % 5 == 0 {
                    std::fs::write(&file, format!("{theirs}\ntrack more{holds}\nC4:{} D4:1\n", 1 + n / 5)).unwrap();
                }
                if holds { pull(n) } else { vec![] }
            });
            w.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
            w.frame(vec![press(false), Event::PointerMoved(at)]);
        }
    }
}
