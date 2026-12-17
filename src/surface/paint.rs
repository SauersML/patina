// How the song looks: copper under the patina where it sounds, and its notes on it.
//
// There is one way to draw it. `View::z` goes from 0, the whole song, to 1, close
// up, and every size goes with it; a note's name is there as soon as the note is
// thick enough to hold it. The lamp and the metals are the panel's (metal.rs).

use super::band::{blur, loudest, Band, Body, Score};
use crate::metal::{clouds, lerp, mix, rgb, speck, Rgb};
use eframe::egui::{epaint::Vertex, pos2, vec2, Color32, Mesh, Pos2, Rect, TextureId};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

/// A metal in shade, in light and in glare.
pub(super) type Metal = [u32; 3];
pub(super) const COPPER: Metal = [0x482618, 0xA9643A, 0xF0A066];
/// A note at rest, in your hand, and while it sounds. (Pale green light is always sound on
/// this panel, and warm light your hand. The others' colours are in others.rs.)
pub(super) const REST: Metal = [0x8F7142, 0xE4D09F, 0xFFFDF2];
pub(super) const BRASS: Metal = [0xC8861F, 0xFFC94F, 0xFFF3C4];
pub(super) const SOUND: Metal = [0x5FA98C, 0xB6F5DA, 0xF4FFFA];
/// The green that has grown up to the copper's edge.
const RIM: u32 = 0x7DB5A2;

/// Left of the song, right of it, over it (the names of its parts) and under it.
pub(super) const LEFT: f32 = 92.0;
pub(super) const RIGHT: f32 = 40.0;
pub(super) const OVER: f32 = 92.0;
pub(super) const UNDER: f32 = 36.0;

/// Sizes from afar and close up, in points: from track to track, a semitone, a
/// band at loudness 1, a note struck as hard as can be. From afar they are for
/// lanes this wide and shrink or grow with them.
const LANE: [f32; 2] = [62.0, 262.0];
const SEMI: [f32; 2] = [1.6, 8.6];
const THICK: [f32; 2] = [44.0, 226.0];
const NOTE: [f32; 2] = [6.6, 42.0];
/// So much of a lane its notes may lie over or under its middle.
const REACH: f32 = 0.42;
/// With notes so many semitones from its middle a band needs no smaller ones, at any
/// distance; and half a lane is so much more than its notes may lie over.
pub(super) const ROOM: f64 = (REACH * LANE[1] / SEMI[1]) as f64;
pub(super) const LANE_PER_REACH: f64 = 0.5 / REACH as f64;
/// The widest lane from afar.
const MOST_LANE: f32 = 112.0;
/// The sizes from afar are for beats this wide.
const FAR_BEAT: f32 = 8.55;
/// Close up a beat is at least so wide.
const NEAR_BEAT: f64 = 104.0;
/// One can go so much closer still; then only time grows.
const CLOSER: f64 = 4.0;
/// So much more than a round is in view with it, if the song has more.
const BEHIND_ROUND: f64 = 1.25;
/// So much shows of a note that isn't heard.
pub(super) const UNHEARD: f32 = 0.3;
/// A wake is at most so long, from afar and close up.
const WAKE: [f32; 2] = [46.0, 150.0];
/// A drum is a little thicker than a note.
const DRUM: f32 = 1.35;

/// The song that the sizes are for: so many beats, so many lanes. It gets longer under
/// somebody's hands, and what one looks at stays as large as it was until one goes closer
/// or further away oneself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Extent {
    pub end: f64,
    pub lanes: usize,
}

impl Extent {
    pub fn of(score: &Score) -> Extent {
        Extent { end: score.last.min(BEHIND_ROUND * score.end), lanes: score.bands.len().max(1) }
    }
}

/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub field: Rect,
    /// The beat at the left edge, and points per beat.
    pub from: f64,
    pub zoom: f64,
    /// From afar 0, close up 1.
    pub z: f32,
    /// The middle of the upper lane, and from one lane to the next.
    pub top: f32,
    pub lane: f32,
    pub semi: f32,
    pub thick: f32,
    pub note: f32,
    /// A pixel.
    pub px: f32,
}

/// How close one can be, as the logarithm of how much larger than the whole song.
pub(super) fn closest(field: Rect, end: f64) -> f64 {
    let whole = whole(field, end);
    (near(whole) * CLOSER / whole).ln()
}

/// Points per beat when the whole song is in view.
fn whole(field: Rect, end: f64) -> f64 {
    ((field.width() - LEFT - RIGHT).max(100.0) as f64) / end
}

fn near(whole: f64) -> f64 {
    NEAR_BEAT.max(3.0 * whole)
}

