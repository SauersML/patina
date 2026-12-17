//! What the panel is made of: a verdigris plate and turned metal caps under
//! one warm lamp at the upper left. Painted once with arithmetic, no image
//! files, and from then on only drawn.

use egui::{Color32, ColorImage};

pub(crate) type Rgb = [f32; 3];

/// The plate: bare, and where the green has grown thin or thick.
const PLATE: [u32; 3] = [0x33504a, 0x40625a, 0x2c453f];
/// A cap in shade, in light and in glare: as nobody has touched it, and
/// polished by hands.
const BRONZE: [u32; 3] = [0x161c19, 0x3b443c, 0x8d9482];
const BRASS: [u32; 3] = [0x6b4a1c, 0xc8983f, 0xfff0c4];
/// The lamp's direction, as the angle of a round thing's lit side.
const LAMP: f32 = -2.27;

pub(crate) fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|shift| ((hex >> shift) & 0xff) as f32 / 255.0)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|c| lerp(a[c], b[c], t))
}

/// A fixed random number, 0..1, for every whole place.
pub(crate) fn speck(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

/// Smooth noise around 0.5: `octaves` layers, each twice as fine and half as
/// strong as the one before.
pub(crate) fn clouds(mut x: f32, mut y: f32, octaves: usize) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for _ in 0..octaves {
        let (ix, iy) = (x.floor(), y.floor());
        let [fx, fy] = [x - ix, y - iy].map(|t| t * t * (3.0 - 2.0 * t));
        let at = |dx, dy| speck(ix as i32 + dx, iy as i32 + dy);
        let row = |dy| lerp(at(0, dy), at(1, dy), fx);
        sum += weight * lerp(row(0), row(1), fy);
        total += weight;
        weight *= 0.5;
        (x, y) = (x * 2.0 + 17.0, y * 2.0 + 31.0);
    }
    sum / total
}

/// The front plate, `w` by `h` points: slow clouds of oxide, brushed grain,
/// brightest near the lamp.
pub fn plate(w: usize, h: usize) -> ColorImage {
    // The clouds are slow, so they are worked out every 8 points
    const STEP: usize = 8;
    let (cols, rows) = (w / STEP + 2, h / STEP + 2);
    let oxide: Vec<f32> = (0..cols * rows)
        .map(|i| {
            let (x, y) = ((i % cols * STEP) as f32, (i / cols * STEP) as f32);
            let n = 0.8 * clouds(x / 420.0, y / 420.0, 4) + 0.2 * clouds(x / 60.0, y / 60.0, 3);
            ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 1.0)
        })
        .collect();
    let [bare, thin, thick] = PLATE.map(rgb);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let i = y / STEP * cols + x / STEP;
            let [fx, fy] = [x, y].map(|p| (p % STEP) as f32 / STEP as f32);
            let t = lerp(
                lerp(oxide[i], oxide[i + 1], fx),
                lerp(oxide[i + cols], oxide[i + cols + 1], fx),
                fy,
            );
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let far = ((u - 0.2) * 1.2).powi(2) + (v + 0.15).powi(2);
            let light = 0.54 + 0.46 * (-far).exp();
            // The brush went from left to right
            let stroke = x as f32 / 57.0;
            let brushed = lerp(
                speck(stroke as i32, y as i32),
                speck(stroke as i32 + 1, y as i32),
                stroke.fract(),
            );
            let grain = (speck(x as i32, y as i32) - 0.5) * 0.012 + (brushed - 0.5) * 0.016;
            let metal = mix(mix(thick, thin, t), bare, 0.4);
            let warm = [1.06, 1.0, 0.92];
            let [r, g, b] =
                std::array::from_fn(|c| ((metal[c] + grain) * light * warm[c] * 255.0) as u8);
            pixels.push(Color32::from_rgb(r, g, b));
        }
    }
    ColorImage {
        size: [w, h],
        pixels,
    }
}

/// The shadow of a disc of radius 1 whose middle is at `x`, `y` when seen from
/// the disc, `soft` at its edge. It has faded away `end` below the middle: a
/// picture that ends there shows no edge of its own.
fn shadow(x: f32, y: f32, soft: f32, end: f32) -> impl Fn(f32, f32) -> f32 {
    let dark =
        move |px: f32, py: f32| 0.62 / (1.0 + (((px - x).hypot(py - y) - 1.02) / soft).exp());
    let left = dark(x, end);
    move |px, py| (dark(px, py) - left).max(0.0)
}

