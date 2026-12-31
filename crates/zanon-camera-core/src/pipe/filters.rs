//! Imagepipe's colour filters (matrices and palettes taken from its `ImageFilters.java`).

use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Greyscale,
    Sepia,
    SepiaLight,
    Sepia1960,
    SepiaCold,
    Invert,
    Mystify,
    Dawn,
    Dither2,
    Dither16,
    Dither64,
    Dither256,
    DitherFixed16,
    Halftone,
    Retro1,
    Retro2,
    Retro3,
}

impl Filter {
    pub const ALL: [Filter; 17] = [
        Filter::Greyscale,
        Filter::Sepia,
        Filter::SepiaLight,
        Filter::Sepia1960,
        Filter::SepiaCold,
        Filter::Invert,
        Filter::Mystify,
        Filter::Dawn,
        Filter::Dither2,
        Filter::Dither16,
        Filter::Dither64,
        Filter::Dither256,
        Filter::DitherFixed16,
        Filter::Halftone,
        Filter::Retro1,
        Filter::Retro2,
        Filter::Retro3,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Filter::Greyscale => "Greyscale",
            Filter::Sepia => "Sepia",
            Filter::SepiaLight => "Sepia light",
            Filter::Sepia1960 => "Sepia 1960",
            Filter::SepiaCold => "Sepia cold",
            Filter::Invert => "Invert",
            Filter::Mystify => "Mystify",
            Filter::Dawn => "Dawn",
            Filter::Dither2 => "2 colours",
            Filter::Dither16 => "16 colours",
            Filter::Dither64 => "64 colours",
            Filter::Dither256 => "256 colours",
            Filter::DitherFixed16 => "EGA",
            Filter::Halftone => "Halftone",
            Filter::Retro1 => "Retro 1",
            Filter::Retro2 => "Retro 2",
            Filter::Retro3 => "Retro 3",
        }
    }
}

type Rgb = [u8; 3];
/// Rows for red, green and blue: factors for r, g, b and a constant.
type Matrix = [[f32; 4]; 3];

const GREYSCALE: Matrix = [[0.213, 0.715, 0.072, 0.0]; 3];
const SEPIA: Matrix = [[0.5, 0.65, 0.15, 0.0], [0.38, 0.57, 0.04, 0.0], [0.25, 0.5, 0.002, 0.0]];
const SEPIA_LIGHT: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.83, 0.0]];
const SEPIA_1960: Matrix = [[0.65, 0.3, 0.3, 0.0], [0.0, 0.6, 0.6, 0.0], [0.0, 0.0, 0.8, 0.0]];
const SEPIA_COLD: Matrix = [[0.3, 0.57, 0.05, 0.0], [0.45, 0.7, 0.03, 0.0], [0.5, 0.8, 0.02, 0.0]];
const INVERT: Matrix = [[-1.0, 0.0, 0.0, 255.0], [0.0, -1.0, 0.0, 255.0], [0.0, 0.0, -1.0, 255.0]];
const MYSTIFY: Matrix = [[1.0, 0.0, -0.5, 0.0], [0.0, 1.0, -0.6, 0.0], [0.0, 0.0, 1.0, 0.0]];
const DAWN: Matrix = [[0.5, 0.6, 0.1, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.2, 1.0, 0.0]];

const EGA: [Rgb; 16] = [
    [0, 0, 0],
    [0, 0, 0xaa],
    [0, 0xaa, 0],
    [0, 0xaa, 0xaa],
    [0xaa, 0, 0],
    [0xaa, 0, 0xaa],
    [0xaa, 0x55, 0],
    [0xaa, 0xaa, 0xaa],
    [0x55, 0x55, 0x55],
    [0x55, 0x55, 0xff],
    [0x55, 0xff, 0x55],
    [0x55, 0xff, 0xff],
    [0xff, 0x55, 0x55],
    [0xff, 0x55, 0xff],
    [0xff, 0xff, 0x55],
    [0xff, 0xff, 0xff],
];
const RETRO1: [Rgb; 4] = [[0, 0, 0], [0, 0xaa, 0], [0xaa, 0, 0], [0xaa, 0x55, 0]];
const RETRO2: [Rgb; 4] = [[0, 0, 0], [0x55, 0xff, 0x55], [0xff, 0x55, 0x55], [0xff, 0xff, 0x55]];
const RETRO3: [Rgb; 4] = [[0, 0, 0], [0x55, 0xff, 0xff], [0xff, 0x55, 0xff], [0xff, 0xff, 0xff]];