impl View {
    /// `closer` is 0 with the whole song in view. Its place comes from `go`.
    pub fn new(field: Rect, extent: Extent, closer: f64, px: f32) -> View {
        let whole = whole(field, extent.end);
        let z = (closer / (near(whole) / whole).ln()).clamp(0.0, 1.0) as f32;
        let far = ((field.height() - OVER - UNDER) / extent.lanes as f32).clamp(4.0, MOST_LANE);
        let k = far / LANE[0];
        // Lanes are as high as the window lets them. A note grows with them only as far as
        // a beat is wide, or a short one would be thicker than long
        let fine = k.min((k * whole as f32 / FAR_BEAT).sqrt());
        // (what is large from afar isn't smaller close up)
        let between = |[a, b]: [f32; 2], k: f32| (a * k) * (b.max(a * k) / (a * k)).powf(z);
        View {
            field,
            from: 0.0,
            zoom: whole * closer.exp(),
            z,
            top: 0.0,
            lane: between(LANE, k),
            semi: between(SEMI, fine),
            thick: between(THICK, k),
            note: between(NOTE, fine),
            px,
        }
    }

    /// Show this place, or the nearest that is in the song. A song that others have made
    /// longer or higher may lie `loose` points from its middle.
    pub fn go(&mut self, from: f64, top: f32, loose: f32, score: &Score) {
        let (left, right) = (-LEFT as f64 / self.zoom, score.last + RIGHT as f64 / self.zoom);
        self.from = from.min(right - self.field.width() as f64 / self.zoom).max(left);
        // From afar the song lies in the middle. Close up any note can come there, so
        // that what one goes closer to stays under the pointer
        let all = self.lane * score.bands.len().max(1) as f32;
        let hidden = 0.5 * (all - (self.field.height() - OVER - UNDER)).max(0.0);
        let room = hidden.max(self.z * (0.5 * (all - self.lane) + REACH * self.lane)).max(loose);
        let rest = self.rest(score);
        self.top = top.clamp(rest - room, rest + room);
    }

    /// The upper lane's middle with the song in the middle of the window.
    pub fn rest(&self, score: &Score) -> f32 {
        let all = self.lane * score.bands.len().max(1) as f32;
        0.5 * (self.field.top() + OVER + self.field.bottom() - UNDER - all + self.lane)
    }

    pub fn x(&self, beat: f64) -> f32 {
        self.field.left() + ((beat - self.from) * self.zoom) as f32
    }
    pub fn beat(&self, x: f32) -> f64 {
        self.from + (x - self.field.left()) as f64 / self.zoom
    }
    pub fn lane_y(&self, lane: usize) -> f32 {
        self.top + lane as f32 * self.lane
    }
    /// The lane at a height, if there is one.
    pub fn lane_at(&self, y: f32, score: &Score) -> usize {
        let at = ((y - self.top) / self.lane).round().max(0.0) as usize;
        at.min(score.bands.len().saturating_sub(1))
    }
    /// A semitone on this band: a track with a wide range stays in its lane, and drums
    /// lie across the whole band.
    pub fn semi_of(&self, band: &Band) -> f32 {
        let reach = band.reach.max(1.0) as f32;
        if band.drums {
            let half = 0.5 * self.thick * band.loudest(self.z);
            return (half - 0.5 * DRUM * self.note).max(0.3 * half) / reach;
        }
        self.semi.min(REACH * self.lane / reach)
    }

    /// Above this height there are only the names of the parts.
    pub fn edge(&self) -> f32 {
        self.field.top() + 0.75 * OVER
    }

    /// The band's middle at a beat, and half its thickness.
    pub fn band(&self, band: &Band, lane: usize, beat: f64) -> (f32, f32) {
        let middle = self.lane_y(lane) - band.bend(beat) * self.semi_of(band);
        (middle, 0.5 * self.thick * band.loud(beat, self.z))
    }

    /// The height a note lies at. From afar a chord lies closer together where its band is
    /// thin. (A drum stays in its row, and the band makes way for it: `Edges`.)
    pub fn y(&self, band: &Band, lane: usize, b: &Body) -> f32 {
        let semi = self.semi_of(band);
        let high = |high: f64| self.lane_y(lane) - (high - band.middle) as f32 * semi;
        let y = high(b.high);
        if self.z >= 1.0 || band.drums || !band.hears(b) {
            return y;
        }
        let (middle, half) = self.band(band, lane, b.beat + (0.5 * (b.end - b.beat)).min(2.0));
        let most = (high(b.chord.0) - middle).abs().max((high(b.chord.1) - middle).abs());
        let on_it = (0.78 * half / most.max(0.01)).min(1.0);
        middle + (y - middle) * lerp(on_it, 1.0, self.z)
    }

