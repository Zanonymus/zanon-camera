use slint::ComponentHandle;
use zanon_camera_ui::MainWindow;

mod camera;
mod files;

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use slint::{Rgb8Pixel, SharedPixelBuffer};
use v4l::io::traits::CaptureStream;
use zanon_camera_core::capture::{encode_jpeg, Frame, Rotation};
use zanon_camera_core::{pipe, qr};
use zanon_camera_ui::pipe_ui::{self, toast, PipeHandle};

type Latest = Arc<Mutex<Option<Frame>>>;

fn main() -> Result<(), slint::PlatformError> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--pipe") {
        args.remove(0);
        std::process::exit(files::pipe_all(&args));
    }
    let ui = MainWindow::new()?;
    let latest: Latest = Arc::default();
    let last_photo: Arc<Mutex<Option<String>>> = Arc::default();
    let pipe = pipe_ui::start(&ui, files::Files, files::config_path());
    if !args.is_empty() {
        pipe.open(args, true);
    }
    {
        let (pipe, last_photo) = (pipe.clone(), last_photo.clone());
        ui.on_open_pipe(move || pipe.open(last_photo.lock().unwrap().iter().cloned().collect(), false));
    }

    {
        let (latest, pipe, weak) = (latest.clone(), pipe.clone(), ui.as_weak());
        ui.on_shutter(move || {
            let Some(frame) = latest.lock().unwrap().take() else { return };
            let thumb = frame.thumbnail(160);
            let encoded = match pipe.photo_settings() {
                Some(s) => pipe::pipe_frame(frame, Rotation::None, &s).map(|d| (d, s.format)),
                None => encode_jpeg(frame, Rotation::None, 92).map(|d| (d, pipe::Format::Jpeg)),
            };
            match encoded.map_err(|e| e.to_string()).and_then(|(d, f)| files::save("IMG", &d, f)) {
                Ok(path) => {
                    toast(&weak, files::describe(&path));
                    *last_photo.lock().unwrap() = Some(path);
                    if let Some(ui) = weak.upgrade() {
                        let buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&thumb.rgb, thumb.width, thumb.height);
                        ui.set_last_photo(slint::Image::from_rgb8(buf));
                    }
                }
                Err(e) => toast(&weak, format!("Could not save photo: {e}")),
            }
        });
    }

    let weak = ui.as_weak();
    ui.on_dismiss_qr(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_qr_text("".into());
        }
    });
    let weak = ui.as_weak();
    ui.on_open_link(move |link| {
        if !qr::is_link(&link) {
            return;
        }
        match std::process::Command::new("xdg-open").arg(link.as_str()).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => toast(&weak, format!("Could not open the link: {e}")),
        }
    });

    let (flip_tx, flip_rx) = mpsc::channel();
    ui.on_flip(move || {
        let _ = flip_tx.send(());
    });
    let weak = ui.as_weak();
    std::thread::spawn(move || capture_loop(weak, latest, flip_rx, pipe));

    ui.run()
}

fn set_status(weak: &slint::Weak<MainWindow>, msg: String) {
    eprintln!("{msg}");
    let _ = weak.upgrade_in_event_loop(move |ui| ui.set_status(msg.into()));
}

fn capture_loop(weak: slint::Weak<MainWindow>, latest: Latest, flips: Receiver<()>, pipe: PipeHandle) {
    let mut log = Vec::new();
    let mut usable = Vec::new();
    for path in camera::candidates() {
        match camera::try_open(&path) {
            Ok(_) => usable.push(path),
            Err(e) => log.push(e),
        }
    }
    let mut idx = 0;
    while !usable.is_empty() {
        idx %= usable.len();
        match stream(&usable[idx], &weak, &latest, &flips, &pipe) {
            Ok(()) => idx += 1,
            Err(e) => {
                log.push(format!("{}: {e}", usable[idx].display()));
                usable.remove(idx);
            }
        }
    }
    let mut msg = String::from("No usable camera found.");
    if camera::candidates().is_empty() {
        msg.push_str("\nThere is no /dev/video* device.");
    }
    for l in &log {
        msg.push('\n');
        msg.push_str(l);
    }
    msg.push_str("\nIf access is denied, add your user to the \"video\" group.");
    set_status(&weak, msg);
}

fn stream(path: &std::path::Path, weak: &slint::Weak<MainWindow>, latest: &Latest, flips: &Receiver<()>, pipe: &PipeHandle) -> Result<(), String> {
    let opened = camera::try_open(path)?;
    let mut stream = camera::open_stream(&opened)?;
    while flips.try_recv().is_ok() {}
    let mut n = 0u32;
    let mut codes = qr::Tracker::default();
    loop {
        let (buf, meta) = stream.next().map_err(|e| format!("capture failed ({e})"))?;
        if flips.try_recv().is_ok() {
            return Ok(());
        }
        if pipe.is_open() {
            continue; // nobody sees the preview
        }
        let data = &buf[..(meta.bytesused as usize).min(buf.len())];
        let Some(frame) = camera::decode(&opened, data) else { continue };
        n += 1;
        let code = if n % 5 == 0 { codes.update(qr::scan_first(frame.width as usize, frame.height as usize, frame.gray())) } else { None };
        let pixels = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&frame.rgb, frame.width, frame.height);
        *latest.lock().unwrap() = Some(frame);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_preview(slint::Image::from_rgb8(pixels));
            ui.set_status("".into());
            if let Some(code) = code {
                zanon_camera_ui::show_code(&ui, code);
            }
        });
    }
}
