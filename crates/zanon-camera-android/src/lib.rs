mod camera;
mod jni_util;
mod recorder;
mod tilt;

use std::sync::mpsc;
use std::time::Duration;

use slint::{ComponentHandle, SharedPixelBuffer};
use zanon_camera_core::capture::encode_jpeg;
use zanon_camera_core::pipe::{pipe_frame, FallbackDecoder, Format};
use zanon_camera_core::qr;
use zanon_camera_ui::pipe_ui::{self, Host, PipeHandle};
use zanon_camera_ui::{rgb, MainWindow, Pipe, Theme};

enum Cmd {
    Shutter,
    Flip,
    Zoom(f32),
    Flash(i32),
    ToggleRecord,
}

/// Flash modes: 0 off, 1 auto, 2 on (fires with the photo), 3 torch (always lit).
const FLASH_AUTO: i32 = 1;
const FLASH_ON: i32 = 2;
const FLASH_TORCH: i32 = 3;
static LAST_URI: std::sync::Mutex<Option<(String, &'static str)>> = std::sync::Mutex::new(None);

fn publish_caps(weak: &slint::Weak<MainWindow>, cam: &camera::Camera) {
    let (max, flash) = (cam.max_zoom, cam.has_flash);
    let _ = weak.upgrade_in_event_loop(move |ui| {
        ui.set_max_zoom(max);
        ui.set_zoom(1.0);
        ui.set_flash_available(flash);
    });
}

fn apply_material_you(ui: &MainWindow) {
    let dark = jni_util::is_dark();
    let c = |dark_name: &str, light_name: &str, fallback: u32| {
        jni_util::system_color(if dark { dark_name } else { light_name }).unwrap_or(fallback)
    };
    let t = ui.global::<Theme>();
    t.set_primary(rgb(c("system_accent1_200", "system_accent1_600", if dark { 0xd0bcff } else { 0x6750a4 })));
    t.set_on_primary(rgb(c("system_accent1_800", "system_accent1_0", if dark { 0x381e72 } else { 0xffffff })));
    t.set_primary_container(rgb(c("system_accent1_700", "system_accent1_100", if dark { 0x4f378b } else { 0xeaddff })));
    t.set_on_primary_container(rgb(c("system_accent1_100", "system_accent1_900", if dark { 0xeaddff } else { 0x21005d })));
    t.set_secondary_container(rgb(c("system_accent2_700", "system_accent2_100", if dark { 0x4a4458 } else { 0xe8def8 })));
    t.set_on_secondary_container(rgb(c("system_accent2_100", "system_accent2_900", if dark { 0xe8def8 } else { 0x1d192b })));
    t.set_surface(rgb(c("system_neutral1_900", "system_neutral1_10", if dark { 0x141218 } else { 0xfef7ff })));
    t.set_surface_container(rgb(c("system_neutral1_800", "system_neutral1_50", if dark { 0x211f26 } else { 0xf3edf7 })));
    t.set_on_surface(rgb(c("system_neutral1_100", "system_neutral1_900", if dark { 0xe6e0e9 } else { 0x1d1b20 })));
}

static DATA_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Next number for IMG_/VID_ names, persisted so names stay unique across launches without timestamps.
fn next_number(kind: &str) -> u32 {
    let path = DATA_DIR.get().map(|d| d.join(format!("{kind}_counter")));
    let n = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0) + 1;
    if let Some(p) = path {
        let _ = std::fs::write(p, n.to_string());
    }
    n
}

fn start_recording(cam: &camera::Camera, audio: bool) -> Result<(recorder::Recorder, String), String> {
    let (w, h) = cam.video_size();
    let (uri, fd) = jni_util::create_video(&format!("VID_{:05}.mp4", next_number("vid"))).ok_or("Could not create video file")?;
    match recorder::Recorder::start(fd, w, h, audio) {
        Ok(r) => Ok((r, uri)),
        Err(e) => {
            jni_util::finish_video(&uri, false);
            Err(e)
        }
    }
}

