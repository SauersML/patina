// A tiny software rasterizer for egui's tessellated output.
//
// Why software, not GPU: modern Logic always hosts Audio Units out of
// process (in AUHostingServiceXPC). A raw OpenGL/Metal context drawn in
// that service can't be composited back into Logic's window through the
// AppKit ViewBridge, so a GPU-backed plugin view shows up blank / 1×1.
// A CPU-drawn bitmap set as a layer-backed NSView's `layer.contents`
// remotes cleanly (it becomes an IOSurface) and sizes correctly. So the
// AU editor renders egui here on the CPU and blits the result.
//
// Scope: exactly what Patina's editor emits — textured, vertex-colored
// triangles, no paint callbacks. Colors are egui `Color32` (sRGBA,
// premultiplied); we blend in that space (as egui's own glow backend does
// by default) which is visually identical for an opaque panel. Textures
// are sampled nearest-neighbour: egui rasterizes glyphs and bakes our
// panels at the target pixels-per-point, so quads map ~1:1 to the atlas
// and nearest is both correct-looking and cheap.

use egui::epaint::{ClippedPrimitive, Color32, Primitive, TextureId, Vertex};
use egui::TexturesDelta;
use std::collections::HashMap;

struct Tex {
    w: usize,
    h: usize,
    /// Premultiplied sRGBA, row-major top-to-bottom.
    px: Vec<Color32>,
}

impl Tex {
    #[inline]
    fn sample(&self, u: f32, v: f32) -> Color32 {
        if self.w == 0 || self.h == 0 {
            return Color32::TRANSPARENT;
        }
        // Nearest texel, clamped.
        let x = ((u * self.w as f32) as isize).clamp(0, self.w as isize - 1) as usize;
        let y = ((v * self.h as f32) as isize).clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }
}

/// The rasterizer owns the framebuffer and the texture store, so a redraw
/// is one call. Reused across frames; only reallocates on a size change.
pub struct Raster {
    /// Physical pixels, RGBA8 premultiplied, top-to-bottom.
    pub fb: Vec<u8>,
    pub w: usize,
    pub h: usize,
    textures: HashMap<TextureId, Tex>,
}

impl Raster {
    pub fn new() -> Self {
        Self {
            fb: Vec::new(),
            w: 0,
            h: 0,
            textures: HashMap::new(),
        }
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        if w != self.w || h != self.h {
            self.w = w;
            self.h = h;
            self.fb = vec![0; w * h * 4];
        }
    }

