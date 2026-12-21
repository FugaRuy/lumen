//! Covers and thumbnails: fetched from the engine, decoded off the UI thread at the size they are
//! shown, and cached in memory. A picture whose shape doesn't match its slot (a movie poster in a
//! wide card) is shown whole over a blurred, darkened copy instead of being cut to a strip.

use image::{imageops::FilterType, DynamicImage, GenericImageView, RgbaImage};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Decoded pixels, safe to send between threads; turned into a `slint::Image` on the UI thread.
#[derive(Clone)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl Pixels {
    pub fn to_image(&self) -> slint::Image {
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&self.rgba, self.w, self.h);
        slint::Image::from_rgba8(buf)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// Square (album art): always fill, centre crop.
    Square,
    /// Poster 2:3 or video 16:9: fill when the shapes are close, otherwise fit over a blur.
    Shaped,
}

fn cache() -> &'static Mutex<HashMap<(String, u32, u32), Pixels>> {
    static C: OnceLock<Mutex<HashMap<(String, u32, u32), Pixels>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Fetches `path` from the engine (e.g. "/api/cover/i/12") and prepares it for a w×h pixel slot.
pub async fn load(engine: &lumen::Embedded, path: &str, w: u32, h: u32, slot: Slot) -> Option<Pixels> {
    let key = (path.to_string(), w, h);
    if let Some(p) = cache().lock().unwrap().get(&key) { return Some(p.clone()); }
    let bytes = match engine.bytes(path).await { Ok(b) => b, Err(e) => { if !e.to_string().starts_with("404") { eprintln!("cover {path}: {e:#}"); } return None; } };
    let p = tokio::task::spawn_blocking(move || prepare(&bytes, w, h, slot)).await.ok()??;
    let mut c = cache().lock().unwrap();
    if c.len() > 600 { c.clear(); } // simple bound; covers are re-read from the engine's disk cache
    c.insert(key, p.clone());
    Some(p)
}

pub fn prepare(bytes: &[u8], w: u32, h: u32, slot: Slot) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let out = fit(&img, w.max(1), h.max(1), slot);
    Some(Pixels { w: out.width(), h: out.height(), rgba: Arc::new(out.into_raw()) })
}

fn fit(img: &DynamicImage, w: u32, h: u32, slot: Slot) -> RgbaImage {
    let (iw, ih) = img.dimensions();
    let (ia, sa) = (iw as f32 / ih.max(1) as f32, w as f32 / h as f32);
    let close = (ia / sa - 1.0).abs() < 0.25;
    if slot == Slot::Square || close {
        return img.resize_to_fill(w, h, FilterType::Triangle).to_rgba8();
    }
    // Background: the same picture, tiny, blurred, darkened, stretched to fill.
    let mut bg = img.resize_to_fill((w / 16).max(4), (h / 16).max(4), FilterType::Triangle).blur(1.5).to_rgba8();
    for p in bg.pixels_mut() { for c in 0..3 { p[c] = (p[c] as f32 * 0.45) as u8; } }
    let mut canvas = image::imageops::resize(&bg, w, h, FilterType::Triangle);
    // Foreground: the whole picture, centred.
    let fg = img.resize(w, h, FilterType::Triangle).to_rgba8();
    let (x, y) = ((w - fg.width()) / 2, (h - fg.height()) / 2);
    image::imageops::overlay(&mut canvas, &fg, x as i64, y as i64);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, image::Rgba([200, 100, 50, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn poster_in_wide_slot_is_shown_whole() {
        let p = prepare(&png(200, 300), 320, 180, Slot::Shaped).unwrap();
        assert_eq!((p.w, p.h), (320, 180));
        // the left edge is the darkened background, the centre is the poster itself
        let px = |x: u32, y: u32| { let i = ((y * p.w + x) * 4) as usize; [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]] };
        assert!(px(2, 90)[0] < 120);
        assert_eq!(px(160, 90), [200, 100, 50]);
    }

    #[test]
    fn close_shapes_fill() {
        let p = prepare(&png(1280, 720), 320, 180, Slot::Shaped).unwrap();
        assert_eq!((p.w, p.h), (320, 180));
        let p = prepare(&png(1280, 720), 200, 200, Slot::Square).unwrap();
        assert_eq!((p.w, p.h), (200, 200));
    }
}
