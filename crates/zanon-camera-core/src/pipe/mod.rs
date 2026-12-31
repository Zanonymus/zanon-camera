//! Image pipe: takes any picture, shrinks it, re-encodes it from bare pixels and hands it on, so
//! nothing but the image itself is shared. Includes the editing tools.
//!
//! The workflow, default values and filters follow Imagepipe by Pawel Dube
//! (<https://codeberg.org/Starfish/Imagepipe>, GPL-3.0-or-later), reimplemented in Rust.

pub mod crop;
pub mod draw;
pub mod editor;
pub mod filters;
pub mod settings;
pub mod text;

use std::io::Cursor;

use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, RgbaImage};

use crate::capture::{Error, Frame, Rotation};
pub use editor::Editor;
pub use filters::Filter;
pub use settings::{Format, Resize, Settings};

/// Decodes formats we have no decoder for (HEIC, AVIF, ...) with whatever the platform offers.
pub type FallbackDecoder = fn(&[u8]) -> Option<RgbaImage>;

/// Decodes JPEG, PNG or WebP and turns the pixels upright, so the EXIF orientation is not needed any more.
pub fn decode(data: &[u8], fallback: Option<FallbackDecoder>) -> Result<RgbaImage, Error> {
    decode_native(data).or_else(|e| fallback.and_then(|f| f(data)).ok_or(e))
}

fn decode_native(data: &[u8]) -> Result<RgbaImage, Error> {
    let mut decoder = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| Error::Encode(e.into()))?
        .into_decoder()
        .map_err(Error::Encode)?;
    // Unreadable EXIF must not stop us from opening the picture.
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(Error::Encode)?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img.into_rgba8())
}

/// Scales to the size wanted by `settings`. Pictures that are already small enough are left alone.
pub fn resize(img: RgbaImage, settings: &Settings) -> RgbaImage {
    let (w, h) = settings.target_size(img.width(), img.height());
    if (w, h) == img.dimensions() {
        return img;
    }
    imageops::resize(&img, w, h, FilterType::Triangle)
}

/// Encodes bare pixels. No encoder here is ever given metadata, so none can end up in the file.
pub fn encode(img: &RgbaImage, format: Format, quality: u8) -> Result<Vec<u8>, Error> {
    let (w, h) = img.dimensions();
    let mut out = Vec::new();
    let opaque = img.pixels().all(|p| p[3] == 255);
    if format == Format::Jpeg || opaque {
        let rgb = flatten(img);
        match format {
            Format::Jpeg => JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(&rgb, w, h, ExtendedColorType::Rgb8),
            Format::Png => PngEncoder::new(&mut out).write_image(&rgb, w, h, ExtendedColorType::Rgb8),
            Format::Webp => WebPEncoder::new_lossless(&mut out).write_image(&rgb, w, h, ExtendedColorType::Rgb8),
        }
    } else {
        match format {
            Format::Png => PngEncoder::new(&mut out).write_image(img, w, h, ExtendedColorType::Rgba8),
            _ => WebPEncoder::new_lossless(&mut out).write_image(img, w, h, ExtendedColorType::Rgba8),
        }
    }
    .map_err(Error::Encode)?;
    Ok(out)
}

/// RGB pixels with transparency blended onto white.
fn flatten(img: &RgbaImage) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(img.as_raw().len() / 4 * 3);
    for p in img.pixels() {
        let a = p[3] as u32;
        rgb.extend(p.0[..3].iter().map(|&c| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8));
    }
    rgb
}

/// The whole pipe for one picture: decode, rotate, shrink, optional filter, encode.
pub fn pipe(data: &[u8], settings: &Settings, fallback: Option<FallbackDecoder>) -> Result<Vec<u8>, Error> {
    finish(decode(data, fallback)?, settings)
}

/// Same for a frame straight from the sensor, before any file exists.
pub fn pipe_frame(frame: Frame, rotation: Rotation, settings: &Settings) -> Result<Vec<u8>, Error> {
    let f = frame.rotated(rotation)?;
    let rgb = image::RgbImage::from_raw(f.width, f.height, f.rgb).ok_or(Error::BadFrame)?;
    finish(DynamicImage::ImageRgb8(rgb).into_rgba8(), settings)
}

fn finish(img: RgbaImage, settings: &Settings) -> Result<Vec<u8>, Error> {
    let mut img = resize(img, settings);
    if settings.auto_filter {
        filters::apply(&mut img, settings.filter);
    }
    encode(&img, settings.format, settings.quality)
}

#[cfg(test)]
mod tests;