/// A turned cap seen from the front, `radius` points wide at `scale` pixels
/// per point: knurled skirt, bright chamfer, spun face, and the shadow it
/// throws on the plate. `worn` is brass that hands have polished.
pub fn cap(radius: f32, scale: f32, worn: bool) -> ColorImage {
    const FINE: usize = 3; // samples per pixel, each way
    let [shade, light, glare] = if worn { BRASS } else { BRONZE }.map(rgb);
    let metal = |v: f32| {
        if v < 0.5 {
            mix(shade, light, v.max(0.0) * 2.0)
        } else {
            mix(light, glare, v.min(1.0) * 2.0 - 1.0)
        }
    };
    let teeth = (radius * 2.1).max(24.0).floor();
    let shadow = shadow(0.16, 0.24, 0.13, 1.5);
    let sample = |x: f32, y: f32| -> [f32; 4] {
        // x and y in radii from the middle
        let (r, angle) = (x.hypot(y), y.atan2(x));
        let facing = (angle - LAMP).cos();
        let across = (angle - LAMP).sin();
        let v = if r < 0.76 {
            // Fine rings from the lathe, and two fans of light across them
            let ring = r * 90.0;
            let ring = lerp(
                speck(ring as i32, 7),
                speck(ring as i32 + 1, 7),
                ring.fract(),
            );
            let fan = (-(across / 0.36).powi(2)).exp() * if facing > 0.0 { 1.0 } else { 0.72 };
            0.38 + 0.40 * fan * (r * 2.2).clamp(0.25, 1.0) + (ring - 0.5) * (0.05 + 0.13 * fan)
                - 0.10 * r * facing
        } else if r < 0.82 {
            0.50 + 0.48 * facing
        } else {
            let tooth = (teeth * angle).cos();
            0.36 + 0.28 * facing + 0.20 * tooth * across + 0.10 * tooth
        };
        let seam = 1.0 - 0.55 * (-((r - 0.825) * radius * 2.0).powi(2)).exp();
        let cover = if r < 1.0 { 1.0 } else { 0.0 };
        let [red, green, blue] = metal(v).map(|c| c * seam * cover);
        [red, green, blue, cover + shadow(x, y) * (1.0 - cover)]
    };
    let side = (radius * 3.1 * scale).ceil() as usize;
    let place = |pixel: usize, i: usize| {
        let p = pixel as f32 + (i as f32 + 0.5) / FINE as f32;
        (p - side as f32 / 2.0) / (radius * scale)
    };
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0.0; 4];
            for i in 0..FINE * FINE {
                let part = sample(place(x, i % FINE), place(y, i / FINE));
                sum = std::array::from_fn(|c| sum[c] + part[c]);
            }
            let [r, g, b, a] = sum.map(|c| (c * 255.0 / (FINE * FINE) as f32 + 0.5) as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage {
        size: [side, side],
        pixels,
    }
}

