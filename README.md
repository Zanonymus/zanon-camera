# Zanon Camera

Privacy-first camera app by [Zanonymus](https://github.com/Zanonymus). Rust + Slint, one codebase for Android and Linux (Wayland and X11).

Goals: metadata is never recorded (frames are encoded by us straight from the sensor, rotation baked into pixels, no EXIF/GPS/timestamps; no post-hoc stripping), QR scanning, minimal footprint.

## Taking pictures

- Photos and videos are saved the way the phone was held, also sideways. The pixels themselves are turned; no orientation tag or any other metadata is written.
- QR codes are read in photo and QR mode. The full text is shown first; links only open when you tap Open.

## Image pipe

The button in the top right corner opens the picture page. It shrinks any picture, turns it upright and encodes it again from bare pixels, so EXIF, GPS, XMP and comments stay behind. The original is never touched.

- Size by longest or shortest side, width, height or percent; JPEG with quality, PNG or lossless WebP. The page shows the real result and its file size.
- Crop, rotate, straighten, mirror, paint, blur, text and 17 filters, with undo and redo.
- Android: share one or more pictures to Camera and they are passed on small and clean. Originals and results are both in the gallery.
- Linux: `zanon-camera photo.jpg` opens a picture, `zanon-camera --pipe *.jpg` works without a window. Results go to `Pictures/Camera`.
- "Shrink new photos" uses the same settings for photos as they are taken.

The workflow, default values and filters come from [Imagepipe](https://codeberg.org/Starfish/Imagepipe) by Pawel Dube (GPL-3.0-or-later), rewritten in Rust.

## Layout

- `crates/zanon-camera-core`: shared logic in pure Rust (capture, MP4, QR, image pipe)
- `crates/zanon-camera-ui`: Slint UI and the picture page logic
- `crates/zanon-camera-desktop`: Linux
- `crates/zanon-camera-android`: Android, including one small Java class for events that Android only gives to an Activity
