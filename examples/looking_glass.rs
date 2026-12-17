//! The looking glass: photographs Patina's panels without opening a window,
//! so a change to how they look comes with a picture.
//!
//!     cargo run --release --features editor --example looking_glass -- <out dir>
//!
//! The app is drawn as the window draws it, by egui's wgpu renderer into an
//! offscreen texture (Mesa's lavapipe will do; without any adapter the app is
//! drawn on its CPU fallback path). The plugin editor is drawn by
//! `patina::raster`, the software rasteriser the Audio Unit uses. Each picture
//! also prints what its last frame cost and when the panel asked to be drawn
//! again, which is what an open window costs while nothing moves.

use eframe::egui::{self, pos2, vec2, FullOutput, Rect};
use eframe::egui_wgpu::{RenderState, ScreenDescriptor, WgpuConfiguration};
use eframe::wgpu;
use parking_lot::Mutex;
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use patina::editor::{EditorState, ParamHost, EDITOR_HEIGHT, EDITOR_WIDTH};
use patina::raster::Raster;
use patina::surface;
use patina::tune::{booth, cli::write_wav, roll};
use patina::ui::{SynthUI, WINDOW, WINDOW_MIN};
use patina::voice_manager::VoiceManager;

const RATE: f32 = 48_000.0;
const FPS: f32 = 30.0;

/// Draws one egui frame into RGBA8 pixels.
trait Camera {
    fn develop(&mut self, ctx: &egui::Context, frame: FullOutput, px: [u32; 2]) -> Vec<u8>;
}

impl Camera for Raster {
    fn develop(&mut self, ctx: &egui::Context, frame: FullOutput, px: [u32; 2]) -> Vec<u8> {
        self.update_textures(&frame.textures_delta);
        let prims = ctx.tessellate(frame.shapes, frame.pixels_per_point);
        self.resize(px[0] as usize, px[1] as usize);
        self.clear([0x0a, 0x11, 0x14]);
        self.paint(&prims, frame.pixels_per_point);
        self.fb.clone()
    }
}

struct Gpu(RenderState);

impl Gpu {
    fn new() -> Option<Self> {
        let config = WgpuConfiguration::default();
        let instance = pollster::block_on(config.wgpu_setup.new_instance());
        let create = RenderState::create(&config, &instance, None, None, 1, true);
        let rs = pollster::block_on(create).ok()?;
        println!("adapter: {}", rs.adapter.get_info().name);
        patina::aurora_gpu::init(&rs);
        Some(Self(rs))
    }
}

impl Camera for Gpu {
    fn develop(&mut self, ctx: &egui::Context, frame: FullOutput, px: [u32; 2]) -> Vec<u8> {
        let (device, queue) = (&self.0.device, &self.0.queue);
        let mut renderer = self.0.renderer.write();
        for (id, delta) in &frame.textures_delta.set {
            renderer.update_texture(device, queue, *id, delta);
        }
        let prims = ctx.tessellate(frame.shapes, frame.pixels_per_point);
        let screen = ScreenDescriptor {
            size_in_pixels: px,
            pixels_per_point: frame.pixels_per_point,
        };
        let size = wgpu::Extent3d {
            width: px[0],
            height: px[1],
            depth_or_array_layers: 1,
        };
        let film = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.0.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (px[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * px[1]) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands = renderer.update_buffers(device, queue, &mut encoder, &prims, &screen);
        {
            let view = film.create_view(&Default::default());
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            renderer.render(&mut pass.forget_lifetime(), &prims, &screen);
        }
        encoder.copy_texture_to_buffer(
            film.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            size,
        );
        commands.push(encoder.finish());
        queue.submit(commands);
        for id in &frame.textures_delta.free {
            renderer.free_texture(id);
        }
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |mapped| mapped.expect("readback"));
        device.poll(wgpu::Maintain::Wait);
        let rows = buffer.slice(..).get_mapped_range();
        rows.chunks_exact(stride as usize)
            .flat_map(|row| &row[..px[0] as usize * 4])
            .copied()
            .collect()
    }
}