/// Pictures behind content URIs, for the image pipe.
struct Gallery;

impl Host for Gallery {
    fn load(&self, source: &str) -> Result<Vec<u8>, String> {
        jni_util::read_uri(source).ok_or_else(|| "the other app does not let us read it".into())
    }

    fn save(&self, data: &[u8], format: Format) -> Result<String, String> {
        let name = format!("PIPE_{:05}.{}", next_number("pipe"), format.extension());
        jni_util::save_image(&name, format.mime(), "Pictures/Camera", data).ok_or_else(|| "the gallery refused the picture".into())
    }

    fn pick(&self) -> Vec<String> {
        jni_util::pick_pictures();
        Vec::new()
    }

    fn share(&self, saved: &[String], format: Format) -> Option<Result<(), String>> {
        Some(if jni_util::share(saved, format.mime()) { Ok(()) } else { Err("no app can take it".into()) })
    }

    fn can_share(&self) -> bool {
        true
    }

    fn describe(&self, _: &str) -> String {
        "Saved to gallery".into()
    }

    fn fallback(&self) -> Option<FallbackDecoder> {
        Some(jni_util::decode_bitmap)
    }
}

/// Handles what MainActivity queued: shared or picked pictures and the back button.
fn handle_events(ui: &MainWindow, pipe: &PipeHandle) {
    while let Some(mut event) = jni_util::next_event() {
        match event.remove(0).as_str() {
            "back" if pipe.is_open() => ui.global::<Pipe>().invoke_close(),
            "back" => jni_util::finish_activity(),
            kind => pipe.open(event, kind == "received"),
        }
    }
}

