//! Covers and thumbnails: fetched from the engine, decoded off the UI thread at the size they are
//! shown, and cached in memory. A picture whose shape doesn't match its slot (a movie poster in a
//! wide card) is shown whole over a blurred, darkened copy instead of being cut to a strip.

use image::{imageops::FilterType, DynamicImage, GenericImageView, RgbaImage};
use std::collections::HashMap;
use parking_lot::Mutex;
use std::sync::OnceLock;

/// Decoded pixels, safe to send between threads; turned into a `slint::Image` on the UI thread. That costs nothing there:
/// both use the same memory (a wide picture is 4 MB, a page of a webtoon up to 60: copied while you scroll, that's a hitch).
#[derive(Clone)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Rgba,
}
#[derive(Clone)]
pub struct Rgba(slint::SharedPixelBuffer<slint::Rgba8Pixel>);
impl std::ops::Deref for Rgba {
    type Target = [u8];
    fn deref(&self) -> &[u8] { self.0.as_bytes() }
}

impl Pixels {
    /// (not on the UI thread: this does copy)
    pub fn new(w: u32, h: u32, rgba: &[u8]) -> Self { Pixels { w, h, rgba: Rgba(slint::SharedPixelBuffer::clone_from_slice(rgba, w, h)) } }
    /// Its colours, four bytes for each point.
    pub fn pixels(&self) -> &[u8] { &self.rgba }
    pub fn to_image(&self) -> slint::Image { slint::Image::from_rgba8(self.rgba.0.clone()) }
    /// Cut out as a circle, for the label of a record.
    pub fn round(&self) -> Pixels {
        let mut v = self.rgba.to_vec();
        let (cx, cy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        let r = cx.min(cy) - 0.5;
        for (i, p) in v.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i as u32 % self.w) as f32 + 0.5 - cx, (i as u32 / self.w) as f32 + 0.5 - cy);
            p[3] = (p[3] as f32 * (r - x.hypot(y) + 0.5).clamp(0.0, 1.0)) as u8;
        }
        Pixels::new(self.w, self.h, &v)
    }
    /// Only its colours, softly flowing into each other: small, the screen makes it big.
    pub fn blurred(&self) -> Pixels {
        let Some(img) = RgbaImage::from_raw(self.w, self.h, self.rgba.to_vec()) else { return self.clone() };
        let small = image::imageops::resize(&img, 24, 24, FilterType::Triangle);
        let soft = image::imageops::blur(&small, 2.4);
        let mut out = image::imageops::resize(&soft, 144, 144, FilterType::CatmullRom);
        // Mixing colours makes mud: they get their strength back, and none is so light that the text on it can't be read.
        for p in out.pixels_mut() { let c = crate::look::lively(p[0], p[1], p[2]); (p[0], p[1], p[2]) = (c[0], c[1], c[2]); }
        Pixels::new(144, 144, &out)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// Square (album art): always fill, centre crop.
    Square,
    /// Poster 2:3 or video 16:9: fill when the shapes are close, otherwise fit over a blur.
    Shaped,
}

type Key = (String, u32, u32);
/// The pictures used last, up to a number of bytes: a wide one on a phone's screen takes 2 to 3 MB, and a phone short
/// of memory closes the app. Others are read again from the engine's disk cache.
#[derive(Default)]
struct Cache { all: HashMap<Key, (Pixels, u64)>, bytes: usize, uses: u64 }
impl Cache {
    fn get(&mut self, k: &Key) -> Option<Pixels> {
        self.uses += 1;
        let n = self.uses;
        self.all.get_mut(k).map(|e| { e.1 = n; e.0.clone() })
    }
    fn put(&mut self, k: Key, p: Pixels, max: usize) {
        self.uses += 1;
        self.bytes += p.rgba.len();
        if let Some(old) = self.all.insert(k, (p, self.uses)) { self.bytes -= old.0.rgba.len(); }
        if self.bytes <= max { return; }
        // A quarter at once, so this isn't done for every picture.
        let mut by_use: Vec<(u64, Key)> = self.all.iter().map(|(k, e)| (e.1, k.clone())).collect();
        by_use.sort();
        for (_, k) in by_use {
            if self.bytes <= max / 4 * 3 { break; }
            if let Some(e) = self.all.remove(&k) { self.bytes -= e.0.rgba.len(); }
        }
    }
}
static CACHE: std::sync::LazyLock<Mutex<Cache>> = std::sync::LazyLock::new(Default::default);
/// 1/64 of the phone's memory: 64 MB with 4 GB, at most 128 MB.
fn cache_max() -> usize { static M: OnceLock<usize> = OnceLock::new(); *M.get_or_init(|| ((crate::memory_kb() * 1024 / 64) as usize).clamp(24 << 20, 128 << 20)) }