/// Runs `frames` frames of `panel` at 30 Hz and keeps the last as
/// `<dir>/<name>.png`. `events(n)` is what the player does before frame n.
fn photograph(
    out: &Path,
    camera: &mut dyn Camera,
    size: [f32; 2],
    scale: f32,
    frames: usize,
    mut events: impl FnMut(usize) -> Vec<egui::Event>,
    mut panel: impl FnMut(&egui::Context),
) {
    let ctx = egui::Context::default();
    let px = size.map(|side| (side * scale).round() as u32);
    for n in 0..frames {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]))),
            time: Some((n as f32 / FPS) as f64),
            focused: true,
            events: events(n),
            ..Default::default()
        };
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(scale);

        let laid_out = Instant::now();
        let frame = ctx.run(input, &mut panel);
        let laid_out = laid_out.elapsed();
        let again = frame.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        let drawn = Instant::now();
        let rgba = camera.develop(&ctx, frame, px);
        let drawn = drawn.elapsed();
        if n + 1 == frames {
            write_png(out, px, &rgba);
            println!(
                "{:<28} {:>4}x{:<4} layout {:>6.2} ms, draw {:>7.2} ms, next frame in {again:?}",
                out.file_name().unwrap().to_string_lossy(),
                px[0],
                px[1],
                laid_out.as_secs_f64() * 1e3,
                drawn.as_secs_f64() * 1e3,
            );
        }
    }
}

fn write_png(path: &Path, px: [u32; 2], rgba: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create picture"));
    let mut png = png::Encoder::new(file, px[0], px[1]);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut png = png.write_header().expect("write picture");
    png.write_image_data(rgba).expect("write picture");
}

/// A picture of the app's window.
struct Scene {
    name: &'static str,
    /// Which of `Panel::pages` is open.
    page: usize,
    size: [f32; 2],
    scale: f32,
    /// A chord over a kick with the filter down and the bus compressor in,
    /// so every meter has something to say.
    playing: bool,
    sky: bool,
    /// The text of the sound that is chosen, if not the one the window comes on in.
    patch: &'static str,
    /// Opened with this song. It plays, or waits if `--keys` offers its tracks.
    song: &'static str,
    /// Opened with `--keys`, on a computer without MIDI.
    keys: &'static str,
    click: Option<egui::Pos2>,
    /// Space, and then a chord that is struck and let go.
    held: bool,
}

const OPENING: Scene = Scene {
    name: "app-quiet",
    page: 0,
    size: WINDOW,
    scale: 1.0,
    playing: false,
    sky: false,
    patch: "",
    song: "",
    keys: "",
    click: None,
    held: false,
};

