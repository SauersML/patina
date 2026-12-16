// Patina's shared visual language: the materials' colours and the widget set.
// Everything here is pure egui (no eframe, no wgpu), so the SAME widgets
// drive the standalone app (src/ui.rs) and the plugin editor
// (src/editor.rs), which a host shows in a window of its own.

use egui::epaint::{tessellator::path, EllipseShape, Mesh, PathStroke, RectShape};
use egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, RichText,
    Sense, Shape, Stroke, TextureHandle, TextureOptions, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::metal;
use crate::oscillator::Waveform;

// ---------------------------------------------------------------------------
// Design system: a verdigris plate, turned caps, cream words, one warm lamp
// at the upper left (metal.rs). A control nobody has moved is dull bronze;
// one that stands anywhere else is brass, polished by hands, so a glance
// reads the patch. Pale green light is only ever sound.
// ---------------------------------------------------------------------------
pub const BG0: Color32 = Color32::from_rgb(0x1f, 0x30, 0x2b); // menus and hints
pub const BG2: Color32 = Color32::from_rgb(0x2f, 0x40, 0x38); // plain buttons
pub const BG2_HOVER: Color32 = Color32::from_rgb(0x42, 0x54, 0x4a);
pub const INSET: Color32 = Color32::from_rgb(0x0f, 0x17, 0x14); // wells cut into the plate

// The lit lip of a cut edge, and an engraved mark
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(0x1e, 0x1d, 0x1a, 0x20);
pub const HAIRLINE_HI: Color32 = Color32::from_rgba_premultiplied(0x5a, 0x57, 0x4e, 0x60);

pub const TXT: Color32 = Color32::from_rgb(0xf3, 0xea, 0xd2);
pub const TXT_MID: Color32 = Color32::from_rgb(0xe4, 0xdc, 0xc6);
pub const TXT_LOW: Color32 = Color32::from_rgb(0xd6, 0xcf, 0xba);

// Text in the wells
pub const WELL_TXT: Color32 = Color32::from_rgb(0xa9, 0xa4, 0x91);
pub const WELL_TXT_HOVER: Color32 = Color32::from_rgb(0xf3, 0xea, 0xd2);
pub const WELL_LINE: Color32 = Color32::from_rgba_premultiplied(0x16, 0x15, 0x13, 22);

/// Brass: what a hand has moved, and what is switched on.
pub const TOUCH: Color32 = Color32::from_rgb(0xf0, 0xbf, 0x62);
pub const TOUCH_HI: Color32 = Color32::from_rgb(0xff, 0xe0, 0xa0);
pub const TOUCH_DEEP: Color32 = Color32::from_rgb(0x9a, 0x70, 0x2a);
pub const TOUCH_TXT: Color32 = Color32::from_rgb(0xf6, 0xcf, 0x83);
/// Words and glyphs on brass.
pub const TOUCH_INK: Color32 = Color32::from_rgb(0x1d, 0x1a, 0x14);
/// How far an untouched control stands.
pub const DULL: Color32 = Color32::from_rgb(0x93, 0x93, 0x7c);

/// The lamp's light on an edge or a slope; `gamma_multiply` dims it.
pub const LAMPLIGHT: Color32 = Color32::from_rgb(0xff, 0xf5, 0xd9);

/// Sound, and nothing else: the scope, the meter, a struck pad.
pub const PHOSPHOR: Color32 = Color32::from_rgb(0xb6, 0xf5, 0xda);

pub const IVORY: Color32 = Color32::from_rgb(0xeb, 0xe0, 0xc4);
pub const IVORY_SHADE: Color32 = Color32::from_rgb(0xcf, 0xc0, 0x9a);
pub const EBONY: Color32 = Color32::from_rgb(0x1b, 0x18, 0x15);
pub const EBONY_EDGE: Color32 = Color32::from_rgb(0x38, 0x32, 0x2a);

/// Whether the animated sky is behind the panel this frame (app only). The
/// cards are then trays cut from the plate, in front of it.
pub static SKY: AtomicBool = AtomicBool::new(false);

/// The front plate, painted at the panel's size.
pub struct Plate {
    pub texture: TextureHandle,
    pub size: [usize; 2],
}

impl Plate {
    pub fn paint(ctx: &egui::Context, size: [usize; 2]) -> Self {
        let image = metal::plate(size[0], size[1]);
        Self {
            texture: ctx.load_texture("plate", image, TextureOptions::LINEAR),
            size,
        }
    }
}

