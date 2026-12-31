//! Connects the picture page to the image pipe. Pictures are handled on one worker thread; the
//! platform only provides loading, saving, sharing and picking.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak};
use zanon_camera_core::capture::Rotation;
use zanon_camera_core::pipe::crop::{Drag, Rect};
use zanon_camera_core::pipe::text::Style;
use zanon_camera_core::pipe::{self, filters, Editor, FallbackDecoder, Filter, Format, Resize, Settings};

use crate::{FilterItem, MainWindow, Pipe, Tool};

/// What differs between platforms. Pictures are named by an opaque string: a path or a content URI.
pub trait Host: Send + 'static {
    fn load(&self, source: &str) -> Result<Vec<u8>, String>;
    fn save(&self, data: &[u8], format: Format) -> Result<String, String>;
    /// Lets the user choose pictures. Hosts that get the answer later return nothing here.
    fn pick(&self) -> Vec<String>;
    /// `None` if the platform has no way to share; pictures are only saved then.
    fn share(&self, saved: &[String], format: Format) -> Option<Result<(), String>>;
    fn can_share(&self) -> bool;
    /// How to tell the user where a saved picture went.
    fn describe(&self, saved: &str) -> String;
    fn fallback(&self) -> Option<FallbackDecoder> {
        None
    }
}

/// Longest side of the on-screen copy.
const PREVIEW_MAX: u32 = 1600;
const THUMB: u32 = 160;

enum Cmd {
    /// Pictures from the picker or from another app; `received` ones may be passed on at once.
    Open { sources: Vec<String>, received: bool },
    Pick,
    Save,
    Share,
    Undo,
    Redo,
    Reset,
    Settings(Settings),
    Resize(Settings),
    Filters,
    Filter(Filter),
    Crop(Rect),
    Rotate(Rotation),
    Flip(bool),
    Straighten { degrees: f32, crop: bool, apply: bool },
    BeginStroke,
    Paint { a: (f32, f32), b: (f32, f32), size: f32, color: [u8; 3] },
    Blur { a: (f32, f32), b: (f32, f32), size: f32 },
    Text { text: String, at: (f32, f32), size: f32, color: [u8; 3], style: Style },
    PickColor(f32, f32),
    Close,
}

/// Handle for the platform code.
#[derive(Clone)]
pub struct PipeHandle {
    tx: Sender<Cmd>,
    settings: Arc<Mutex<Settings>>,
    open: Arc<AtomicBool>,
    weak: Weak<MainWindow>,
}

impl PipeHandle {
    /// Opens the page, with pictures if there are any.
    pub fn open(&self, sources: Vec<String>, received: bool) {
        self.open.store(true, Ordering::Relaxed);
        let _ = self.weak.upgrade_in_event_loop(|ui| ui.global::<Pipe>().set_open(true));
        if !sources.is_empty() {
            let _ = self.tx.send(Cmd::Open { sources, received });
        }
    }

    /// True while the page covers the camera, which can rest meanwhile.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    /// Settings for new photos, if the user wants them shrunk too.
    pub fn photo_settings(&self) -> Option<Settings> {
        let s = self.settings.lock().unwrap();
        s.pipe_photos.then(|| s.clone())
    }
}

pub fn toast(weak: &Weak<MainWindow>, msg: impl Into<String>) {
    let msg: slint::SharedString = msg.into().into();
    let _ = weak.upgrade_in_event_loop(move |ui| {
        ui.set_toast(msg.clone());
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(2500), move || {
            if let Some(ui) = weak.upgrade().filter(|ui| ui.get_toast() == msg) {
                ui.set_toast("".into());
            }
        });
    });
}

fn aspect(index: i32) -> Option<f32> {
    [None, Some(1.0), Some(4.0 / 3.0), Some(3.0 / 4.0), Some(16.0 / 9.0), Some(9.0 / 16.0)].get(index as usize).copied().flatten()
}

fn show_settings(p: &Pipe, s: &Settings) {
    p.set_resize_mode(Resize::ALL.iter().position(|r| *r == s.resize).unwrap_or(0) as i32);
    p.set_size_text(s.size.to_string().into());
    p.set_quality(s.quality as f32);
    p.set_format(Format::ALL.iter().position(|f| *f == s.format).unwrap_or(0) as i32);
    p.set_filter(Filter::ALL.iter().position(|f| *f == s.filter).unwrap_or(0) as i32);
    p.set_auto_filter(s.auto_filter);
    p.set_auto_share(s.auto_share);
    p.set_pipe_photos(s.pipe_photos);
}