fn app(dir: &Path, camera: &mut dyn Camera, gpu: bool, scene: &Scene) {
    let playing = scene.playing;
    let mut engine = VoiceManager::new(RATE, 10);
    let mut player = None;
    if !scene.song.is_empty() {
        let mut song = patina::song::parse_song_text(scene.song).expect("a song");
        if scene.keys.is_empty() {
            let song = patina::song::Player::new(&mut engine, song);
            song.cue().store(true, std::sync::atomic::Ordering::Relaxed);
            player = Some(song);
        } else {
            let sounds = patina::keys::twins(&mut song, scene.keys).expect("its tracks");
            patina::song::Player::new(&mut engine, song);
            patina::keys::open(sounds, &mut engine);
        }
    }
    let vm = Arc::new(Mutex::new(engine));
    let mut ui = if scene.song.is_empty() { SynthUI::new(vm.clone()) } else { SynthUI::over_a_song(vm.clone()) };
    ui.set_gpu_available(gpu);
    ui.show_sky(scene.sky);
    ui.set_midi_missing(!scene.keys.is_empty());
    ui.show_page(scene.page);
    if !scene.patch.is_empty() {
        patina::patch::load(&mut vm.lock(), scene.patch).expect("a patch the engine knows");
    }
    if playing {
        let mut vm = vm.lock();
        let knobs = "cutoff 1800\nresonance 0.35\nfilter_env 2\nunison 3\nreverb_wet 0.3\n\
                     comp_in 1\ncomp_threshold -30";
        patina::patch::apply(&mut vm, knobs).expect("a patch the engine knows");
        for note in [48, 55, 60, 64, 71] {
            vm.note_on(note, 0.8);
        }
    }
    let frames = if playing || player.is_some() { 46 } else { 90 };
    let chord = [egui::Key::Space, egui::Key::Q, egui::Key::E, egui::Key::T];
    let tap = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    let click = |frame| match (scene.click, frame) {
        (None, 40..=47) if scene.held => vec![tap(chord[(frame - 40) / 2], frame % 2 == 0)],
        (Some(pos), 40) => vec![egui::Event::PointerMoved(pos)],
        (Some(pos), 42 | 44) => vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: frame == 42,
            modifiers: egui::Modifiers::NONE,
        }],
        _ => Vec::new(),
    };
    photograph(
        &dir.join(format!("{}.png", scene.name)),
        camera,
        scene.size,
        scene.scale,
        frames,
        click,
        |ctx| {
            {
                let mut vm = vm.lock();
                let beat = (ctx.input(|i| i.time) * 2.0).fract() < 1.0 / FPS as f64;
                if playing && beat {
                    let kick = patina::drums::note_from_name("BD").unwrap();
                    vm.note_on_channel(kick, 0.9, patina::drums::DRUM_CHANNEL);
                }
                for _ in 0..(RATE / FPS) as usize {
                    if let Some(player) = &mut player {
                        player.step(&mut vm);
                    }
                    vm.render_next();
                }
            }
            ui.update(ctx);
        },
    );
}

/// Ten notes for the tuner, none quite in tune: a buzz through a throat.
/// (There is no recording of a person in this repo.)
fn sung_take(rate: f32) -> Vec<f32> {
    // MIDI note, seconds, the rest after it, how loud
    let notes: [(f32, f32, f32, f32); 10] = [
        (57.3, 0.50, 0.00, 0.8),
        (59.7, 0.35, 0.00, 0.6),
        (60.2, 0.90, 0.30, 1.0),
        (63.6, 0.45, 0.00, 0.9),
        (61.8, 0.40, 0.00, 0.5),
        (60.3, 1.10, 0.40, 0.7),
        (56.8, 0.40, 0.00, 0.6),
        (59.9, 0.60, 0.00, 1.0),
        (64.4, 0.50, 0.00, 0.9),
        (61.7, 1.30, 0.30, 0.6),
    ];
    let pole = |hz: f32, wide: f32| {
        let r = (-PI * wide / rate).exp();
        (2.0 * r * (TAU * hz / rate).cos(), -r * r)
    };
    let throat = [pole(650.0, 80.0), pole(1100.0, 90.0), pole(2600.0, 120.0)];
    let (mut out, mut rings, mut phase) = (Vec::new(), [[0.0f32; 2]; 3], 0.0f32);
    for (note, secs, rest, loud) in notes {
        for i in 0..(secs * rate) as usize {
            let t = i as f32 / rate;
            // a scoop into the note, then a vibrato that comes in late
            let vibrato = 0.7 * (t - 0.2).clamp(0.0, 0.5) * (TAU * 5.4 * t).sin();
            let bend = vibrato - 0.9 * (-20.0 * t).exp();
            phase += 440.0 * ((note + bend - 69.0) / 12.0).exp2() / rate;
            let mut x = 0.0;
            if phase >= 1.0 {
                phase -= 1.0;
                x = 0.002 * loud * (0.3 + 0.7 * (PI * t / secs).sin());
            }
            for (&(a, b), ring) in throat.iter().zip(&mut rings) {
                x += a * ring[0] + b * ring[1];
                *ring = [x, ring[0]];
            }
            out.push(x);
        }
        out.resize(out.len() + (rest * rate) as usize, 0.0);
    }
    out
}

