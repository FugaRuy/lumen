//! The app's colours. Every tab has a colour of its own, and a page about one song, album, film or book takes its colours
//! from the cover.
//!
//! How they're made:
//! - Everything is worked out in OKLCH (lightness, chroma, hue), where the same lightness looks equally bright in every hue.
//!   In RGB or HSL a yellow and a blue of "50 %" don't, and five tabs would look like five apps.
//! - The five hues go once around the colour wheel in the order of the tabs, about 70° apart, so each is clearly another
//!   colour and neighbours on the bar are neighbours on the wheel: violet, red, amber, green, blue.
//! - Within a tab the colours stay close together (the main hue and one next to it, up to 45°), and differ in lightness. That's
//!   the kind of pair people find harmonious (Schloss & Palmer 2011); contrasting hues are for telling tabs apart.
//! - Most of the screen is a very dark, slightly tinted neutral, some of it a deep version of the colour, and only the
//!   things to press are bright.
//! - Text keeps a contrast of at least 4.5:1 on every surface it's on (the tests check all hues).

use crate::{AppWindow, Theme};
use slint::{Color, ComponentHandle};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// OKLab: lightness and two colour axes. Mixing two of these gives the colour in between, without a grey or dark dip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab { pub l: f32, pub a: f32, pub b: f32 }

fn to_linear(c: f32) -> f32 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }
fn to_gamma(c: f32) -> f32 { if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 } }

impl Lab {
    pub fn rgb(r: u8, g: u8, b: u8) -> Lab {
        let (r, g, b) = (to_linear(r as f32 / 255.0), to_linear(g as f32 / 255.0), to_linear(b as f32 / 255.0));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Lab { l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s }
    }
    fn linear(self) -> [f32; 3] {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        [4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s, -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s, -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s]
    }
    fn fits(self) -> bool { self.linear().iter().all(|c| (-0.0005..=1.0005).contains(c)) }
    pub fn bytes(self) -> [u8; 3] { self.linear().map(|c| (to_gamma(c.clamp(0.0, 1.0)) * 255.0).round() as u8) }
    pub fn color(self) -> Color { let [r, g, b] = self.bytes(); Color::from_rgb_u8(r, g, b) }
    pub fn chroma(self) -> f32 { self.a.hypot(self.b) }
    pub fn hue(self) -> f32 { self.b.atan2(self.a).to_degrees().rem_euclid(360.0) }
    fn mix(self, o: Lab, t: f32) -> Lab { Lab { l: self.l + (o.l - self.l) * t, a: self.a + (o.a - self.a) * t, b: self.b + (o.b - self.b) * t } }
    /// The light it gives off (0..1), for the contrast between two colours.
    pub fn luminance(self) -> f32 { let [r, g, b] = self.bytes().map(|c| to_linear(c as f32 / 255.0)); 0.2126 * r + 0.7152 * g + 0.0722 * b }
}

/// A colour by lightness, chroma and hue. When a screen can't show it that vivid, it gets as vivid as it can; its lightness
/// and hue stay.
pub fn lch(l: f32, c: f32, h: f32) -> Lab {
    let at = |c: f32| { let (s, k) = h.to_radians().sin_cos(); Lab { l, a: c * k, b: c * s } };
    if at(c).fits() { return at(c); }
    let (mut lo, mut hi) = (0.0, c);
    for _ in 0..14 { let mid = (lo + hi) / 2.0; if at(mid).fits() { lo = mid } else { hi = mid } }
    at(lo)
}

/// A colour from a blurred picture: stronger, and dark enough to have white text on it.
pub fn lively(r: u8, g: u8, b: u8) -> [u8; 3] { let c = Lab::rgb(r, g, b); lch((c.l * 0.86).clamp(0.16, 0.50), (c.chroma() * 1.9).min(0.19), c.hue()).bytes() }

/// Contrast between two colours, 1 to 21 (WCAG).
pub fn contrast(a: Lab, b: Lab) -> f32 { let (x, y) = (a.luminance(), b.luminance()); (x.max(y) + 0.05) / (x.min(y) + 0.05) }