fn read_settings(p: &Pipe) -> Settings {
    let d = Settings::default();
    let s = Settings {
        resize: Resize::ALL.get(p.get_resize_mode() as usize).copied().unwrap_or(d.resize),
        size: p.get_size_text().trim().parse().ok().filter(|&n| n > 0).unwrap_or(d.size),
        quality: p.get_quality().round().clamp(1.0, 100.0) as u8,
        format: Format::ALL.get(p.get_format() as usize).copied().unwrap_or(d.format),
        filter: Filter::ALL.get(p.get_filter() as usize).copied().unwrap_or(d.filter),
        auto_filter: p.get_auto_filter(),
        auto_share: p.get_auto_share(),
        pipe_photos: p.get_pipe_photos(),
    };
    p.set_size_text(s.size.to_string().into());
    s
}

fn set_crop(p: &Pipe, r: Rect) {
    p.set_crop_left(r.left);
    p.set_crop_top(r.top);
    p.set_crop_right(r.right);
    p.set_crop_bottom(r.bottom);
}

/// Aspect ratio of the crop frame in fractions of the current picture.
fn crop_aspect(p: &Pipe) -> Option<f32> {
    aspect(p.get_aspect()).map(|a| a * p.get_image_height() / p.get_image_width())
}

/// Wires the page up and starts the worker. `config` is where settings are kept.
pub fn start(ui: &MainWindow, host: impl Host, config: Option<PathBuf>) -> PipeHandle {
    let stored = config.as_ref().and_then(|c| std::fs::read_to_string(c).ok()).unwrap_or_default();
    let settings = Arc::new(Mutex::new(Settings::from_text(&stored)));
    let (tx, rx) = mpsc::channel();
    let open = Arc::new(AtomicBool::new(false));
    let p = ui.global::<Pipe>();
    show_settings(&p, &settings.lock().unwrap());
    p.set_can_share(host.can_share());

    let send = |cmd: fn(&Pipe) -> Cmd| {
        let (tx, weak) = (tx.clone(), ui.as_weak());
        move || {
            if let Some(ui) = weak.upgrade() {
                let _ = tx.send(cmd(&ui.global::<Pipe>()));
            }
        }
    };
    p.on_pick(send(|_| Cmd::Pick));
    p.on_save(send(|_| Cmd::Save));
    p.on_share(send(|_| Cmd::Share));
    p.on_undo(send(|_| Cmd::Undo));
    p.on_redo(send(|_| Cmd::Redo));
    p.on_reset(send(|_| Cmd::Reset));
    p.on_size_changed(send(|p| Cmd::Resize(read_settings(p))));
    p.on_settings_changed(send(|p| Cmd::Settings(read_settings(p))));
    p.on_apply_crop(send(|p| {
        let r = Rect { left: p.get_crop_left(), top: p.get_crop_top(), right: p.get_crop_right(), bottom: p.get_crop_bottom() };
        Cmd::Crop(r)
    }));
    {
        let (tx, weak, open) = (tx.clone(), ui.as_weak(), open.clone());
        p.on_close(move || {
            open.store(false, Ordering::Relaxed);
            if let Some(ui) = weak.upgrade() {
                ui.global::<Pipe>().set_open(false);
            }
            let _ = tx.send(Cmd::Close);
        });
    }
    {
        let (tx, weak) = (tx.clone(), ui.as_weak());
        p.on_tool_changed(move || {
            let Some(ui) = weak.upgrade() else { return };
            let p = ui.global::<Pipe>();
            p.set_picking(false);
            p.set_angle(0.0);
            set_crop(&p, Rect::centered(crop_aspect(&p)));
            // Drops a straightening preview that was not applied.
            let _ = tx.send(Cmd::Straighten { degrees: 0.0, crop: false, apply: false });
            if p.get_tool() == Tool::Filter {
                let _ = tx.send(Cmd::Filters);
            }
        });
    }
    {
        let weak = ui.as_weak();
        p.on_set_aspect(move |_| {
            if let Some(ui) = weak.upgrade() {
                let p = ui.global::<Pipe>();
                set_crop(&p, Rect::centered(crop_aspect(&p)));
            }
        });
    }
    let sender = tx.clone();
    p.on_rotate(move |right| {
        let _ = sender.send(Cmd::Rotate(if right { Rotation::Cw90 } else { Rotation::Cw270 }));
    });
    let sender = tx.clone();
    p.on_flip(move |vertical| {
        let _ = sender.send(Cmd::Flip(vertical));
    });
    {
        let (tx, weak) = (tx.clone(), ui.as_weak());
        p.on_straighten(move |degrees, apply| {
            if let Some(ui) = weak.upgrade() {
                let crop = ui.global::<Pipe>().get_crop_corners();
                let _ = tx.send(Cmd::Straighten { degrees, crop, apply });
            }
        });
    }
    {
        let (tx, weak) = (tx.clone(), ui.as_weak());
        p.on_apply_filter(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let _ = tx.send(Cmd::Settings(read_settings(&ui.global::<Pipe>())));
            if let Some(f) = Filter::ALL.get(i as usize) {
                let _ = tx.send(Cmd::Filter(*f));
            }
        });
    }
    wire_pointer(ui, &tx);

    let handle = PipeHandle { tx, settings: settings.clone(), open: open.clone(), weak: ui.as_weak() };
    let worker = Worker { weak: ui.as_weak(), host, config, settings, open, editor: None, straighten: None, encoded: None, saved: None };
    std::thread::spawn(move || worker.run(rx));
    handle
}