/// The window with the tuner open and the pointer on a note; `saved`: the hand
/// has moved it up and pressed Cmd-S.
fn tuner(out: &Path, camera: &mut dyn Camera, gpu: bool, size: [f32; 2], scale: f32, saved: bool) {
    let dir = std::env::temp_dir().join("patina-looking-glass");
    std::fs::create_dir_all(&dir).expect("create the take's folder");
    let (take, song) = (dir.join("take.wav"), dir.join("sung.song"));
    let sung = sung_take(RATE);
    write_wav(&take.to_string_lossy(), &sung, &sung, RATE as u32).expect("write the take");
    let text = format!(
        "bpm 100\ntrack lead vocal={} at=4 scale=A:minor\ntune lead @2.2s pitch=D4\n",
        take.display()
    );
    std::fs::write(&song, &text).expect("write the song");
    let song = song.to_string_lossy();
    let read = patina::song::load_song(&song).expect("a song that loads");
    let booth = booth::open(RATE, Default::default()).0;
    let page = roll::Page::open(&song, read, booth, None).expect("a song on disk");

    let mut ui = SynthUI::new(Arc::new(Mutex::new(VoiceManager::new(RATE, 10))));
    ui.set_gpu_available(gpu);
    ui.set_tuner(page.expect("a vocal"), true);
    // Down through the third note's time until the pointer is on it
    let (y, found, since) = (Cell::new(60.0), Cell::new(false), Cell::new(None));
    let hand = |n: usize| {
        use egui::{Event, Key, Modifiers, PointerButton::Primary};
        if saved && found.get() && since.get().is_none() {
            since.set(Some(n));
        }
        let at = |up: usize| pos2(0.24 * size[0], y.get() - up as f32);
        let button = |pos, pressed| Event::PointerButton { pos, button: Primary, pressed, modifiers: Modifiers::NONE };
        let modifiers = Modifiers::COMMAND;
        let key = |pressed| Event::Key { key: Key::S, physical_key: None, pressed, repeat: false, modifiers };
        match since.get().map(|since| n - since) {
            None => {
                if !found.get() {
                    y.set(y.get() + 7.0);
                }
                vec![Event::PointerMoved(at(0))]
            }
            Some(0) => vec![button(at(0), true)],
            Some(k @ 1..=10) => vec![Event::PointerMoved(at(6 * k))],
            Some(11) => vec![button(at(60), false)],
            Some(30) => vec![key(true)],
            Some(31) => vec![key(false)],
            Some(_) => vec![],
        }
    };
    let frames = if saved { 180 } else { 100 };
    photograph(out, camera, size, scale, frames, hand, |ctx| {
        ui.update(ctx);
        found.set(ctx.output(|o| o.cursor_icon) == egui::CursorIcon::ResizeVertical);
    });
    let written = std::fs::read_to_string(&*song).expect("the song is there");
    assert_eq!(written != text, saved, "{written}");
}

