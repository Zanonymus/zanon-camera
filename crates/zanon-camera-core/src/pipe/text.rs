//! Text on pictures, drawn with a font of the system so the app does not have to ship one.

use std::path::{Path, PathBuf};

use ab_glyph::{point, Font, FontVec, ScaleFont};
use image::RgbaImage;

use super::draw::blend;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

/// Loads the first plain sans font found in the usual Android, Linux and Windows places.
pub fn system_font() -> Option<FontVec> {
    const KNOWN: [&str; 8] = [
        "/system/fonts/Roboto-Regular.ttf",
        "/system/fonts/DroidSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
    ];
    if let Some(f) = KNOWN.iter().find_map(|p| load(Path::new(p))) {
        return Some(f);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut found = Vec::new();
    for dir in ["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), "/system/fonts".into()] {
        collect(&dir, 5, &mut found);
    }
    // Prefer upright sans fonts; anything is better than no text.
    found.sort_by_key(|p| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        (!n.contains("sans"), !n.contains("regular"), n.contains("mono"), n.len())
    });
    found.iter().find_map(|p| load(p))
}

fn load(path: &Path) -> Option<FontVec> {
    let font = FontVec::try_from_vec(std::fs::read(path).ok()?).ok()?;
    // Skip symbol fonts.
    (font.glyph_id('a').0 != 0).then_some(font)
}

fn collect(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                collect(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x == "ttf" || x == "otf") {
            out.push(p);
        }
    }
}

fn width(font: &FontVec, text: &str, size: f32) -> f32 {
    let f = font.as_scaled(size);
    let mut last = None;
    let mut w = 0.0;
    for c in text.chars() {
        let id = f.glyph_id(c);
        w += last.map_or(0.0, |l| f.kern(l, id)) + f.h_advance(id);
        last = Some(id);
    }
    w
}

/// Draws one line with its left end at `x` and its baseline at `y`. Text that would run over the
/// right border is made smaller, down to 6 px.
pub fn draw(img: &mut RgbaImage, font: &FontVec, text: &str, (x, y): (f32, f32), size: f32, color: [u8; 3], style: Style) {
    let room = img.width() as f32 - x;
    let mut size = size.max(6.0);
    while size > 6.0 && width(font, text, size) > room {
        size -= 1.0;
    }
    let f = font.as_scaled(size);
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let mut dot = |px: i32, py: i32, coverage: f32| {
        if (0..iw).contains(&px) && (0..ih).contains(&py) {
            blend(img.get_pixel_mut(px as u32, py as u32), color, coverage);
        }
    };
    let bold = if style.bold { (size / 24.0).max(1.0) } else { 0.0 };
    let mut pen = x;
    let mut last = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        pen += last.map_or(0.0, |l| f.kern(l, id));
        last = Some(id);
        if let Some(outline) = f.outline_glyph(id.with_scale_and_position(size, point(pen, y))) {
            let b = outline.px_bounds();
            let (w, h) = (b.width() as usize, b.height() as usize);
            let mut cov = vec![0.0f32; w * h];
            outline.draw(|gx, gy, v| cov[gy as usize * w + gx as usize] = v);
            for gy in 0..h {
                let py = b.min.y as i32 + gy as i32;
                let lean = if style.italic { (y - py as f32) * 0.25 } else { 0.0 };
                let spread = bold.ceil() as usize;
                // Look up each target pixel once, so bold and italic never blend a pixel twice.
                for gx in 0..w + spread + 1 {
                    let sample = |at: f32| -> f32 {
                        let i = at.floor();
                        let get = |i: f32| if i >= 0.0 && (i as usize) < w { cov[gy * w + i as usize] } else { 0.0 };
                        get(i) + (get(i + 1.0) - get(i)) * (at - i)
                    };
                    let at = gx as f32 - lean.rem_euclid(1.0);
                    let v = (0..=spread).map(|k| sample(at - (k as f32).min(bold))).fold(0.0, f32::max);
                    if v > 0.0 {
                        dot(b.min.x as i32 + gx as i32 + lean.floor() as i32, py, v);
                    }
                }
            }
        }
        pen += f.h_advance(id);
    }
    let thick = (size / 16.0).round().max(1.0) as i32;
    for (on, at) in [(style.underline, y + size * 0.1), (style.strikethrough, y - size * 0.27)] {
        if on {
            for py in 0..thick {
                (x as i32..pen as i32).for_each(|px| dot(px, at as i32 + py, 1.0));
            }
        }
    }
}