fn wire_pointer(ui: &MainWindow, tx: &Sender<Cmd>) {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let p = ui.global::<Pipe>();
    let drag: Rc<RefCell<Option<Drag>>> = Rc::default();
    let last: Rc<Cell<Option<(f32, f32)>>> = Rc::default();

    let (weak, sender, drag_, last_) = (ui.as_weak(), tx.clone(), drag.clone(), last.clone());
    p.on_press(move |x, y| {
        let Some(ui) = weak.upgrade() else { return };
        let p = ui.global::<Pipe>();
        let (w, h) = (p.get_image_width(), p.get_image_height());
        let at = (x * w, y * h);
        if p.get_picking() {
            p.set_picking(false);
            let _ = sender.send(Cmd::PickColor(at.0, at.1));
            return;
        }
        match p.get_tool() {
            Tool::Crop => {
                let r = Rect { left: p.get_crop_left(), top: p.get_crop_top(), right: p.get_crop_right(), bottom: p.get_crop_bottom() };
                *drag_.borrow_mut() = Some(Drag::start(r, x, y));
            }
            Tool::Paint | Tool::Blur => {
                last_.set(Some(at));
                let _ = sender.send(Cmd::BeginStroke);
                let _ = sender.send(stroke(&p, at, at));
            }
            Tool::Text if !p.get_text().trim().is_empty() => {
                let c = p.get_color();
                let style = Style { bold: p.get_bold(), italic: p.get_italic(), underline: p.get_underline(), strikethrough: p.get_strikethrough() };
                let color = [c.red(), c.green(), c.blue()];
                let _ = sender.send(Cmd::Text { text: p.get_text().into(), at, size: brush_px(&p), color, style });
            }
            _ => {}
        }
    });
    let (weak, sender, drag_, last_) = (ui.as_weak(), tx.clone(), drag.clone(), last.clone());
    p.on_drag(move |x, y| {
        let Some(ui) = weak.upgrade() else { return };
        let p = ui.global::<Pipe>();
        if let Some(d) = &*drag_.borrow() {
            set_crop(&p, d.to(x, y, crop_aspect(&p)));
        }
        if let Some(from) = last_.get() {
            let to = (x * p.get_image_width(), y * p.get_image_height());
            last_.set(Some(to));
            let _ = sender.send(stroke(&p, from, to));
        }
    });
    p.on_release(move || {
        *drag.borrow_mut() = None;
        last.set(None);
    });
}

/// Brush size in picture pixels; the slider is in percent of the longer side.
fn brush_px(p: &Pipe) -> f32 {
    p.get_brush() / 100.0 * p.get_image_width().max(p.get_image_height())
}