macro_rules! roles {
    ($($name:ident => $set:ident),* $(,)?) => {
        /// One colour for each role on the screen (theme.slint says what each is for).
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette { $(pub $name: Lab),* }
        impl Palette {
            fn mix(self, o: Palette, t: f32) -> Palette { Palette { $($name: self.$name.mix(o.$name, t)),* } }
            fn show(self, ui: &AppWindow) { let th = ui.global::<Theme>(); $(th.$set(self.$name.color());)* }
        }
    };
}
roles! {
    primary => set_primary, on_primary => set_on_primary, primary_container => set_primary_container, on_primary_container => set_on_primary_container,
    secondary => set_secondary, secondary_container => set_secondary_container, on_secondary_container => set_on_secondary_container,
    tertiary => set_tertiary, tertiary_container => set_tertiary_container, on_tertiary_container => set_on_tertiary_container,
    vivid => set_vivid, vivid2 => set_vivid2, on_vivid => set_on_vivid,
    glow => set_glow, glow2 => set_glow2,
    surface => set_tinted, container_low => set_surface_container_low, container => set_surface_container, container_high => set_surface_container_high, container_highest => set_surface_container_highest,
    on_surface => set_on_surface, on_surface_variant => set_on_surface_variant, outline => set_outline, outline_variant => set_outline_variant,
    inverse_surface => set_inverse_surface, inverse_on_surface => set_inverse_on_surface, inverse_primary => set_inverse_primary,
}

/// The bright version of a hue: red is at its strongest darker than yellow is, so the lightness leans a little that way.
fn bright(h: f32) -> f32 {
    let towards = |to: f32, wide: f32| { let d = ((h - to + 540.0).rem_euclid(360.0) - 180.0).abs(); (1.0 - d / wide).max(0.0) };
    0.80 - 0.055 * towards(25.0, 45.0) + 0.03 * towards(90.0, 50.0) - 0.02 * towards(265.0, 50.0)
}

/// Dark yellow looks like olive, not like dark yellow. Painters shade it with orange, and so does this: the darker, the more.
fn shade(h: f32, l: f32) -> f32 {
    let yellow = (1.0 - ((h - 92.0 + 540.0).rem_euclid(360.0) - 180.0).abs() / 45.0).max(0.0);
    h - 34.0 * yellow * ((0.82 - l) / 0.42).clamp(0.0, 1.0)
}

impl Palette {
    /// `vivid`: 1 = a tab's own colour, 0 = grey. `second`: the hue that goes with it.
    pub fn of(hue: f32, second: f32, vivid: f32) -> Palette {
        let v = vivid.clamp(0.0, 1.3);
        let p = bright(hue);
        // Neutrals keep a trace of the colour, also on a grey cover.
        let n = 0.35 + 0.65 * v.min(1.0);
        let q = |l: f32, c: f32| lch(l, c * n, shade(hue, l));
        let lch = |l: f32, c: f32, h: f32| lch(l, c, shade(h, l));
        Palette {
            primary: lch(p, 0.155 * v, hue), on_primary: lch(0.235, 0.07 * v, hue),
            primary_container: lch(0.42, 0.135 * v, hue), on_primary_container: lch(0.94, 0.045 * v, hue),
            secondary: lch(0.83, 0.075 * v, hue), secondary_container: lch(0.335, 0.085 * v, hue), on_secondary_container: lch(0.92, 0.05 * v, hue),
            tertiary: lch(bright(second), 0.14 * v, second), tertiary_container: lch(0.40, 0.12 * v, second), on_tertiary_container: lch(0.94, 0.045 * v, second),
            vivid: lch(0.53, 0.21 * v, hue), vivid2: lch(0.51, 0.20 * v, second), on_vivid: lch(0.985, 0.015 * v, hue),
            glow: lch(0.415, 0.155 * v, hue), glow2: lch(0.365, 0.135 * v, second),
            surface: q(0.158, 0.022), container_low: q(0.195, 0.028), container: q(0.222, 0.032), container_high: q(0.262, 0.036), container_highest: q(0.312, 0.040),
            on_surface: q(0.955, 0.012), on_surface_variant: q(0.785, 0.030), outline: q(0.60, 0.035), outline_variant: q(0.40, 0.040),
            inverse_surface: q(0.93, 0.02), inverse_on_surface: q(0.26, 0.035), inverse_primary: lch(0.43, 0.16 * v, hue),
        }
    }
    #[cfg(test)]
    fn hue2(self) -> f32 { self.tertiary.hue() }
}