/// Give egui's own texts, menus and hints the panel's lettering and colours.
/// Its fonts still supply any letter that Barlow lacks.
pub fn dress(ctx: &egui::Context) {
    let barlow = include_bytes!("../assets/fonts/BarlowSemiCondensed-Medium.ttf");
    let mut fonts = egui::FontDefinitions::default();
    let data = egui::FontData::from_static(barlow);
    fonts.font_data.insert("Barlow".into(), Arc::new(data));
    for family in fonts.families.values_mut() {
        family.insert(0, "Barlow".into());
    }
    ctx.set_fonts(fonts);
    // They come with the next pass, and nobody should see this one
    ctx.request_discard("new letters");

    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = BG0;
    v.window_stroke = Stroke::new(1.0_f32, HAIRLINE);
    v.override_text_color = Some(TXT);
    let looks = &mut v.widgets;
    for (look, fill, edge, ink) in [
        (&mut looks.inactive, BG2, HAIRLINE, TXT_MID),
        (&mut looks.hovered, BG2_HOVER, HAIRLINE_HI, TXT),
        (&mut looks.active, INSET, HAIRLINE_HI, TOUCH),
    ] {
        look.bg_fill = fill;
        look.bg_stroke = Stroke::new(1.0_f32, edge);
        look.fg_stroke = Stroke::new(1.0_f32, ink);
        look.corner_radius = CornerRadius::same(6);
    }
    v.selection.bg_fill = BG2;
    v.selection.stroke = Stroke::new(1.0_f32, TOUCH);
    ctx.all_styles_mut(|style| style.visuals = v.clone());
}

/// A quad whose top and bottom edges carry different vertex colors — the
/// GPU interpolates, giving a smooth vertical gradient.
pub fn gradient_quad(rect: Rect, top: Color32, bottom: Color32) -> Shape {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    Shape::mesh(mesh)
}

/// The dark rail above and below the plate.
pub fn rail_shapes(rect: Rect) -> Vec<Shape> {
    let mut lit = rect;
    lit.set_height(rect.height() * 0.5);
    vec![
        Shape::rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgb(0x16, 0x20, 0x1c),
        ),
        gradient_quad(lit, LAMPLIGHT.gamma_multiply(0.07), Color32::TRANSPARENT),
    ]
}

/// A tray pressed into the plate: a little darker than the metal around it,
/// with a lip that lies in shadow on the lamp's side and catches the light on
/// the far one.
fn tray_shapes(rect: Rect) -> [Shape; 2] {
    let round = CornerRadius::same(12);
    let mut lip = Vec::new();
    path::rounded_rectangle(&mut lip, rect.shrink(0.5), round.into());
    let light = PathStroke::new_uv(1.2, |bounds, at| {
        let far = (at - bounds.min) / bounds.size();
        match far.x + far.y - 1.0 {
            shade if shade < 0.0 => Color32::from_black_alpha((shade * -120.0) as u8),
            light => LAMPLIGHT.gamma_multiply(light * 0.3),
        }
    });
    [
        Shape::rect_filled(rect, round, Color32::from_black_alpha(41)),
        Shape::closed_line(lip, light),
    ]
}

/// A push key that is in: polished brass, lit from above.
pub fn brass_key(painter: &egui::Painter, rect: Rect, rounding: f32) {
    let round = CornerRadius::same(rounding as u8);
    painter.rect_filled(rect, round, Color32::from_rgb(0xc8, 0x98, 0x3f));
    painter.add(gradient_quad(
        rect.shrink2(vec2(rounding * 0.5, 1.0)),
        LAMPLIGHT.gamma_multiply(0.6),
        Color32::TRANSPARENT,
    ));
    painter.rect_stroke(
        rect,
        round,
        Stroke::new(1.0_f32, LAMPLIGHT.gamma_multiply(0.4)),
        egui::StrokeKind::Inside,
    );
}