/// A turned ring round a glass, seen from the front: knurled rim, spun face,
/// bright lip round the hole. `outer` and `inner` are radii in points.
pub fn ring(outer: f32, inner: f32, scale: f32, worn: bool) -> ColorImage {
    let [shade, light, glare] = if worn { BRASS } else { BRONZE }.map(rgb);
    let metal = |v: f32| {
        if v < 0.5 {
            mix(shade, light, v.max(0.0) * 2.0)
        } else {
            mix(light, glare, v.min(1.0) * 2.0 - 1.0)
        }
    };
    let teeth = (outer * 0.7).round();
    let shadow = shadow(0.042, 0.065, 0.042, 1.18);
    let side = (outer * 2.4 * scale).ceil() as usize;
    let mut pixels = Vec::with_capacity(side * side);
    for i in 0..side * side {
        let [x, y] = [i % side, i / side].map(|p| (p as f32 + 0.5 - side as f32 / 2.0) / scale);
        let far = x.hypot(y);
        let within = |edge: f32| ((edge - far) * scale + 0.5).clamp(0.0, 1.0);
        let cover = within(outer) * (1.0 - within(inner));
        let shadow = shadow(x / outer, y / outer) * (1.0 - cover) * (1.0 - within(inner));
        if cover == 0.0 && far < inner {
            // The glass: the ring's shadow round its edge, deepest towards the
            // lamp, and the lamp itself, faintly
            let edge = ((far - inner * 0.84) / (inner * 0.16)).max(0.0);
            let shade = 0.55 * edge * edge * (1.0 - (x + y) / inner / 2.4).min(1.0);
            let [x, y] = [x / inner, y / inner];
            let lamp = 1.0 - ((x + 0.24) / 0.9).hypot((y + 0.72) / 0.39);
            let lamp = (0.08 * lamp.max(0.0) * 255.0) as u8;
            let a = (shade * 255.0) as u8;
            pixels.push(Color32::from_rgba_premultiplied(
                lamp,
                lamp,
                lamp,
                a.max(lamp),
            ));
            continue;
        }
        if cover == 0.0 {
            let a = (shadow * 255.0) as u8;
            pixels.push(Color32::from_rgba_premultiplied(0, 0, 0, a));
            continue;
        }
        let angle = y.atan2(x);
        let (facing, across) = ((angle - LAMP).cos(), (angle - LAMP).sin());
        let v = if far > outer - 9.0 {
            let tooth = (teeth * angle).cos();
            0.34 + 0.28 * facing + 0.22 * tooth * across + 0.10 * tooth
        } else if far > outer - 12.0 {
            0.5 + 0.48 * facing
        } else if far < inner + 3.0 {
            0.5 - 0.46 * facing
        } else {
            let line = far * 2.2;
            let line = lerp(
                speck(line as i32, 5),
                speck(line as i32 + 1, 5),
                line.fract(),
            );
            let fan = (-(across / 0.34).powi(2)).exp() * if facing > 0.0 { 1.0 } else { 0.7 };
            0.36 + 0.36 * fan + (line - 0.5) * (0.05 + 0.15 * fan) - 0.08 * facing
        };
        let seam = 1.0 - 0.5 * (-((far - outer + 10.5) / 0.8).powi(2)).exp();
        let [r, g, b] = metal(v).map(|c| (c * seam * cover * 255.0 + 0.5) as u8);
        let a = ((cover + shadow) * 255.0 + 0.5) as u8;
        pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
    }
    ColorImage {
        size: [side, side],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{INSET, TOUCH_TXT, TXT, TXT_LOW, TXT_MID, WELL_TXT};

    fn luminance(c: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Every text colour keeps 4.5:1 (WCAG AA) wherever it may stand.
    #[test]
    fn words_can_be_read_on_the_metal() {
        let plate = plate(690, 490);
        let plate = plate.pixels.iter().map(|&c| luminance(c));
        let plate = plate.fold(0.0, f32::max);
        for (text, behind) in [
            (TXT, plate),
            (TXT_MID, plate),
            (TXT_LOW, plate),
            (TOUCH_TXT, plate),
            (WELL_TXT, luminance(INSET)),
        ] {
            let contrast = (luminance(text) + 0.05) / (behind + 0.05);
            assert!(contrast >= 4.5, "{text:?} reads at {contrast:.1}:1");
        }
    }

    /// The shadow fades away before the picture ends, so no edge shows.
    fn ends_softly(image: &ColorImage) -> bool {
        let last = image.size[0] - 1;
        let edge = (0..=last).flat_map(|i| [(i, 0), (i, last), (0, i), (last, i)]);
        edge.map(|at| image[at].a()).all(|a| a == 0)
    }

    /// The glass shows through the ring, and a worn ring shines.
    #[test]
    fn a_ring_has_a_hole() {
        let (old, worn) = (ring(50.0, 38.0, 1.0, false), ring(50.0, 38.0, 1.0, true));
        let middle = worn.size[0] / 2;
        assert_eq!(worn[(middle, middle)].a(), 0);
        assert_eq!(worn[(middle + 40, middle)].a(), 255);
        let light = |ring: &ColorImage| luminance(ring[(middle + 40, middle)]);
        assert!(light(&worn) > 2.0 * light(&old));
        assert!(ends_softly(&worn));
    }

    #[test]
    fn a_worn_cap_shines_and_the_lamp_is_at_the_upper_left() {
        let middle = |cap: &ColorImage, dx: f32, dy: f32| {
            let half = cap.size[0] as f32 / 2.0;
            luminance(cap[((half + dx) as usize, (half + dy) as usize)])
        };
        let (old, worn) = (cap(14.0, 2.0, false), cap(14.0, 2.0, true));
        for (dx, dy) in [(-10.0, 4.0), (8.0, -8.0), (3.0, 12.0)] {
            assert!(middle(&worn, dx, dy) > 2.0 * middle(&old, dx, dy));
        }
        // On the chamfer, 0.79 of the way out
        let edge = 0.79 * 28.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(middle(&worn, -edge, -edge) > 3.0 * middle(&worn, edge, edge));
        assert!(ends_softly(&worn));
    }
}