    /// How thick a note is where it is struck.
    pub fn struck(&self, b: &Body) -> f32 {
        b.vel.clamp(0.0, 1.0) * self.note * if b.tail.is_some() { DRUM } else { 1.0 }
    }

    /// Where a note is taken: all of it, also where it has grown thin.
    pub fn around(&self, band: &Band, lane: usize, b: &Body) -> Rect {
        let (left, y) = (self.x(b.beat), self.y(band, lane, b));
        let right = left + self.width(b);
        Rect::from_x_y_ranges(left..=right, y - 0.5 * self.struck(b)..=y + 0.5 * self.struck(b))
    }

    fn width(&self, b: &Body) -> f32 {
        match b.tail {
            // A drop, as long as it rings. From afar it leaves room for the next
            Some(tail) => {
                let most = 2.0 * ((b.end - b.beat) * self.zoom) as f32;
                ((26.0 * tail).clamp(1.1, 6.0) * self.note / NOTE[0]).min(most).max(1.1)
            }
            None => (((b.end - b.beat) * self.zoom) as f32).max(1.0),
        }
    }

    /// A note's outline: as thick at its start as it is struck, and from there evenly
    /// down to where its envelope is when it is let go. A slow attack rises out of the
    /// metal.
    pub fn form(&self, band: &Band, lane: usize, b: &Body, score: &Score) -> Form {
        let (x, y, wide) = (self.x(b.beat), self.y(band, lane, b), self.width(b));
        let r = 0.5 * self.struck(b);
        let mut form = Form { y, r, rows: Vec::with_capacity(20), tail: Vec::new() };
        let fine = if r < 4.0 { 2 } else { 6 };
        let shows = if band.hears(b) { 1.0 } else { UNHEARD };
        let mut add = |run: f32, half: f32, there: f32| form.rows.push([x + run, half, shows * there]);
        if b.tail.is_some() {
            for i in 0..=2 * fine {
                let along = 1.0 - (FRAC_PI_2 * (i as f32 / fine as f32)).cos();
                add(0.5 * wide * along, r * (1.0 - (along - 1.0).powi(2)).max(0.0).sqrt(), 1.0);
            }
            return form;
        }
        let (struck, off) = (score.time.secs(b.beat), score.time.secs(b.end));
        let held = off - struck;
        let last = (r * band.envelope.level(held - 1e-4, held) as f32).clamp(0.4_f32.min(r), r.max(0.4));
        let body = |run: f32| last + (r - last) * (1.0 - (run / wide).clamp(0.0, 1.0)).powf(1.6);
        let round = last.min(0.5 * wide);
        let slow = self.x(score.time.beat(struck + band.envelope.attack)) - x;
        let (front, high, bright) = if slow < r {
            let front = r.min(0.5 * wide);
            for i in 0..=fine {
                let (sin, cos) = (FRAC_PI_2 * i as f32 / fine as f32).sin_cos();
                let run = front * (1.0 - cos);
                add(run, sin * body(run), 1.0);
            }
            (front, body(front), 1.0)
        } else {
            let front = slow.min(wide - round);
            let level = |run: f32| band.envelope.level(band.envelope.attack * (run / slow) as f64, f64::INFINITY) as f32;
            // One that ends on its way up goes into its round end as high and as bright as it
            // got, though not so pale that nobody sees it. The less of the way up lies in the
            // round end, the more it looks like all others, so that nothing jumps under a hand
            // that pulls at it
            let high = lerp(body(front), last, ((slow - front) / round).min(1.0));
            let bright = level(slow.min(wide)).powf(1.3).max(0.4);
            for i in 0..=8 {
                let run = front * i as f32 / 8.0;
                let level = level(run) / level(front);
                add(run, level * body(run) * (high / body(front)), bright * level.powf(1.3));
            }
            (front, high, bright)
        };
        // (between its ends a row every four points is enough. In a short note one end begins
        // where the other stops, and with a step if that has another height)
        let room = wide - round - front;
        let between = if r - last > 0.5 { (room / 4.0).ceil().clamp(0.0, 3.0) as usize } else { 0 };
        for i in 1..=between {
            let run = lerp(front, wide - round, i as f32 / (between + 1) as f32);
            add(run, body(run), 1.0);
        }
        for i in usize::from(room < 0.1 && (high - last).abs() < 0.1)..=fine {
            let (sin, cos) = (FRAC_PI_2 * i as f32 / fine as f32).sin_cos();
            add(wide - round * (1.0 - sin), last * cos, bright);
        }
        // What still sounds after it
        if r > 5.0 && band.hears(b) {
            for i in 0..=8 {
                let secs = off + band.envelope.release * i as f64 / 8.0;
                let level = band.envelope.level(secs - struck, held) as f32;
                let x = self.x(score.time.beat(secs));
                let (high, there) = (0.8 * r * level, 0.38 * level);
                if i == 0 {
                    // (it begins under the round end. Through a pale one that would be seen, so
                    // there it comes up only towards the end)
                    form.tail.push([x - round, high, there * bright.powi(8)]);
                }
                if i > 0 || bright < 1.0 {
                    form.tail.push([x, high, there]);
                }
            }
        }
        form
    }
}