/// Hue and companion hue of the tabs, in the order of the bottom bar.
pub const TABS: [(&str, f32, f32); 5] = [
    ("Music", 314.0, 356.0),    // violet into pink: night, a club's lights
    ("YouTube", 25.0, 48.0),    // its red, warmed with orange
    ("Watch", 80.0, 52.0),      // a cinema's gold; Lumen's own orange is next to it
    ("Read", 160.0, 190.0),     // green into teal, the calmest: a reading lamp
    ("Settings", 248.0, 276.0), // blue, for tools
];
/// Lumen's orange: for people who want one colour everywhere.
const LUMEN: (f32, f32) = (62.0, 40.0);

/// (the panels of a tab have the colour of what's behind them: `lib.rs` has the numbers)
fn kind(n: usize) -> usize { match n as i32 { crate::HUB_YOUTUBE => crate::TAB_YOUTUBE as usize, crate::HUB_WATCH => crate::TAB_WATCH as usize, crate::HUB_READ => crate::TAB_READ as usize, _ => n.min(TABS.len() - 1) } }
/// For an app without an icon to take them from: always the same ones for the same name.
pub fn named(name: &str) -> Palette { let h = match name { "Stremio" => 292, "Nuvio" => 196, _ => 0 }; let h = if h > 0 { h } else { name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360 }; Palette::of(h as f32, h as f32 + 28.0, 1.0) }
pub fn tab(n: usize) -> Palette { let t = TABS[kind(n)]; if one_colour() { Palette::of(LUMEN.0, LUMEN.1, 1.0) } else { Palette::of(t.1, t.2, 1.0) } }
fn one_colour() -> bool { crate::settings::local()["colours"] == "one" }
fn from_covers() -> bool { crate::settings::local()["cover_colours"] != false }

/// The colours of a picture (RGBA): its strongest hue, the one that goes with it, and how colourful it is. None: it's black
/// and white, and a page in grey would look dead; those get their tab's colours.
pub fn cover(rgba: &[u8]) -> Option<Palette> {
    const N: usize = 36;
    let mut bins = [0f32; N];
    let (mut all, mut sum) = (0f32, 0f32);
    // A few thousand points are plenty.
    let step = (rgba.len() / 4 / 6000).max(1);
    for p in rgba.chunks_exact(4).step_by(step) {
        let c = Lab::rgb(p[0], p[1], p[2]);
        all += 1.0;
        // Nearly black or white has no colour to speak of.
        let w = c.chroma() * ((c.l - 0.12) / 0.2).clamp(0.0, 1.0) * ((0.98 - c.l) / 0.1).clamp(0.0, 1.0);
        sum += w;
        // Skin and wood are everywhere on covers; a real colour next to them counts more.
        bins[(c.hue() / 10.0) as usize % N] += w * (0.4 + c.chroma() * 6.0);
    }
    let near = |i: usize| bins[i] + 0.7 * (bins[(i + 1) % N] + bins[(i + N - 1) % N]) + 0.3 * (bins[(i + 2) % N] + bins[(i + N - 2) % N]);
    let best = (0..N).max_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(0);
    // The middle of that group, not the edge of a bin.
    let (mut x, mut y) = (0f32, 0f32);
    for d in -2i32..=2 { let i = (best as i32 + d).rem_euclid(N as i32) as usize; let h = (i as f32 * 10.0 + 5.0).to_radians(); x += bins[i] * h.cos(); y += bins[i] * h.sin(); }
    let hue = if x == 0.0 && y == 0.0 { LUMEN.0 } else { y.atan2(x).to_degrees().rem_euclid(360.0) };
    let far = |i: usize| ((i as f32 * 10.0 + 5.0 - hue + 540.0).rem_euclid(360.0) - 180.0).abs();
    let other = (0..N).filter(|i| far(*i) >= 40.0).max_by(|a, b| near(*a).total_cmp(&near(*b))).filter(|i| near(*i) > near(best) * 0.15);
    // Its second colour, but no further than a neighbour on the wheel: opposite hues side by side look restless.
    let second = other.map(|i| { let d = (i as f32 * 10.0 + 5.0 - hue + 540.0).rem_euclid(360.0) - 180.0; hue + d.clamp(-60.0, 60.0) }).unwrap_or(hue + 30.0);
    let colourful = sum / all.max(1.0);
    if colourful < 0.012 { return None; }
    Some(Palette::of(hue, second.rem_euclid(360.0), ((colourful - 0.004) / 0.05).clamp(0.45, 1.0)))
}

