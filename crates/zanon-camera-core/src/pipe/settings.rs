use super::Filter;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resize {
    Width,
    Height,
    /// The longer side gets the wanted size.
    Longest,
    /// The shorter side gets the wanted size.
    Shortest,
    Percent,
}

impl Resize {
    pub const ALL: [Resize; 5] = [Resize::Longest, Resize::Shortest, Resize::Width, Resize::Height, Resize::Percent];

    pub fn name(self) -> &'static str {
        match self {
            Resize::Width => "Width",
            Resize::Height => "Height",
            Resize::Longest => "Longest side",
            Resize::Shortest => "Shortest side",
            Resize::Percent => "Percent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    /// Lossless only: there is no lossy WebP encoder in pure Rust.
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Jpeg, Format::Png, Format::Webp];

    pub fn name(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG",
            Format::Png => "PNG",
            Format::Webp => "WebP",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Webp => "webp",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Format::Jpeg => "image/jpeg",
            Format::Png => "image/png",
            Format::Webp => "image/webp",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub resize: Resize,
    /// Pixels, or percent for [`Resize::Percent`].
    pub size: u32,
    pub quality: u8,
    pub format: Format,
    pub filter: Filter,
    /// Apply `filter` to every picture that goes through the pipe.
    pub auto_filter: bool,
    /// Pass received pictures on at once instead of waiting for a tap on Share.
    pub auto_share: bool,
    /// Shrink and re-encode new photos with these settings as they are taken.
    pub pipe_photos: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            resize: Resize::Longest,
            size: 1024,
            quality: 70,
            format: Format::Jpeg,
            filter: Filter::Greyscale,
            auto_filter: false,
            auto_share: true,
            pipe_photos: false,
        }
    }
}

impl Settings {
    /// Size after scaling, keeping the aspect ratio and never enlarging.
    pub fn target_size(&self, w: u32, h: u32) -> (u32, u32) {
        let size = self.size.max(1) as f64;
        let (w, h) = (w as f64, h as f64);
        let scale = match self.resize {
            Resize::Width => size / w,
            Resize::Height => size / h,
            Resize::Longest => size / w.max(h),
            Resize::Shortest => size / w.min(h),
            Resize::Percent => size / 100.0,
        }
        .min(1.0);
        ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32)
    }

    /// `key=value` lines. Unknown keys and broken values are ignored on reading.
    pub fn to_text(&self) -> String {
        let pos = |i: Option<usize>| i.unwrap_or(0);
        format!(
            "resize={}\nsize={}\nquality={}\nformat={}\nfilter={}\nauto_filter={}\nauto_share={}\npipe_photos={}\n",
            pos(Resize::ALL.iter().position(|r| *r == self.resize)),
            self.size,
            self.quality,
            self.format.extension(),
            pos(Filter::ALL.iter().position(|f| *f == self.filter)),
            self.auto_filter,
            self.auto_share,
            self.pipe_photos,
        )
    }

    pub fn from_text(text: &str) -> Settings {
        let mut s = Settings::default();
        for (key, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            let index = v.parse::<usize>().ok();
            match key.trim() {
                "resize" => s.resize = index.and_then(|i| Resize::ALL.get(i).copied()).unwrap_or(s.resize),
                "size" => s.size = v.parse().ok().filter(|&n| n > 0).unwrap_or(s.size),
                "quality" => s.quality = v.parse().ok().filter(|n| (1..=100).contains(n)).unwrap_or(s.quality),
                "format" => s.format = Format::ALL.into_iter().find(|f| f.extension() == v).unwrap_or(s.format),
                "filter" => s.filter = index.and_then(|i| Filter::ALL.get(i).copied()).unwrap_or(s.filter),
                "auto_filter" => s.auto_filter = v == "true",
                "auto_share" => s.auto_share = v == "true",
                "pipe_photos" => s.pipe_photos = v == "true",
                _ => {}
            }
        }
        s
    }
}