pub(super) struct Form {
    pub y: f32,
    /// Half as thick as it is struck.
    pub r: f32,
    /// From left to right: where, half its thickness there, and how much of it shows.
    pub rows: Vec<[f32; 3]>,
    tail: Vec<[f32; 3]>,
}

impl Form {
    pub fn left(&self) -> f32 {
        self.rows.first().map_or(0.0, |row| row[0])
    }
    pub fn right(&self) -> f32 {
        self.rows.last().map_or(0.0, |row| row[0])
    }
    /// Once around it.
    pub fn outline(&self) -> Vec<Pos2> {
        let over = self.rows.iter().map(|row| pos2(row[0], self.y - row[1]));
        over.chain(self.rows.iter().rev().map(|row| pos2(row[0], self.y + row[1]))).collect()
    }
}

/// The plate, `texture`, under the lamp that shines on the copper too. The song lies
/// on it.
pub(super) fn plate(texture: TextureId, screen: Rect) -> Mesh {
    let rows = (0..=16).map(|i| (lerp(screen.top(), screen.bottom(), i as f32 / 16.0), 1.0));
    rows_of_plate(texture, screen, rows)
}

/// The plate once more, over what goes under the names of the parts and fades there.
pub(super) fn upper_edge(texture: TextureId, screen: Rect) -> Mesh {
    let rows = [(0.0, 1.0), (0.66, 1.0), (0.74, 0.8), (0.86, 0.3), (0.96, 0.0)];
    rows_of_plate(texture, screen, rows.into_iter().map(|(v, there)| (screen.top() + v * OVER, there)))
}

/// Rows of the plate: at which height, and how much of it shows there.
fn rows_of_plate(texture: TextureId, screen: Rect, rows: impl Iterator<Item = (f32, f32)>) -> Mesh {
    const FIELDS: u32 = 16;
    let light = Light { screen, lamps: &[] };
    let mut mesh = Mesh::with_texture(texture);
    for (i, (y, there)) in rows.enumerate() {
        for k in 0..=FIELDS {
            let u = k as f32 / FIELDS as f32;
            let pos = pos2(lerp(screen.left(), screen.right(), u), y);
            let uv = pos2(u, (y - screen.top()) / screen.height());
            mesh.vertices.push(Vertex { pos, uv, color: light.on(pos, [0.93; 3], there) });
            if i > 0 && k > 0 {
                let here = i as u32 * (FIELDS + 1) + k;
                let over = here - FIELDS - 1;
                mesh.add_triangle(over - 1, over, here - 1);
                mesh.add_triangle(here - 1, over, here);
            }
        }
    }
    mesh
}

/// Somebody's light on the plate.
#[derive(Clone, Copy)]
pub(super) struct Lamp {
    pub at: Pos2,
    pub reach: f32,
    pub color: u32,
    pub strength: f32,
}

/// Everything that shines on the song: the room's lamp, and people's.
pub(super) struct Light<'a> {
    pub screen: Rect,
    pub lamps: &'a [Lamp],
}

impl Light<'_> {
    fn at(&self, at: Pos2) -> Shine {
        let part = (at - self.screen.min) / self.screen.size();
        let far = ((part.x - 0.34) / 0.95).powi(2) + ((part.y - 0.22) / 1.1).powi(2);
        let mut lamps = [0.0; 3];
        for lamp in self.lamps {
            let far = (at - lamp.at).length_sq() / (lamp.reach * lamp.reach);
            if far < 4.0 {
                let light = lamp.strength * (-1.6 * far).exp();
                lamps = std::array::from_fn(|c| lamps[c] + light * rgb(lamp.color)[c]);
            }
        }
        Shine { room: 0.62 + 0.5 * (-far).exp(), lamps }
    }

    fn on(&self, at: Pos2, color: Rgb, there: f32) -> Color32 {
        self.at(at).on(color, there)
    }
}

/// The light at one place: the room's, and what the lamps add to it.
#[derive(Clone, Copy)]
struct Shine {
    room: f32,
    lamps: Rgb,
}

impl Shine {
    fn on(&self, color: Rgb, there: f32) -> Color32 {
        paint(std::array::from_fn(|c| color[c] * self.room + self.lamps[c] * (color[c] + 0.035)), there)
    }
}

