/// Decodes every QR code found in an 8-bit grayscale frame (`width * height` bytes, row-major).
pub fn scan_gray(width: usize, height: usize, pixels: &[u8]) -> Vec<String> {
    assert_eq!(pixels.len(), width * height);
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        pixels[y * width + x]
    });
    img.detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
        .collect()
}

/// First code in a camera picture, dark on light or light on dark.
pub fn scan_first(width: usize, height: usize, mut pixels: Vec<u8>) -> Option<String> {
    scan_gray(width, height, &pixels).into_iter().next().or_else(|| {
        pixels.iter_mut().for_each(|p| *p = 255 - *p);
        scan_gray(width, height, &pixels).into_iter().next()
    })
}

/// Decides when a result is news, so a result the user closed does not pop up again while the
/// camera still points at the same code.
#[derive(Default)]
pub struct Tracker {
    current: Option<String>,
    misses: u32,
}

impl Tracker {
    /// Takes the outcome of one scan and returns a text to show, if there is a new one.
    pub fn update(&mut self, code: Option<String>) -> Option<String> {
        if code.is_none() {
            self.misses += 1;
            if self.misses >= 10 {
                self.current = None;
            }
            return None;
        }
        self.misses = 0;
        if code == self.current {
            return None;
        }
        self.current = code.clone();
        code
    }
}

/// True for links that are safe to hand to another app when the user asks for it.
pub fn is_link(text: &str) -> bool {
    let scheme = text.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    let known = matches!(scheme.as_deref(), Some("http" | "https" | "mailto" | "tel" | "sms" | "geo"));
    known && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws a code the way a camera sees it: turned, small in the frame, uneven light, noise.
    fn photo_of(text: &str, w: usize, h: usize, module: f32, degrees: f32, inverted: bool) -> Vec<u8> {
        let code = qrcode::QrCode::new(text).unwrap();
        let n = code.width() as f32;
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut noise = 12345u32;
        (0..w * h)
            .map(|i| {
                let (dx, dy) = ((i % w) as f32 - w as f32 / 2.0, (i / w) as f32 - h as f32 / 2.0);
                let (mx, my) = ((dx * cos + dy * sin) / module + n / 2.0, (dy * cos - dx * sin) / module + n / 2.0);
                let inside = |v: f32| (0.0..n).contains(&v);
                let dark = inside(mx) && inside(my) && code[(mx as usize, my as usize)] == qrcode::Color::Dark;
                noise = noise.wrapping_mul(1103515245).wrapping_add(12345);
                let light = 0.6 + 0.4 * (i % w) as f32 / w as f32;
                (if dark != inverted { 40.0 } else { 220.0 } * light + (noise >> 16) as f32 % 20.0) as u8
            })
            .collect()
    }

    #[test]
    fn reads_codes_like_a_camera_sees_them() {
        let text = "https://example.org/a/rather/long/link?with=parameters&and=more";
        for degrees in [0.0, 17.0, 90.0, 200.0] {
            for inverted in [false, true] {
                let px = photo_of(text, 1280, 960, 5.0, degrees, inverted);
                assert_eq!(scan_first(1280, 960, px).as_deref(), Some(text), "{degrees} degrees, inverted {inverted}");
            }
        }
    }

    #[test]
    fn tracker_shows_each_code_once() {
        let mut t = Tracker::default();
        let a = || Some("a".to_string());
        assert_eq!(t.update(a()), a());
        assert_eq!(t.update(a()), None);
        assert_eq!(t.update(None), None);
        assert_eq!(t.update(a()), None, "one missed scan is not a new code");
        assert_eq!(t.update(Some("b".into())), Some("b".into()));
        (0..10).for_each(|_| assert_eq!(t.update(None), None));
        assert_eq!(t.update(Some("b".into())), Some("b".into()), "looked away and back");
    }

    #[test]
    fn only_plain_links_can_be_opened() {
        for ok in ["https://example.org", "HTTP://EXAMPLE.ORG", "mailto:a@b.c", "tel:123", "geo:1,2"] {
            assert!(is_link(ok), "{ok}");
        }
        for no in ["hello", "WIFI:S:x;P:y;;", "file:///etc/passwd", "intent://x#Intent;end", "javascript:alert(1)", "https://a b", "-x", ""] {
            assert!(!is_link(no), "{no}");
        }
    }

    #[test]
    fn decodes_generated_qr() {
        let code = qrcode::QrCode::new(b"https://example.org/zanon").unwrap();
        let scale = 6;
        let quiet = 4;
        let n = code.width();
        let size = (n + quiet * 2) * scale;
        let mut px = vec![255u8; size * size];
        for y in 0..n {
            for x in 0..n {
                if code[(x, y)] == qrcode::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px[((y + quiet) * scale + dy) * size + (x + quiet) * scale + dx] = 0;
                        }
                    }
                }
            }
        }
        assert_eq!(scan_gray(size, size, &px), vec!["https://example.org/zanon"]);
    }

    #[test]
    fn blank_frame_has_no_codes() {
        assert!(scan_gray(32, 32, &[255; 32 * 32]).is_empty());
    }
}