fn stroke(p: &Pipe, a: (f32, f32), b: (f32, f32)) -> Cmd {
    let size = brush_px(p);
    if p.get_tool() == Tool::Blur {
        return Cmd::Blur { a, b, size };
    }
    let c = p.get_color();
    Cmd::Paint { a, b, size, color: [c.red(), c.green(), c.blue()] }
}

fn pixels(img: &image::RgbaImage, max: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    let (w, h) = img.dimensions();
    if w.max(h) <= max {
        return SharedPixelBuffer::clone_from_slice(img.as_raw(), w, h);
    }
    let k = max as f32 / w.max(h) as f32;
    let small = image::imageops::thumbnail(img, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    SharedPixelBuffer::clone_from_slice(small.as_raw(), small.width(), small.height())
}

fn bytes(n: usize) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{} KB", n / 1024),
        _ => format!("{:.1} MB", n as f32 / 1_048_576.0),
    }
}

struct Worker<H: Host> {
    weak: Weak<MainWindow>,
    host: H,
    config: Option<PathBuf>,
    settings: Arc<Mutex<Settings>>,
    open: Arc<AtomicBool>,
    editor: Option<Editor>,
    /// Angle and corner choice of a straightening that is only previewed so far.
    straighten: Option<(f32, bool)>,
    /// The finished file for the current state.
    encoded: Option<Vec<u8>>,
    /// Where the current state was saved, so sharing it again does not save it twice.
    saved: Option<String>,
}

impl<H: Host> Worker<H> {
    fn run(mut self, rx: Receiver<Cmd>) {
        while let Ok(first) = rx.recv() {
            let mut next = Some(first);
            // Work off everything that is waiting before drawing, so a fast finger never queues up.
            // Once it stays quiet for a moment, encode to show the real result and its size.
            loop {
                let mut redraw = false;
                while let Some(cmd) = next.take().or_else(|| rx.try_recv().ok()) {
                    if self.handle(cmd) {
                        // At once, because the next command may already be Save.
                        self.encoded = None;
                        self.saved = None;
                        redraw = true;
                    }
                }
                if redraw {
                    self.show();
                }
                if self.encoded.is_some() || self.editor.is_none() {
                    break;
                }
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(cmd) => next = Some(cmd),
                    Err(RecvTimeoutError::Timeout) => {
                        self.show_result();
                        break;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }

    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    fn store(&self, s: Settings) {
        if let Some(path) = &self.config {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, s.to_text());
        }
        *self.settings.lock().unwrap() = s;
    }

    fn busy(&self, busy: bool) {
        let _ = self.weak.upgrade_in_event_loop(move |ui| ui.global::<Pipe>().set_busy(busy));
    }

    /// Returns true if the picture (or how it will be encoded) changed.
    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Open { sources, received } => return self.open(sources, received),
            Cmd::Pick => {
                let sources = self.host.pick();
                return self.open(sources, false);
            }
            Cmd::Close => {
                self.editor = None;
                self.straighten = None;
                self.encoded = None;
                self.saved = None;
                let _ = self.weak.upgrade_in_event_loop(|ui| {
                    let p = ui.global::<Pipe>();
                    p.set_tool(Tool::Size);
                    p.set_loaded(false);
                    p.set_preview(Image::default());
                    p.set_filters(ModelRc::default());
                    p.set_info("".into());
                    p.set_can_undo(false);
                    p.set_can_redo(false);
                });
                return false;
            }
            Cmd::Settings(s) => {
                let old = self.settings();
                let changed = (s.quality, s.format) != (old.quality, old.format);
                self.store(s);
                return changed && self.editor.is_some();
            }
            Cmd::Resize(s) => {
                self.store(s.clone());
                let Some(e) = &mut self.editor else { return false };
                if let Err(err) = e.resize(&s) {
                    toast(&self.weak, err.to_string());
                    self.editor = None;
                }
                return true;
            }
            _ => {}
        }
        let settings = self.settings();
        let Some(e) = &mut self.editor else { return false };
        match cmd {
            Cmd::Save => {
                if let Some(saved) = self.save() {
                    toast(&self.weak, self.host.describe(&saved));
                }
                return false;
            }
            Cmd::Share => {
                if let Some(saved) = self.save() {
                    self.share(&[saved]);
                }
                return false;
            }
            Cmd::Filters => {
                self.show_filters();
                return false;
            }
            Cmd::PickColor(x, y) => {
                if let Some([r, g, b]) = e.color_at(x, y) {
                    let _ = self.weak.upgrade_in_event_loop(move |ui| ui.global::<Pipe>().set_color(slint::Color::from_rgb_u8(r, g, b)));
                }
                return false;
            }
            Cmd::Undo => e.undo(),
            Cmd::Redo => e.redo(),
            Cmd::Reset => {
                if let Err(err) = e.reset(&settings) {
                    toast(&self.weak, err.to_string());
                    self.editor = None;
                }
            }
            Cmd::Filter(f) => e.filter(f),
            Cmd::Crop(r) => e.crop(r),
            Cmd::Rotate(r) => e.rotate(r),
            Cmd::Flip(v) => e.flip(v),
            Cmd::Straighten { degrees, crop, apply: true } => e.straighten(degrees, crop),
            Cmd::Straighten { degrees, crop, apply: false } => {
                let new = (degrees != 0.0).then_some((degrees, crop));
                let changed = new != self.straighten;
                self.straighten = new;
                return changed;
            }
            Cmd::BeginStroke => {
                e.checkpoint();
                return false;
            }
            Cmd::Paint { a, b, size, color } => e.paint(a, b, size, color),
            Cmd::Blur { a, b, size } => e.blur(a, b, size),
            Cmd::Text { text, at, size, color, style } => {
                if !e.text(&text, at, size, color, style) {
                    toast(&self.weak, "No font found on this system");
                    return false;
                }
            }
            Cmd::Open { .. } | Cmd::Pick | Cmd::Close | Cmd::Settings(_) | Cmd::Resize(_) => {}
        }
        self.straighten = None;
        true
    }