/// A turned cap, drawn from a picture that is painted once per size.
fn cap(ui: &egui::Ui, center: Pos2, radius: f32, worn: bool) {
    let scale = ui.ctx().pixels_per_point();
    let id = Id::new(("cap", radius.to_bits(), scale.to_bits(), worn));
    let known = ui.data(|d| d.get_temp::<TextureHandle>(id));
    let texture = known.unwrap_or_else(|| {
        let image = metal::cap(radius, scale, worn);
        let texture = ui.ctx().load_texture("cap", image, TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    // On whole pixels, so the knurling stays sharp
    let size = texture.size_vec2() / scale;
    let corner = ((center - size / 2.0).to_vec2() * scale).round() / scale;
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(corner.to_pos2(), size),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// The line that points at the value: cream on bronze, ink on brass.
fn pointer(painter: &egui::Painter, center: Pos2, radius: f32, angle: f32, worn: bool) {
    let dir = Vec2::angled(angle);
    painter.line_segment(
        [center + dir * radius * 0.28, center + dir * radius * 0.74],
        Stroke::new(2.0_f32, if worn { TOUCH_INK } else { TXT }),
    );
}

fn arc(painter: &egui::Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let n = ((to - from).abs() * 10.0).ceil().max(1.0) as usize;
    let at = |i: usize| center + Vec2::angled(from + (to - from) * i as f32 / n as f32) * radius;
    painter.add(Shape::line((0..=n).map(at).collect(), stroke));
}

// ---------------------------------------------------------------------------
// Type helpers
// ---------------------------------------------------------------------------

pub fn legend(text: &str) -> RichText {
    RichText::new(text).size(14.0).color(TXT)
}

pub fn sublegend(text: &str) -> RichText {
    RichText::new(text).size(12.0).color(TXT_MID)
}

pub fn fmt_hz(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.1} kHz", v / 1000.0)
    } else {
        format!("{:.0} Hz", v)
    }
}

pub fn fmt_time(v: f32) -> String {
    if v < 1.0 {
        format!("{:.0} ms", v * 1000.0)
    } else {
        format!("{:.2} s", v)
    }
}

pub fn fmt_pct(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn fmt_x(v: f32) -> String {
    format!("{:.2}", v)
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

/// Whose the wheel is. A swipe that scrolls the page brings knobs under the
/// pointer, and a trackpad keeps scrolling after the fingers lift; so what
/// the wheel starts on keeps it, until it rests and the pointer moves on.
#[derive(Clone, Copy)]
struct Wheel {
    owner: Option<egui::Id>, // none: the page
    began: f64,
    turned: f64, // last, and where the pointer was on the screen then
    at: Pos2,
}

/// How far the wheel turned `control` this frame; the page under it then
/// stays where it is. With Shift held, egui and macOS both hand a vertical
/// scroll over as a horizontal one.
fn wheel_travel(ui: &egui::Ui, control: &egui::Response) -> f32 {
    let (now, delta, shift, at) = ui.input(|i| {
        let at = i.pointer.latest_pos().unwrap_or_default();
        (i.time, i.raw_scroll_delta, i.modifiers.shift, at)
    });
    let id = egui::Id::new("wheel");
    let before = ui.data(|d| d.get_temp::<Wheel>(id));
    let mut wheel = before.unwrap_or(Wheel {
        owner: None,
        began: f64::NEG_INFINITY,
        turned: f64::NEG_INFINITY,
        at: pos2(f32::INFINITY, f32::INFINITY),
    });
    if delta != Vec2::ZERO {
        if now - wheel.turned > 0.15 && wheel.at.distance(at) > 4.0 {
            (wheel.owner, wheel.began) = (None, now);
        }
        (wheel.turned, wheel.at) = (now, at);
        // A sideways swipe is always the page's
        let upright = shift || delta.y.abs() >= delta.x.abs();
        if wheel.began == now && upright && control.hovered() {
            wheel.owner = Some(control.id);
        }
        ui.data_mut(|d| d.insert_temp(id, wheel));
    }
    if wheel.owner != Some(control.id) {
        return 0.0;
    }
    ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    if shift {
        delta.x
    } else {
        delta.y
    }
}

/// How a knob or a switch is laid out: its cell, the cap's centre from the
/// top, the radius of the groove and of the cap, and the size of its words.
struct Dial {
    cell: Vec2,
    center: f32,
    groove: f32,
    cap: f32,
    words: f32,
}

const DIAL: Dial = Dial {
    cell: vec2(59.0, 78.0),
    center: 39.5,
    groove: 19.0,
    cap: 14.0,
    words: 12.0,
};
const SMALL_DIAL: Dial = Dial {
    cell: vec2(48.0, 74.0),
    center: 36.5,
    groove: 16.0,
    cap: 11.5,
    words: 10.5,
};

impl Dial {
    /// The name over the control and its reading under it.
    fn letter(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        name: &str,
        reading: &str,
        worn: bool,
        engaged: bool,
    ) {
        let font = FontId::proportional(self.words);
        let quiet = if engaged { TXT } else { TXT_LOW };
        painter.text(
            pos2(rect.center().x, rect.top() + 2.0),
            Align2::CENTER_TOP,
            name,
            font.clone(),
            quiet,
        );
        painter.text(
            pos2(rect.center().x, rect.bottom() - 1.0),
            Align2::CENTER_BOTTOM,
            reading,
            font,
            if worn { TOUCH_TXT } else { quiet },
        );
    }
}

/// A knob: a turned cap in a groove that fills up to the value, from 12
/// o'clock when the range goes both ways. Off its `default` it is polished
/// brass. Drag vertically or scroll; Shift for fine control; double-click to
/// put it back.
pub fn knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    logarithmic: bool,
    fmt: impl Fn(f32) -> String,
) -> bool {
    knob_sized(ui, label, value, min, max, default, logarithmic, fmt, false)
}

pub fn knob_sized(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    logarithmic: bool,
    fmt: impl Fn(f32) -> String,
    compact: bool,
) -> bool {
    let dial = if compact { &SMALL_DIAL } else { &DIAL };
    let (rect, response) = ui.allocate_exact_size(dial.cell, Sense::click_and_drag());
    let mut changed = false;

    let to_t = |v: f32| -> f32 {
        if logarithmic {
            ((v / min).ln() / (max / min).ln()).clamp(0.0, 1.0)
        } else {
            ((v - min) / (max - min)).clamp(0.0, 1.0)
        }
    };
    let from_t = |t: f32| -> f32 {
        if logarithmic {
            min * (max / min).powf(t)
        } else {
            min + (max - min) * t
        }
    };

    if response.double_clicked() {
        *value = default;
        changed = true;
    } else if response.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let sensitivity = if fine { 0.0015 } else { 0.006 };
        let dy = response.drag_delta().y;
        if dy != 0.0 {
            *value = from_t((to_t(*value) - dy * sensitivity).clamp(0.0, 1.0));
            changed = true;
        }
    }
    let scroll = wheel_travel(ui, &response);
    if scroll != 0.0 {
        let fine = ui.input(|i| i.modifiers.shift);
        let sensitivity = if fine { 0.0004 } else { 0.0015 };
        *value = from_t((to_t(*value) + scroll * sensitivity).clamp(0.0, 1.0));
        changed = true;
    }

    let response = response
        .on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text("drag or scroll · shift for fine · double-click resets");
    let engaged = response.hovered() || response.dragged();

    let painter = ui.painter();
    let center = pos2(rect.center().x, rect.top() + dial.center);
    let angle = |t: f32| (135.0 + 270.0 * t).to_radians();
    let t = to_t(*value);
    let worn = (t - to_t(default)).abs() > 0.002;
    arc(
        painter,
        center,
        dial.groove,
        angle(0.0),
        angle(1.0),
        Stroke::new(4.4_f32, INSET),
    );
    let from = if min < 0.0 { to_t(0.0) } else { 0.0 };
    if (t - from).abs() > 0.004 {
        let color = match (worn, engaged) {
            (true, false) => TOUCH,
            (true, true) => TOUCH_HI,
            (false, false) => DULL,
            (false, true) => TXT_LOW,
        };
        let stroke = Stroke::new(2.4_f32, color);
        arc(painter, center, dial.groove, angle(from), angle(t), stroke);
    }
    cap(ui, center, dial.cap, worn);
    pointer(painter, center, dial.cap, angle(t), worn);
    dial.letter(painter, rect, label, &fmt(*value), worn, engaged);

    changed
}

/// Pictographic drum-voice glyphs, drawn in the same hand as the wave
/// glyphs: 0 kick head, 1 snare shell with wires, 2 stick on the rim,
/// 3 clap burst, 4 closed hats kissed on the stand, 5 open hats lifted,
/// 6 the bus-drive saturation curve. `ghost` fades the glyph (the soft
/// snare pad for rolls).
pub fn drum_glyph(painter: &egui::Painter, rect: Rect, which: usize, color: Color32, ghost: bool) {
    let color = if ghost {
        color.gamma_multiply(0.5)
    } else {
        color
    };
    let s = Stroke::new(1.7_f32, color);
    let thin = Stroke::new(1.2_f32, color);
    let c = rect.center();
    let w = rect.width().min(rect.height() * 1.6);
    match which {
        0 => {
            // Kick: a front-facing bass drum — big round shell on its two
            // floor spurs, dot for the beater pad
            let r = w * 0.36;
            let dc = c - vec2(0.0, 1.0);
            painter.circle_stroke(dc, r, s);
            painter.circle_filled(dc, 1.8, color);
            for sx in [-1.0f32, 1.0] {
                painter.line_segment(
                    [
                        dc + vec2(sx * r * 0.6, r * 0.75),
                        dc + vec2(sx * r * 0.95, r + 3.0),
                    ],
                    thin,
                );
            }
        }
        1 => {
            // Snare: crossed sticks over the shallow shell — the classic
            // percussion mark, unmistakable at pad size
            let shell = Rect::from_center_size(c + vec2(0.0, w * 0.22), vec2(w * 0.85, w * 0.30));
            painter.rect_stroke(shell, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            let top = shell.top() - 1.0;
            painter.line_segment(
                [
                    pos2(c.x - w * 0.42, c.y - w * 0.44),
                    pos2(c.x + w * 0.20, top),
                ],
                Stroke::new(1.8_f32, color),
            );
            painter.line_segment(
                [
                    pos2(c.x + w * 0.42, c.y - w * 0.44),
                    pos2(c.x - w * 0.20, top),
                ],
                Stroke::new(1.8_f32, color),
            );
        }
        2 => {
            // Rim shot: the stick striking down onto the drum's edge
            let shell = Rect::from_center_size(c + vec2(0.0, w * 0.18), vec2(w * 0.9, w * 0.34));
            painter.rect_stroke(shell, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    pos2(c.x + w * 0.45, c.y - w * 0.42),
                    pos2(c.x - w * 0.05, shell.top() + 1.0),
                ],
                Stroke::new(2.2_f32, color),
            );
            painter.circle_filled(pos2(c.x - w * 0.05, shell.top() + 1.0), 1.8, color);
        }
        3 => {
            // Clap: a bold eight-ray burst, long and short rays alternating
            for k in 0..8 {
                let a = std::f32::consts::TAU * k as f32 / 8.0 + std::f32::consts::FRAC_PI_8;
                let d = vec2(a.cos(), a.sin());
                let reach = if k % 2 == 0 { w * 0.42 } else { w * 0.27 };
                painter.line_segment([c + d * (w * 0.10), c + d * reach], s);
            }
        }
        4 => {
            // Closed hat: two cymbal lenses kissed together on the stand
            let rx = w * 0.42;
            let ry = (w * 0.10).max(2.0);
            painter.line_segment([c + vec2(0.0, 2.0), c + vec2(0.0, w * 0.42)], thin);
            for dy in [-2.5f32, 2.0] {
                painter.add(Shape::Ellipse(EllipseShape {
                    center: c + vec2(0.0, dy),
                    radius: vec2(rx, ry),
                    fill: color,
                    stroke: Stroke::NONE,
                }));
            }
        }
        5 => {
            // Open hat: the top cymbal lifted clear off the bottom one
            let rx = w * 0.42;
            let ry = (w * 0.10).max(2.0);
            painter.line_segment([c + vec2(0.0, 4.0), c + vec2(0.0, w * 0.46)], thin);
            for dy in [-w * 0.34, 3.5] {
                painter.add(Shape::Ellipse(EllipseShape {
                    center: c + vec2(0.0, dy),
                    radius: vec2(rx, ry),
                    fill: color,
                    stroke: Stroke::NONE,
                }));
            }
        }
        _ => {
            // Bus drive: a tanh curve pressed into the rails
            let n = 14;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    let x = (t - 0.5) * w * 0.9;
                    let y = -(x * 0.24).tanh() * w * 0.36;
                    pos2(c.x + x, c.y + y)
                })
                .collect();
            painter.add(Shape::line(pts, s));
        }
    }
}