/// What was painted in the room's light, under a hand's light too.
pub(super) fn lit(mesh: &Arc<Mesh>, light: &Light) -> Arc<Mesh> {
    let near = |v: &Vertex| light.lamps.iter().any(|lamp| (v.pos - lamp.at).length_sq() < 4.0 * lamp.reach * lamp.reach);
    let Some(first) = mesh.vertices.iter().position(near) else { return Arc::clone(mesh) };
    let mut mesh = Mesh::clone(mesh);
    for v in mesh.vertices[first..].iter_mut().filter(|v| near(v)) {
        let [r, g, b, a] = v.color.to_array();
        // (black is a shadow, and what covers nothing is light itself)
        if a > 0 && r.max(g).max(b) > 0 {
            let shine = light.at(v.pos);
            let color = [r, g, b].map(|c| c as f32 / (a as f32 * shine.room));
            v.color = shine.on(color, a as f32 / 255.0);
        }
    }
    Arc::new(mesh)
}

fn paint(color: Rgb, there: f32) -> Color32 {
    // (what is too bright for a screen keeps its hue)
    let most = color.into_iter().fold(1.0, f32::max);
    let color = color.map(|c| c / most);
    let a = there.clamp(0.0, 1.0);
    let [r, g, b] = color.map(|c| (c.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8);
    Color32::from_rgba_premultiplied(r, g, b, (a * 255.0 + 0.5) as u8)
}

/// A strip of metal, laid from left to right in columns of `N` points.
struct Strip<'m> {
    mesh: &'m mut Mesh,
    before: Option<u32>,
}

impl Strip<'_> {
    fn on(mesh: &mut Mesh) -> Strip<'_> {
        Strip { mesh, before: None }
    }

    fn column<const N: usize>(&mut self, x: f32, points: [(f32, Color32); N]) {
        self.lay(x, points.into_iter());
    }

    fn lay(&mut self, x: f32, points: impl Iterator<Item = (f32, Color32)>) {
        self.row(points.map(|(y, color)| (pos2(x, y), color)));
    }

    fn row(&mut self, points: impl Iterator<Item = (Pos2, Color32)>) {
        let first = self.mesh.vertices.len() as u32;
        points.for_each(|(at, color)| self.mesh.colored_vertex(at, color));
        let count = self.mesh.vertices.len() as u32 - first;
        if let Some(before) = self.before {
            for i in 0..count.saturating_sub(1) {
                let (a, b) = (before + i, first + i);
                self.mesh.add_triangle(a, b, a + 1);
                self.mesh.add_triangle(a + 1, b, b + 1);
            }
        }
        self.before = Some(first);
    }

    fn cut(&mut self) {
        self.before = None;
    }
}

/// The metal's own drawing at a place that belongs to the song. It neither swims
/// when one goes closer nor grows with it: it is drawn in two sizes, and one fades
/// into the other.
struct Grain {
    scale: f32,
    fade: f32,
}

impl Grain {
    fn of(view: &View) -> Grain {
        let octave = (view.zoom as f32 / FAR_BEAT).max(1e-3).log2();
        Grain { scale: octave.floor().exp2(), fade: octave.fract().rem_euclid(1.0) }
    }

    /// `of` a place `x` (beats) and `y` (points under the lane's middle).
    fn at(&self, view: &View, x: f64, y: f32, of: impl Fn(f32, f32) -> f32) -> f32 {
        let (x, y) = (x as f32 * FAR_BEAT * self.scale, y * self.scale * FAR_BEAT / view.zoom as f32);
        lerp(of(x, y), of(2.0 * x, 2.0 * y), self.fade)
    }
}

/// A band is drawn in columns, so many points apart.
const ACROSS: f32 = 4.0;

/// The upper and the lower edge of a band.
pub(super) struct Edges(Vec<[f32; 2]>);