    /// Apply egui's per-frame texture changes. Call before `paint`.
    pub fn update_textures(&mut self, delta: &TexturesDelta) {
        for (id, image_delta) in &delta.set {
            let [iw, ih] = image_delta.image.size();
            let new_px: Vec<Color32> = match &image_delta.image {
                egui::epaint::ImageData::Color(img) => img.pixels.clone(),
                // Coverage -> premultiplied white, exactly as the GPU
                // backends do (gamma None = egui's default 0.55 curve).
                egui::epaint::ImageData::Font(font) => font.srgba_pixels(None).collect(),
            };
            match image_delta.pos {
                None => {
                    self.textures.insert(
                        *id,
                        Tex {
                            w: iw,
                            h: ih,
                            px: new_px,
                        },
                    );
                }
                Some([px, py]) => {
                    if let Some(tex) = self.textures.get_mut(id) {
                        for row in 0..ih {
                            let y = py + row;
                            if y >= tex.h {
                                break;
                            }
                            for col in 0..iw {
                                // Bound the COLUMN too: a `dst < len` test
                                // alone lets an overwide patch wrap onto the
                                // start of the next row and corrupt it.
                                let x = px + col;
                                if x >= tex.w {
                                    break;
                                }
                                tex.px[y * tex.w + x] = new_px[row * iw + col];
                            }
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Fill the framebuffer with an opaque base color (premultiplied).
    pub fn clear(&mut self, rgb: [u8; 3]) {
        for px in self.fb.chunks_exact_mut(4) {
            px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    /// Rasterize the tessellated primitives at the given scale (physical
    /// pixels per logical point). Positions and clip rects are in points.
    pub fn paint(&mut self, prims: &[ClippedPrimitive], ppp: f32) {
        // Borrow the framebuffer and the texture store as disjoint fields so
        // `triangle` (a free fn) can write pixels while `tex` is held.
        let (fw, fh) = (self.w, self.h);
        let fb = &mut self.fb;
        let textures = &self.textures;
        for prim in prims {
            let Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            let Some(tex) = textures.get(&mesh.texture_id) else {
                continue;
            };

            // Clip rect -> physical pixel bounds, intersected with the frame.
            let cx0 = (prim.clip_rect.min.x * ppp).floor().max(0.0) as usize;
            let cy0 = (prim.clip_rect.min.y * ppp).floor().max(0.0) as usize;
            let cx1 = ((prim.clip_rect.max.x * ppp).ceil() as usize).min(fw);
            let cy1 = ((prim.clip_rect.max.y * ppp).ceil() as usize).min(fh);
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }

            for tri in mesh.indices.chunks_exact(3) {
                let corners = [0, 1, 2].map(|i| &mesh.vertices[tri[i] as usize]);
                triangle(fb, fw, corners, tex, ppp, [cx0, cy0, cx1, cy1]);
            }
        }
    }
}

/// Premultiplied "over": dst = src + dst * (1 - src_a).
#[inline]
fn over(dst: &mut [u8], src: [f32; 4]) {
    let keep = 1.0 - src[3] * (1.0 / 255.0);
    for (d, s) in dst.iter_mut().zip(src) {
        *d = (s + *d as f32 * keep).min(255.0) as u8;
    }
}

/// Draws one triangle inside `clip` (left, top, right, bottom, in pixels).
fn triangle(
    fb: &mut [u8],
    fbw: usize,
    mut corners: [&Vertex; 3],
    tex: &Tex,
    ppp: f32,
    clip: [usize; 4],
) {
    let at = |v: &Vertex| [v.pos.x, v.pos.y].map(|p| (p * ppp) as f64);
    // Which side of the line from `a` to `b` a point is on, and how far
    let side = |a: [f64; 2], b: [f64; 2], x: f64, y: f64| {
        (a[0] - x) * (b[1] - y) - (a[1] - y) * (b[0] - x)
    };
    let mut p = corners.map(at);
    let mut area = side(p[1], p[2], p[0][0], p[0][1]);
    if area.abs() < 1e-6 {
        return;
    }
    // egui isn't consistent about winding, so turn them all the same way
    if area < 0.0 {
        corners.swap(1, 2);
        p.swap(1, 2);
        area = -area;
    }

    let least = |axis: usize| p[0][axis].min(p[1][axis]).min(p[2][axis]).floor();
    let most = |axis: usize| p[0][axis].max(p[1][axis]).max(p[2][axis]).ceil();
    let (left, right) = (
        clip[0].max(least(0) as usize),
        clip[2].min(most(0) as usize),
    );
    let (top, bottom) = (
        clip[1].max(least(1) as usize),
        clip[3].min(most(1) as usize),
    );

    // The side opposite each corner, how fast one gets away from it going
    // right, and whether a pixel right on it is ours. The triangle across
    // that side turns it the other way round and gets the other answer, so a
    // see-through colour is never laid on twice.
    let sides = [(1, 2), (2, 0), (0, 1)].map(|(j, k)| {
        let (a, b) = (p[j], p[k]);
        let right = a[1] - b[1];
        let ours = right > 0.0 || (right == 0.0 && b[0] > a[0]);
        (a, b, right, ours)
    });

    // Texture place and colour, and how they change from pixel to pixel
    let paint = corners.map(|v| {
        let [r, g, b, a] = v.color.to_array().map(|c| c as f64);
        [v.uv.x as f64, v.uv.y as f64, r, g, b, a]
    });
    let blend = |weights: [f64; 3]| -> [f32; 6] {
        std::array::from_fn(|c| {
            let sum: f64 = (0..3).map(|i| weights[i] * paint[i][c]).sum();
            (sum / area) as f32
        })
    };
    let step = blend(sides.map(|(_, _, right, _)| right));
    let colour = |q: [f32; 6]| -> [f32; 4] {
        let texel = tex.sample(q[0], q[1]).to_array();
        std::array::from_fn(|c| q[c + 2] * texel[c] as f32 * (1.0 / 255.0))
    };
    let plain = paint[0] == paint[1] && paint[1] == paint[2];
    let picture = corners.iter().all(|v| v.color == Color32::WHITE);

    for row in top..bottom {
        let y = row as f64 + 0.5;
        let inside = |column: usize| {
            sides.iter().all(|&(a, b, _, ours)| {
                let away = side(a, b, column as f64 + 0.5, y);
                away > 0.0 || (away == 0.0 && ours)
            })
        };
        // Where the sides cut this row; the pixels at the ends are then
        // asked one by one
        let (mut from, mut to) = (left as f64, right as f64);
        for (a, b, right, _) in sides {
            let cut = -side(a, b, 0.5, y) / right;
            if right > 0.0 {
                from = from.max(cut.floor());
            } else if right < 0.0 {
                to = to.min(cut.ceil() + 1.0);
            }
        }
        let (mut from, mut to) = (from as usize, to.max(0.0) as usize);
        while from < to && !inside(from) {
            from += 1;
        }
        while from < to && !inside(to - 1) {
            to -= 1;
        }
        if from >= to {
            continue;
        }

        let x = from as f64 + 0.5;
        let first = blend(sides.map(|(a, b, _, _)| side(a, b, x, y)));
        let pixels = fb[(row * fbw + from) * 4..(row * fbw + to) * 4].chunks_exact_mut(4);
        if plain {
            let src = colour(first);
            pixels.for_each(|dst| over(dst, src));
        } else if picture {
            // The plate alone is every pixel of the panel: copy what is solid
            for (n, dst) in pixels.enumerate() {
                let [u, v] = [0, 1].map(|c| first[c] + step[c] * n as f32);
                let texel = tex.sample(u, v).to_array();
                match texel[3] {
                    0 => {}
                    255 => dst.copy_from_slice(&texel),
                    _ => over(dst, texel.map(f32::from)),
                }
            }
        } else {
            for (n, dst) in pixels.enumerate() {
                let q = std::array::from_fn(|c| first[c] + step[c] * n as f32);
                over(dst, colour(q));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Mesh, Rect};

    /// Half-transparent grey rectangles side by side, whose borders and
    /// diagonals run right through the middle of pixels.
    #[test]
    fn no_pixel_is_painted_twice() {
        let mut mesh = Mesh::default();
        for (left, right) in [(2.5, 6.5), (6.5, 13.5)] {
            let rect = Rect::from_min_max(pos2(left, 1.5), pos2(right, 5.5));
            mesh.add_colored_rect(rect, Color32::from_rgba_premultiplied(100, 100, 100, 128));
        }
        let mut raster = Raster::new();
        raster.resize(16, 8);
        let white = Tex {
            w: 1,
            h: 1,
            px: vec![Color32::WHITE],
        };
        raster.textures.insert(TextureId::default(), white);
        raster.clear([0, 0, 0]);
        let clip_rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(16.0, 8.0));
        let primitive = Primitive::Mesh(mesh);
        let shape = ClippedPrimitive {
            clip_rect,
            primitive,
        };
        raster.paint(&[shape], 1.0);

        for (i, px) in raster.fb.chunks_exact(4).enumerate() {
            let (x, y) = (i % 16, i / 16);
            let covered = (2..13).contains(&x) && (1..5).contains(&y);
            assert_eq!(px[0], if covered { 100 } else { 0 }, "at {x}, {y}");
        }
    }
}