/// Applies `filter` in place; transparency is kept.
pub fn apply(img: &mut RgbaImage, filter: Filter) {
    match filter {
        Filter::Greyscale => color_matrix(img, &GREYSCALE),
        Filter::Sepia => color_matrix(img, &SEPIA),
        Filter::SepiaLight => color_matrix(img, &SEPIA_LIGHT),
        Filter::Sepia1960 => color_matrix(img, &SEPIA_1960),
        Filter::SepiaCold => color_matrix(img, &SEPIA_COLD),
        Filter::Invert => color_matrix(img, &INVERT),
        Filter::Mystify => color_matrix(img, &MYSTIFY),
        Filter::Dawn => color_matrix(img, &DAWN),
        Filter::Dither2 => dither_own_colors(img, 1),
        Filter::Dither16 => dither_own_colors(img, 4),
        Filter::Dither64 => dither_own_colors(img, 6),
        Filter::Dither256 => dither_own_colors(img, 8),
        Filter::DitherFixed16 => dither(img, &EGA),
        Filter::Retro1 => dither(img, &RETRO1),
        Filter::Retro2 => dither(img, &RETRO2),
        Filter::Retro3 => dither(img, &RETRO3),
        Filter::Halftone => halftone(img),
    }
}

fn color_matrix(img: &mut RgbaImage, m: &Matrix) {
    for p in img.pixels_mut() {
        let [r, g, b, _] = p.0.map(f32::from);
        for (out, row) in p.0.iter_mut().zip(m) {
            *out = (row[0] * r + row[1] * g + row[2] * b + row[3]).round() as u8;
        }
    }
}

fn dither_own_colors(img: &mut RgbaImage, depth: u32) {
    let mut px: Vec<Rgb> = img.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    let mut palette = Vec::with_capacity(1 << depth);
    median_cut(&mut px, depth, &mut palette);
    dither(img, &palette);
}

/// Splits the pixels `depth` times at the median of their widest channel and averages each bucket.
fn median_cut(px: &mut [Rgb], depth: u32, palette: &mut Vec<Rgb>) {
    if px.is_empty() {
        return;
    }
    if depth == 0 || px.len() == 1 {
        let mut sum = [0u64; 3];
        for p in px.iter() {
            (0..3).for_each(|c| sum[c] += p[c] as u64);
        }
        palette.push(sum.map(|s| (s / px.len() as u64) as u8));
        return;
    }
    let (mut lo, mut hi) = ([255u8; 3], [0u8; 3]);
    for p in px.iter() {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let widest = (0..3).max_by_key(|&c| hi[c] - lo[c]).unwrap_or(0);
    let mid = px.len() / 2;
    px.select_nth_unstable_by_key(mid, |p| p[widest]);
    let (a, b) = px.split_at_mut(mid);
    median_cut(a, depth - 1, palette);
    median_cut(b, depth - 1, palette);
}

fn closest(palette: &[Rgb], c: Rgb) -> Rgb {
    let distance = |p: &Rgb| (0..3).map(|i| p[i].abs_diff(c[i]) as u32).sum::<u32>();
    palette.iter().copied().min_by_key(distance).unwrap_or(c)
}

/// Floyd-Steinberg error diffusion.
fn dither(img: &mut RgbaImage, palette: &[Rgb]) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    for y in 0..h {
        for x in 0..w {
            let p = img.get_pixel_mut(x as u32, y as u32);
            let old = [p[0], p[1], p[2]];
            let new = closest(palette, old);
            p.0[..3].copy_from_slice(&new);
            for (dx, dy, share) in [(1, 0, 7.0), (-1, 1, 3.0), (0, 1, 5.0), (1, 1, 1.0f32)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || nx >= w || ny >= h {
                    continue;
                }
                let n = img.get_pixel_mut(nx as u32, ny as u32);
                for c in 0..3 {
                    let err = (share / 16.0 * (old[c] as i32 - new[c] as i32) as f32).round() as i32;
                    n[c] = (n[c] as i32 + err).clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// Black and white 2x2 cells with more white dots the brighter the cell is.
fn halftone(img: &mut RgbaImage) {
    let luma = |p: &Rgba<u8>| (p[0] as u64 + p[1] as u64 + p[2] as u64) / 3;
    let (w, h) = img.dimensions();
    let average = img.pixels().map(luma).sum::<u64>() / (w as u64 * h as u64).max(1);
    let threshold = (average / 2).max(1);
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let cell = [(x, y + 1), (x + 1, y), (x + 1, y + 1), (x, y)].map(|(x, y)| (x < w && y < h).then_some((x, y)));
            let count = cell.iter().flatten().count() as u64;
            let mean = cell.iter().flatten().map(|&(x, y)| luma(img.get_pixel(x, y))).sum::<u64>() / count;
            for (i, (x, y)) in cell.iter().enumerate().filter_map(|(i, c)| c.map(|c| (i, c))) {
                let v = if mean >= threshold * (i as u64 + 1) { 255 } else { 0 };
                img.get_pixel_mut(x, y).0[..3].fill(v);
            }
        }
    }
}