impl Edges {
    /// As far apart as the track is loud, and so far that all its notes lie on it.
    pub fn of(view: &View, band: &Band, lane: usize) -> Edges {
        // (so softly, in columns, the edge makes way for a note; and so early, that it is
        // out of its way where the note begins)
        let soft = lerp(5.0, 22.0, view.z) / ACROSS;
        let early = (2.3 * soft).ceil() as usize;
        let beside = 3 * early;
        let left = view.field.left() - beside as f32 * ACROSS;
        let count = (view.field.width() / ACROSS).ceil() as usize + 1 + 2 * beside;
        let level = |i: usize| {
            let (middle, half) = view.band(band, lane, view.beat(left + i as f32 * ACROSS));
            [middle - half, middle + half]
        };
        let mut edges: Vec<[f32; 2]> = (0..count).map(level).collect();
        let mut more = [vec![0.0f32; count], vec![0.0f32; count]];
        let pad = lerp(1.2, 5.0, view.z);
        for b in band.bodies.iter().filter(|b| b.end > b.beat && band.hears(b)) {
            let (from, to) = ((view.x(b.beat) - left) / ACROSS, (view.x(b.end) - left) / ACROSS);
            if to < 0.0 || from > (count - 1) as f32 {
                continue;
            }
            let r = view.around(band, lane, b);
            let to = ((r.right() - left) / ACROSS).ceil() as usize;
            for i in from.max(0.0) as usize..=to.min(count - 1) {
                more[0][i] = more[0][i].max(edges[i][0] - r.top() + pad);
                more[1][i] = more[1][i].max(r.bottom() + pad - edges[i][1]);
            }
        }
        let [up, down] = more.map(|more| blur(loudest(&more, early), soft as f64));
        for (i, edge) in edges.iter_mut().enumerate() {
            *edge = [edge[0] - up[i], edge[1] + down[i]];
        }
        Edges(edges[beside..count - beside].to_vec())
    }

    /// The edges at `x`.
    pub fn at(&self, view: &View, x: f32) -> [f32; 2] {
        let i = ((x - view.field.left()) / ACROSS).round().max(0.0) as usize;
        self.0.get(i.min(self.0.len().saturating_sub(1))).copied().unwrap_or([0.0; 2])
    }

    /// The highest place in view, if there is any copper.
    pub fn top(&self) -> Option<f32> {
        self.0.iter().filter(|edge| edge[1] - edge[0] > 2.0).map(|edge| edge[0]).reduce(f32::min)
    }
}

/// The copper that shows where a track sounds.
pub(super) fn band(mesh: &mut Mesh, view: &View, light: &Light, edges: &Edges, lane: usize) {
    // (so many points from row to row)
    const DOWN: f32 = 11.0;
    let k = lerp(1.0, 1.7, view.z);
    let grain = Grain::of(view);
    let seed = 31.0 * lane as f32;
    let lane_y = view.lane_y(lane);
    let most = edges.0.iter().map(|edge| edge[1] - edge[0]).fold(0.0, f32::max);
    // Each column has as many rows, so that they join
    let rows = ((most / DOWN).ceil() as usize).clamp(2, 24);

    let columns: Vec<_> = (0..)
        .zip(&edges.0)
        .map(|(i, &[top, bottom])| {
            let x = view.field.left() + i as f32 * ACROSS;
            let beat = view.beat(x);
            let half = 0.5 * (bottom - top);
            let rough = |side: f32| {
                let edge = |x: f32, y: f32| clouds(x / 24.0 + 40.0, y / 14.0 + side + seed, 2) - 0.5;
                2.0 * grain.at(view, beat, 0.0, edge) * (half / 4.0).min(1.0)
            };
            (x, beat, top - rough(3.0), bottom + rough(9.0), half)
        })
        .collect();

    let mut rim = Strip::on(mesh);
    for &(x, _, top, bottom, half) in &columns {
        let there = (1.2 * half - 0.6).clamp(0.0, 1.0);
        if there <= 0.0 {
            rim.cut();
            continue;
        }
        let color = |y: f32, a: f32| (y, light.on(pos2(x, y), rgb(RIM), a * there));
        rim.column(x, [color(top - 4.5 * k, 0.0), color(top - k, 0.09), color(top, 0.2), color(bottom, 0.2), color(bottom + k, 0.09), color(bottom + 4.5 * k, 0.0)]);
    }
    let mut copper = Strip::on(mesh);
    for &(x, beat, top, bottom, half) in &columns {
        let there = (1.2 * half - 0.6).clamp(0.0, 1.0);
        if there <= 0.0 {
            copper.cut();
            continue;
        }
        let tone = |y: f32| {
            let round = ((y - 0.5 * (top + bottom)) / half.max(1.0)).clamp(-1.0, 1.0);
            let cloud = grain.at(view, beat, y - lane_y, |x, y| clouds(x / 210.0, y / 120.0 + seed, 3));
            // (the lamp slides over it in broad slanting stripes, as over any brushed metal)
            let sheen = grain.at(view, beat, y - lane_y, |x, y| {
                let slide = (x + 0.7 * y) / 170.0 + 5.0 * lane as f32;
                let (i, part) = (slide.floor(), slide - slide.floor());
                let part = 0.5 - 0.5 * (2.0 * FRAC_PI_2 * part).cos();
                lerp(speck(i as i32, 3), speck(i as i32 + 1, 3), part)
            });
            let tone = 0.40 + 0.34 * (cloud - 0.5) + lerp(0.42, 0.50, view.z) * (sheen - 0.45) - 0.07 * round;
            metal(COPPER, tone.clamp(0.0, 1.0))
        };
        // It lies a little deeper than the patina: dark under the upper edge, and a
        // glint at the lower one
        let edge = (2.6 * k).min(0.4 * (bottom - top));
        let dark = |y: f32, by: f32| tone(y).map(|c| c * (1.0 - by));
        let glint = |y: f32, by: f32| {
            let light = rgb(0xFFCFA0);
            let copper = tone(y);
            std::array::from_fn(|c| copper[c] + by * light[c])
        };
        let on = |y: f32, color: Rgb, a: f32| (y, light.on(pos2(x, y), color, a * there));
        let px = view.px;
        let upper = [on(top - px, dark(top, 0.55), 0.0), on(top + px, dark(top, 0.52), 1.0), on(top + edge, dark(top + edge, 0.1), 1.0)];
        let lower = [
            on(bottom - edge, glint(bottom - edge, 0.02), 1.0),
            on(bottom - px, glint(bottom, 0.10), 1.0),
            on(bottom + px, glint(bottom, 0.10), 0.0),
        ];
        let (a, b) = (top + edge, bottom - edge);
        let inside = (1..rows).map(|i| {
            let y = lerp(a, b, i as f32 / rows as f32);
            on(y, tone(y), 1.0)
        });
        copper.lay(x, upper.into_iter().chain(inside).chain(lower));
    }
}