pub fn wave_glyph(painter: &egui::Painter, rect: Rect, waveform: Waveform, color: Color32) {
    let inner = rect.shrink2(vec2(9.0, 9.0));
    let (l, r, top, bot, mid) = (
        inner.left(),
        inner.right(),
        inner.top(),
        inner.bottom(),
        inner.center().y,
    );
    let points: Vec<Pos2> = match waveform {
        Waveform::Sine => (0..=24)
            .map(|i| {
                let x = i as f32 / 24.0;
                pos2(
                    l + x * inner.width(),
                    mid - (x * std::f32::consts::TAU).sin() * inner.height() * 0.5,
                )
            })
            .collect(),
        Waveform::Square => vec![
            pos2(l, bot),
            pos2(l, top),
            pos2(inner.center().x, top),
            pos2(inner.center().x, bot),
            pos2(r, bot),
            pos2(r, top),
        ],
        Waveform::Sawtooth => vec![
            pos2(l, bot),
            pos2(inner.center().x, top),
            pos2(inner.center().x, bot),
            pos2(r, top),
        ],
        Waveform::Triangle => vec![
            pos2(l, mid),
            pos2(l + inner.width() * 0.25, top),
            pos2(l + inner.width() * 0.75, bot),
            pos2(r, mid),
        ],
    };
    painter.add(Shape::line(points, Stroke::new(1.6_f32, color)));
}