/// The ones on a page stay (it holds them itself), the rest is read again when needed.
pub fn let_go() { *CACHE.lock() = Cache::default(); }

/// Google's pictures say in their address how big they come ("=w120-h120-l90-rj", "=s88-c"), and lists give small ones. This
/// asks for one that's sharp at `px`, in a few fixed steps so the same file serves several places.
pub fn sharp(url: &str, px: u32) -> String {
    // YouTube's own: without the size after it, it's the whole 1280 × 720.
    if px > 1100 && url.contains("ytimg.com/") { if let Some((u, _)) = url.split_once('?').filter(|(u, _)| u.ends_with("/hq720.jpg")) { return u.to_string(); } }
    if !url.contains("googleusercontent.com/") && !url.contains("ggpht.com/") { return url.to_string(); }
    let Some((base, how)) = url.rsplit_once('=').filter(|(_, h)| !h.contains('/')) else { return url.to_string() };
    let step = [120, 226, 360, 544, 720, 1080].into_iter().find(|s| *s >= px).unwrap_or(1080);
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<String> = how.split('-').enumerate().map(|(i, p)| match p.split_at(p.len().min(1)) {
        ("w" | "h", n) if number(n) => format!("{}{step}", &p[..1]),
        ("s", n) if i == 0 && number(n) => format!("s{step}"),
        _ => p.to_string(),
    }).collect();
    format!("{base}={}", parts.join("-"))
}
/// The picture's bytes, sharp enough for `px`.
pub async fn bytes(engine: &lumen::Embedded, path: &str, px: u32) -> anyhow::Result<Vec<u8>> {
    let big = sharp(path, px);
    if big != path { if let Ok(b) = engine.bytes(&big).await { return Ok(b.to_vec()); } }
    Ok(engine.bytes(path).await?.to_vec())
}

/// Fetches `path` from the engine (e.g. "/api/cover/i/12") and prepares it for a w×h pixel slot.
pub async fn load(engine: &lumen::Embedded, path: &str, w: u32, h: u32, slot: Slot) -> Option<Pixels> {
    let key = (path.to_string(), w, h);
    if let Some(p) = CACHE.lock().get(&key) { return Some(p); }
    let bytes = match bytes(engine, path, w.max(h)).await { Ok(b) => b, Err(e) => { if !e.to_string().starts_with("404") { eprintln!("cover {path}: {e:#}"); } return None; } };
    let p = tokio::task::spawn_blocking(move || prepare(&bytes, w, h, slot)).await.ok()??;
    CACHE.lock().put(key, p.clone(), cache_max());
    Some(p)
}

/// The pictures of a list: six at a time, the first ones first. (One after another, a page with twenty of them took as long as
/// all twenty together.) `put` shows one, and says no when its page is gone: then the rest isn't fetched.
pub async fn several<K: Send + 'static>(engine: &std::sync::Arc<lumen::Embedded>, w: &slint::Weak<crate::AppWindow>, list: Vec<(K, String, (u32, u32), Slot)>,
    put: impl Fn(&crate::AppWindow, K, slint::Image) -> bool + Send + Sync + 'static) {
    let n = list.len().min(6);
    let left = std::sync::Arc::new(Mutex::new(std::collections::VecDeque::from(list)));
    let put = std::sync::Arc::new(put);
    let tasks: Vec<_> = (0..n).map(|_| {
        let (engine, w, left, put) = (engine.clone(), w.clone(), left.clone(), put.clone());
        tokio::spawn(async move {
            loop {
                let next = left.lock().pop_front();
                let Some((k, path, (pw, ph), slot)) = next else { return };
                if path.is_empty() { continue; }
                let Some(img) = load(&engine, &path, pw, ph, slot).await else { continue };
                let (put, left) = (put.clone(), left.clone());
                let _ = w.upgrade_in_event_loop(move |ui| if !put(&ui, k, img.to_image()) { left.lock().clear(); });
            }
        })
    }).collect();
    for t in tasks { let _ = t.await; }
}