struct Now { shown: Palette, from: Palette, to: Palette, since: Instant, timer: slint::Timer }
thread_local! {
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    /// Colours of the pages that have a cover: "song", "list", "title", "book".
    static PAGES: RefCell<std::collections::HashMap<&'static str, Palette>> = RefCell::default();
}

/// Goes over to other colours, softly.
fn go(ui: &AppWindow, to: Palette, soft: bool) {
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        let now = Instant::now();
        match &mut *n {
            Some(x) if x.to == to => {}
            Some(x) if soft => {
                (x.from, x.to, x.since) = (x.shown, to, now);
                let w = ui.as_weak();
                x.timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || { if let Some(ui) = w.upgrade() { step(&ui); } });
            }
            _ => { *n = Some(Now { shown: to, from: to, to, since: now, timer: slint::Timer::default() }); to.show(ui); }
        }
    });
}
fn step(ui: &AppWindow) {
    let p = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let x = n.as_mut()?;
        let t = (x.since.elapsed().as_secs_f32() / 0.32).min(1.0);
        if t >= 1.0 { x.timer.stop(); }
        // fast first, then settling
        x.shown = if t >= 1.0 { x.to } else { x.from.mix(x.to, 1.0 - (1.0 - t).powi(3)) };
        Some(x.shown)
    });
    if let Some(p) = p { p.show(ui); }
}

/// The colours that belong to what's on the screen now. `soft`: go over to them instead of switching.
pub fn refresh(ui: &AppWindow, soft: bool) {
    let place = ui.get_place();
    let p = PAGES.with(|p| p.borrow().get(place.as_str()).copied()).filter(|_| from_covers());
    // A song always has a colour of its own; while its cover loads, that's Music's.
    let p = p.unwrap_or_else(|| tab(match place.as_str() { "song" | "list" | "page" => crate::TAB_MUSIC, "book" => crate::TAB_READ, "title" => crate::TAB_WATCH, "listen" => listen_tab(ui), "video" => crate::TAB_YOUTUBE, _ => ui.get_tab() } as usize));
    go(ui, p, soft);
}

/// Sound that isn't a song belongs to the tab it came from.
fn listen_tab(ui: &AppWindow) -> i32 { match ui.global::<crate::NowState>().get_kind().as_str() { "video" => crate::TAB_YOUTUBE, "book" => crate::TAB_READ, "podcast" => crate::TAB_WATCH, _ => crate::TAB_MUSIC } }
/// The small player's own colours: the cover's for a song, the tab's for a video, podcast or audiobook.
pub fn small(ui: &AppWindow) {
    let t = listen_tab(ui);
    let p = PAGES.with(|p| p.borrow().get("song").copied()).filter(|_| from_covers() && t == crate::TAB_MUSIC);
    song(ui, p.unwrap_or_else(|| tab(t as usize)));
}

/// A page's cover is there (None: it has none): its colours.
pub fn page(ui: &AppWindow, which: &'static str, picture: Option<&crate::images::Pixels>) {
    let p = picture.and_then(|p| cover(&p.rgba));
    PAGES.with(|m| match p { Some(p) => { m.borrow_mut().insert(which, p); } None => { m.borrow_mut().remove(which); } });
    if which == "song" { small(ui); }
    refresh(ui, true);
}
/// The small player keeps the song's colours on every tab.
fn song(ui: &AppWindow, p: Palette) {
    let ns = ui.global::<crate::NowState>();
    ns.set_tint(p.glow.mix(p.surface, 0.25).color());
    ns.set_tint2(p.glow2.mix(p.surface, 0.35).color());
    ns.set_tint_ink(p.on_primary_container.color());
    ns.set_tint_bright(p.primary.color());
}
/// After the settings changed.
pub fn again(ui: &AppWindow) {
    small(ui);
    bar(ui);
    refresh(ui, true);
}
/// Each tab's colour in the bottom bar.
fn bar(ui: &AppWindow) {
    let l: Vec<crate::TabInk> = (0..TABS.len()).map(|n| { let p = tab(n); crate::TabInk { pill: p.primary_container.color(), ink: p.on_primary_container.color(), bright: p.primary.color() } }).collect();
    let l = slint::ModelRc::new(slint::VecModel::from(l));
    ui.global::<crate::Art>().set_inks(l.clone());
    ui.set_tab_inks(l);
}

