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
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use patina::editor::{EditorState, ParamHost, EDITOR_HEIGHT, EDITOR_WIDTH};
use patina::raster::Raster;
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
    /// Opened with this song. It plays, or waits if `--keys` offers its tracks.
    song: &'static str,
    /// Opened with `--keys`, on a computer without MIDI.
    keys: &'static str,
    click: Option<egui::Pos2>,
}

const OPENING: Scene = Scene {
    name: "app-quiet",
    page: 0,
    size: WINDOW,
    scale: 1.0,
    playing: false,
    sky: false,
    song: "",
    keys: "",
    click: None,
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
    let mut ui = SynthUI::new(vm.clone());
    ui.set_gpu_available(gpu);
    ui.show_sky(scene.sky);
    ui.set_midi_missing(!scene.keys.is_empty());
    ui.show_page(scene.page);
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
    let click = |frame| match (scene.click, frame) {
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
            name: "app-sky",
            sky: true,
            ..playing
        },
        Scene {
            name: "app-menu",
            click: Some(pos2(1000.0, 29.0)), // the patch's name
            ..OPENING
        },
    ] {
        app(dir, camera.as_mut(), live, &scene);
    }
    plugin(&dir.join("plugin.png"), 0, 1.0, None);
    plugin(&dir.join("plugin-drums.png"), 3, 1.0, None);
    plugin(
        &dir.join("plugin-hover@2x.png"),
        0,
        2.0,
        Some(pos2(1093.0, 254.0)), // the first Sustain
    );
}