/// Decodes a picture. A picture of 24 megapixels takes 100 MB while it's open: big ones go one at a time (keep the second value
/// until you're done with the first), and what no phone can hold isn't opened.
pub fn decode(bytes: &[u8]) -> Option<(DynamicImage, Option<parking_lot::MutexGuard<'static, ()>>)> {
    static ONE: Mutex<()> = Mutex::new(());
    let bytes = &*lumen::reader::known_kind(bytes);
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    let size = w as u64 * h as u64;
    let one = (size > 6_000_000).then(|| ONE.lock());
    // (an enormous one is made smaller while it's opened: whole, it takes more than a phone gives an app)
    let less = if size > 80_000_000 { lumen::reader::OTHER_PICTURES.get().and_then(|f| f(bytes).ok()) } else { None };
    if size > 120_000_000 && less.is_none() { eprintln!("a picture of {w} × {h} isn't opened"); return None; }
    Some((image::load_from_memory(less.as_deref().unwrap_or(bytes)).ok()?, one))
}

pub fn prepare(bytes: &[u8], w: u32, h: u32, slot: Slot) -> Option<Pixels> {
    let (img, _one) = decode(bytes)?;
    let out = fit(&img, w.max(1), h.max(1), slot);
    Some(Pixels::new(out.width(), out.height(), &out))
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
    fn asks_for_sharp_pictures() {
        assert_eq!(sharp("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", 188), "https://lh3.googleusercontent.com/abc=w226-h226-l90-rj");
        assert_eq!(sharp("https://yt3.ggpht.com/abc=s88-c-k-c0x00ffffff-no-rj", 400), "https://yt3.ggpht.com/abc=s544-c-k-c0x00ffffff-no-rj");
        assert_eq!(sharp("https://lh3.googleusercontent.com/abc=w60-h60", 3000), "https://lh3.googleusercontent.com/abc=w1080-h1080");
        assert_eq!(sharp("https://i.ytimg.com/vi/x/hq720.jpg?sqp=abc&rs=d", 1320), "https://i.ytimg.com/vi/x/hq720.jpg");
        assert!(sharp("https://i.ytimg.com/vi/x/hq720.jpg?sqp=abc&rs=d", 990).ends_with("rs=d"), "not needed on that screen");
        for same in ["https://i.ytimg.com/vi/x/hqdefault.jpg?sqp=w120", "/api/cover/i/4", "https://lh3.googleusercontent.com/abc"] { assert_eq!(sharp(same, 500), same); }
    }

    #[test]
    fn cache_stays_small() {
        let (mut c, k) = (Cache::default(), |n: usize| (n.to_string(), 1, 1));
        let pic = || Pixels::new(5, 5, &[0; 100]);
        for n in 0..10 { c.put(k(n), pic(), 1000); }
        assert_eq!((c.all.len(), c.bytes), (10, 1000));
        assert!(c.get(&k(0)).is_some());
        c.put(k(10), pic(), 1000);
        assert_eq!((c.all.len(), c.bytes), (7, 700), "the ones not used for longest went");
        assert!(c.get(&k(0)).is_some() && c.get(&k(1)).is_none() && c.get(&k(10)).is_some());
        c.put(k(10), pic(), 1000);
        assert_eq!(c.bytes, 700, "the same picture again");
    }

    #[test]
    fn close_shapes_fill() {
        let p = prepare(&png(1280, 720), 320, 180, Slot::Shaped).unwrap();
        assert_eq!((p.w, p.h), (320, 180));
        let p = prepare(&png(1280, 720), 200, 200, Slot::Square).unwrap();
        assert_eq!((p.w, p.h), (200, 200));
    }
}