pub fn start(ui: &AppWindow) {
    let art = ui.global::<crate::Art>();
    art.set_glow(slint::Image::from_rgba8(light(220)));
    let mut grey = Dots::new(8, 8);
    grey.make_mut_slice().fill(slint::Rgba8Pixel { r: 40, g: 40, b: 40, a: 255 });
    art.set_solid(slint::Image::from_rgba8(grey));
    // The bigger ones take a moment: not while the app opens.
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let ((disc, sheen), wave) = (record(960), wave());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let art = ui.global::<crate::Art>();
            art.set_disc(slint::Image::from_rgba8(disc));
            art.set_sheen(slint::Image::from_rgba8(sheen));
            art.set_wave(slint::Image::from_rgba8(wave));
        });
    });
    bar(ui);
    song(ui, tab(crate::TAB_MUSIC as usize));
    refresh(ui, false);
    move_with_music(ui);
}

type Dots = slint::SharedPixelBuffer<slint::Rgba8Pixel>;
fn picture(w: u32, h: u32, dot: impl Fn(f32, f32) -> [f32; 4]) -> Dots {
    let mut b = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
        let c = dot((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        *p = slint::Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: c[3] };
    }
    b
}
/// -0.5..0.5, the same every time for the same place.
fn grain(x: f32, y: f32) -> f32 { let n = (x * 12.9898 + y * 78.233).sin() * 43_758.547; n - n.floor() - 0.5 }

/// A round light that fades out evenly. A little grain keeps it from showing steps on a dark screen.
fn light(n: u32) -> Dots {
    let r = n as f32 / 2.0;
    picture(n, n, |x, y| {
        let d = ((x - r).hypot(y - r) / r).min(1.0);
        let a = (1.0 - d * d).powi(2) * 0.86;
        [1.0, 1.0, 1.0, if d >= 1.0 { 0.0 } else { a + grain(x, y) * 0.02 }]
    })
}

/// A record: the grooves, and apart from them the light on it.
fn record(n: u32) -> (Dots, Dots) {
    let r = n as f32 / 2.0;
    let edge = move |d: f32| ((1.0 - d) * r).clamp(0.0, 1.0);
    // The pauses between songs, where the grooves are further apart.
    let pause = |d: f32| [0.47f32, 0.59, 0.68, 0.81, 0.90].iter().any(|p| (d - p).abs() < 0.0045);
    let disc = picture(n, n, |x, y| {
        let d = (x - r).hypot(y - r) / r;
        let ring = grain((d * r).floor(), 3.0);
        let l = if d > 0.975 { 0.115 } else if d < 0.40 { 0.055 } else if pause(d) { 0.035 } else { 0.075 + ring * 0.05 };
        [l * 1.02, l * 0.96, l * 1.08, edge(d)]
    });
    let sheen = picture(n, n, |x, y| {
        let (dx, dy) = (x - r, y - r);
        let d = dx.hypot(dy) / r;
        let a = dy.atan2(dx);
        // Two wide beams of light and two faint ones across them.
        let beam = |to: f32, sharp: i32| (a - to).cos().abs().powi(sharp);
        let v = 0.34 * beam(-0.95, 14) + 0.10 * beam(0.75, 22);
        let ring = 1.0 + grain((d * r).floor(), 9.0) * 0.55;
        let on = if d < 0.40 || pause(d) { 0.15 } else if d > 0.975 { 1.5 } else { 1.0 };
        [1.0, 1.0, 1.0, v * ring * on * edge(d) + grain(x, y) * 0.008 * edge(d)]
    });
    (disc, sheen)
}

