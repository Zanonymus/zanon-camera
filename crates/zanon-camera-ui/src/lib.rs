slint::include_modules!();

pub mod pipe_ui;

pub use slint::Rgb8Pixel;

pub fn show_code(ui: &MainWindow, text: String) {
    ui.set_qr_is_link(zanon_camera_core::qr::is_link(&text));
    ui.set_qr_text(text.into());
}

pub fn rgb(hex: u32) -> slint::Color {
    slint::Color::from_rgb_u8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
