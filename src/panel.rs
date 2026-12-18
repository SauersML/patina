// Patina's shared visual language: the materials' colours and the widget set.
// Everything here is pure egui (no eframe, no wgpu), so the SAME widgets
// drive the standalone app (src/ui.rs) and the plugin editor
// (src/editor.rs), which a host shows in a window of its own.

use egui::epaint::{tessellator::path, EllipseShape, Mesh, PathStroke};
use egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Sense,
    Shape, Stroke, TextureHandle, TextureOptions, Vec2,
};
use std::sync::Arc;

use crate::envelope::{attack_curve, fall_curve};
use crate::metal;
use crate::oscillator::{CircuitModel, Waveform};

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

/// The front plate, painted at the panel's size.
pub struct Plate {
    pub texture: TextureHandle,
    /// The panel's size, also where the picture is smaller and stretched.
    pub size: [usize; 2],
}

impl Plate {
    pub fn paint(ctx: &egui::Context, size: [usize; 2]) -> Self {
        // A larger picture than the graphics driver takes would end the app
        let most = ctx.input(|i| i.max_texture_side);
        let image = metal::plate(size[0].min(most), size[1].min(most));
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

/// A push key that is in, lit from above: polished brass if a hand chose it,
/// dark metal like the caps while it is as it comes.
pub fn push_key(painter: &egui::Painter, rect: Rect, worn: bool) {
    let round = CornerRadius::same(5);
    let (metal, light) = if worn {
        (Color32::from_rgb(0xc8, 0x98, 0x3f), 0.6)
    } else {
        (Color32::from_rgb(0x3b, 0x47, 0x3f), 0.2)
    };
    painter.rect_filled(rect, round, metal);
    painter.add(gradient_quad(
        rect.shrink2(vec2(2.5, 1.0)),
        LAMPLIGHT.gamma_multiply(light),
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
    picture(ui, center, &texture);
}

/// A picture of something round, on whole pixels so that it stays sharp.
fn picture(ui: &egui::Ui, center: Pos2, texture: &TextureHandle) {
    let scale = ui.ctx().pixels_per_point();
    let size = texture.size_vec2() / scale;
    let corner = ((center - size / 2.0).to_vec2() * scale).round() / scale;
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(corner.to_pos2(), size),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// The ring round a glass. Of the pictures painted for it only the last is
/// kept, because they are large.
pub fn ring(ui: &egui::Ui, center: Pos2, outer: f32, inner: f32, worn: bool) {
    let scale = ui.ctx().pixels_per_point();
    let id = Id::new(("ring", worn));
    let size = [outer, inner, scale];
    let known = ui.data(|d| d.get_temp::<([f32; 3], TextureHandle)>(id));
    let texture = match known {
        Some((painted, texture)) if painted == size => texture,
        _ => {
            let image = metal::ring(outer, inner, scale, worn);
            let texture = ui.ctx().load_texture("ring", image, TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(id, (size, texture.clone())));
            texture
        }
    };
    picture(ui, center, &texture);
}

/// The line that points at the value: cream on bronze, ink on brass.
fn pointer(painter: &egui::Painter, center: Pos2, radius: f32, angle: f32, worn: bool) {
    let dir = Vec2::angled(angle);
    painter.line_segment(
        [center + dir * radius * 0.28, center + dir * radius * 0.74],
        Stroke::new(
            (radius * 0.085).max(2.0),
            if worn { TOUCH_INK } else { TXT },
        ),
    );
}

pub fn arc(painter: &egui::Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let n = ((to - from).abs() * 10.0).ceil().max(1.0) as usize;
    let at = |i: usize| center + Vec2::angled(from + (to - from) * i as f32 / n as f32) * radius;
    painter.add(Shape::line((0..=n).map(at).collect(), stroke));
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
pub fn wheel_travel(ui: &egui::Ui, control: &egui::Response) -> f32 {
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
pub struct Dial {
    pub cell: Vec2,
    pub center: f32,
    groove: f32,
    cap: f32,
    words: f32,
}

pub const SMALL_DIAL: Dial = Dial {
    cell: vec2(68.0, 85.0),
    center: 46.0,
    groove: 24.0,
    cap: 17.0,
    words: 13.0,
};
pub const MEDIUM_DIAL: Dial = Dial {
    cell: vec2(76.0, 91.0),
    center: 49.0,
    groove: 27.0,
    cap: 20.0,
    words: 13.0,
};
pub const LARGE_DIAL: Dial = Dial {
    cell: vec2(88.0, 105.0),
    center: 56.0,
    groove: 34.0,
    cap: 27.0,
    words: 13.5,
};
/// For the bar at the top, without words of its own.
pub const BAR_DIAL: Dial = Dial {
    cell: vec2(44.0, 44.0),
    center: 22.0,
    groove: 18.5,
    cap: 13.0,
    words: 12.0,
};
/// The one knob a part of the page is about.
pub const HERO_DIAL: Dial = Dial {
    cell: vec2(160.0, 191.0),
    center: 99.0,
    groove: 73.0,
    cap: 64.0,
    words: 15.0,
};

impl Dial {
    pub fn scaled(&self, by: f32) -> Dial {
        Dial {
            cell: self.cell * by,
            center: self.center * by,
            groove: self.groove * by,
            cap: self.cap * by,
            words: (self.words * by).max(12.0),
        }
    }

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
        let center = pos2(rect.center().x, rect.top() + self.center);
        // (the knob in the bar at the top has neither)
        let write = |at: Pos2, side: Align2, word: &str, color: Color32| {
            if !word.is_empty() {
                painter.text(at, side, word, font.clone(), color);
            }
        };
        let above = center - vec2(0.0, self.groove + 3.5);
        write(above, Align2::CENTER_BOTTOM, name, quiet);
        let below = center + vec2(0.0, (self.groove * 0.95).max(self.cap + 3.0));
        let color = if worn { TOUCH_TXT } else { quiet };
        write(below, Align2::CENTER_TOP, reading, color);
    }
}

/// How far round a knob stands, from 0 to 1, for a value in its range, and
/// back.
#[derive(Clone, Copy)]
pub struct Travel {
    pub min: f32,
    pub max: f32,
    pub logarithmic: bool,
}

impl Travel {
    pub fn of(self, value: f32) -> f32 {
        let part = if self.logarithmic {
            (value / self.min).ln() / (self.max / self.min).ln()
        } else {
            (value - self.min) / (self.max - self.min)
        };
        part.clamp(0.0, 1.0)
    }

    pub fn value(self, part: f32) -> f32 {
        if self.logarithmic {
            self.min * (self.max / self.min).powf(part)
        } else {
            self.min + (self.max - self.min) * part
        }
    }
}

/// Far enough from where Init has it to call it moved.
pub fn moved(at: f32, init: f32) -> bool {
    (at - init).abs() > 0.002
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
    dial: &Dial,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(dial.cell, Sense::click_and_drag());

    let travel = Travel {
        min,
        max,
        logarithmic,
    };
    let to_t = |v: f32| travel.of(v);
    let from_t = |t: f32| travel.value(t);

    if response.double_clicked() {
        *value = default;
        response.mark_changed();
    } else if response.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let sensitivity = if fine { 0.0015 } else { 0.006 };
        let dy = response.drag_delta().y;
        if dy != 0.0 {
            *value = from_t((to_t(*value) - dy * sensitivity).clamp(0.0, 1.0));
            response.mark_changed();
        }
    }
    let scroll = wheel_travel(ui, &response);
    if scroll != 0.0 {
        let fine = ui.input(|i| i.modifiers.shift);
        let sensitivity = if fine { 0.0004 } else { 0.0015 };
        *value = from_t((to_t(*value) + scroll * sensitivity).clamp(0.0, 1.0));
        response.mark_changed();
    }

    let response = response.on_hover_cursor(CursorIcon::ResizeVertical);
    let engaged = response.hovered() || response.dragged();

    let painter = ui.painter();
    let center = pos2(rect.center().x, rect.top() + dial.center);
    let angle = |t: f32| (135.0 + 270.0 * t).to_radians();
    let t = to_t(*value);
    let worn = moved(t, to_t(default));
    let groove = (dial.groove * 0.1).max(4.4);
    arc(
        painter,
        center,
        dial.groove,
        angle(0.0),
        angle(1.0),
        Stroke::new(groove, INSET),
    );
    let from = if min < 0.0 { to_t(0.0) } else { 0.0 };
    if (t - from).abs() > 0.004 {
        let color = match (worn, engaged) {
            (true, false) => TOUCH,
            (true, true) => TOUCH_HI,
            (false, false) => DULL,
            (false, true) => TXT_LOW,
        };
        let stroke = Stroke::new(groove * 0.55, color);
        arc(painter, center, dial.groove, angle(from), angle(t), stroke);
    }
    cap(ui, center, dial.cap, worn);
    pointer(painter, center, dial.cap, angle(t), worn);
    dial.letter(painter, rect, label, &fmt(*value), worn, engaged);

    response
}

/// An envelope as its curve, with points to drag: the attack's end, the
/// decay's end, the sustain, the release's end. `turned` is how far round the
/// attack, decay, sustain and release knobs stand, and each time is as wide
/// as its knob is far round: to scale, 5 ms beside 2 s would be a line.
/// Shift for fine control, double-click puts a point back. Returns whether a
/// point has moved.
pub fn contour(
    ui: &mut egui::Ui,
    size: Vec2,
    circuit: CircuitModel,
    turned: &mut [f32; 4],
    init: [f32; 4],
) -> bool {
    // The width each part has with its knob at the end; the held note's is fixed
    const PARTS: [f32; 4] = [0.28, 0.28, 0.12, 0.32];
    // Which knobs a point turns: sideways, and up or down
    const TURNS: [(Option<usize>, Option<usize>); 4] = [
        (Some(0), None),
        (Some(1), Some(2)),
        (None, Some(2)),
        (Some(3), None),
    ];
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let inner = rect.shrink2(vec2(16.0, 14.0));
    let part = |i: usize| PARTS[i] * inner.width();

    // Where the points are, from the left, and the level at any place
    let places = |[attack, decay, _, release]: [f32; 4]| {
        let peak = part(0) * attack;
        let settled = peak + part(1) * decay;
        let let_go = settled + part(2);
        [peak, settled, let_go, let_go + part(3) * release]
    };
    let level = |turned: [f32; 4], x: f32| {
        let [peak, settled, let_go, end] = places(turned);
        let way = |from: f32, to: f32| (x - from) / (to - from).max(1.0);
        let held = |way: f32| turned[2] + (1.0 - turned[2]) * fall_curve(way);
        if x < peak {
            attack_curve(circuit, way(0.0, peak))
        } else if x < let_go {
            held(way(peak, settled))
        } else {
            turned[2] * fall_curve(way(let_go, end))
        }
    };
    let at = |x: f32, level: f32| pos2(inner.left() + x, inner.bottom() - level * inner.height());
    let points = |turned: [f32; 4]| places(turned).map(|x| at(x, level(turned, x)));

    let nearest = |to: Pos2| {
        let far = points(*turned).map(|point| point.distance_sq(to));
        (0..4).min_by(|&a, &b| far[a].total_cmp(&far[b])).unwrap()
    };
    let id = response.id.with("held");
    let (from, fine) = ui.input(|i| (i.pointer.press_origin(), i.modifiers.shift));
    if let (true, Some(from)) = (response.drag_started(), from) {
        ui.data_mut(|d| d.insert_temp(id, nearest(from)));
    }
    let held = if response.dragged() {
        ui.data(|d| d.get_temp::<usize>(id))
    } else {
        response.hover_pos().map(nearest)
    };
    let before = *turned;
    if let Some(point) = held {
        let (across, up) = TURNS[point];
        let step = response.drag_delta() * if fine { 0.25 } else { 1.0 };
        for (knob, step) in [
            (across, step.x / part(point)),
            (up, -step.y / inner.height()),
        ] {
            let Some(knob) = knob else { continue };
            if response.double_clicked() {
                turned[knob] = init[knob];
            } else if response.dragged() {
                turned[knob] = (turned[knob] + step).clamp(0.0, 1.0);
            }
        }
    }
    response
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text("drag a point · shift for fine · double-click resets");

    let painter = ui.painter();
    well(painter, rect);
    let worn = |knob: usize| moved(turned[knob], init[knob]);
    let color = if (0..4).any(worn) { TOUCH } else { DULL };
    // The curve every 1.5 points, and at the corners between
    let steps = (inner.width() / 1.5) as usize;
    let mut across: Vec<f32> = (0..=steps).map(|i| i as f32 * 1.5).collect();
    across.extend(places(*turned));
    across.sort_by(f32::total_cmp);
    let mut line = vec![at(0.0, 0.0)];
    line.extend(across.iter().map(|&x| at(x, level(*turned, x))));
    let mut under = Mesh::default();
    for (i, point) in line.iter().enumerate() {
        let depth = (inner.bottom() - point.y) / inner.height();
        under.colored_vertex(*point, color.gamma_multiply(0.04 + 0.18 * depth));
        under.colored_vertex(pos2(point.x, inner.bottom()), color.gamma_multiply(0.04));
        if i > 0 {
            let n = 2 * i as u32;
            under.add_triangle(n - 2, n - 1, n);
            under.add_triangle(n, n - 1, n + 1);
        }
    }
    painter.add(Shape::mesh(under));
    painter.add(Shape::line(line, Stroke::new(1.8_f32, color)));
    for (i, point) in points(*turned).into_iter().enumerate() {
        let (across, up) = TURNS[i];
        let worn = [across, up].into_iter().flatten().any(worn);
        let (radius, ring) = if held == Some(i) {
            (5.5, TXT)
        } else {
            (3.5, INSET)
        };
        let fill = if worn { TOUCH_HI } else { TXT_LOW };
        painter.circle(point, radius, fill, Stroke::new(1.2_f32, ring));
    }
    *turned != before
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
    let inner = rect.shrink2(rect.size() * vec2(0.24, 0.27));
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

/// A row of `count` keys in a well, of which one is in: polished brass.
/// `picture` draws what stands on each. Returns the key that was pushed in,
/// and the response of all of them together.
pub fn keys(
    ui: &mut egui::Ui,
    rect: Rect,
    count: usize,
    now: Option<usize>,
    worn: bool,
    picture: impl Fn(&egui::Painter, Rect, usize, Color32),
) -> (Option<usize>, egui::Response) {
    let painter = ui.painter();
    well(painter, rect);
    let row = rect.shrink(2.0);
    let width = row.width() / count as f32;
    let mut pushed = None;
    let mut row_response = ui.interact(rect, ui.id().with("row"), Sense::hover());
    for i in 0..count {
        let corner = row.min + vec2(width * i as f32, 0.0);
        let key = Rect::from_min_size(corner, vec2(width, row.height()));
        let response = ui.interact(key, ui.id().with(i), Sense::click());
        let is_in = now == Some(i);
        if response.clicked() && !is_in {
            pushed = Some(i);
        }
        if is_in {
            push_key(painter, key, worn);
        }
        let color = match (is_in, response.hovered()) {
            (true, _) if worn => TOUCH_INK,
            (true, _) => TXT,
            (false, true) => WELL_TXT_HOVER,
            (false, false) => WELL_TXT,
        };
        picture(painter, key, i, color);
        row_response |= response;
    }
    (pushed, row_response)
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
    dial: &Dial,
) -> (Option<usize>, egui::Response) {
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

    let response = response.on_hover_cursor(CursorIcon::ResizeVertical);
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

    ((next != selected).then_some(next), response)
}

/// Full scale of the gain-reduction meter, dB.
pub const GR_METER_FULL_DB: f32 = 20.0;

/// The gain-reduction meter: how far the bus compressor turns the mix down,
/// in decibels, zero at the right.
pub fn gr_meter(painter: &egui::Painter, rect: Rect, needle_db: f32, lit: bool) {
    let size = rect.width() / 132.0;
    let font = |points: f32| FontId::proportional((points * size).max(12.0));
    painter.text(
        rect.center_top() - vec2(0.0, 5.0 * size),
        Align2::CENTER_BOTTOM,
        "Gain reduction",
        font(13.0),
        TXT_LOW,
    );
    painter.text(
        rect.center_bottom() + vec2(0.0, 4.0 * size),
        Align2::CENTER_TOP,
        // Not "-0.0" while it rests
        format!("{:.1} dB", 0.0 - (needle_db.max(0.0) * 10.0).round() / 10.0),
        font(13.0),
        TXT_LOW,
    );
    well(painter, rect);
    let painter = painter.with_clip_rect(rect.shrink(1.0));

    // The movement pivots below the window, as behind a real meter face
    let pivot = rect.center_bottom() + vec2(0.0, 38.0 * size);
    let half_throw = 40.0_f32.to_radians();
    let up = -std::f32::consts::FRAC_PI_2;
    let angle_of =
        |db: f32| up + half_throw - 2.0 * half_throw * (db / GR_METER_FULL_DB).clamp(-0.02, 1.02);
    let at = |db: f32, r: f32| pivot + Vec2::angled(angle_of(db)) * r * size;

    // The scale: an arc, a tick every 2 dB, legends every 4
    let arc: Vec<Pos2> = (0..=40).map(|i| at(i as f32 * 0.5, 78.0)).collect();
    painter.add(Shape::line(arc, Stroke::new(1.0_f32, WELL_LINE)));
    for i in 0..=10 {
        let db = i as f32 * 2.0;
        let major = i % 2 == 0;
        let (long, color) = if major {
            (6.0, WELL_TXT)
        } else {
            (3.5, WELL_LINE)
        };
        let tick = [at(db, 78.0 - long), at(db, 78.0)];
        painter.line_segment(tick, Stroke::new(1.0_f32, color));
        if major {
            let word = painter.layout_no_wrap(format!("{db:.0}"), font(10.5), WELL_TXT);
            let place = Align2::CENTER_CENTER.anchor_size(at(db, 86.5), word.size());
            // In a small meter the letters are large for it: the outer ones
            // move in from the edge
            let room = painter.clip_rect().shrink(0.5);
            let x = place.left().min(room.right() - place.width());
            let corner = pos2(x.max(room.left()), place.top());
            painter.galley(corner, word, WELL_TXT);
        }
    }

    // The needle, with the faint bloom the scope trace carries
    let needle = [at(needle_db, 40.0), at(needle_db, 80.0)];
    let bloom = Stroke::new(3.0 * size, PHOSPHOR.gamma_multiply(0.16));
    painter.line_segment(needle, bloom);
    painter.line_segment(needle, Stroke::new(1.3_f32, PHOSPHOR));

    // Lit while the compressor is in; else dark lamp glass
    let lamp = if lit {
        TOUCH_HI
    } else {
        Color32::from_rgb(0x2c, 0x30, 0x28)
    };
    painter.circle_filled(rect.right_top() + vec2(-9.0, 9.0) * size, 2.5, lamp);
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

/// A dark well cut into the plate, for a picture of something. Its lip lies
/// in shadow on the lamp's side and catches the light on the far one.
pub fn well(painter: &egui::Painter, rect: Rect) {
    let round = CornerRadius::same(if rect.height() > 40.0 { 10 } else { 7 });
    let mut lip = Vec::new();
    path::rounded_rectangle(&mut lip, rect, round.into());
    let light = PathStroke::new_uv(1.4_f32, |bounds, at| {
        let far = (at - bounds.min) / bounds.size();
        match far.x + far.y - 1.0 {
            shade if shade < 0.0 => Color32::from_black_alpha((shade * -200.0) as u8),
            light => LAMPLIGHT.gamma_multiply(light * 0.35),
        }
    });
    painter.rect_filled(rect, round, INSET);
    painter.add(Shape::closed_line(lip, light));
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

    /// Words stand apart in the smallest letters too. The text library puts every
    /// letter on a whole pixel, and a space of two of them is no space.
    #[test]
    fn a_space_is_three_pixels_wide_in_the_smallest_letters() {
        let ctx = egui::Context::default();
        let mut space = 0.0;
        for first in [true, false] {
            let _ = ctx.run(Default::default(), |ctx| {
                if first {
                    dress(ctx);
                }
                space = ctx.fonts(|f| f.glyph_width(&FontId::proportional(12.0), ' '));
            });
        }
        assert!(space.round() >= 3.0, "{space}");
    }

    #[test]
    fn a_wide_panel_stretches_its_plate() {
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            let most = ctx.input(|i| i.max_texture_side);
            let plate = Plate::paint(ctx, [most + 100, 40]);
            assert_eq!(plate.texture.size(), [most, 40]);
            // or the window would paint it again and again
            assert_eq!(plate.size, [most + 100, 40]);
        });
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
                    knob(
                        ui,
                        "K",
                        &mut value,
                        0.0,
                        1.0,
                        0.5,
                        false,
                        |v| v.to_string(),
                        &SMALL_DIAL,
                    );
                });
            });
        }
        value - 0.5
    }