/// Segmented waveform selector: one hairline container, four cells.
/// `id` distinguishes the three oscillator sections' selectors.
pub fn waveform_selector(ui: &mut egui::Ui, id: &str, selected: &mut Waveform) -> bool {
    const OPTIONS: [Waveform; 4] = [
        Waveform::Sine,
        Waveform::Triangle,
        Waveform::Sawtooth,
        Waveform::Square,
    ];
    let cell = vec2(40.0, 30.0);
    let (rect, _) =
        ui.allocate_exact_size(vec2(cell.x * OPTIONS.len() as f32, cell.y), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), INSET);

    let mut changed = false;
    for (i, wf) in OPTIONS.iter().enumerate() {
        let cell_rect =
            Rect::from_min_size(pos2(rect.left() + cell.x * i as f32, rect.top()), cell);
        let response = ui.interact(cell_rect, ui.id().with((id, "wave", i)), Sense::click());
        let is_selected = *selected == *wf;
        if response.clicked() && !is_selected {
            *selected = *wf;
            changed = true;
        }
        if is_selected {
            brass_key(&painter, cell_rect.shrink(2.0), 5.0);
        }
        let color = if is_selected {
            TOUCH_INK
        } else if response.hovered() {
            WELL_TXT_HOVER
        } else {
            WELL_TXT
        };
        wave_glyph(&painter, cell_rect, *wf, color);
        if i > 0 && !is_selected {
            painter.line_segment(
                [
                    pos2(cell_rect.left(), cell_rect.top() + 7.0),
                    pos2(cell_rect.left(), cell_rect.bottom() - 7.0),
                ],
                Stroke::new(1.0_f32, HAIRLINE),
            );
        }
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    changed
}