/// Where somebody goes on the surface: so many notches of the wheel closer, on this lane
/// and this beat; and what they do there.
#[derive(Clone, Copy)]
struct Visit {
    closer: usize,
    lane: usize,
    beat: f32,
    hand: Does,
    /// The README's picture: nobody else is in the song, and singing isn't promised.
    front: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Does {
    /// Has just opened it: the song stands still.
    Looks,
    /// Presses Space at its beginning.
    Listens,
    /// Pulls a note up and holds it.
    Pulls,
    /// Pulls it and lets it go.
    LetsGo,
}

/// The Long Way Home as a surface. Somebody else has just written three notes in the
/// lead.
fn song(out: &Path, camera: &mut dyn Camera, gpu: bool, size: [f32; 2], scale: f32, visit: Visit) {
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton::Primary};
    let dir = std::env::temp_dir().join("patina-looking-glass");
    std::fs::create_dir_all(&dir).expect("create the song's folder");
    let file = dir.join("the-long-way-home.song");
    let text = std::fs::read_to_string("songs/the-long-way-home.song").expect("the song, from the repo's folder");
    let theirs = "D5:1@0.9 R:0.5 C5:1@0.85 R:1 A4:2.5@0.9";
    assert!(text.contains(theirs), "the song has changed");
    let before = if visit.front { text.clone() } else { text.replace(theirs, "C5:1@0.9 R:0.5 B4:1@0.85 R:1 G4:2.5@0.9") };
    std::fs::write(&file, before).expect("write the song");
    let (booth, mut speaker) = booth::open(RATE, Default::default());

    let mut engine = VoiceManager::new(RATE, 10);
    let mut read = patina::song::load_song_with_patch(&file.to_string_lossy(), None).expect("a song that loads");
    patina::watch::at_rest(&mut read);
    let mut relay = patina::watch::follow(&file.to_string_lossy(), None, None, &read, &[], RATE, 10);
    let mut player = patina::song::Player::new(&mut engine, read);
    let mut page = surface::Page::open(&file.to_string_lossy(), booth, relay.line()).expect("a song that loads");
    if visit.front {
        page = page.deaf();
    }
    let vm = Arc::new(Mutex::new(engine));
    let mut ui = SynthUI::new(vm.clone());
    ui.set_gpu_available(gpu);
    ui.set_surface(page);