/// A metal's colour, 0 in shade and 1 in glare.
fn metal(of: Metal, tone: f32) -> Rgb {
    let [dark, middle, bright] = of.map(rgb);
    if tone < 0.5 {
        mix(dark, middle, 2.0 * tone)
    } else {
        mix(middle, bright, 2.0 * tone - 1.0)
    }
}

/// Between two metals.
pub(super) fn blend(a: Metal, b: Metal, t: f32) -> [Rgb; 3] {
    std::array::from_fn(|i| mix(rgb(a[i]), rgb(b[i]), t))
}

/// A note, with its shadow and what still sounds after it.
pub(super) fn note(mesh: &mut Mesh, view: &View, light: &Light, form: &Form, [dark, middle, bright]: [Rgb; 3]) {
    let (y, r, px) = (form.y, form.r, 0.5 * view.px);
    let mut tail = Strip::on(mesh);
    for &[x, half, there] in &form.tail {
        let color = |dy: f32, a: f32| (y + dy, light.on(pos2(x, y), middle, a * there));
        tail.column(x, [color(-half - px, 0.0), color(-0.4 * half, 0.8), color(0.4 * half, 0.8), color(half + px, 0.0)]);
    }
    let low = lerp(0.8, 1.6, view.z);
    if r > 1.4 {
        let mut shadow = Strip::on(mesh);
        for &[x, half, there] in &form.rows {
            let black = |dy: f32, a: f32| (y + low + dy, paint([0.0; 3], 0.45 * a * there * (0.5 * half).min(1.0)));
            let soft = 1.6 * low;
            shadow.column(x, [black(-half - soft, 0.0), black(-0.7 * half, 1.0), black(0.7 * half, 1.0), black(half + soft, 0.0)]);
        }
    }
    let color = |v: f32| {
        if v < 0.0 {
            mix(middle, bright, 0.8 * (-((v + 0.58) / 0.24).powi(2)).exp())
        } else {
            mix(middle, dark, 0.8 * v * v)
        }
    };
    let small = [-1.0, -0.55, 0.1, 1.0].map(|v| (v, color(v)));
    let large = [-1.0, -0.8, -0.58, -0.36, -0.1, 0.4, 0.75, 1.0].map(|v| (v, color(v)));
    let tones: &[(f32, Rgb)] = if r < 4.0 { &small } else { &large };
    // (all of a small note has the light of its middle)
    let one = light.at(pos2(0.5 * (form.left() + form.right()), y));
    let ready: [Color32; 4] = small.map(|(_, tone)| one.on(tone, 1.0));
    let mut metal = Strip::on(mesh);
    for &[x, half, there] in &form.rows {
        let there = there * (2.4 * half).min(1.0);
        let inner = (half - px).max(0.0);
        let shine = if r < 4.0 { one } else { light.at(pos2(x, y)) };
        let edge = |v: f32| std::iter::once((y + v * (half + px), Color32::TRANSPARENT));
        if r < 4.0 && there >= 1.0 {
            let on = small.iter().zip(ready).map(|((v, _), color)| (y + v * inner, color));
            metal.lay(x, edge(-1.0).chain(on).chain(edge(1.0)));
            continue;
        }
        let on = tones.iter().map(|(v, tone)| (y + v * inner, shine.on(*tone, there)));
        metal.lay(x, edge(-1.0).chain(on).chain(edge(1.0)));
    }
}

