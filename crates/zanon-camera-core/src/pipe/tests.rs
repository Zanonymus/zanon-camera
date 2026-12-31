use image::{Rgba, RgbaImage};

use super::crop::{Drag, Rect};
use super::text::Style;
use super::*;

fn gradient(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]))
}

/// EXIF block with an orientation and a GPS latitude reference.
fn exif_blob(orientation: u8) -> Vec<u8> {
    let mut b = b"MM\0*\0\0\0\x08\0\x02".to_vec();
    b.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    b.extend([0x88, 0x25, 0, 4, 0, 0, 0, 1, 0, 0, 0, 38]);
    b.extend([0, 0, 0, 0]);
    b.extend([0, 1, 0, 1, 0, 2, 0, 0, 0, 2, b'N', 0, 0, 0, 0, 0, 0, 0]);
    b
}

/// A photo as other cameras write it: EXIF with GPS, XMP and a comment.
fn dirty_jpeg(img: &RgbaImage, orientation: u8) -> Vec<u8> {
    let clean = encode(img, Format::Jpeg, 95).unwrap();
    let mut out = clean[..2].to_vec();
    let exif = [b"Exif\0\0".to_vec(), exif_blob(orientation)].concat();
    for (marker, body) in [(0xE1, &exif[..]), (0xE1, b"http://ns.adobe.com/xap/1.0/\0<x>SECRETXMP</x>"), (0xFE, b"SECRETCOMMENT")] {
        out.extend([0xFF, marker]);
        out.extend(((body.len() + 2) as u16).to_be_bytes());
        out.extend(body);
    }
    out.extend(&clean[2..]);
    out
}

fn has(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn pipe_shrinks_rotates_and_drops_all_metadata() {
    let src = dirty_jpeg(&gradient(2000, 1000), 6);
    let parsed = exif::Reader::new().read_from_container(&mut Cursor::new(&src)).expect("test input must carry EXIF");
    assert!(parsed.get_field(exif::Tag::GPSLatitudeRef, exif::In::PRIMARY).is_some());
    assert!(has(&src, b"SECRETXMP") && has(&src, b"SECRETCOMMENT"));

    for format in Format::ALL {
        let out = pipe(&src, &Settings { format, ..Settings::default() }, None).unwrap();
        assert!(exif::Reader::new().read_from_container(&mut Cursor::new(&out)).is_err(), "{format:?}");
        for needle in [&b"Exif"[..], b"SECRET", b"eXIf", b"EXIF", b"tEXt", b"iTXt", b"tIME", b"XMP "] {
            assert!(!has(&out, needle), "{format:?} contains {}", String::from_utf8_lossy(needle));
        }
        let img = image::load_from_memory(&out).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (512, 1024), "upright and longest side 1024");
        // Orientation 6: the left edge of the stored pixels becomes the top, so red grows downwards.
        assert!(img.get_pixel(256, 1000)[0] > 230 && img.get_pixel(256, 20)[0] < 20);
        assert_eq!(image::guess_format(&out).unwrap().to_mime_type(), format.mime());
    }
}

#[test]
fn every_orientation_is_applied() {
    let img = gradient(64, 32);
    for o in 1..=8 {
        let out = decode(&dirty_jpeg(&img, o), None).unwrap();
        assert_eq!(out.dimensions(), if o < 5 { (64, 32) } else { (32, 64) }, "orientation {o}");
    }
}

#[test]
fn photos_can_be_piped_without_a_file() {
    let f = Frame { width: 400, height: 200, rgb: vec![120; 400 * 200 * 3] };
    let out = pipe_frame(f, Rotation::Cw90, &Settings { size: 100, ..Settings::default() }).unwrap();
    assert_eq!(image::load_from_memory(&out).unwrap().height(), 100);
}

#[test]
fn garbage_is_an_error_and_fallback_is_used() {
    assert!(decode(b"not an image", None).is_err());
    assert!(decode(b"", None).is_err());
    let img = decode(b"heic", Some(|_| Some(RgbaImage::new(3, 2)))).unwrap();
    assert_eq!(img.dimensions(), (3, 2));
}

#[test]
fn target_sizes() {
    let t = |resize, size, w, h| Settings { resize, size, ..Settings::default() }.target_size(w, h);
    assert_eq!(t(Resize::Longest, 1024, 4000, 3000), (1024, 768));
    assert_eq!(t(Resize::Longest, 1024, 3000, 4000), (768, 1024));
    assert_eq!(t(Resize::Shortest, 768, 4000, 3000), (1024, 768));
    assert_eq!(t(Resize::Width, 1000, 3000, 4000), (1000, 1333));
    assert_eq!(t(Resize::Height, 1000, 4000, 2000), (2000, 1000));
    assert_eq!(t(Resize::Percent, 50, 4000, 3000), (2000, 1500));
    assert_eq!(t(Resize::Longest, 1024, 200, 100), (200, 100), "never enlarges");
    assert_eq!(t(Resize::Longest, 10, 5000, 1), (10, 1), "never empty");
}

