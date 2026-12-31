use std::collections::VecDeque;

use ab_glyph::FontVec;
use image::{imageops, RgbaImage};

use super::crop::Rect;
use super::text::{self, Style};
use super::{decode, draw, encode, filters, resize, FallbackDecoder, Filter, Settings};
use crate::capture::{Error, Rotation};

/// Memory allowed for undo steps, so big pictures get fewer steps instead of more RAM.
const HISTORY_BYTES: usize = 64 << 20;
const HISTORY_STEPS: usize = 20;

/// One open picture with undo history.
pub struct Editor {
    source: Vec<u8>,
    fallback: Option<FallbackDecoder>,
    original_size: (u32, u32),
    image: RgbaImage,
    undo: VecDeque<RgbaImage>,
    redo: Vec<RgbaImage>,
    edited: bool,
    font: Option<FontVec>,
}

impl Editor {
    /// Opens a picture already shrunk (and filtered, if wanted) like the pipe would send it.
    pub fn open(source: Vec<u8>, settings: &Settings, fallback: Option<FallbackDecoder>) -> Result<Editor, Error> {
        let full = decode(&source, fallback)?;
        let original_size = full.dimensions();
        let mut image = resize(full, settings);
        if settings.auto_filter {
            filters::apply(&mut image, settings.filter);
        }
        Ok(Editor { source, fallback, original_size, image, undo: VecDeque::new(), redo: Vec::new(), edited: false, font: None })
    }

    pub fn image(&self) -> &RgbaImage {
        &self.image
    }

    pub fn original_size(&self) -> (u32, u32) {
        self.original_size
    }

    pub fn original_bytes(&self) -> usize {
        self.source.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Starts an undoable change; brush strokes call this once per stroke.
    pub fn checkpoint(&mut self) {
        self.redo.clear();
        self.edited = true;
        self.undo.push_back(self.image.clone());
        while self.undo.len() > 1 && (self.undo.len() > HISTORY_STEPS || self.undo.iter().map(|i| i.as_raw().len()).sum::<usize>() > HISTORY_BYTES) {
            self.undo.pop_front();
        }
    }

    fn replace(&mut self, image: RgbaImage) {
        self.checkpoint();
        self.image = image;
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.image, prev));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push_back(std::mem::replace(&mut self.image, next));
        }
    }

    /// Throws all edits away and loads the original again.
    pub fn reset(&mut self, settings: &Settings) -> Result<(), Error> {
        let font = self.font.take();
        *self = Editor::open(std::mem::take(&mut self.source), settings, self.fallback)?;
        self.font = font;
        Ok(())
    }

    /// Applies a changed target size: from the original if nothing was edited, else to the edited picture.
    pub fn resize(&mut self, settings: &Settings) -> Result<(), Error> {
        if !self.edited {
            return self.reset(settings);
        }
        if settings.target_size(self.image.width(), self.image.height()) != self.image.dimensions() {
            self.replace(resize(self.image.clone(), settings));
        }
        Ok(())
    }

    pub fn crop(&mut self, rect: Rect) {
        let (x, y, w, h) = rect.to_pixels(self.image.width(), self.image.height());
        if (w, h) != self.image.dimensions() {
            self.replace(imageops::crop_imm(&self.image, x, y, w, h).to_image());
        }
    }

    pub fn rotate(&mut self, rotation: Rotation) {
        match rotation {
            Rotation::None => {}
            Rotation::Cw90 => self.replace(imageops::rotate90(&self.image)),
            Rotation::Cw180 => self.replace(imageops::rotate180(&self.image)),
            Rotation::Cw270 => self.replace(imageops::rotate270(&self.image)),
        }
    }

    /// What [`Editor::straighten`] would give, for a live preview.
    pub fn straightened(&self, degrees: f32, crop: bool) -> RgbaImage {
        draw::rotate(&self.image, degrees, crop)
    }

    pub fn straighten(&mut self, degrees: f32, crop: bool) {
        if degrees != 0.0 {
            self.replace(self.straightened(degrees, crop));
        }
    }

    pub fn flip(&mut self, vertical: bool) {
        self.replace(if vertical { imageops::flip_vertical(&self.image) } else { imageops::flip_horizontal(&self.image) });
    }

    pub fn filter(&mut self, filter: Filter) {
        self.checkpoint();
        filters::apply(&mut self.image, filter);
    }

    pub fn paint(&mut self, a: (f32, f32), b: (f32, f32), size: f32, color: [u8; 3]) {
        draw::paint(&mut self.image, a, b, size, color);
    }

    pub fn blur(&mut self, a: (f32, f32), b: (f32, f32), size: f32) {
        draw::blur(&mut self.image, a, b, size);
    }

    /// Returns false if the system has no usable font.
    pub fn text(&mut self, text: &str, at: (f32, f32), size: f32, color: [u8; 3], style: Style) -> bool {
        if self.font.is_none() {
            self.font = text::system_font();
        }
        let Some(font) = self.font.take() else { return false };
        self.checkpoint();
        text::draw(&mut self.image, &font, text, at, size, color, style);
        self.font = Some(font);
        true
    }

    pub fn color_at(&self, x: f32, y: f32) -> Option<[u8; 3]> {
        if x < 0.0 || y < 0.0 {
            return None;
        }
        self.image.get_pixel_checked(x as u32, y as u32).map(|p| [p[0], p[1], p[2]])
    }

    pub fn encode(&self, settings: &Settings) -> Result<Vec<u8>, Error> {
        encode(&self.image, settings.format, settings.quality)
    }
}