/// A line like a sound wave: 900 × 12 dp, one wave every 24 dp. Four dots per dp, for sharp screens (3.75 on a phone in QHD).
fn wave() -> Dots {
    const S: f32 = 4.0;
    picture((900.0 * S) as u32, (12.0 * S) as u32, |x, y| {
        let (x, y) = (x / S, y / S - 6.0);
        let k = std::f32::consts::TAU / 24.0;
        // How far from the line, measured square to it.
        let d = (y - 3.6 * (x * k).sin()).abs() / (1.0 + (3.6 * k * (x * k).cos()).powi(2)).sqrt();
        [1.0, 1.0, 1.0, (1.9 - d) * S + 0.5]
    })
}

/// Two colours and a text colour for a tile without a picture (a mood, a playlist without songs).
pub fn tile(hue: f32, vivid: f32) -> (Color, Color, Color) {
    let h = hue.rem_euclid(360.0);
    let of = |l: f32, c: f32, h: f32| lch(l, c * vivid, shade(h, l)).color();
    (of(0.51, 0.17, h), of(0.37, 0.14, h + 34.0), of(0.97, 0.02, h))
}
/// The same from a picture.
pub fn tints(rgba: &[u8]) -> (Color, Color, Color) { let p = cover(rgba).unwrap_or_else(|| Palette::of(TABS[0].1, TABS[0].2, 0.45)); (p.primary_container.color(), p.secondary_container.color(), p.on_primary_container.color()) }

/// A page with a hue of its own (a mood); None: Music's.
pub fn page_hue(ui: &AppWindow, which: &'static str, hue: Option<(f32, f32)>) {
    PAGES.with(|m| match hue { Some((h, v)) => { m.borrow_mut().insert(which, Palette::of(h, h + 34.0, v)); } None => { m.borrow_mut().remove(which); } });
    refresh(ui, true);
}

/// Frames drawn so far (video.rs counts them): when it stands still, nobody is looking.
pub static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// While music plays and the app is on the screen: turns the record and moves the bars. Otherwise it only looks now and then
/// whether that began: thirty times a second kept the phone awake for nothing.
fn move_with_music(ui: &AppWindow) {
    thread_local! { static T: slint::Timer = slint::Timer::default(); }
    const GOING: Duration = Duration::from_millis(33);
    const RESTING: Duration = Duration::from_millis(400);
    let w = ui.as_weak();
    let (mut n, mut seen, mut quiet) = (0u32, 0, 0u32);
    let pace = |d: Duration| T.with(|t| if t.interval() != d { t.set_interval(d); });
    T.with(|t| t.start(slint::TimerMode::Repeated, RESTING, move || {
        let Some(ui) = w.upgrade() else { return };
        let ns = ui.global::<crate::NowState>();
        if !ns.get_playing() || ns.get_loading() || !crate::smooth::on_screen() || crate::size::STILL.load(std::sync::atomic::Ordering::Relaxed) { quiet = 0; return pace(RESTING); }
        n = n.wrapping_add(1);
        // Drawn while nothing else moves? When no picture was drawn for a while, nobody is looking.
        let f = FRAMES.load(std::sync::atomic::Ordering::Relaxed);
        quiet = if f == seen { quiet + 1 } else { 0 };
        seen = f;
        let still = quiet > 20;
        pace(if still { RESTING } else { GOING });
        ns.set_turn((ns.get_turn() + 1.35).rem_euclid(720.0));
        if n % 3 == 0 || still { ns.set_beat((ns.get_beat() + 1) % 360); }
    }));
}