/// Segmented text selector; returns the newly selected index if it changed.
pub fn segmented(ui: &mut egui::Ui, id: &str, labels: &[&str], selected: usize) -> Option<usize> {
    // Cells size to their text so long labels (MOOG) never overflow
    let widths: Vec<f32> = labels
        .iter()
        .map(|l| (l.len() as f32 * 9.0 + 26.0).max(36.0))
        .collect();
    let cell_h = 24.0;
    let total: f32 = widths.iter().sum();
    let (rect, _) = ui.allocate_exact_size(vec2(total, cell_h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), INSET);

    let mut result = None;
    let mut cx = rect.left();
    for (i, label) in labels.iter().enumerate() {
        let cell_rect = Rect::from_min_size(pos2(cx, rect.top()), vec2(widths[i], cell_h));
        cx += widths[i];
        let response = ui.interact(cell_rect, ui.id().with((id, i)), Sense::click());
        let is_selected = i == selected;
        if response.clicked() && !is_selected {
            result = Some(i);
        }
        if is_selected {
            brass_key(&painter, cell_rect.shrink(2.0), 5.0);
        }
        let color = if is_selected {
            TOUCH_INK
        } else if response.hovered() {
            WELL_TXT_HOVER
        } else {
            WELL_TXT
        };
        painter.text(
            cell_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(13.0),
            color,
        );
        if i > 0 && !is_selected {
            painter.line_segment(
                [
                    pos2(cell_rect.left(), cell_rect.top() + 6.0),
                    pos2(cell_rect.left(), cell_rect.bottom() - 6.0),
                ],
                Stroke::new(1.0_f32, WELL_LINE),
            );
        }
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    result
}

/// Rotary switch in the knob's hand, for the controls the hardware steps
/// rather than turns (the bus compressor's ratio, attack and release): marks
/// in place of the groove, the one it stands on lit, and the reading names
/// the position. Drag or scroll clicks between marks (the travel
/// accumulates, so a slow hand still steps); a click advances one position,
/// wrapping. `worn`: it is off its Init position. Returns the new position
/// when it changes.
pub fn rotary_switch(
    ui: &mut egui::Ui,
    label: &str,
    selected: usize,
    positions: &[&str],
    worn: bool,
    compact: bool,
) -> Option<usize> {
    let dial = if compact { &SMALL_DIAL } else { &DIAL };
    let n = positions.len().max(1);
    let selected = selected.min(n - 1);
    let (rect, response) = ui.allocate_exact_size(dial.cell, Sense::click_and_drag());

    // 16 px of drag or 30 px of scroll per detent, carried between frames
    let travel_id = response.id.with("travel");
    let mut travel = ui.data(|d| d.get_temp::<f32>(travel_id)).unwrap_or(0.0);
    if response.drag_started() {
        travel = 0.0;
    }
    if response.dragged() {
        travel -= response.drag_delta().y / 16.0;
    }
    travel += wheel_travel(ui, &response) / 30.0;
    let mut next = selected;
    while travel >= 1.0 && next + 1 < n {
        next += 1;
        travel -= 1.0;
    }
    while travel <= -1.0 && next > 0 {
        next -= 1;
        travel += 1.0;
    }
    // Against an end stop, travel does not wind up
    let floor = if next == 0 { 0.0 } else { -1.0 };
    let ceiling = if next + 1 == n { 0.0 } else { 1.0 };
    travel = travel.clamp(floor, ceiling);
    if response.clicked() {
        next = (selected + 1) % n;
        travel = 0.0;
    }
    ui.data_mut(|d| d.insert_temp(travel_id, travel));

    let response = response
        .on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text("drag, scroll or click · a switch: it steps");
    let engaged = response.hovered() || response.dragged();
    let painter = ui.painter();
    let center = pos2(rect.center().x, rect.top() + dial.center);

    // A wafer switch throws a fixed angle per position; the throw is
    // centred on 12 o'clock and never wider than the knob's 270 degrees
    let step = if n > 1 {
        (270.0 / (n - 1) as f32).min(45.0).to_radians()
    } else {
        0.0
    };
    let start = 270.0_f32.to_radians() - 0.5 * step * (n - 1) as f32;
    let angle = |i: usize| start + step * i as f32;
    for i in 0..n {
        let dir = Vec2::angled(angle(i));
        let mark = match (i == next, worn) {
            (true, true) => Stroke::new(2.4_f32, TOUCH),
            (true, false) => Stroke::new(2.4_f32, TXT_LOW),
            _ => Stroke::new(1.0_f32, HAIRLINE_HI),
        };
        painter.line_segment(
            [
                center + dir * (dial.groove - 2.2),
                center + dir * (dial.groove + 2.2),
            ],
            mark,
        );
    }
    cap(ui, center, dial.cap, worn);
    pointer(painter, center, dial.cap, angle(next), worn);
    dial.letter(painter, rect, label, positions[next], worn, engaged);

    (next != selected).then_some(next)
}

/// Full scale of the gain-reduction meter, dB.
pub const GR_METER_FULL_DB: f32 = 20.0;

/// Moving-coil gain-reduction meter set into a dark well, like the scope:
/// the needle rests on 0 at the right and swings left as the compressor
/// takes gain, over a LINEAR dB scale — the movement reads the dB control
/// voltage itself. `needle_db` is where the needle is (the caller owns the
/// movement's ballistics); `lit` is the IN lamp.
pub fn gr_meter(ui: &mut egui::Ui, needle_db: f32, lit: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(132.0, 78.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    painter.rect_filled(rect, CornerRadius::same(8), INSET);

    // The movement pivots below the window, as behind a real meter face
    let pivot = pos2(rect.center().x, rect.bottom() + 22.0);
    let radius = 80.0;
    let half_throw = 40.0_f32.to_radians();
    let up = -std::f32::consts::FRAC_PI_2;
    let angle_of =
        |db: f32| up + half_throw - 2.0 * half_throw * (db / GR_METER_FULL_DB).clamp(-0.02, 1.02);
    let at = |db: f32, r: f32| {
        let a = angle_of(db);
        pivot + vec2(a.cos(), a.sin()) * r
    };

    // The scale: an arc, a tick every 2 dB, legends every 4
    let arc: Vec<Pos2> = (0..=40).map(|i| at(i as f32 * 0.5, radius)).collect();
    painter.add(Shape::line(arc, Stroke::new(1.0_f32, WELL_LINE)));
    for i in 0..=10 {
        let db = i as f32 * 2.0;
        let major = i % 2 == 0;
        painter.line_segment(
            [
                at(db, radius - if major { 6.0 } else { 3.5 }),
                at(db, radius),
            ],
            Stroke::new(1.0_f32, if major { WELL_TXT } else { WELL_LINE }),
        );
        if major {
            painter.text(
                at(db, radius + 8.0),
                Align2::CENTER_CENTER,
                format!("{}", db as i32),
                FontId::proportional(10.5),
                WELL_TXT,
            );
        }
    }

    // The needle, with the faint bloom the scope trace carries
    let tip = at(needle_db, radius + 2.0);
    let base = at(needle_db, radius - 46.0);
    painter.line_segment(
        [base, tip],
        Stroke::new(3.0_f32, PHOSPHOR.gamma_multiply(0.16)),
    );
    painter.line_segment([base, tip], Stroke::new(1.3_f32, PHOSPHOR));

    painter.text(
        pos2(rect.left() + 9.0, rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        "Gain reduction",
        FontId::proportional(11.0),
        WELL_TXT,
    );
    painter.text(
        pos2(rect.right() - 9.0, rect.bottom() - 6.0),
        Align2::RIGHT_BOTTOM,
        // Not "-0.0" while it rests
        format!("{:.1} dB", 0.0 - (needle_db.max(0.0) * 10.0).round() / 10.0),
        FontId::proportional(11.0),
        WELL_TXT,
    );
    // The IN lamp
    painter.circle_filled(
        pos2(rect.right() - 10.0, rect.top() + 10.0),
        2.5,
        // Unlit: dark lamp glass, not a hairline colour
        if lit {
            TOUCH_HI
        } else {
            Color32::from_rgb(0x2c, 0x30, 0x28)
        },
    );

    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, HAIRLINE),
        egui::StrokeKind::Inside,
    );
}

/// The ballistics of the meter's movement: a spring-mass needle, a touch
/// under critical damping, resting against its zero peg. Advance `pos`
/// (dB) and `vel` (dB/s) toward `target` over `dt` seconds of wall time.
pub fn gr_needle_step(pos: &mut f32, vel: &mut f32, target: f32, dt: f32) {
    const OMEGA: f32 = 30.0; // rad/s: ~40 ms to swing
    const ZETA: f32 = 0.8;
    let target = target.clamp(0.0, GR_METER_FULL_DB + 1.0);
    let mut remaining = dt.clamp(0.0, 0.5);
    while remaining > 0.0 {
        let h = remaining.min(0.004);
        let accel = OMEGA * OMEGA * (target - *pos) - 2.0 * ZETA * OMEGA * *vel;
        *vel += accel * h;
        *pos += *vel * h;
        remaining -= h;
    }
    // The zero peg: the needle cannot swing past rest
    if *pos < -0.2 {
        *pos = -0.2;
        *vel = 0.0;
    }
}

/// A quiet square button for the octave stepper.
pub fn step_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let painter = ui.painter();
    let fill = if response.is_pointer_button_down_on() {
        INSET
    } else if response.hovered() {
        BG2_HOVER
    } else {
        BG2
    };
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        if response.hovered() { TXT } else { TXT_MID },
    );
    response
}