    /// Dragging the points of an envelope turns the knobs under them, and no
    /// others; a double-click puts them back.
    #[test]
    fn the_points_of_an_envelope_turn_its_knobs() {
        const INIT: [f32; 4] = [0.5; 4];
        // The curve's room in a 428 x 128 picture is 396 x 100 at 16, 14
        let held = pos2(16.0 + 0.28 * 396.0, 14.0 + 50.0);
        let ctx = egui::Context::default();
        let (mut turned, mut time) = (INIT, 0.0);
        let mut frame = |events: Vec<Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 200.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let frame = egui::Frame::NONE;
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                    contour(
                        ui,
                        vec2(428.0, 128.0),
                        CircuitModel::Moog,
                        &mut turned,
                        INIT,
                    );
                });
            });
            turned
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let there = held + vec2(30.0, -20.0);
        frame(vec![Event::PointerMoved(held)]);
        frame(vec![button(held, true)]);
        frame(vec![Event::PointerMoved(there)]);
        let [attack, decay, sustain, release] = frame(vec![button(there, false)]);
        assert_eq!([attack, release], [0.5; 2]);
        assert!(
            (decay - 0.5 - 30.0 / (0.28 * 396.0)).abs() < 0.01,
            "{decay}"
        );
        assert!((sustain - 0.7).abs() < 0.01, "{sustain}");

        // Long enough for this not to count as one more click
        for _ in 0..20 {
            frame(vec![]);
        }
        for pressed in [true, false, true, false] {
            frame(vec![button(there, pressed)]);
        }
        assert_eq!(frame(vec![]), INIT);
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
                            knob(
                                ui,
                                "K",
                                &mut value,
                                0.0,
                                1.0,
                                0.5,
                                false,
                                |v| v.to_string(),
                                &SMALL_DIAL,
                            );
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