    fn open(&mut self, sources: Vec<String>, received: bool) -> bool {
        match &sources[..] {
            [] => return false,
            [_] => {}
            _ => {
                self.batch(&sources);
                return false;
            }
        }
        self.busy(true);
        let settings = self.settings();
        let opened = self.host.load(&sources[0]).and_then(|data| Editor::open(data, &settings, self.host.fallback()).map_err(|e| e.to_string()));
        self.busy(false);
        match opened {
            Ok(e) => {
                self.editor = Some(e);
                self.straighten = None;
                self.encoded = None;
                self.saved = None;
                if received && settings.auto_share && self.host.can_share() {
                    self.show();
                    if let Some(saved) = self.save() {
                        self.show_result();
                        self.share(&[saved]);
                    }
                    return false;
                }
                true
            }
            Err(e) => {
                toast(&self.weak, format!("Could not open the picture: {e}"));
                false
            }
        }
    }

    /// Several pictures go straight through the pipe, one at a time to keep memory low.
    fn batch(&mut self, sources: &[String]) {
        self.busy(true);
        let settings = self.settings();
        let mut saved = Vec::new();
        for (i, source) in sources.iter().enumerate() {
            let info = format!("Picture {} of {}", i + 1, sources.len());
            let _ = self.weak.upgrade_in_event_loop(move |ui| ui.global::<Pipe>().set_info(info.into()));
            let done = self
                .host
                .load(source)
                .and_then(|d| pipe::pipe(&d, &settings, self.host.fallback()).map_err(|e| e.to_string()))
                .and_then(|out| self.host.save(&out, settings.format));
            match done {
                Ok(s) => saved.push(s),
                Err(e) => eprintln!("{source}: {e}"),
            }
        }
        self.busy(false);
        let failed = sources.len() - saved.len();
        if !saved.is_empty() {
            self.share(&saved);
        }
        let mut msg = format!("{} pictures done", saved.len());
        if failed > 0 {
            msg.push_str(&format!(", {failed} could not be read"));
        }
        toast(&self.weak, msg);
        if self.editor.is_some() {
            return self.show_result(); // a picture is still being edited
        }
        self.open.store(false, Ordering::Relaxed);
        let _ = self.weak.upgrade_in_event_loop(|ui| ui.global::<Pipe>().invoke_close());
    }