/// A tray of controls under its title.
pub fn card<R>(
    ui: &mut egui::Ui,
    title: &str,
    plate: Option<&Plate>,
    fill_width: Option<f32>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) {
    let bg_idx = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 12,
            right: 12,
            top: 7,
            bottom: 8,
        })
        .show(ui, |ui| {
            // The card sizes to its content — measured widths only, never
            // available_width (unbounded inside rows in egui 0.31). A row's
            // LAST card passes the measured remainder to run flush right.
            if let Some(w) = fill_width {
                ui.set_min_width((w - 24.0).max(60.0));
            }
            ui.label(legend(title));
            ui.add_space(3.0);
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let mut shapes = Vec::with_capacity(4);
    if let (true, Some(plate)) = (SKY.load(Ordering::Relaxed), plate) {
        let screen = ui.ctx().screen_rect();
        let on_plate = |at: Pos2| ((at - screen.min) / screen.size()).to_pos2();
        let part = Rect::from_min_max(on_plate(rect.min), on_plate(rect.max));
        let tray = RectShape::filled(rect, CornerRadius::same(12), Color32::WHITE);
        shapes.push(tray.with_texture(plate.texture.id(), part).into());
    }
    shapes.extend(tray_shapes(rect));
    ui.painter().set(bg_idx, Shape::Vec(shapes));
}

/// Vertical hairline between subgroups inside a card.
pub fn vseparator(ui: &mut egui::Ui, height: f32) {
    // A breath of space, not a line — the grouping reads from the gap
    let _ = ui.allocate_exact_size(vec2(9.0, height), Sense::hover());
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;

    /// The first picture has the panel's letters, not egui's.
    #[test]
    fn the_first_picture_is_dressed() {
        let ctx = egui::Context::default();
        let mut dressed = false;
        let mut picture = || {
            let mut width = 0.0;
            let _ = ctx.run(Default::default(), |ctx| {
                if !std::mem::replace(&mut dressed, true) {
                    dress(ctx);
                }
                let font = FontId::proportional(20.0);
                let word = ctx.fonts(|f| f.layout_no_wrap("Patina".into(), font, TXT));
                width = word.size().x;
            });
            width
        };
        assert_eq!(picture(), picture());
    }

    /// How far one scroll moves a 0..1 knob that sits at 0.5.
    fn scrolled(modifiers: egui::Modifiers, delta: Vec2) -> f32 {
        let ctx = egui::Context::default();
        let mut value = 0.5;
        let over = Event::PointerMoved(pos2(40.0, 40.0));
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            modifiers,
        };
        // egui hit-tests against the frame before, so the wheel comes third
        for events in [vec![over], vec![], vec![wheel]] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))),
                modifiers,
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    knob(ui, "K", &mut value, 0.0, 1.0, 0.5, false, fmt_pct);
                });
            });
        }
        value - 0.5
    }

    #[test]
    fn shift_makes_the_wheel_finer_instead_of_dead() {
        let coarse = scrolled(egui::Modifiers::NONE, vec2(0.0, 20.0));
        let fine = scrolled(egui::Modifiers::SHIFT, vec2(0.0, 20.0));
        assert!(coarse > 0.0);
        assert!(fine > 0.0 && fine < coarse * 0.5, "{fine} vs {coarse}");
    }

    #[test]
    fn a_sideways_swipe_turns_no_knob() {
        assert_eq!(scrolled(egui::Modifiers::NONE, vec2(-7.0, -1.0)), 0.0);
    }

    /// A page scrolled until a knob slides under the pointer scrolls on, and
    /// the knob stays as it was: in one quick swipe, and in slow notches while
    /// the hand drifts. Only a pointer that then moves away turns it.
    #[test]
    fn a_page_that_scrolls_leaves_the_knobs_alone() {
        for wait in [0.016, 0.2] {
            let ctx = egui::Context::default();
            let (mut value, mut time) = (0.5, 0.0);
            let mut frame = |wait: f64, events: Vec<Event>| {
                time += wait;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                };
                let mut scrolled = 0.0;
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let page = egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.add_space(100.0);
                            knob(ui, "K", &mut value, 0.0, 1.0, 0.5, false, fmt_pct);
                            ui.add_space(600.0);
                        });
                        scrolled = page.state.offset.y;
                    });
                });
                (scrolled, value)
            };
            // Steps under 8 points pass through egui unsmoothed
            let swipe = || Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -7.0),
                modifiers: egui::Modifiers::NONE,
            };
            frame(0.1, vec![Event::PointerMoved(pos2(30.0, 40.0))]);
            frame(0.1, vec![]);
            for n in 0..16 {
                let drift = Event::PointerMoved(pos2(30.0 + n as f32, 40.0));
                frame(wait, vec![drift, swipe()]);
            }
            let (page, knob) = frame(1.0, vec![swipe()]);
            assert!(page > 105.0, "the page stopped at {page}");
            assert_eq!(knob, 0.5);

            frame(1.0, vec![Event::PointerMoved(pos2(50.0, 46.0))]);
            frame(0.016, vec![swipe()]);
            let (after, knob) = frame(0.016, vec![swipe()]);
            assert_eq!(after, page);
            assert!(knob < 0.5);
        }
    }
}