    // From afar the song is 192 beats wide between its margins, and the lead is the
    // upper one of six bands, the drums the lowest. Then down to where a note must be,
    // until the pointer says so
    let Visit { closer, lane, beat, hand, front } = visit;
    let wide = ((size[1] - 128.0) / 6.0).min(112.0);
    let x = 92.0 + beat * (size[0] - 132.0) / 192.0;
    let there = 0.5 * (92.0 + size[1] - 36.0 - 6.0 * wide) + (lane as f32 + 0.5) * wide;
    let (y, found, since) = (Cell::new(there - 90.0), Cell::new(false), Cell::new(None));
    let asked = Cell::new(false);
    let events = |n: usize| {
        if n == 12 && !front {
            std::fs::write(&file, &text).expect("write the song");
        }
        // (somebody else's change comes by itself)
        if (12..16).contains(&n) {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        if closer == 0 {
            return vec![];
        }
        let notch = || Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, 1.0), modifiers: Modifiers::NONE };
        if n < 2 && hand == Does::Listens {
            let key = Event::Key { key: egui::Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            asked.set(n == 1);
            return if n == 0 { vec![Event::PointerMoved(pos2(93.0, there))] } else { vec![key] };
        }
        if n < 20 + closer {
            return if n < 20 { vec![Event::PointerMoved(pos2(x, there))] } else { vec![notch()] };
        }
        if n < 60 + closer {
            return vec![];
        }
        if hand == Does::Listens {
            // two fingers along, so that where the song is comes to the middle
            let along = Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(390.0, 0.0), modifiers: Modifiers::NONE };
            return if n == 60 + closer { vec![along] } else { vec![] };
        }
        if found.get() && since.get().is_none() {
            since.set(Some(n));
        }
        let at = |up: usize| pos2(x, y.get() - up as f32);
        match since.get().map(|since| n - since) {
            None => {
                y.set(y.get() + 5.0);
                vec![Event::PointerMoved(at(0))]
            }
            Some(0) => vec![Event::PointerButton { pos: at(0), button: Primary, pressed: true, modifiers: Modifiers::NONE }],
            Some(k @ 1..=9) => vec![Event::PointerMoved(at(2 * k))],
            Some(10) if hand == Does::LetsGo => vec![Event::PointerButton { pos: at(18), button: Primary, pressed: false, modifiers: Modifiers::NONE }],
            Some(_) => vec![],
        }
    };
    let frames = if closer == 0 { 40 } else { 130 };
    photograph(out, camera, size, scale, frames, events, |ctx| {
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
        if asked.take() {
            // (a picture doesn't wait until the song has been made ready)
            let (mut vm, mut was) = (vm.lock(), player.place() - 0.01);
            while (player.place() - was - 0.01).abs() < 1e-3 {
                was = player.place();
                for _ in 0..480 {
                    player.step(&mut vm);
                    let out = vm.render_next();
                    relay.cross(&mut player, &mut vm, out);
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        found.set(ctx.output(|o| o.cursor_icon) == egui::CursorIcon::Grab);
    });
}

/// A plugin host that remembers what the panel sets.
struct Shelf(Mutex<Vec<f32>>);

impl ParamHost for Shelf {
    fn get(&self, index: usize) -> f32 {
        self.0.lock()[index]
    }
    fn set(&self, index: usize, value: f32) {
        self.0.lock()[index] = value;
    }
    fn begin_gesture(&self, _index: usize) {}
    fn end_gesture(&self, _index: usize) {}
}

fn plugin(out: &Path, page: usize, scale: f32, pointer: Option<egui::Pos2>) {
    let defs = patina::host_params::param_defs();
    let values = defs.iter().map(|d| d.default_value()).collect();
    let mut editor = EditorState::new(Arc::new(Shelf(Mutex::new(values))));
    editor.show_page(page);
    let size = [EDITOR_WIDTH as f32, EDITOR_HEIGHT as f32];
    let hover = |_| pointer.map(egui::Event::PointerMoved).into_iter().collect();
    photograph(out, &mut Raster::new(), size, scale, 30, hover, |ctx| {
        editor.update(ctx)
    });
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or("renders/pictures".into());
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).expect("create the picture folder");

    let mut camera: Box<dyn Camera> = Box::new(Raster::new());
    let gpu = Gpu::new();
    let live = gpu.is_some();
    if let Some(gpu) = gpu {
        camera = Box::new(gpu);
    }
    let playing = Scene {
        playing: true,
        ..OPENING
    };
    for scene in [
        OPENING,
        Scene {
            name: "app-small",
            size: WINDOW_MIN,
            ..playing
        },
        // (the longest name that Sync can show, in the narrowest room)
        Scene {
            name: "app-small-effects",
            page: 2,
            size: WINDOW_MIN,
            patch: "echo 0.6\necho_beats 0.0833\necho_feedback 0.7\n",
            ..OPENING
        },
        Scene {
            name: "app-small-details",
            page: 1,
            size: WINDOW_MIN,
            ..playing
        },
        Scene {
            name: "app-small-drums",
            page: 3,
            size: WINDOW_MIN,
            ..playing
        },
        Scene {
            name: "app-small-keys",
            size: WINDOW_MIN,
            song: "track growl additive\n A2:1\ntrack grand piano\n A3:1\ntrack lead\n A4:1\n",
            keys: "growl,grand,lead",
            ..OPENING
        },
        Scene {
            name: "app-large",
            size: [1800.0, 1120.0],
            ..playing
        },
        Scene {
            name: "app-playing@2x",
            scale: 2.0,
            ..playing
        },
        Scene {
            name: "app-details",
            page: 1,
            ..playing
        },
        Scene {
            name: "app-effects",
            page: 2,
            ..playing
        },
        Scene {
            name: "app-drums",
            page: 3,
            ..playing
        },
        Scene {
            name: "app-drums-break",
            page: 3,
            song:
                "bpm 156\ntrack kit kit=break\nBD=9.5.....\nSD=....9.2.\nCH=7.4.6...\nRD=3...3...\n\
                   track old wow=0.5 flutter=0.3 age=0.6 hiss=0.2\n [C4 E4 G4]:8\n",
            ..OPENING
        },
        Scene {
            name: "app-mix",
            page: 4,
            ..playing
        },
        Scene {
            name: "app-play",
            page: 5,
            patch: include_str!("../patches/growler.patch"),
            click: Some(pos2(640.0, 250.0)), // in the first macro's window
            ..OPENING
        },
        Scene {
            name: "app-small-play",
            page: 5,
            size: WINDOW_MIN,
            patch: "macro bright=0.6 cutoff=200..9000 resonance=0.2..0.8 filter_env=0..4\n\
                    macro dirt=0.3 drive=1..4 shaper=0..18 fuzz=0..0.6\n\
                    macro air=0.5 noise_osc=0..0.3 noise_cutoff=400..12000\n\
                    macro far=0.4 reverb_wet=0..0.6 reverb_decay=0.4..0.95 echo=0..0.4 spring=0..0.3\n\
                    macro slow=0.2 attack=0.002..2 release=0.05..6\n\
                    macro hollow=0.7 pulse_width=0.5..0.9\n\
                    macro wide=0.5 supersaw_detune=0..1 supersaw_mix=0..1\n\
                    macro short=0.4 decay=2..0.05 sustain=1..0\n",
            ..OPENING
        },
        Scene {
            name: "app-sky",
            sky: true,
            ..playing
        },
        Scene {
            name: "app-held",
            held: true,
            ..OPENING
        },
        Scene {
            name: "app-menu",
            click: Some(pos2(1000.0, 29.0)), // the patch's name
            ..OPENING
        },
        Scene {
            name: "app-small-menu",
            size: WINDOW_MIN,
            click: Some(pos2(632.0, 29.0)), // the same, there
            ..OPENING
        },
    ] {
        app(dir, camera.as_mut(), live, &scene);
    }
    tuner(&dir.join("tuner@2x.png"), camera.as_mut(), live, WINDOW, 2.0, false);
    tuner(&dir.join("tuner-saved.png"), camera.as_mut(), live, WINDOW, 1.0, true);
    tuner(&dir.join("tuner-small.png"), camera.as_mut(), live, WINDOW_MIN, 1.0, false);
    let whole = Visit { closer: 0, lane: 0, beat: 0.0, hand: Does::Looks, front: false };
    let lead = Visit { closer: 13, lane: 0, beat: 101.0, hand: Does::Pulls, front: false };
    song(&dir.join("front@2x.png"), camera.as_mut(), live, WINDOW, 2.0, Visit { front: true, ..whole });
    song(&dir.join("song-far@2x.png"), camera.as_mut(), live, WINDOW, 2.0, whole);
    song(&dir.join("song-closer.png"), camera.as_mut(), live, WINDOW, 1.0, Visit { closer: 5, ..lead });
    song(&dir.join("song-near@2x.png"), camera.as_mut(), live, WINDOW, 2.0, lead);
    let drums = Visit { lane: 5, beat: 98.0, hand: Does::LetsGo, ..lead };
    song(&dir.join("song-drums@2x.png"), camera.as_mut(), live, WINDOW, 2.0, drums);
    let intro = Visit { lane: 3, beat: 4.0, hand: Does::Listens, ..lead };
    song(&dir.join("song-plays@2x.png"), camera.as_mut(), live, WINDOW, 2.0, intro);
    song(&dir.join("song-small.png"), camera.as_mut(), live, WINDOW_MIN, 1.0, whole);
    plugin(&dir.join("plugin.png"), 0, 1.0, None);
    plugin(&dir.join("plugin-drums.png"), 3, 1.0, None);
    plugin(
        &dir.join("plugin-hover@2x.png"),
        0,
        2.0,
        Some(pos2(1093.0, 254.0)), // the first Sustain
    );
}
