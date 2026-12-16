//! What the panel is made of: a verdigris plate and turned metal caps under
//! one warm lamp at the upper left. Painted once with arithmetic, no image
//! files, and from then on only drawn.

use egui::{Color32, ColorImage};

type Rgb = [f32; 3];

/// The plate: bare, and where the green has grown thin or thick.
const PLATE: [u32; 3] = [0x33504a, 0x40625a, 0x2c453f];
/// A cap in shade, in light and in glare: as nobody has touched it, and
/// polished by hands.
const BRONZE: [u32; 3] = [0x161c19, 0x3b443c, 0x8d9482];
const BRASS: [u32; 3] = [0x6b4a1c, 0xc8983f, 0xfff0c4];
/// The lamp's direction, as the angle of a round thing's lit side.
const LAMP: f32 = -2.27;

fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|shift| ((hex >> shift) & 0xff) as f32 / 255.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|c| lerp(a[c], b[c], t))
}

/// A fixed random number, 0..1, for every whole place.
fn speck(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

/// Smooth noise around 0.5: `octaves` layers, each twice as fine and half as
/// strong as the one before.
fn clouds(mut x: f32, mut y: f32, octaves: usize) -> f32 {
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
        let away = ((x - 0.16).hypot(y - 0.24) - 1.02) / 0.13;
        let shadow = 0.62 / (1.0 + away.exp());
        let [red, green, blue] = metal(v).map(|c| c * seam * cover);
        [red, green, blue, cover + shadow * (1.0 - cover)]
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
        assert_eq!(worn[(0, 0)].a(), 0, "the shadow ends inside the picture");
    }
}