/// Light that is added to what is there, not laid over it.
fn added(color: u32, strength: f32) -> Color32 {
    let [r, g, b] = rgb(color).map(|c| (c * strength * 255.0).clamp(0.0, 255.0) as u8);
    Color32::from_rgba_premultiplied(r, g, b, 0)
}

/// Behind a note that has moved: light that comes from the beat where it was. From very
/// far it only comes from that side. (It goes on under the note to where that is thickest: a
/// slow attack lets it through.)
pub(super) fn wake(mesh: &mut Mesh, view: &View, form: &Form, from: f64, color: u32, strength: f32) {
    let Some(thickest) = form.rows.iter().max_by(|a, b| a[1].total_cmp(&b[1])) else { return };
    let (to, most) = (thickest[0], lerp(WAKE[0], WAKE[1], view.z));
    let was = view.x(from).clamp(to - most, to + most);
    let mut light = Strip::on(mesh);
    for i in 0..=8 {
        let v = i as f32 / 8.0;
        let half = v * (0.45 * form.r).max(1.2);
        let dark = Color32::TRANSPARENT;
        light.column(lerp(was, to, v), [(form.y - half, dark), (form.y, added(color, v * strength)), (form.y + half, dark)]);
    }
}

/// Light that comes from a note itself, `wide` points around it.
pub(super) fn halo(mesh: &mut Mesh, form: &Form, color: u32, wide: f32, strength: f32) {
    let light = |a: f32| added(color, a * strength);
    let mut inside = Strip::on(mesh);
    for &[x, half, there] in &form.rows {
        inside.column(x, [(form.y - half, light(there)), (form.y + half, light(there))]);
    }
    // And out from its edge, all around
    let edge = form.outline();
    let there: Vec<f32> = form.rows.iter().chain(form.rows.iter().rev()).map(|row| row[2]).collect();
    let count = edge.len();
    let mut around = Strip::on(mesh);
    for i in 0..=count {
        let (at, a) = (edge[i % count], there[i % count]);
        let along = (edge[(i + 1) % count] - edge[(i + count - 1) % count]).normalized();
        let out = wide * vec2(along.y, -along.x);
        around.row([(at, light(a)), (at + 0.4 * out, light(0.4 * a)), (at + out, light(0.0))].into_iter());
    }
}

/// A light's own shine on the plate.
pub(super) fn shine(mesh: &mut Mesh, lamp: &Lamp) {
    const SPOKES: u32 = 28;
    let glow = |far: f32| {
        let a = 0.13 * lamp.strength * (-1.6 * far * far).exp() - 0.13 * lamp.strength * (-1.6_f32 * 3.24).exp();
        let [r, g, b] = rgb(lamp.color).map(|c| (c * a * 255.0).clamp(0.0, 255.0) as u8);
        Color32::from_rgba_premultiplied(r, g, b, 0)
    };
    let first = mesh.vertices.len() as u32;
    mesh.colored_vertex(lamp.at, glow(0.0));
    for ring in 1..=5 {
        let far = 1.8 * ring as f32 / 5.0;
        for i in 0..SPOKES {
            let (sin, cos) = (4.0 * FRAC_PI_2 * i as f32 / SPOKES as f32).sin_cos();
            mesh.colored_vertex(lamp.at + lamp.reach * far * vec2(cos, sin), glow(far));
            let next = (i + 1) % SPOKES;
            let own = first + 1 + (ring - 1) * SPOKES;
            if ring == 1 {
                mesh.add_triangle(first, own + i, own + next);
            } else {
                let inner = own - SPOKES;
                mesh.add_triangle(inner + i, own + i, own + next);
                mesh.add_triangle(inner + i, own + next, inner + next);
            }
        }
    }
}

/// A hair in the metal, where a part or a bar begins.
pub(super) fn seam(mesh: &mut Mesh, x: f32, top: f32, bottom: f32, strength: f32) {
    for (off, color, a) in [(-0.5, 0x000000, 0.55), (0.5, 0xFFE9BE, 0.20)] {
        fading_line(mesh, x + off, top, bottom, 1.0, color, a * strength);
    }
}

/// An upright line that fades away at both ends.
pub(super) fn fading_line(mesh: &mut Mesh, x: f32, top: f32, bottom: f32, wide: f32, color: u32, strength: f32) {
    let mut strip = Strip::on(mesh);
    for x in [x - 0.5 * wide, x + 0.5 * wide] {
        let points = (0..=6).map(|i| {
            let v = i as f32 / 6.0;
            (lerp(top, bottom, v), paint(rgb(color), strength * 4.0 * v * (1.0 - v)))
        });
        strip.lay(x, points);
    }
}