    fn save(&mut self) -> Option<String> {
        // Save what is on the screen, also if "Straighten" was not tapped.
        if let (Some((degrees, crop)), Some(e)) = (self.straighten.take(), &mut self.editor) {
            e.straighten(degrees, crop);
            self.encoded = None;
            self.saved = None;
            let _ = self.weak.upgrade_in_event_loop(|ui| ui.global::<Pipe>().set_angle(0.0));
            self.show();
        }
        if self.saved.is_none() {
            let settings = self.settings();
            let result = match self.encoded.take() {
                Some(data) => Ok(data),
                None => self.editor.as_ref()?.encode(&settings).map_err(|e| e.to_string()),
            };
            match result.and_then(|data| self.host.save(&data, settings.format).map(|s| (s, data))) {
                Ok((s, data)) => {
                    self.saved = Some(s);
                    self.encoded = Some(data);
                }
                Err(e) => toast(&self.weak, format!("Could not save: {e}")),
            }
        }
        self.saved.clone()
    }

    fn share(&self, saved: &[String]) {
        if let Some(Err(e)) = self.host.share(saved, self.settings().format) {
            toast(&self.weak, format!("Could not share: {e}"));
        }
    }

    /// Shows the working picture.
    fn show(&self) {
        let Some(e) = &self.editor else {
            let _ = self.weak.upgrade_in_event_loop(|ui| ui.global::<Pipe>().set_loaded(false));
            return;
        };
        let turned = self.straighten.map(|(degrees, crop)| e.straightened(degrees, crop));
        let img = turned.as_ref().unwrap_or(e.image());
        let (w, h) = img.dimensions();
        let buf = pixels(img, PREVIEW_MAX);
        let (undo, redo) = (e.can_undo(), e.can_redo());
        let _ = self.weak.upgrade_in_event_loop(move |ui| {
            let p = ui.global::<Pipe>();
            let resized = (p.get_image_width(), p.get_image_height()) != (w as f32, h as f32);
            p.set_image_width(w as f32);
            p.set_image_height(h as f32);
            p.set_preview(Image::from_rgba8(buf));
            p.set_loaded(true);
            p.set_can_undo(undo);
            p.set_can_redo(redo);
            if resized {
                set_crop(&p, Rect::centered(crop_aspect(&p)));
            }
        });
    }

    /// Encodes the picture and shows what the receiver will really get, and how big it is.
    fn show_result(&mut self) {
        let settings = self.settings();
        let Some(e) = &self.editor else { return };
        if self.encoded.is_none() {
            match e.encode(&settings) {
                Ok(data) => self.encoded = Some(data),
                Err(err) => return toast(&self.weak, err.to_string()),
            }
        }
        let Some(data) = &self.encoded else { return };
        let ((ow, oh), (w, h)) = (e.original_size(), e.image().dimensions());
        let info = format!("{ow}×{oh}, {}  →  {w}×{h}, {}", bytes(e.original_bytes()), bytes(data.len()));
        // Only JPEG looks different after encoding; a straightening preview must stay visible.
        let lossy = settings.format == Format::Jpeg && self.straighten.is_none();
        let preview = lossy.then(|| pipe::decode(data, None).ok()).flatten().map(|i| pixels(&i, PREVIEW_MAX));
        let _ = self.weak.upgrade_in_event_loop(move |ui| {
            let p = ui.global::<Pipe>();
            p.set_info(info.into());
            if let Some(buf) = preview {
                p.set_preview(Image::from_rgba8(buf));
            }
        });
    }

    fn show_filters(&self) {
        let Some(e) = &self.editor else { return };
        let small = pixels(e.image(), THUMB);
        let Some(small) = image::RgbaImage::from_raw(small.width(), small.height(), small.as_bytes().to_vec()) else { return };
        let thumbs: Vec<_> = Filter::ALL
            .iter()
            .map(|&f| {
                let mut t = small.clone();
                filters::apply(&mut t, f);
                (f.name(), pixels(&t, THUMB))
            })
            .collect();
        let _ = self.weak.upgrade_in_event_loop(move |ui| {
            let items: Vec<_> = thumbs.into_iter().map(|(name, buf)| FilterItem { name: name.into(), thumb: Image::from_rgba8(buf) }).collect();
            ui.global::<Pipe>().set_filters(ModelRc::new(VecModel::from(items)));
        });
    }
}
