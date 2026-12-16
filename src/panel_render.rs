//! CPU rendering pipeline for Patina's front panel.
//!
//! This is the non-wgpu FALLBACK path only — the live UI renders its sky
//! and glass in WGSL (see aurora_gpu). Kept here: a baked aurora backdrop
//! and true frosted glass made by cropping the backdrop behind each panel,
//! Gaussian-blurring it, and masking it with an AA rounded-rect SDF.

use egui::{Color32, ColorImage};

// ---------------------------------------------------------------------------
// Noise
// ---------------------------------------------------------------------------

fn vhash(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393)
        ^ (iy as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_654_435_761);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

// ---------------------------------------------------------------------------
// Float RGB raster
// ---------------------------------------------------------------------------

fn to_color_image(w: usize, h: usize, rgb: &[[f32; 3]]) -> ColorImage {
    let pixels = rgb
        .iter()
        .map(|c| {
            Color32::from_rgb(
                (c[0].clamp(0.0, 1.0) * 255.0) as u8,
                (c[1].clamp(0.0, 1.0) * 255.0) as u8,
                (c[2].clamp(0.0, 1.0) * 255.0) as u8,
            )
        })
        .collect();
    ColorImage {
        size: [w, h],
        pixels,
    }
}

fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil() as i32;
    let mut k: Vec<f32> = (-radius..=radius)
        .map(|i| (-(i as f32 * i as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    for v in &mut k {
        *v /= sum;
    }
    k
}

/// Separable Gaussian blur over an RGB buffer, edge-clamped.
fn blur_rgb(src: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let kernel = gaussian_kernel(sigma);
    let radius = (kernel.len() / 2) as i32;
    let mut tmp = vec![[0.0f32; 3]; w * h];
    let mut out = vec![[0.0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (ki, kv) in kernel.iter().enumerate() {
                let sx = (x as i32 + ki as i32 - radius).clamp(0, w as i32 - 1) as usize;
                let p = src[y * w + sx];
                acc[0] += p[0] * kv;
                acc[1] += p[1] * kv;
                acc[2] += p[2] * kv;
            }
            tmp[y * w + x] = acc;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (ki, kv) in kernel.iter().enumerate() {
                let sy = (y as i32 + ki as i32 - radius).clamp(0, h as i32 - 1) as usize;
                let p = tmp[sy * w + x];
                acc[0] += p[0] * kv;
                acc[1] += p[1] * kv;
                acc[2] += p[2] * kv;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Separable Gaussian blur over a scalar mask.
fn blur_mask(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let kernel = gaussian_kernel(sigma);
    let radius = (kernel.len() / 2) as i32;
    let mut tmp = vec![0.0f32; w * h];
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (ki, kv) in kernel.iter().enumerate() {
                let sx = (x as i32 + ki as i32 - radius).clamp(0, w as i32 - 1) as usize;
                acc += src[y * w + sx] * kv;
            }
            tmp[y * w + x] = acc;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (ki, kv) in kernel.iter().enumerate() {
                let sy = (y as i32 + ki as i32 - radius).clamp(0, h as i32 - 1) as usize;
                acc += tmp[sy * w + x] * kv;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Anti-aliased coverage of a rounded rect at pixel center (x, y); the rect
/// spans [0,w]×[0,h] with corner radius r.
fn rounded_coverage(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x - w * 0.5;
    let cy = y - h * 0.5;
    let qx = cx.abs() - (w * 0.5 - r);
    let qy = cy.abs() - (h * 0.5 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    let sdf = outside + inside - r;
    (0.5 - sdf).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Backdrop — the app's sky, at rest
// ---------------------------------------------------------------------------

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `sky` in aurora_gpu.rs at (x, y) of the window, 0..1, without its clouds:
/// the panel's text colours are chosen for this light.
fn sky(x: f32, y: f32) -> [f32; 3] {
    let glow = |cx: f32, cy: f32, r: f32| (-((x - cx).powi(2) + (y - cy).powi(2)) / (r * r)).exp();
    let (mid, low) = (smoothstep(0.0, 0.70, y), smoothstep(0.40, 1.05, y));
    let (sun, aqua) = (glow(0.20, 0.14, 0.26) * 0.58, glow(0.86, 0.80, 0.45) * 0.14);
    let haze = (-(y - 0.90).powi(2) * 55.0).exp() * 0.05;
    let green = 0.12 * smoothstep(0.84, 1.0, y);
    let zenith = [0.13, 0.38, 0.76];
    let middle = [0.36, 0.66, 0.91];
    let horizon = [0.84, 0.94, 0.96];
    std::array::from_fn(|c| {
        let blue = zenith[c] + (middle[c] - zenith[c]) * mid;
        blue + (horizon[c] - blue) * low
            + [1.00, 0.97, 0.88][c] * sun
            + [0.28, 0.82, 0.72][c] * aqua
            + [0.90, 0.96, 1.00][c] * haze
            + [0.25, 0.52, 0.22][c] * green
    })
}

/// The sky at the window's size, dithered.
pub fn render_backdrop(w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let d = (vhash(x as i32, y as i32, 3) - 0.5) * 0.0065;
            out.push(sky(x as f32 / w as f32, y as f32 / h as f32).map(|c| c + d));
        }
    }
    out
}

pub fn backdrop_image(w: usize, h: usize, rgb: &[[f32; 3]]) -> ColorImage {
    to_color_image(w, h, rgb)
}

// ---------------------------------------------------------------------------
// Frosted glass — the real thing
// ---------------------------------------------------------------------------

const SHADOW_PAD: usize = 22;

/// How white the frost is: enough that dark text reads over the deepest
/// blue. The shader's glass uses the same share.
const MILK: f32 = 0.65;

/// Bake a frosted-glass panel over the given backdrop region.
///
/// `panel` = (x, y, w, h) in backdrop pixels, `corner` the corner radius.
/// The output is RGBA sized (w + 2·pad, h + 2·pad): the pad carries a real
/// blurred drop shadow. Inside the mask: the backdrop cropped and Gaussian-
/// blurred (σ=11) and whitened, with a baked top light sweep,
/// bottom inner shade, and a 1.2px inner border glint.
pub fn frost_panel(
    backdrop: &[[f32; 3]],
    bw: usize,
    bh: usize,
    panel: (f32, f32, f32, f32),
    corner: f32,
) -> ColorImage {
    let (px_, py_, pw_, ph_) = panel;
    let pw = pw_.round().max(8.0) as usize;
    let ph = ph_.round().max(8.0) as usize;
    let pad = SHADOW_PAD;
    let ow = pw + pad * 2;
    let oh = ph + pad * 2;

    // 1. Crop the backdrop under the panel (edge-clamped), with blur margin
    let sigma = 11.0f32;
    let margin = (sigma * 3.0).ceil() as i32;
    let cw = pw + 2 * margin as usize;
    let ch = ph + 2 * margin as usize;
    let x0 = px_.round() as i32 - margin;
    let y0 = py_.round() as i32 - margin;
    let mut crop = vec![[0.0f32; 3]; cw * ch];
    for y in 0..ch {
        let sy = (y0 + y as i32).clamp(0, bh as i32 - 1) as usize;
        for x in 0..cw {
            let sx = (x0 + x as i32).clamp(0, bw as i32 - 1) as usize;
            crop[y * cw + x] = backdrop[sy * bw + sx];
        }
    }

    // 2. True frost: Gaussian blur of what's behind the glass
    let blurred = blur_rgb(&crop, cw, ch, sigma);

    // 3. Panel coverage mask, then its blurred copy as the drop shadow
    let mut mask = vec![0.0f32; ow * oh];
    for y in 0..oh {
        for x in 0..ow {
            mask[y * ow + x] = rounded_coverage(
                x as f32 - pad as f32 + 0.5,
                y as f32 - pad as f32 + 0.5,
                pw as f32,
                ph as f32,
                corner,
            );
        }
    }
    let shadow = blur_mask(&mask, ow, oh, 7.0);

    // 4. Composite
    let mut pixels = Vec::with_capacity(ow * oh);
    for y in 0..oh {
        for x in 0..ow {
            let m = mask[y * ow + x];
            // Drop shadow, biased downward
            let sy = (y as i32 - 5).clamp(0, oh as i32 - 1) as usize;
            let sh = (shadow[sy * ow + x] - m).max(0.0) * 0.55;

            if m <= 0.002 {
                pixels.push(Color32::from_rgba_unmultiplied(0, 0, 0, (sh * 255.0) as u8));
                continue;
            }

            let bx = x as i32 - pad as i32 + margin;
            let by = y as i32 - pad as i32 + margin;
            let p = blurred
                [(by.clamp(0, ch as i32 - 1) as usize) * cw + bx.clamp(0, cw as i32 - 1) as usize];

            let [mut r, mut g, mut b] = p.map(|c| c + (1.0 - c) * MILK);

            let fx = (x as f32 - pad as f32) / pw as f32;
            let fy = (y as f32 - pad as f32) / ph as f32;

            // Top light sweep, angled slightly like a real pane
            let sweep = (1.0 - (fy * 2.6 + fx * 0.25)).clamp(0.0, 1.0);
            let sw = sweep * sweep * 0.085;
            r += sw;
            g += sw;
            b += sw;

            // Bottom inner shade seats the glass
            let seat = ((fy - 0.86) / 0.14).clamp(0.0, 1.0) * 0.05;
            r -= seat;
            g -= seat;
            b -= seat;

            // Inner border glint from the mask gradient
            let edge = (m - rounded_coverage(
                x as f32 - pad as f32 + 0.5,
                y as f32 - pad as f32 + 0.5 + 1.2,
                pw as f32,
                ph as f32,
                corner,
            ))
            .max(0.0);
            let glint = edge * if fy < 0.5 { 0.55 } else { 0.18 };
            r += glint;
            g += glint;
            b += glint;

            // Blend rim: shadow shows through the anti-aliased edge
            let alpha = (m + sh * (1.0 - m)).clamp(0.0, 1.0);
            let inv = sh * (1.0 - m);
            let scale = m / alpha.max(1e-4);
            r = r * scale;
            g = g * scale;
            b = b * scale;
            let _ = inv;
            pixels.push(Color32::from_rgba_unmultiplied(
                (r.clamp(0.0, 1.0) * 255.0) as u8,
                (g.clamp(0.0, 1.0) * 255.0) as u8,
                (b.clamp(0.0, 1.0) * 255.0) as u8,
                (alpha * 255.0) as u8,
            ));
        }
    }
    ColorImage {
        size: [ow, oh],
        pixels,
    }
}

pub const fn frost_pad() -> f32 {
    SHADOW_PAD as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{TOUCH_TXT, TXT, TXT_LOW, TXT_MID};

    fn luminance(c: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Every text colour keeps 4.5:1 (WCAG AA) against the glass, wherever
    /// on the panel the text stands.
    #[test]
    fn text_on_the_glass_can_be_read() {
        let (w, h) = (292, 146);
        let glass = frost_panel(&render_backdrop(w, h), w, h, (3.0, 9.0, 286.0, 134.0), 3.0);
        let pad = SHADOW_PAD + 4;
        let darkest = (pad..glass.size[1] - pad)
            .flat_map(|y| (pad..glass.size[0] - pad).map(move |x| (x, y)))
            .map(|at| luminance(glass[at]))
            .fold(1.0, f32::min);
        for text in [TXT, TXT_MID, TXT_LOW, TOUCH_TXT] {
            let contrast = (darkest + 0.05) / (luminance(text) + 0.05);
            assert!(contrast >= 4.5, "{text:?} reads at {contrast:.1}:1");
        }
    }
}