/// Always the same hue for the same name.
pub fn hue_of(name: &str) -> f32 { (name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) >> 8) as f32 % 360.0 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for c in [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [240, 163, 94], [18, 12, 22], [255, 255, 255]] {
            let b = Lab::rgb(c[0], c[1], c[2]).bytes();
            assert!(b.iter().zip(c).all(|(x, y)| x.abs_diff(y) <= 1), "{c:?} came back as {b:?}");
        }
        assert!((Lab::rgb(255, 0, 0).hue() - 29.2).abs() < 0.5);
        assert!(lch(0.8, 0.4, 25.0).fits(), "too vivid is made to fit");
    }

    /// Text can be read, whatever the colour: the five tabs, and any cover.
    #[test]
    fn readable_in_every_colour() {
        let mut worst = (99f32, String::new());
        let hues = (0..72).map(|h| (h as f32 * 5.0, h as f32 * 5.0 + 60.0)).chain((0..72).map(|h| (h as f32 * 5.0, h as f32 * 5.0 - 60.0)));
        for (h, h2) in hues.chain(TABS.map(|t| (t.1, t.2))) {
            for v in [0.0, 0.5, 1.0] {
                let p = Palette::of(h, h2, v);
                let mut check = |what: &str, a: Lab, b: Lab, min: f32| {
                    let c = contrast(a, b);
                    assert!(c >= min, "{what} at hue {h}, vivid {v}: {c:.2} is less than {min}");
                    if c / min < worst.0 { worst = (c / min, format!("{what} at {h}: {c:.2}")); }
                };
                for (n, s) in [("page", p.surface), ("card", p.container), ("sheet", p.container_high), ("field", p.container_highest), ("glow", p.glow), ("second glow", p.glow2)] {
                    check(&format!("text on {n}"), p.on_surface, s, 7.0);
                    check(&format!("bright on {n}"), p.primary, s, 3.0);
                }
                for (n, s) in [("page", p.surface), ("card", p.container), ("sheet", p.container_high), ("field", p.container_highest)] { check(&format!("small text on {n}"), p.on_surface_variant, s, 4.5); check(&format!("bright text on {n}"), p.primary, s, 4.5); }
                check("text on a bright card", p.on_vivid, p.vivid, 4.5);
                check("text at its other end", p.on_vivid, p.vivid2, 4.5);
                check("button", p.on_primary, p.primary, 4.5);
                check("deep button", p.on_primary_container, p.primary_container, 4.5);
                check("quiet button", p.on_secondary_container, p.secondary_container, 4.5);
                check("second button", p.on_tertiary_container, p.tertiary_container, 4.5);
                check("note", p.inverse_on_surface, p.inverse_surface, 7.0);
                check("a note's button", p.inverse_primary, p.inverse_surface, 4.5);
            }
        }
        println!("closest to its limit: {}", worst.1);
    }

    /// The tabs are told apart by hue, and none shouts louder than another.
    #[test]
    fn tabs_are_a_family() {
        for (i, a) in TABS.iter().enumerate() {
            for b in &TABS[i + 1..] { let d = ((a.1 - b.1 + 540.0).rem_euclid(360.0) - 180.0).abs(); assert!(d >= 50.0, "{} and {} are {d}° apart", a.0, b.0); }
            assert!(((a.1 - a.2 + 540.0).rem_euclid(360.0) - 180.0).abs() <= 45.0);
        }
        let l: Vec<f32> = TABS.iter().map(|t| Palette::of(t.1, t.2, 1.0).primary.l).collect();
        assert!(l.iter().cloned().fold(0.0, f32::max) - l.iter().cloned().fold(1.0, f32::min) < 0.1, "{l:?}");
    }

    #[test]
    fn colours_of_a_cover() {
        let pic = |parts: &[([u8; 3], usize)]| -> Vec<u8> { parts.iter().flat_map(|(c, n)| std::iter::repeat_n([c[0], c[1], c[2], 255], *n)).flatten().collect() };
        // Mostly black with a blue shape: blue, not black.
        let p = cover(&pic(&[([8, 8, 10], 800), ([30, 90, 220], 200)])).unwrap();
        assert!((p.primary.hue() - Lab::rgb(30, 90, 220).hue()).abs() < 12.0, "{}", p.primary.hue());
        // Black and white: the tab's colours.
        assert!(cover(&pic(&[([20, 20, 20], 500), ([230, 230, 230], 500)])).is_none());
        // Red with orange next to it: both are used.
        let r = cover(&pic(&[([200, 30, 30], 600), ([240, 170, 40], 400)])).unwrap();
        assert!((20.0..=60.0).contains(&r.primary.hue()) && r.hue2() > r.primary.hue() + 20.0, "{} {}", r.primary.hue(), r.hue2());
        assert_eq!(hue_of("Chill"), hue_of("Chill"));
    }
}