fn camera_thread(weak: slint::Weak<MainWindow>, rx: mpsc::Receiver<Cmd>, pipe: PipeHandle) {
    // Someone who only shares a picture into the app is not asked for the camera.
    while pipe.is_open() && !jni_util::has_camera_permission() {
        std::thread::sleep(Duration::from_millis(200));
    }
    if !jni_util::has_camera_permission() {
        jni_util::request_camera_permission();
    }
    if !jni_util::has_camera_permission() {
        let _ = weak.upgrade_in_event_loop(|ui| ui.set_status("Camera access is needed to take photos.\nAllow it in the permission prompt, or in Settings > Apps > Camera.".into()));
    }
    while !jni_util::has_camera_permission() {
        std::thread::sleep(Duration::from_millis(400));
    }
    let _ = weak.upgrade_in_event_loop(|ui| ui.set_status("".into()));
    let mut front = false;
    let mut cam = match camera::Camera::open(front) {
        Ok(c) => c,
        Err(e) => {
            let _ = weak.upgrade_in_event_loop(move |ui| ui.set_status(e.into()));
            return;
        }
    };
    publish_caps(&weak, &cam);
    let mut rec: Option<(recorder::Recorder, String, std::time::Instant)> = None;
    let mut last_thumb: Option<zanon_camera_core::capture::Frame> = None;
    let mut flash = 0;
    let mut luma = 128u32;
    let mut tick = 0u32;
    let mut codes = qr::Tracker::default();
    let mut tilt = tilt::Tilt::start();
    let mut turn = 0;
    loop {
        let now = tilt.turn();
        if now != turn {
            turn = now;
            // Counter-turn by the short way, so the icons stay upright for the user.
            let icons = if turn == 270 { 90.0 } else { -turn as f32 };
            let _ = weak.upgrade_in_event_loop(move |ui| ui.set_icon_turn(icons));
        }
        if pipe.is_open() && rec.is_none() {
            // The page covers the preview.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        match rx.try_recv() {
            Ok(Cmd::Flip) if rec.is_none() => {
                front = !front;
                drop(cam);
                cam = match camera::Camera::open(front) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = weak.upgrade_in_event_loop(move |ui| ui.set_status(e.into()));
                        return;
                    }
                };
                publish_caps(&weak, &cam);
                cam.set_torch(flash == FLASH_TORCH);
            }
            Ok(Cmd::Flip) => {}
            Ok(Cmd::Zoom(z)) => {
                cam.set_zoom(z);
                let z = cam.zoom();
                let _ = weak.upgrade_in_event_loop(move |ui| ui.set_zoom(z));
            }
            Ok(Cmd::Flash(mode)) => {
                flash = mode;
                cam.set_torch(flash == FLASH_TORCH);
            }
            Ok(Cmd::ToggleRecord) => {
                if let Some((r, uri, _)) = rec.take() {
                    let ok = r.finish().is_ok();
                    jni_util::finish_video(&uri, ok);
                    if ok {
                        *LAST_URI.lock().unwrap() = Some((uri, "video/mp4"));
                    }
                    if cam.has_flash {
                        cam.set_torch(flash == FLASH_TORCH);
                    }
                    let thumb = last_thumb.take();
                    let msg = if ok { "Video saved" } else { "Recording failed" };
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_recording(false);
                        ui.set_toast(msg.into());
                        if let Some(t) = thumb {
                            let buf = SharedPixelBuffer::<zanon_camera_ui::Rgb8Pixel>::clone_from_slice(&t.rgb, t.width, t.height);
                            ui.set_last_photo(slint::Image::from_rgb8(buf));
                        }
                    });
                    std::thread::sleep(Duration::from_millis(1400));
                    let _ = weak.upgrade_in_event_loop(|ui| ui.set_toast("".into()));
                } else {
                    let audio = jni_util::has_permission(jni_util::MICROPHONE);
                    if !audio {
                        jni_util::request_permission(jni_util::MICROPHONE);
                    }
                    cam.set_video_turn(turn);
                    match start_recording(&cam, audio) {
                        Ok(r) => {
                            if flash == FLASH_ON {
                                cam.set_torch(true);
                            }
                            rec = Some((r.0, r.1, std::time::Instant::now()));
                            let _ = weak.upgrade_in_event_loop(|ui| {
                                ui.set_rec_time("0:00".into());
                                ui.set_recording(true);
                            });
                        }
                        Err(e) => {
                            let _ = weak.upgrade_in_event_loop(move |ui| ui.set_toast(e.into()));
                            std::thread::sleep(Duration::from_millis(1800));
                            let _ = weak.upgrade_in_event_loop(|ui| ui.set_toast("".into()));
                        }
                    }
                }
            }
            Ok(Cmd::Shutter) => {
                let fire = flash == FLASH_ON || (flash == FLASH_AUTO && luma < 70);
                if fire {
                    cam.set_torch(true);
                    std::thread::sleep(Duration::from_millis(450));
                }
                let mut thumb = None;
                let rotation = cam.photo_rotation(turn);
                let shrink = pipe.photo_settings();
                let format = shrink.as_ref().map_or(Format::Jpeg, |s| s.format);
                let uri = cam.request_still().ok().and_then(|_| cam.take_still()).and_then(|f| {
                    thumb = f.thumbnail(160).rotated(rotation).ok();
                    let data = match &shrink {
                        Some(s) => pipe_frame(f, rotation, s).ok()?,
                        None => encode_jpeg(f, rotation, 92).ok()?,
                    };
                    let name = format!("IMG_{:05}.{}", next_number("img"), format.extension());
                    jni_util::save_image(&name, format.mime(), "DCIM/Camera", &data)
                });
                if fire {
                    cam.set_torch(flash == FLASH_TORCH);
                }
                let saved = uri.is_some();
                if let Some(u) = uri {
                    *LAST_URI.lock().unwrap() = Some((u, format.mime()));
                }
                if let Some(t) = thumb {
                    let buf = SharedPixelBuffer::<zanon_camera_ui::Rgb8Pixel>::clone_from_slice(&t.rgb, t.width, t.height);
                    let _ = weak.upgrade_in_event_loop(move |ui| ui.set_last_photo(slint::Image::from_rgb8(buf)));
                }
                let msg = if saved { "Saved to gallery" } else { "Could not save photo" };
                let _ = weak.upgrade_in_event_loop(move |ui| ui.set_toast(msg.into()));
                std::thread::sleep(Duration::from_millis(1400));
                let _ = weak.upgrade_in_event_loop(|ui| ui.set_toast("".into()));
            }
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        // Reading codes takes a moment, which would cost frames while recording.
        let scan = rec.is_none() && tick % 6 == 5;
        if let Some(camera::Preview { frame, video, luma: gray }) = cam.preview_frame(rec.is_some(), scan) {
            tick += 1;
            if let (Some((r, _, started)), Some((nv, ts))) = (rec.as_mut(), video) {
                r.push_video(&nv, ts);
                if tick % 15 == 0 {
                    let secs = started.elapsed().as_secs();
                    let t = format!("{}:{:02}", secs / 60, secs % 60);
                    let _ = weak.upgrade_in_event_loop(move |ui| ui.set_rec_time(t.into()));
                    last_thumb = Some(frame.thumbnail(160));
                }
            }
            if tick % 6 == 0 {
                let g = frame.gray();
                luma = (g.iter().step_by(37).map(|&v| v as u32).sum::<u32>() * 37 / g.len().max(1) as u32).min(255);
            }
            let code = gray.and_then(|(w, h, px)| codes.update(qr::scan_first(w, h, px)));
            let buf = SharedPixelBuffer::<zanon_camera_ui::Rgb8Pixel>::clone_from_slice(&frame.rgb, frame.width, frame.height);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_preview(slint::Image::from_rgb8(buf));
                if let Some(code) = code {
                    zanon_camera_ui::show_code(&ui, code);
                }
            });
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    jni_util::set_activity(app.activity_as_ptr());
    if let Some(d) = app.internal_data_path() {
        let _ = DATA_DIR.set(d);
    }
    slint::android::init(app).unwrap();
    let ui = MainWindow::new().unwrap();
    apply_material_you(&ui);
    let pipe = pipe_ui::start(&ui, Gallery, DATA_DIR.get().map(|d| d.join("pipe.conf")));
    handle_events(&ui, &pipe);
    let events = slint::Timer::default();
    {
        let (weak, pipe) = (ui.as_weak(), pipe.clone());
        events.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
            if let Some(ui) = weak.upgrade() {
                handle_events(&ui, &pipe);
            }
        });
    }
    {
        let pipe = pipe.clone();
        ui.on_open_pipe(move || {
            let last = LAST_URI.lock().unwrap().clone();
            pipe.open(last.into_iter().filter(|(_, mime)| mime.starts_with("image/")).map(|(u, _)| u).collect(), false);
        });
    }
    let (tx, rx) = mpsc::channel();
    let tx2 = tx.clone();
    let tx3 = tx.clone();
    ui.on_shutter(move || {
        let _ = tx.send(Cmd::Shutter);
    });
    ui.on_flip(move || {
        let _ = tx2.send(Cmd::Flip);
    });
    let (txz, txf, txr) = (tx3.clone(), tx3.clone(), tx3);
    ui.on_set_zoom(move |z| {
        let _ = txz.send(Cmd::Zoom(z));
    });
    ui.on_set_flash(move |m| {
        let _ = txf.send(Cmd::Flash(m));
    });
    ui.on_toggle_record(move || {
        let _ = txr.send(Cmd::ToggleRecord);
    });
    ui.on_open_gallery(|| {
        if let Some((u, mime)) = LAST_URI.lock().unwrap().clone() {
            jni_util::open_in_gallery(&u, mime);
        }
    });
    let weak = ui.as_weak();
    ui.on_open_link(move |link| {
        if qr::is_link(&link) && !jni_util::open_link(&link) {
            pipe_ui::toast(&weak, "No app can open this link");
        }
    });
    let weak = ui.as_weak();
    ui.on_dismiss_qr(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_qr_text("".into());
        }
    });
    let weak = ui.as_weak();
    std::thread::spawn(move || camera_thread(weak, rx, pipe));
    ui.run().unwrap();
    // Slint and the camera cannot be set up a second time in one process.
    std::process::exit(0);
}
