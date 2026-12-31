//! Brushes and free rotation.

use image::{Rgba, RgbaImage};

/// Blends `color` over a pixel with `coverage` 0..1.
pub(super) fn blend(p: &mut Rgba<u8>, color: [u8; 3], coverage: f32) {
    let c = coverage.clamp(0.0, 1.0);
    if c == 0.0 {
        return;
    }
    let under = p[3] as f32 / 255.0 * (1.0 - c);
    let alpha = c + under;
    for i in 0..3 {
        p[i] = ((color[i] as f32 * c + p[i] as f32 * under) / alpha).round() as u8;
    }
    p[3] = (alpha * 255.0).round() as u8;
}

/// Pixel bounds of everything within `reach` of the line, clipped to the image.
fn bounds(img: &RgbaImage, a: (f32, f32), b: (f32, f32), reach: f32) -> (u32, u32, u32, u32) {
    let clip = |v: f32, n: u32| v.clamp(0.0, n as f32) as u32;
    (
        clip((a.0.min(b.0) - reach).floor(), img.width()),
        clip((a.1.min(b.1) - reach).floor(), img.height()),
        clip((a.0.max(b.0) + reach).ceil(), img.width()),
        clip((a.1.max(b.1) + reach).ceil(), img.height()),
    )
}

/// Distance of the centre of pixel (x, y) to the line a-b.
fn distance(x: u32, y: u32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { ((px * dx + py * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (px - t * dx).hypot(py - t * dy)
}

/// Solid round brush stroke.
pub fn paint(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), size: f32, color: [u8; 3]) {
    let r = (size / 2.0).max(0.5);
    let (x0, y0, x1, y1) = bounds(img, a, b, r + 1.0);
    for y in y0..y1 {
        for x in x0..x1 {
            blend(img.get_pixel_mut(x, y), color, r + 0.5 - distance(x, y, a, b));
        }
    }
}

/// Smears the image along the line. Every dab replaces the area under the brush with its average
/// colour (soft only at the rim), so what was there is gone and cannot be sharpened back.
pub fn blur(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), size: f32) {
    let r = (size / 2.0).max(1.0);
    let steps = ((b.0 - a.0).hypot(b.1 - a.1) / (r / 2.0)).ceil().max(1.0) as u32;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let c = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let rim = r * 1.35;
        let (x0, y0, x1, y1) = bounds(img, c, c, rim);
        let (mut sum, mut n) = ([0u64; 3], 0u64);
        for y in y0..y1 {
            for x in x0..x1 {
                if distance(x, y, c, c) <= r {
                    let p = img.get_pixel(x, y);
                    (0..3).for_each(|i| sum[i] += p[i] as u64);
                    n += 1;
                }
            }
        }
        if n == 0 {
            continue;
        }
        let mean = sum.map(|s| (s / n) as u8);
        for y in y0..y1 {
            for x in x0..x1 {
                blend(img.get_pixel_mut(x, y), mean, (rim - distance(x, y, c, c)) / (rim - r));
            }
        }
    }
}

/// Rotates clockwise by any angle. The result either holds the whole picture with transparent
/// corners, or (with `crop`) the largest upright part without corners.
pub fn rotate(img: &RgbaImage, degrees: f32, crop: bool) -> RgbaImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (s, c) = (sin.abs(), cos.abs());
    let (ow, oh) = if crop { inscribed(w, h, s, c) } else { (w * c + h * s, w * s + h * c) };
    let limit = |v: f32| (if crop { v.floor() } else { v.round() }).max(1.0) as u32;
    let (ow, oh) = (limit(ow), limit(oh));
    RgbaImage::from_fn(ow, oh, |x, y| {
        let dx = x as f32 + 0.5 - ow as f32 / 2.0;
        let dy = y as f32 + 0.5 - oh as f32 / 2.0;
        let (sx, sy) = (dx * cos + dy * sin + w / 2.0, dy * cos - dx * sin + h / 2.0);
        // Half a pixel of tolerance keeps rounding from cutting into the border.
        if sx < -0.5 || sy < -0.5 || sx > w + 0.5 || sy > h + 0.5 {
            return Rgba([0; 4]);
        }
        bilinear(img, sx - 0.5, sy - 0.5)
    })
}

/// Size of the largest axis-parallel rectangle inside a w x h rectangle turned by the given angle.
fn inscribed(w: f32, h: f32, sin: f32, cos: f32) -> (f32, f32) {
    let (long, short) = (w.max(h), w.min(h));
    if short <= 2.0 * sin * cos * long || (sin - cos).abs() < 1e-6 {
        let half = short / 2.0;
        if w >= h {
            (half / sin, half / cos)
        } else {
            (half / cos, half / sin)
        }
    } else {
        let cos2 = cos * cos - sin * sin;
        ((w * cos - h * sin) / cos2, (h * cos - w * sin) / cos2)
    }
}

fn bilinear(img: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
    let (x, y) = (x.clamp(0.0, img.width() as f32 - 1.0), y.clamp(0.0, img.height() as f32 - 1.0));
    let (x0, y0) = (x as u32, y as u32);
    let (x1, y1) = ((x0 + 1).min(img.width() - 1), (y0 + 1).min(img.height() - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let corners = [
        (img.get_pixel(x0, y0), (1.0 - fx) * (1.0 - fy)),
        (img.get_pixel(x1, y0), fx * (1.0 - fy)),
        (img.get_pixel(x0, y1), (1.0 - fx) * fy),
        (img.get_pixel(x1, y1), fx * fy),
    ];
    // Weight colours by alpha so transparent neighbours do not darken the edge.
    let alpha: f32 = corners.iter().map(|(p, k)| p[3] as f32 * k).sum();
    if alpha <= 0.0 {
        return Rgba([0; 4]);
    }
    let mut out = [0u8; 4];
    for (i, o) in out[..3].iter_mut().enumerate() {
        *o = (corners.iter().map(|(p, k)| p[i] as f32 * p[3] as f32 * k).sum::<f32>() / alpha).round() as u8;
    }
    out[3] = alpha.round() as u8;
    Rgba(out)
}
