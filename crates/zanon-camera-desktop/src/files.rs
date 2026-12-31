//! Pictures on disk for the image pipe.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use zanon_camera_core::pipe::{self, Format, Settings};
use zanon_camera_ui::pipe_ui::Host;

fn home(rest: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest))
}

pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home(".config"))?;
    Some(base.join("zanon-camera/pipe.conf"))
}

/// Writes to the first free `<prefix>_00001`-style name in Pictures/Camera, never over another file.
pub fn save(prefix: &str, data: &[u8], format: Format) -> Result<String, String> {
    let dir = std::env::var_os("XDG_PICTURES_DIR")
        .map(PathBuf::from)
        .or_else(|| home("Pictures"))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Camera");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for n in 1u32.. {
        let path = dir.join(format!("{prefix}_{n:05}.{}", format.extension()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                return match f.write_all(data) {
                    Ok(()) => Ok(path.to_string_lossy().into_owned()),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(e.to_string())
                    }
                }
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err("no free file name".into())
}

/// "Saved ~/Pictures/Camera/..."
pub fn describe(path: &str) -> String {
    match home("").and_then(|h| std::path::Path::new(path).strip_prefix(h).ok().map(|p| p.display().to_string())) {
        Some(short) => format!("Saved ~/{short}"),
        None => format!("Saved {path}"),
    }
}

pub struct Files;

impl Host for Files {
    fn load(&self, source: &str) -> Result<Vec<u8>, String> {
        std::fs::read(source).map_err(|e| format!("{source}: {e}"))
    }

    fn save(&self, data: &[u8], format: Format) -> Result<String, String> {
        save("PIPE", data, format)
    }

    fn pick(&self) -> Vec<String> {
        rfd::FileDialog::new()
            .set_title("Choose pictures")
            .add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "JPG", "JPEG", "PNG", "WEBP"])
            .pick_files()
            .into_iter()
            .flatten()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    fn share(&self, _: &[String], _: Format) -> Option<Result<(), String>> {
        None
    }

    fn can_share(&self) -> bool {
        false
    }

    fn describe(&self, saved: &str) -> String {
        describe(saved)
    }
}

/// `zanon-camera --pipe FILE...`: the pipe without a window, using the settings of the app.
/// Prints the new files and returns the exit code.
pub fn pipe_all(sources: &[String]) -> i32 {
    if sources.is_empty() {
        eprintln!("usage: zanon-camera --pipe PICTURE...");
        return 2;
    }
    let settings = Settings::from_text(&config_path().and_then(|c| std::fs::read_to_string(c).ok()).unwrap_or_default());
    let mut code = 0;
    for source in sources {
        let done = Files
            .load(source)
            .and_then(|d| pipe::pipe(&d, &settings, None).map_err(|e| format!("{source}: {e}")))
            .and_then(|out| save("PIPE", &out, settings.format));
        match done {
            Ok(path) => println!("{path}"),
            Err(e) => {
                eprintln!("{e}");
                code = 1;
            }
        }
    }
    code
}
