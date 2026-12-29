//! Desktop preview of the Android app — the same Rust + Slint code, for fast checking.
//!
//!   lumen-preview [--data DIR]                 open it in a window
//!   lumen-preview --shot out.png [--tab N]     render one phone-sized screen to a PNG (no display needed)
//!                 [--size 1080x2340] [--scale 2.625] [--demo]
//!
//! `--demo` fills the library with made-up titles and generated pictures to check layouts.

use lumen_app::{images, watch, AppWindow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::rc::Rc;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}
fn flag(name: &str) -> bool { std::env::args().any(|x| x == name) }

struct ShotPlatform { window: Rc<MinimalSoftwareWindow>, start: std::time::Instant }
impl Platform for ShotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> { Ok(self.window.clone()) }
    fn duration_since_start(&self) -> std::time::Duration { self.start.elapsed() }
}

fn main() -> anyhow::Result<()> {
    let data = PathBuf::from(arg("--data").unwrap_or_else(|| "/tmp/lumen-preview".into()));
    // --check: what Android runs while Lumen is closed; prints the notifications it would show
    if flag("--check") { println!("{}", lumen_app::news::check_closed(data)); return Ok(()); }
    // --stremio: what Stremio's site talks to on the phone, without a window (tests/stremio.py brings the site)
    if flag("--stremio") { return lumen_app::stremio::for_tests(data); }
    let Some(out) = arg("--shot") else {
        // --play ID: open that item in the player a moment after start (for testing the player)
        if let Some(id) = arg("--play").and_then(|s| s.parse::<i64>().ok()) {
            std::thread::spawn(move || {
                while lumen_app::ENGINE.get().is_none() { std::thread::sleep(std::time::Duration::from_millis(100)); }
                std::thread::sleep(std::time::Duration::from_millis(800));
                lumen_app::open_player_from_outside(id);
            });
        }
        return lumen_app::run(data);
    };

    let (w, h) = arg("--size").and_then(|s| { let (a, b) = s.split_once('x')?; Some((a.parse().ok()?, b.parse().ok()?)) }).unwrap_or((1080u32, 2340u32));
    let scale: f32 = arg("--scale").and_then(|s| s.parse().ok()).unwrap_or(2.625);
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone(), start: std::time::Instant::now() })).ok();
    let ui = AppWindow::new()?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    window.set_size(slint::PhysicalSize::new(w, h));
    ui.set_fake_top(36.0);    // a phone's status bar…
    ui.set_fake_bottom(24.0); // …and gesture bar, as on the S24+
    if let Some(t) = arg("--tab").and_then(|t| t.parse().ok()) { ui.set_tab(t); }
    ui.show()?;

    let shelves = if flag("--demo") { demo() } else {
        let engine = lumen_app::rt().block_on(lumen_app::start_engine(data))?;
        watch::fetch(&engine)
    };
    watch::apply(&ui, &shelves);
    for (si, s) in shelves.iter().enumerate() {
        let (pw, ph, slot) = watch::slot_px(s.kind, scale);
        for (ci, c) in s.cards.iter().enumerate() {
            let px = if flag("--demo") {
                images::prepare(&demo_picture(&c.title, si, ci, s.kind), pw, ph, slot)
            } else {
                let engine = lumen_app::ENGINE.get().unwrap().clone();
                let path = c.cover.clone();
                lumen_app::rt().block_on(async move { images::load(&engine, &path, pw, ph, slot).await })
            };
            if let Some(px) = px { watch::set_picture(&ui, si, ci, &px); }
        }
    }
    for _ in 0..40 { slint::platform::update_timers_and_animations(); std::thread::sleep(std::time::Duration::from_millis(10)); }

    let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
    window.request_redraw();
    window.draw_if_needed(|r| { r.render(&mut buf, w as usize); });
    let raw: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::RgbImage::from_raw(w, h, raw).unwrap().save(&out)?;
    println!("saved {out}");
    Ok(())
}

fn demo() -> Vec<watch::ShelfData> {
    let card = |id: i64, t: &str, sub: &str, dur: &str, prog: f32, off: bool, badge: &str| watch::CardData {
        id, is_source: false, title: t.into(), sub: sub.into(), badge: badge.into(), duration: dur.into(), progress: prog, offline: off, cover: "demo".into(), ..Default::default()
    };
    vec![
        watch::ShelfData { title: "Continue watching".into(), kind: "video", key: "continue".into(), cards: vec![
            card(1, "Dune: Part Two", "Movie", "2:46:12", 0.35, true, ""),
            card(2, "The Bear — Fishes", "S2 · E6 · The Bear", "1:06:02", 0.7, false, ""),
            card(3, "How mpv renders subtitles", "Linus Talks", "18:04", 0.2, false, ""),
        ]},
        watch::ShelfData { title: "Shows".into(), kind: "poster", key: "shows".into(), cards: vec![
            card(4, "Severance", "19 episodes", "", 0.0, false, "2 new"),
            card(5, "The Bear", "28 episodes", "", 0.0, false, ""),
            card(6, "Shōgun", "10 episodes", "", 0.0, false, ""),
            card(7, "Arcane", "18 episodes", "", 0.0, false, ""),
        ]},
        watch::ShelfData { title: "Movies".into(), kind: "poster", key: "movies".into(), cards: vec![
            card(8, "Dune: Part Two", "Downloaded", "", 0.0, true, ""),
            card(9, "The Odyssey", "Movie", "", 0.0, false, ""),
            card(10, "Perfect Days", "Movie", "", 0.0, false, ""),
            card(11, "Past Lives", "Downloaded", "", 0.0, true, ""),
        ]},
        watch::ShelfData { title: "Recently added".into(), kind: "video", key: "recent".into(), cards: vec![
            card(12, "Rust in 100 seconds", "Fireship", "2:28", 0.0, true, ""),
            card(13, "Building a home server", "Jeff Geerling", "24:51", 0.0, false, ""),
        ]},
    ]
}

/// A made-up picture: a gradient with the title's colour, poster- or video-shaped.
fn demo_picture(title: &str, si: usize, ci: usize, kind: &str) -> Vec<u8> {
    let (w, h) = if kind == "poster" { (400, 600) } else { (640, 360) };
    let hue = (title.bytes().map(|b| b as u32).sum::<u32>() * 37 + (si * 7 + ci) as u32 * 11) % 360;
    let base = hsl(hue as f32, 0.45, 0.42);
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let t = (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
        image::Rgb([(base[0] as f32 * (1.2 - t)) as u8, (base[1] as f32 * (1.2 - t)) as u8, (base[2] as f32 * (1.2 - t)) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) };
    let m = l - c / 2.0;
    [((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8]
}
