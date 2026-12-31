//! Crop frame handling, in fractions of the image (0..1) so it does not depend on the view size.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const FULL: Rect = Rect { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };

    /// Largest centred frame with `aspect` (fraction-space width / height), or everything.
    pub fn centered(aspect: Option<f32>) -> Rect {
        let Some(a) = aspect else { return Rect::FULL };
        let (w, h) = if a >= 1.0 { (1.0, 1.0 / a) } else { (a, 1.0) };
        Rect { left: (1.0 - w) / 2.0, top: (1.0 - h) / 2.0, right: (1.0 + w) / 2.0, bottom: (1.0 + h) / 2.0 }
    }

    /// Pixel rectangle `(x, y, w, h)`, at least one pixel in size and inside the image.
    pub fn to_pixels(self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let side = |a: f32, b: f32, n: u32| {
            let start = ((a * n as f32).round() as u32).min(n.saturating_sub(1));
            let end = ((b * n as f32).round() as u32).clamp(start + 1, n);
            (start, end - start)
        };
        let ((x, cw), (y, ch)) = (side(self.left, self.right, w), side(self.top, self.bottom, h));
        (x, y, cw, ch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Move,
    /// Which sides follow the finger: right (else left), bottom (else top).
    Corner { right: bool, bottom: bool },
}

/// One drag on the crop frame, from press to release.
pub struct Drag {
    grip: Grip,
    start: Rect,
    from: (f32, f32),
}

const MIN: f32 = 0.05;

impl Drag {
    /// The outer third of the frame grabs the nearest corner, the middle moves the whole frame.
    pub fn start(rect: Rect, x: f32, y: f32) -> Drag {
        let fx = (x - rect.left) / (rect.right - rect.left);
        let fy = (y - rect.top) / (rect.bottom - rect.top);
        let middle = |f: f32| (0.33..=0.67).contains(&f);
        let grip = if middle(fx) && middle(fy) { Grip::Move } else { Grip::Corner { right: fx > 0.5, bottom: fy > 0.5 } };
        Drag { grip, start: rect, from: (x, y) }
    }

    /// Frame for the current finger position; `aspect` as in [`Rect::centered`].
    pub fn to(&self, x: f32, y: f32, aspect: Option<f32>) -> Rect {
        let (dx, dy) = (x - self.from.0, y - self.from.1);
        let s = self.start;
        let Grip::Corner { right, bottom } = self.grip else {
            let dx = dx.clamp(-s.left, 1.0 - s.right);
            let dy = dy.clamp(-s.top, 1.0 - s.bottom);
            return Rect { left: s.left + dx, top: s.top + dy, right: s.right + dx, bottom: s.bottom + dy };
        };
        // The opposite corner stays put; width and height grow away from it up to the image border.
        let max_w = if right { 1.0 - s.left } else { s.right };
        let max_h = if bottom { 1.0 - s.top } else { s.bottom };
        let mut w = (s.right - s.left + if right { dx } else { -dx }).clamp(MIN.min(max_w), max_w);
        let mut h = (s.bottom - s.top + if bottom { dy } else { -dy }).clamp(MIN.min(max_h), max_h);
        if let Some(a) = aspect {
            w = w.max(h * a).min(max_w).min(max_h * a);
            h = w / a;
        }
        let (left, right) = if right { (s.left, s.left + w) } else { (s.right - w, s.right) };
        let (top, bottom) = if bottom { (s.top, s.top + h) } else { (s.bottom - h, s.bottom) };
        Rect { left, top, right, bottom }
    }
}