#[test]
fn settings_survive_a_round_trip_and_junk() {
    let s = Settings {
        resize: Resize::Percent,
        size: 40,
        quality: 55,
        format: Format::Webp,
        filter: Filter::Retro2,
        auto_filter: true,
        auto_share: false,
        pipe_photos: true,
    };
    assert_eq!(Settings::from_text(&s.to_text()), s);
    assert_eq!(Settings::from_text("size=0\nquality=900\nformat=exe\nresize=99\nnonsense\n=\n"), Settings::default());
}

#[test]
fn transparency() {
    let mut img = gradient(8, 8);
    img.put_pixel(3, 3, Rgba([0, 0, 0, 0]));
    let png = image::load_from_memory(&encode(&img, Format::Png, 0).unwrap()).unwrap().into_rgba8();
    assert_eq!(png, img);
    let webp = image::load_from_memory(&encode(&img, Format::Webp, 0).unwrap()).unwrap().into_rgba8();
    assert_eq!(webp.get_pixel(3, 3)[3], 0);
    assert_eq!(&flatten(&img)[(3 * 8 + 3) * 3..][..3], &[255, 255, 255]);
}

#[test]
fn filters_do_what_they_say() {
    for f in Filter::ALL {
        for (w, h) in [(33, 17), (1, 1), (2, 1)] {
            let mut img = gradient(w, h);
            img.get_pixel_mut(0, 0)[3] = 7;
            filters::apply(&mut img, f);
            assert_eq!(img.dimensions(), (w, h));
            assert_eq!(img.get_pixel(0, 0)[3], 7, "{f:?} keeps alpha");
        }
    }
    let colors = |f| {
        let mut img = gradient(64, 64);
        filters::apply(&mut img, f);
        img.pixels().map(|p| p.0).collect::<std::collections::HashSet<_>>().len()
    };
    assert_eq!(colors(Filter::Dither2), 2);
    assert!((9..=16).contains(&colors(Filter::Dither16)));
    assert!((33..=64).contains(&colors(Filter::Dither64)));
    assert!(colors(Filter::Retro1) <= 4 && colors(Filter::DitherFixed16) <= 16);
    assert_eq!(colors(Filter::Halftone), 2);

    let mut img = gradient(16, 16);
    filters::apply(&mut img, Filter::Greyscale);
    assert!(img.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
    let mut img = gradient(16, 16);
    filters::apply(&mut img, Filter::Invert);
    filters::apply(&mut img, Filter::Invert);
    assert_eq!(img, gradient(16, 16));
}

#[test]
fn crop_frame() {
    let near = |a: Rect, b: [f32; 4]| [a.left, a.top, a.right, a.bottom].iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
    // bottom right corner
    let d = Drag::start(Rect::FULL, 0.95, 0.95);
    assert!(near(d.to(0.45, 0.75, None), [0.0, 0.0, 0.5, 0.8]));
    assert!(near(d.to(9.0, 9.0, None), [0.0, 0.0, 1.0, 1.0]), "stays inside");
    let tiny = d.to(-9.0, -9.0, None);
    assert!(tiny.right > tiny.left && tiny.bottom > tiny.top, "never inverted");
    // moving keeps the size
    let r = Rect { left: 0.2, top: 0.2, right: 0.6, bottom: 0.6 };
    assert!(near(Drag::start(r, 0.4, 0.4).to(1.0, 0.0, None), [0.6, 0.0, 1.0, 0.4]));
    // aspect ratio holds from every corner and never leaves the image
    for (x, y) in [(0.21, 0.21), (0.59, 0.21), (0.21, 0.59), (0.59, 0.59)] {
        for (tx, ty) in [(0.0, 0.0), (1.0, 0.3), (0.3, 1.0), (0.5, 0.5)] {
            let q = Drag::start(r, x, y).to(tx, ty, Some(1.5));
            assert!(((q.right - q.left) / (q.bottom - q.top) - 1.5).abs() < 1e-3);
            assert!(q.left > -1e-4 && q.top > -1e-4 && q.right < 1.0001 && q.bottom < 1.0001, "{q:?}");
        }
    }
    assert_eq!(Rect { left: 0.999, top: 0.999, right: 1.0, bottom: 1.0 }.to_pixels(100, 100), (99, 99, 1, 1));
}

fn editor(w: u32, h: u32) -> Editor {
    let png = encode(&gradient(w, h), Format::Png, 0).unwrap();
    Editor::open(png, &Settings::default(), None).unwrap()
}

#[test]
fn undo_redo_and_reset() {
    let mut e = editor(60, 40);
    let start = e.image().clone();
    e.rotate(Rotation::Cw90);
    assert_eq!(e.image().dimensions(), (40, 60));
    e.crop(Rect { left: 0.5, top: 0.0, right: 1.0, bottom: 0.5 });
    assert_eq!(e.image().dimensions(), (20, 30));
    e.undo();
    e.undo();
    e.undo();
    assert_eq!(*e.image(), start);
    e.redo();
    assert_eq!(e.image().dimensions(), (40, 60));
    e.flip(false);
    assert!(!e.can_redo(), "a new edit drops the redo steps");
    e.reset(&Settings::default()).unwrap();
    assert_eq!(*e.image(), start);
    assert!(!e.can_undo());
    for _ in 0..50 {
        e.flip(true);
    }
    let mut n = 0;
    while e.can_undo() {
        e.undo();
        n += 1;
    }
    assert_eq!(n, 20, "history is bounded");
}

#[test]
fn changing_the_size_goes_back_to_the_original_until_edited() {
    let mut e = editor(400, 200);
    let size = |size| Settings { size, ..Settings::default() };
    e.resize(&size(100)).unwrap();
    assert_eq!(e.image().dimensions(), (100, 50));
    e.resize(&size(300)).unwrap();
    assert_eq!(e.image().dimensions(), (300, 150));
    e.flip(false);
    e.resize(&size(100)).unwrap();
    assert_eq!(e.image().dimensions(), (100, 50));
    e.undo();
    assert_eq!(e.image().dimensions(), (300, 150));
}

#[test]
fn brushes() {
    let mut e = editor(100, 100);
    e.paint((20.0, 50.0), (80.0, 50.0), 10.0, [1, 2, 3]);
    assert_eq!(e.image().get_pixel(50, 50).0, [1, 2, 3, 255]);
    assert_eq!(e.image().get_pixel(50, 60), gradient(100, 100).get_pixel(50, 60));
    e.paint((-50.0, -50.0), (500.0, 500.0), 30.0, [0; 3]); // outside the picture is fine

    // Blurring a black/white checkerboard leaves one flat colour: nothing to recover.
    let board = RgbaImage::from_fn(100, 100, |x, y| if (x / 2 + y / 2) % 2 == 0 { Rgba([255; 4]) } else { Rgba([0, 0, 0, 255]) });
    let mut e = Editor::open(encode(&board, Format::Png, 0).unwrap(), &Settings::default(), None).unwrap();
    e.blur((50.0, 50.0), (50.0, 50.0), 40.0);
    let first = e.image().get_pixel(50, 50)[0];
    assert!((110..=145).contains(&first));
    for (x, y) in [(35, 50), (50, 35), (62, 62), (51, 50)] {
        assert_eq!(e.image().get_pixel(x, y)[0], first);
    }
    assert_eq!(e.image().get_pixel(5, 5), board.get_pixel(5, 5));
}

#[test]
fn free_rotation() {
    let img = gradient(200, 100);
    for deg in [-45.0, -10.0, 0.5, 3.0, 30.0, 45.0] {
        let cropped = draw::rotate(&img, deg, true);
        assert!(cropped.pixels().all(|p| p[3] == 255), "no transparent corners at {deg}");
        assert!(cropped.width() <= 200 && cropped.height() <= 100);
        let full = draw::rotate(&img, deg, false);
        assert!(full.width() > cropped.width() && full.height() > cropped.height());
        if deg.abs() >= 3.0 {
            assert_eq!(full.get_pixel(0, 0)[3], 0);
        }
    }
    // Clockwise: at 90 degrees it must match the exact rotation.
    let quarter = draw::rotate(&img, 90.0, false);
    let exact = image::imageops::rotate90(&img);
    assert_eq!(quarter.dimensions(), exact.dimensions());
    assert!(quarter.pixels().zip(exact.pixels()).all(|(a, b)| a[0].abs_diff(b[0]) < 4 && a[1].abs_diff(b[1]) < 4));
}

#[test]
fn text_is_drawn_and_fits() {
    let white = RgbaImage::from_pixel(200, 80, Rgba([255; 4]));
    let png = encode(&white, Format::Png, 0).unwrap();
    let ink = |text: &str, style| {
        let mut e = Editor::open(png.clone(), &Settings::default(), None).unwrap();
        if !e.text(text, (10.0, 50.0), 40.0, [0; 3], style) {
            return None;
        }
        Some(e.image().pixels().map(|p| 255 - p[0] as u64).sum::<u64>())
    };
    let Some(plain) = ink("Hello", Style::default()) else {
        eprintln!("no system font, skipped");
        return;
    };
    assert!(plain > 0);
    assert!(ink("Hello", Style { bold: true, ..Style::default() }).unwrap() > plain);
    assert!(ink("Hello", Style { underline: true, ..Style::default() }).unwrap() > plain);
    let slanted = ink("Hello", Style { italic: true, ..Style::default() }).unwrap();
    assert!(slanted.abs_diff(plain) < plain / 10, "italic only shifts the ink");
    // Long text shrinks instead of running out of the picture.
    let mut e = Editor::open(png.clone(), &Settings::default(), None).unwrap();
    e.text("A rather long line of text", (10.0, 50.0), 40.0, [0; 3], Style::default());
    assert!((0..80).all(|y| e.image().get_pixel(199, y)[0] > 200));
}
