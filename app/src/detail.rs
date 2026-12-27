//! A show / movie / channel / podcast page: cover, Play or Continue, Download, follow, seasons and
//! episodes with their download state (kept up to date while the page is open).

use crate::images::{self, Slot};
use crate::{AppWindow, DetailState, Episode};
use lumen::db::{Item, ItemQuery};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    /// Which list of episodes is on the screen: its pictures are still wanted.
    static TURN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

struct Page {
    /// Library source id (0 for a Discover title).
    source: i64,
    items: Vec<Item>,
    seasons: Vec<Option<i64>>,
    /// A long podcast or channel, in pieces instead of seasons: a year, or a hundred at a time.
    groups: Vec<(String, Vec<i64>)>,
    /// When each came out (podcasts).
    dates: std::collections::HashMap<i64, i64>,
    /// A Discover title (movie or series from Cinemeta / add-ons) instead of a library source.
    title: Option<crate::discover::Title>,
    /// Keeps the page up to date for as long as it's open.
    _timer: slint::Timer,
    /// Opened from a search: it goes from the library again unless you did something with it.
    looking: bool,
}

fn season_name(s: Option<i64>) -> String {
    match s { Some(0) => "Specials".into(), Some(n) => format!("Season {n}"), None => "All".into() }
}

/// "42 min", "1 h 5 min", "0:48".
pub fn how_long(d: f64) -> String {
    let m = (d / 60.0).round() as i64;
    if d < 60.0 { crate::fmt_duration(d) } else if m < 60 { format!("{m} min") } else if m % 60 == 0 { format!("{} h", m / 60) } else { format!("{} h {} min", m / 60, m % 60) }
}
fn ep_sub(it: &Item) -> String {
    let mut parts = Vec::new();
    if let Some(e) = it.episode { parts.push(format!("E{e}")); }
    if let Some(d) = it.duration.filter(|d| *d > 0.0) { parts.push(how_long(d)); }
    // (whose it is, when that isn't on the page already)
    if !it.uploader.is_empty() && it.episode.is_none() && it.uploader != it.source_title && !it.is_audio { parts.push(it.uploader.clone()); }
    parts.join(" · ")
}

fn episode(it: &Item, now: &mut crate::get::States, old: Option<&Episode>, date: Option<&i64>) -> Episode {
    let (status, pct) = now.of_item(it);
    let dur = it.duration.unwrap_or(0.0);
    Episode {
        id: it.id as i32,
        title: it.title.as_str().into(),
        sub: match date { Some(d) => { let l = ep_sub(&Item { episode: None, ..it.clone() }); if l.is_empty() { lumen::clock::recent(*d) } else { format!("{} · {l}", lumen::clock::recent(*d)) } } None => ep_sub(it) }.into(),
        progress: if dur > 0.0 { (it.position / dur) as f32 } else { 0.0 },
        watched: it.watched,
        status: status.into(),
        pct: pct.clamp(0.0, 1.0),
        image: old.map(|o| o.image.clone()).unwrap_or_default(),
        has_image: old.is_some_and(|o| o.has_image),
    }
}

/// Opens the page for a source (a show, a channel…).
/// What's in the library of the page on screen, if it's one of those.
pub fn on_page(ui: &AppWindow) -> Option<i64> { ui.global::<DetailState>().get_open().then(|| PAGE.with(|p| p.borrow().as_ref().map(|p| p.source))).flatten().filter(|s| *s > 0) }
pub fn open(ui: &AppWindow, source: i64) {
    // A movie or show that an add-on knows has one page, however you get there: with every source to choose from. (There were
    // two, and the one from the library had only what you had started. Ruy, 26 Dec: "the torrent selection is gone again".)
    match title_of(source).filter(|_| !crate::net::off()) {
        Some((typ, id, name)) => crate::discover::open_from_library(ui, source, typ, id, name),
        None => open_library(ui, source),
    }
}

/// What add-ons call this, when everything in it belongs to one movie or show: kind, id, name.
pub fn title_of(source: i64) -> Option<(String, String, String)> {
    let engine = crate::ENGINE.get()?;
    let src = engine.app.db.source(source)?;
    let all = engine.app.db.titles_in(source);
    let (typ, id) = one_title(all.iter().map(|i| (Some(i.0.as_str()), Some(i.1.as_str()))))?;
    Some((typ, id, src.title))
}

/// (kind, id) that all of these belong to. A file that came along without an id doesn't make it something else.
fn one_title<'a>(items: impl Iterator<Item = (Option<&'a str>, Option<&'a str>)>) -> Option<(String, String)> {
    let mut all = items.filter_map(|(t, m)| Some((t.filter(|t| !t.is_empty())?.to_string(), lumen::addons::split_video_id(m.filter(|m| !m.is_empty())?).0)));
    let first = all.next()?;
    all.all(|o| o == first).then_some(first)
}

/// The internet is back while the page of what's on the phone is open: now it can have its sources too.
pub fn back_online(ui: &AppWindow) {
    if !ui.global::<DetailState>().get_open() || is_title() { return; }
    let source = PAGE.with(|p| p.borrow().as_ref().map(|p| p.source));
    if let Some(s) = source.filter(|s| title_of(*s).is_some()) { open(ui, s); }
}

/// The page of what's in the library, without asking anyone: your own files, podcasts, playlists, and everything without internet.
pub fn open_library(ui: &AppWindow, source: i64) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let Some(src) = engine.app.db.source(source) else { return };
    OPENING.set((OPENING.get().0 + 1, false));
    if engine.app.db.size_of(source) <= 300 { let r = read(&engine, &src); return show_library(ui, src, r); }
    // A big one is read away from the screen: nothing on it moved until thousands of videos were read and sorted.
    let (turn, w) = (OPENING.get().0, ui.as_weak());
    crate::rt().spawn_blocking(move || {
        let r = read(&engine, &src);
        let _ = w.upgrade_in_event_loop(move |ui| {
            if OPENING.get().0 != turn { return; }
            show_library(&ui, src, r);
            if OPENING.get().1 { only_looking(); }
        });
    });
}
thread_local! {
    /// The page being opened: its number, and whether it's only to look at.
    static OPENING: std::cell::Cell<(u64, bool)> = const { std::cell::Cell::new((0, false)) };
}
/// The number of the page that's open. An answer that comes later than you went on belongs to another page: it isn't shown then.
pub fn number() -> u64 { OPENING.get().0 }
/// What's in a source, in the order and the groups in which its page shows it.
struct Inside { items: Vec<Item>, dates: std::collections::HashMap<i64, i64>, talk: bool, seasons: Vec<Option<i64>>, groups: Vec<(String, Vec<i64>)> }
fn read(engine: &lumen::Embedded, src: &lumen::db::Source) -> Inside {
    let source = src.id;
    let mut items = engine.app.db.items(&ItemQuery { source: Some(source), sort: Some("idx".into()), ..Default::default() }).unwrap_or_default();
    let talk = matches!(src.kind.as_str(), "podcast" | "feed") && items.iter().any(|i| i.is_audio);
    let dates = if talk { engine.app.db.dates(source) } else { Default::default() };
    // A podcast goes by the day (its makers number seasons and episodes as they like), the newest first.
    if talk { items.sort_by_key(|i| (std::cmp::Reverse(dates.get(&i.id).copied().unwrap_or(0)), i.idx, i.id)); }
    else { items.sort_by_key(|i| (i.season.unwrap_or(0), i.episode.unwrap_or(i.idx), i.id)); }
    if turned(engine, source) { items.reverse(); }
    let mut seasons: Vec<Option<i64>> = if talk { vec![None] } else { items.iter().map(|i| i.season).collect() };
    seasons.dedup();
    seasons.sort_by_key(|s| match s { Some(0) => i64::MAX, Some(n) => *n, None => -1 }); // specials last
    seasons.dedup();
    let groups = if seasons.len() <= 1 { in_groups(&items, &dates) } else { vec![] };
    Inside { items, dates, talk, seasons, groups }
}
/// You want this one with the oldest first.
fn turned(e: &lumen::Embedded, source: i64) -> bool { e.app.db.kv(&format!("turned:{source}")).as_deref() == Some("1") }
/// The other way round, from now on.
fn turn(ui: &AppWindow) {
    let (Some(e), ds) = (crate::ENGINE.get(), ui.global::<DetailState>()) else { return };
    let names = PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.as_mut()?;
        e.app.db.set_kv(&format!("turned:{}", p.source), if ds.get_turned() { "1" } else { "" });
        p.items.reverse();
        if !p.groups.is_empty() { p.groups = in_groups(&p.items, &p.dates); }
        Some((p.groups.iter().map(|g| SharedString::from(g.0.as_str())).collect::<Vec<_>>(), resume_label(&p.items)))
    });
    let Some((names, label)) = names else { return };
    if !names.is_empty() { ds.set_seasons(ModelRc::from(Rc::new(VecModel::from(names)))); ds.set_season(0); }
    ds.set_resume_label(label.into());
    show_season(ui, ds.get_season().max(0) as usize);
}

fn show_library(ui: &AppWindow, src: lumen::db::Source, inside: Inside) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let (ds, source) = (ui.global::<DetailState>(), src.id);
    let Inside { items, dates, talk, seasons, groups } = inside;
    let offline = items.iter().filter(|i| i.status == "done").count();
    let kind = match src.kind.as_str() { "show" | "series" => "Show", "movie" => "Movie", "feed" if !talk => "Channel", "podcast" | "feed" => "Podcast", "playlist" => "Playlist", "channel" => "Channel", _ => "" };
    let mut sub = vec![kind.to_string()];
    if seasons.len() > 1 { sub.push(format!("{} seasons", seasons.iter().filter(|s| s.is_some_and(|n| n > 0)).count())); }
    if src.kind != "movie" {
        let unit = if talk || matches!(src.kind.as_str(), "show" | "series" | "podcast") { "episode" } else { "video" };
        sub.push(format!("{} {unit}{}", items.len(), if items.len() == 1 { "" } else { "s" }));
    }
    if offline > 0 { sub.push(format!("{offline} offline")); }
    sub.retain(|s| !s.is_empty());

    ds.set_title(src.title.as_str().into());
    ds.set_sub(sub.join(" · ").into());
    ds.set_summary("".into());
    ds.set_summary_open(false);
    ds.set_has_cover(false);
    ds.set_has_backdrop(false);
    let names: Vec<SharedString> = if groups.is_empty() { seasons.iter().map(|s| SharedString::from(season_name(*s))).collect() } else { groups.iter().map(|g| g.0.as_str().into()).collect() };
    ds.set_seasons(ModelRc::from(Rc::new(VecModel::from(names))));
    ds.set_square(talk);
    let feed = matches!(src.kind.as_str(), "feed" | "podcast" | "channel");
    ds.set_can_sift(items.len() > 12 && src.kind != "movie");
    ds.set_can_turn(feed);
    ds.set_turned(feed && turned(&engine, source));
    ds.set_finding(false); ds.set_find_text("".into()); ds.set_only_new(false); ds.set_only_here(false);
    ds.set_new_words(if talk { "Not heard" } else { "Not watched" }.into());
    ds.set_removing(false);
    ds.set_can_remove(!src.url.starts_with("local:")); // your own folders: Settings → My files
    ds.set_can_follow(src.kind != "movie");
    ds.set_can_mark(src.kind == "movie");
    ds.set_marked(src.kind == "movie" && !items.is_empty() && items.iter().all(|i| i.watched));
    ds.set_follow(src.follow);
    ds.set_all_offline(!items.is_empty() && offline == items.len());
    ds.set_getting("".into());
    ds.set_any_offline(offline > 0);
    ds.set_can_track(!talk && matches!(src.kind.as_str(), "show" | "series") && crate::ENGINE.get().is_some_and(|e| crate::tracking::there(&e.app)));
    ds.set_can_move(true);
    ds.set_loading(false);
    ds.set_titles(false);
    ds.set_sheet(false);
    ds.set_src_state("".into());

    // Start at the season of the episode you'd continue with.
    let resume = resume_item(&items);
    let start_season = resume.and_then(|r| if groups.is_empty() { seasons.iter().position(|s| *s == r.season) } else { groups.iter().position(|g| g.1.contains(&r.id)) }).unwrap_or(0);
    ds.set_season(start_season as i32);
    ds.set_resume_label(resume_label(&items).into());
    crate::look::page(ui, "title", None);
    crate::story::load(ui, format!("/api/story-of/{source}"));
    ds.set_open(true);
    crate::places::forget("title");
    ds.set_opened(ds.get_opened() + 1);

    let timer = slint::Timer::default();
    let w = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || { if let Some(ui) = w.upgrade() { update(&ui); } });
    PAGE.with(|p| *p.borrow_mut() = Some(Page { source, items, seasons, groups, dates, title: None, _timer: timer, looking: false }));
    show_season(ui, start_season);

    // Pictures: the cover (poster + backdrop) and each episode's picture.
    let scale = ui.window().scale_factor();
    let w = ui.as_weak();
    let e2 = engine.clone();
    let page = number();
    crate::rt().spawn(async move {
        let path = format!("/api/cover/s/{source}");
        let poster = if talk { images::load(&e2, &path, (132.0 * scale) as u32, (132.0 * scale) as u32, Slot::Square).await } else { images::load(&e2, &path, (120.0 * scale) as u32, (180.0 * scale) as u32, Slot::Shaped).await };
        let back = images::load(&e2, &path, (412.0 * scale).min(1440.0) as u32, (220.0 * scale).min(769.0) as u32, Slot::Square).await;
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade().filter(|_| number() == page) {
                let ds = ui.global::<DetailState>();
                if let Some(p) = poster { ds.set_cover(p.to_image()); ds.set_has_cover(true); crate::look::page(&ui, "title", Some(&p)); }
                if let Some(b) = back { ds.set_backdrop(b.to_image()); ds.set_has_backdrop(true); }
            }
        });
    });
}

/// More than fits a list you scroll through: by the year it came out, or a hundred at a time.
fn in_groups(items: &[Item], dates: &std::collections::HashMap<i64, i64>) -> Vec<(String, Vec<i64>)> {
    if items.len() <= 150 { return vec![]; }
    if dates.len() * 10 >= items.len() * 9 {
        let mut v: Vec<(String, Vec<i64>)> = vec![];
        for i in items {
            let y = dates.get(&i.id).map(|d| lumen::clock::day(*d).rsplit(' ').next().unwrap_or("").to_string()).unwrap_or_else(|| "Older".into());
            match v.iter_mut().find(|g| g.0 == y) { Some(g) => g.1.push(i.id), None => v.push((y, vec![i.id])) }
        }
        if v.len() > 1 && v.iter().all(|g| g.1.len() <= 400) { return v; }
    }
    items.chunks(100).enumerate().map(|(n, c)| (format!("{}–{}", n * 100 + 1, n * 100 + c.len()), c.iter().map(|i| i.id).collect())).collect()
}

/// Where a show goes on. (A channel or podcast has the newest first: there it's the first new one.)
fn resume_item(items: &[Item]) -> Option<&Item> {
    let shows = items.iter().any(|i| i.episode.is_some());
    let l: Vec<(bool, bool, i64)> = items.iter().map(|i| (i.watched, i.position > 10.0, if shows { i.last_played } else { 0 })).collect();
    let at = if shows { lumen::watching::go_on(&l) } else { items.iter().enumerate().filter(|(_, i)| !i.watched && i.position > 10.0).max_by_key(|(_, i)| i.last_played).map(|x| x.0).or_else(|| items.iter().position(|i| !i.watched)) };
    at.map(|n| &items[n]).or(items.first())
}

fn resume_label(items: &[Item]) -> String {
    let Some(r) = resume_item(items) else { return "Play".into() };
    let started = r.position > 10.0 || items.iter().any(|i| i.watched);
    let what = match (r.season, r.episode) { (Some(s), Some(e)) => format!(" S{s} E{e}"), (None, Some(e)) => format!(" E{e}"), _ => String::new() };
    if items.len() == 1 { return if r.position > 10.0 { "Continue".into() } else { "Play".into() }; }
    format!("{}{what}", if started { "Continue" } else { "Play" })
}

/// Shows the episodes of season number `i` (index into the season list).
fn show_season(ui: &AppWindow, i: usize) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    if PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.title.is_some())) { crate::discover::show_season(ui, i); return; }
    let Some(mut now) = crate::get::States::now() else { return };
    let dates = PAGE.with(|p| p.borrow().as_ref().map(|p| p.dates.clone()).unwrap_or_default());
    let (list, source) = PAGE.with(|p| {
        let p = p.borrow();
        let Some(p) = p.as_ref() else { return (vec![], 0) };
        // Looking for something: in all of it, not only in this year or season.
        let ds = ui.global::<DetailState>();
        let (text, new, here) = (ds.get_find_text().to_lowercase(), ds.get_only_new(), ds.get_only_here());
        let words: Vec<&str> = text.split_whitespace().collect();
        if ds.get_can_sift() && (new || here || !words.is_empty()) {
            let fits = |it: &&Item| (!new || !it.watched) && (!here || it.status == "done") && { let t = it.title.to_lowercase(); words.iter().all(|w| t.contains(w)) };
            return (p.items.iter().filter(fits).cloned().collect(), p.source);
        }
        if let Some(g) = p.groups.get(i) { let of: std::collections::HashSet<i64> = g.1.iter().copied().collect(); return (p.items.iter().filter(|it| of.contains(&it.id)).cloned().collect(), p.source); }
        let want = p.seasons.get(i).copied().flatten();
        let all = p.seasons.len() <= 1;
        (p.items.iter().filter(|it| all || it.season == want).cloned().collect::<Vec<_>>(), p.source)
    });
    let eps: Vec<Episode> = list.iter().map(|it| episode(it, &mut now, None, dates.get(&it.id))).collect();
    let model = Rc::new(VecModel::from(eps));
    ui.global::<DetailState>().set_episodes(ModelRc::from(model));
    // pictures
    let scale = ui.window().scale_factor();
    let w = ui.as_weak();
    let wide = if ui.global::<DetailState>().get_square() { 64.0 } else { 114.0 };
    let l: Vec<_> = list.iter().enumerate().take(500).map(|(n, i)| ((n, i.id), format!("/api/cover/i/{}?v={}", i.id, i.status), ((wide * scale) as u32, (64.0 * scale) as u32), Slot::Shaped)).collect();
    let turn = TURN.get() + 1;
    TURN.set(turn);
    crate::rt().spawn(async move {
        images::several(&engine, &w, l, move |ui, (n, id), img| {
            // (another season, another page: those pictures aren't needed any more)
            if TURN.get() != turn || PAGE.with(|p| p.borrow().as_ref().map(|p| p.source)) != Some(source) { return false; }
            let eps = ui.global::<DetailState>().get_episodes();
            if let Some(mut e) = eps.row_data(n).filter(|e| e.id as i64 == id) { e.image = img; e.has_image = true; eps.set_row_data(n, e); }
            true
        }).await;
    });
}

/// Every 2 s while open: download progress, watched marks, positions.
fn update(ui: &AppWindow) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let ds = ui.global::<DetailState>();
    if !ds.get_open() { return; }
    if PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.title.is_some())) { crate::discover::update(ui); return; }
    let Some(source) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.source)) else { return };
    let w = ui.as_weak();
    // (read away from the screen: a channel can have thousands of videos, and this happens while you scroll through them)
    crate::rt().spawn_blocking(move || {
        let fresh = engine.app.db.moving(source);
        let _ = w.upgrade_in_event_loop(move |ui| {
            if PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.source == source && p.title.is_none())) { moved(&ui, fresh); }
        });
    });
}
fn moved(ui: &AppWindow, mut fresh: std::collections::HashMap<i64, (String, f64, Option<f64>, bool, i64)>) {
    let ds = ui.global::<DetailState>();
    let Some(mut now) = crate::get::States::now() else { return };
    let eps = ds.get_episodes();
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        let mut at = std::collections::HashMap::with_capacity(eps.row_count());
        for n in 0..eps.row_count() { if let Some(e) = eps.row_data(n) { at.insert(e.id as i64, n); } }
        let mut changed = false;
        for it in p.items.iter_mut() {
            if let Some(f) = fresh.remove(&it.id) {
                if (&it.status, it.position, it.duration, it.watched, it.last_played) != (&f.0, f.1, f.2, f.3, f.4) { changed = true; (it.status, it.position, it.duration, it.watched, it.last_played) = f; }
            }
            let Some(n) = at.get(&it.id).copied() else { continue };
            let Some(old) = eps.row_data(n) else { continue };
            let new = episode(it, &mut now, Some(&old), p.dates.get(&it.id));
            if new.status != old.status || (new.pct - old.pct).abs() > 0.005 || new.watched != old.watched || (new.progress - old.progress).abs() > 0.01 { eps.set_row_data(n, new); }
        }
        if !changed { return; }
        ds.set_resume_label(resume_label(&p.items).into());
        if ds.get_can_mark() { ds.set_marked(!p.items.is_empty() && p.items.iter().all(|i| i.watched)); }
        ds.set_all_offline(!p.items.is_empty() && p.items.iter().all(|i| i.status == "done"));
        ds.set_any_offline(p.items.iter().any(|i| i.status == "done"));
    });
}

/// What's in the library of the title on screen (played, followed or downloaded): the sources that are only about it.
pub fn in_library() -> Vec<i64> {
    let Some(engine) = crate::ENGINE.get() else { return vec![] };
    let mut v: Vec<i64> = with_title(|t| engine.app.db.items_for_title(&t.id)).unwrap_or_default().iter().filter_map(|i| i.source_id).collect();
    v.sort();
    v.dedup();
    v.retain(|s| title_of(*s).is_some());
    v
}

fn is_title() -> bool { PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.title.is_some())) }

/// Opens the page for a Discover title (the page's look and actions are shared).
pub fn open_title(ui: &AppWindow, title: crate::discover::Title) {
    let timer = slint::Timer::default();
    let w = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || { if let Some(ui) = w.upgrade() { update(&ui); } });
    crate::story::load(ui, format!("/api/story/{}/{}", crate::discover::enc(&title.typ), crate::discover::enc(&title.id)));
    OPENING.set((OPENING.get().0 + 1, false));
    PAGE.with(|p| *p.borrow_mut() = Some(Page { source: 0, items: vec![], seasons: vec![], groups: vec![], dates: Default::default(), title: Some(title), _timer: timer, looking: false }));
    ui.global::<DetailState>().set_square(false);
    ui.global::<DetailState>().set_can_sift(false);
    ui.global::<DetailState>().set_can_remove(false);
    ui.global::<DetailState>().set_can_move(false);
    ui.global::<DetailState>().set_removing(false);
    ui.global::<DetailState>().set_open(true);
    crate::places::forget("title");
    ui.global::<DetailState>().set_opened(ui.global::<DetailState>().get_opened() + 1);
}

/// What the open page is about went to the other library.
pub fn left_library(ui: &AppWindow) {
    PAGE.with(|p| *p.borrow_mut() = None);
    ui.global::<DetailState>().set_open(false);
    ui.global::<crate::PageState>().set_open(false);
}

/// The page on screen was only opened to look at (a podcast from a search).
pub fn only_looking() { OPENING.set((OPENING.get().0, true)); PAGE.with(|p| if let Some(p) = p.borrow_mut().as_mut() { p.looking = true; }); }

/// Takes it out of the library again if nothing was followed, played or downloaded.
fn forget_if_unused(p: &Page) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    if !p.looking || engine.app.db.source(p.source).is_none_or(|s| s.follow) { return; }
    let jobs = engine.app.jobs.snapshot();
    let used = p.items.iter().any(|i| engine.app.db.item(i.id).is_some_and(|i| i.status != "remote" || i.last_played > 0 || i.watched)
        || jobs.iter().any(|j| j.item_id == Some(i.id)));
    if !used { let _ = engine.app.db.delete_source(p.source); }
}

/// Held an episode or video: watched or not, also everything before it, or from the start.
fn hold(ui: &AppWindow, id: i32) {
    let eps: Vec<Episode> = ui.global::<DetailState>().get_episodes().iter().collect();
    let Some(at) = eps.iter().position(|e| e.id == id) else { return };
    let e = eps[at].clone();
    // The channels show the newest first: "before" is what's above it in the list of a show, and below it in theirs.
    let show = !ui.global::<DetailState>().get_square() && (is_title() || PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.items.iter().any(|i| i.episode.is_some()))));
    let ids = |l: &[Episode]| l.iter().map(|e| e.id).collect::<Vec<_>>();
    let before: Vec<i32> = if show { earlier(id).unwrap_or_else(|| ids(&eps[..=at])) } else { vec![] };
    let all = ids(&eps);
    let ic = ui.global::<crate::Icons>();
    // (podcasts are heard)
    let talk = ui.global::<DetailState>().get_square();
    let seen = if talk { "heard" } else { "watched" };
    let mut l = vec![if e.watched { crate::menu::row("no", ic.get_visibility_off(), &format!("Mark as not {seen}")) } else { crate::menu::row("yes", ic.get_check_circle(), &format!("Mark as {seen}")) }];
    if before.len() > 1 { l.push(crate::menu::row2("before", ic.get_done_all(), "Watched up to here", &if before.len() == 2 { "This one and the one before it".to_string() } else { format!("This one and the {} before it", before.len() - 1) })); }
    if all.len() > 1 { if eps.iter().all(|e| e.watched) { l.push(crate::menu::row2("none", ic.get_undo(), if talk { "Hear it all again" } else { "Watch it all again" }, &format!("Marks all {} here as not {seen}", all.len()))); } else { l.push(crate::menu::row2("all", ic.get_done_all(), if talk { "Heard all of them" } else if show { "Watched the whole season" } else { "Watched all of them" }, &format!("All {} in this list", all.len()))); } }
    // What you can do with the file, first.
    let title = is_title();
    let mut own = vec![];
    match e.status.as_str() {
        "done" => { own.push(crate::menu::row("export", ic.get_folder_open(), "Save a copy in Downloads")); own.push(crate::menu::danger("gone", ic.get_delete(), "Delete the download", "")); }
        "queued" | "downloading" | "paused" => own.push(crate::menu::row("stop", ic.get_close(), "Stop the download")),
        "later" => {}
        _ => own.push(crate::menu::row("get", ic.get_download(), "Download")),
    }
    if talk && crate::music::something_on(id as i64) { own.insert(0, crate::menu::row("line", ic.get_playlist_play(), "Play next")); }
    if title { own.insert(0, crate::menu::row2("source", ic.get_tune(), "Choose a source", "Another quality, or when this one doesn't work")); }
    l.splice(0..0, own);
    if e.progress > 0.01 || e.watched { l.push(crate::menu::row("start", ic.get_replay(), "Play from the start")); }
    let sub = e.sub.to_string();
    let about = if talk { crate::ENGINE.get().map(|e| e.app.db.about(id as i64)).unwrap_or_default() } else { String::new() };
    crate::menu::read(ui, &e.title, &sub, &about, l, move |ui, k| match k {
        "yes" => mark(ui, vec![id], true, false), "no" => mark(ui, vec![id], false, false), "before" => mark(ui, before, true, false),
        "all" => mark(ui, all, true, false), "none" => mark(ui, all, false, false),
        "source" => crate::discover::episode_sources(ui, id as usize),
        "get" => ui.global::<DetailState>().invoke_download(id),
        "export" => ui.global::<DetailState>().invoke_export(id),
        "stop" | "gone" => let_go(ui, id, k == "gone"),
        "line" => crate::music::line_up(ui, id as i64),
        _ => mark(ui, vec![id], false, true),
    });
}
/// Deletes the download of one episode or video, or stops it.
fn let_go(ui: &AppWindow, id: i32, done: bool) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let ids: Vec<i64> = if is_title() { with_title(|t| t.videos.get(id as usize).and_then(|v| v["id"].as_str()).and_then(|v| t.have.get(v)).and_then(|h| h["id"].as_i64())).flatten().into_iter().collect() } else { vec![id as i64] };
    if ids.is_empty() { return; }
    if let Some(v) = with_title(|t| t.videos.get(id as usize).and_then(|v| v["id"].as_str()).map(String::from)).flatten() { crate::discover::not_asked(&[&v]); }
    let w = ui.as_weak();
    if done {
        crate::rt().spawn(async move { crate::undo::call(w, "POST", "/api/items/bulk", Some(serde_json::json!({ "ids": ids, "action": "remove-file" })), |_| "Deleted from this phone".into(), update).await; });
    } else {
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/items/bulk", Some(serde_json::json!({ "ids": ids, "action": "stop" }))).await { Ok(_) => crate::toast(w.clone(), "Stopped".into()), Err(e) => crate::toast(w.clone(), format!("Couldn't stop it: {e}")) }
            let _ = w.upgrade_in_event_loop(|ui| update(&ui));
        });
    }
}
/// This episode and all before it, also of earlier seasons.
fn earlier(id: i32) -> Option<Vec<i32>> {
    let key = |s: Option<i64>, e: Option<i64>| (s.unwrap_or(1), e.unwrap_or(0));
    if let Some(v) = with_title(|t| {
        let me = t.videos.get(id as usize)?;
        let k = |v: &serde_json::Value| key(v["season"].as_i64(), v["episode"].as_i64());
        let m = k(me);
        if m.0 == 0 { return None; }
        Some((0..t.videos.len()).filter(|n| { let x = k(&t.videos[*n]); x.0 > 0 && x <= m }).map(|n| n as i32).collect())
    }) { return v; }
    PAGE.with(|p| {
        let p = p.borrow();
        let items = &p.as_ref()?.items;
        let me = items.iter().find(|i| i.id == id as i64)?;
        let m = key(me.season, me.episode);
        if m.0 == 0 { return None; }
        Some(items.iter().filter(|i| { let x = key(i.season, i.episode); x.0 > 0 && x <= m }).map(|i| i.id as i32).collect())
    })
}
/// Marks them; `play`: and then plays the first one, from its start.
fn mark(ui: &AppWindow, ids: Vec<i32>, on: bool, play: bool) {
    let title = is_title();
    let (path, body) = if title {
        let vids: Vec<String> = with_title(|t| ids.iter().filter_map(|n| t.videos.get(*n as usize)?["id"].as_str().map(String::from)).collect()).unwrap_or_default();
        ("/api/discover/seen", serde_json::json!({ "ids": vids, "seen": on }))
    } else { ("/api/items/bulk", serde_json::json!({ "ids": ids, "action": if on { "watched" } else { "unwatched" } })) };
    let (w, n, first) = (ui.as_weak(), ids.len(), ids.first().copied().unwrap_or(0));
    let seen = if ui.global::<DetailState>().get_square() { "heard" } else { "watched" };
    let words = if play { String::new() } else { match (n, on) { (1, true) => format!("Marked as {seen}"), (1, false) => format!("Marked as not {seen}"), (n, true) => format!("{n} marked as {seen}"), (n, false) => format!("{n} marked as not {seen}") } };
    crate::rt().spawn(async move {
        crate::undo::call(w.clone(), "POST", path, Some(body), move |_| words, update).await;
        if play { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { if title { crate::discover::play(&ui, first as usize); } else { crate::open_item(&ui, first as i64); } } }); }
    });
}
/// A film: watched or not.
fn mark_film(ui: &AppWindow) {
    let on = !ui.global::<DetailState>().get_marked();
    ui.global::<DetailState>().set_marked(on);
    let (path, body) = match with_title(|t| t.id.clone()) {
        Some(id) => ("/api/discover/seen", serde_json::json!({ "ids": [id], "seen": on })),
        None => ("/api/items/bulk", serde_json::json!({ "ids": PAGE.with(|p| p.borrow().as_ref().map(|p| p.items.iter().map(|i| i.id).collect::<Vec<_>>())).unwrap_or_default(), "action": if on { "watched" } else { "unwatched" } })),
    };
    let w = ui.as_weak();
    crate::rt().spawn(async move { crate::undo::call(w, "POST", path, Some(body), move |_| if on { "Marked as watched".into() } else { "Marked as not watched".into() }, update).await; });
}

/// The open Discover title, if any (to read or change it).
pub fn with_title<R>(f: impl FnOnce(&mut crate::discover::Title) -> R) -> Option<R> {
    PAGE.with(|p| p.borrow_mut().as_mut().and_then(|p| p.title.as_mut()).map(f))
}

fn get_all(ui: &AppWindow, ids: Vec<i64>, unit: &'static str) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let (n, w) = (ids.len(), ui.as_weak());
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/items/bulk", Some(serde_json::json!({ "ids": ids, "action": "download" }))).await {
            Ok(_) => crate::toast(w, format!("Downloading {n} {unit}{}", if n == 1 { "" } else { "s" })),
            Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
        }
    });
}

fn current_ids(ui: &AppWindow) -> Vec<i64> {
    let eps = ui.global::<DetailState>().get_episodes();
    (0..eps.row_count()).filter_map(|n| eps.row_data(n)).map(|e| e.id as i64).collect()
}

pub fn close(ui: &AppWindow) {
    if ui.global::<DetailState>().get_removing() { ui.global::<DetailState>().set_removing(false); return; }
    if ui.global::<DetailState>().get_sheet() { crate::discover::close_sheet(ui); return; }
    if let Some(p) = PAGE.with(|p| p.borrow_mut().take()) { forget_if_unused(&p); }
    ui.global::<DetailState>().set_open(false);
    crate::watch::refresh(ui.as_weak());
}

pub fn wire(ui: &AppWindow) {
    let ds = ui.global::<DetailState>();
    let w = ui.as_weak();
    ds.on_back(move || { if let Some(ui) = w.upgrade() { close(&ui); } });
    let w = ui.as_weak();
    ds.on_play(move |id| {
        if is_title() { if let Some(ui) = w.upgrade() { crate::discover::play(&ui, id as usize); } return; }
        if let Some(ui) = w.upgrade() { crate::open_item(&ui, id as i64); }
    });
    let w = ui.as_weak();
    ds.on_hold(move |id| { if let Some(ui) = w.upgrade() { hold(&ui, id); } });
    let w = ui.as_weak();
    ds.on_mark(move || { if let Some(ui) = w.upgrade() { mark_film(&ui); } });
    let w = ui.as_weak();
    ds.on_play_resume(move || {
        if is_title() { if let Some(ui) = w.upgrade() { crate::discover::play_resume(&ui); } return; }
        let id = PAGE.with(|p| p.borrow().as_ref().and_then(|p| resume_item(&p.items).map(|i| i.id)));
        if let (Some(id), Some(ui)) = (id, w.upgrade()) { crate::open_item(&ui, id); }
    });
    let w = ui.as_weak();
    ds.on_play_source(move |i| { if let Some(ui) = w.upgrade() { crate::discover::play_source(&ui, i as usize); } });
    let w = ui.as_weak();
    ds.on_download_source(move |i| { if let Some(ui) = w.upgrade() { crate::discover::download_source(&ui, i as usize); } });
    let w = ui.as_weak();
    ds.on_more_sources(move || { if let Some(ui) = w.upgrade() { crate::discover::more_sources(&ui); } });
    let w = ui.as_weak();
    ds.on_pick_src_filter(move |i| { if let Some(ui) = w.upgrade() { crate::discover::pick_src_filter(&ui, i); } });
    let w = ui.as_weak();
    ds.on_add_torrentio(move || { if let Some(ui) = w.upgrade() { crate::discover::add_torrentio(&ui); } });
    let w = ui.as_weak();
    ds.on_episode_sources(move |n| { if let Some(ui) = w.upgrade() { crate::discover::episode_sources(&ui, n as usize); } });
    let w = ui.as_weak();
    ds.on_close_sheet(move || { if let Some(ui) = w.upgrade() { crate::discover::close_sheet(&ui); } });
    let w = ui.as_weak();
    ds.on_pick_season(move |i| { if let Some(ui) = w.upgrade() { ui.global::<DetailState>().set_season(i); show_season(&ui, i as usize); } });
    let w = ui.as_weak();
    ds.on_sift(move || { if let Some(ui) = w.upgrade() { show_season(&ui, ui.global::<DetailState>().get_season().max(0) as usize); } });
    let w = ui.as_weak();
    ds.on_turn(move || { if let Some(ui) = w.upgrade() { turn(&ui); } });
    let w = ui.as_weak();
    ds.on_download(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let status = { let eps = ui.global::<DetailState>().get_episodes(); (0..eps.row_count()).filter_map(|n| eps.row_data(n)).find(|e| e.id == id).map(|e| e.status).unwrap_or_default() };
        if !crate::get::go_ahead(&ui, &status) { return; }
        if is_title() { crate::discover::download(&ui, Some(id as usize)); return; }
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let w = w.clone();
        crate::rt().spawn(async move {
            let r = engine.call("POST", &format!("/api/items/{id}/download"), Some(serde_json::json!({}))).await;
            if let Err(e) = r { crate::toast(w, format!("Couldn't download: {e}")); }
        });
    });
    let w = ui.as_weak();
    ds.on_track(move || {
        let Some(ui) = w.upgrade() else { return };
        let source = if is_title() { in_library().first().copied() } else { PAGE.with(|p| p.borrow().as_ref().map(|p| p.source)) };
        if let Some(s) = source { let t = ui.global::<DetailState>().get_title(); crate::tracking::open(&ui, s, &t); }
    });
    let w = ui.as_weak();
    ds.on_remove(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let sources = if is_title() { in_library() } else { PAGE.with(|p| p.borrow().as_ref().map(|p| vec![p.source]).unwrap_or_default()) };
        if sources.is_empty() { return; }
        let all: Vec<Item> = sources.iter().flat_map(|s| engine.app.db.items(&ItemQuery { source: Some(*s), section: Some("*".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default()).collect();
        let items: Vec<i64> = all.iter().map(|i| i.id).collect();
        // Downloads that are still going stop first, so nothing is left behind.
        for j in engine.app.jobs.snapshot() {
            if j.finished == 0 && j.item_id.is_some_and(|i| items.contains(&i)) { engine.app.jobs.cancel(j.id); }
        }
        crate::music::stop_if(&ui, &items);
        let name = ui.global::<DetailState>().get_title();
        PAGE.with(|p| *p.borrow_mut() = None);
        ui.global::<DetailState>().set_open(false);
        let w = ui.as_weak();
        // (A torrent can't be put back: those were asked about, and that's it.)
        let torrent = sources.iter().any(|s| engine.app.db.torrent_for_source(*s).is_some()) || all.iter().any(|i| i.url.starts_with("torrent:"));
        crate::rt().spawn(async move {
            // (one can be put back; of several, all go)
            for source in &sources[1..] { if let Err(e) = engine.call("DELETE", &format!("/api/sources/{source}?files=true"), None).await { eprintln!("remove: {e:#}"); } }
            let source = sources[0];
            if !torrent { crate::undo::call(w, "DELETE", &format!("/api/sources/{source}?files=true"), None, move |_| format!("Removed “{name}”"), |ui| crate::watch::refresh(ui.as_weak())).await; return; }
            match engine.call("DELETE", &format!("/api/sources/{source}?files=true"), None).await {
                Ok(_) => crate::toast(w.clone(), format!("Removed “{name}”")),
                Err(e) => crate::toast(w.clone(), format!("Couldn't remove it: {e}")),
            }
            crate::watch::refresh(w);
        });
    });
    let w = ui.as_weak();
    ds.on_to_private(move || {
        let Some(ui) = w.upgrade() else { return };
        let name = ui.global::<DetailState>().get_title();
        // A title from an add-on: what's in the library of it (played, followed or downloaded).
        let sources = if is_title() { in_library() }
            else { PAGE.with(|p| p.borrow().as_ref().map(|p| vec![p.source]).unwrap_or_default()) };
        crate::space::move_ask(&ui, sources, &name);
    });
    let w = ui.as_weak();
    ds.on_export(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let ds = ui.global::<DetailState>();
        let ids = if is_title() { crate::discover::downloaded(if id < 0 { None } else { Some(id as usize) }) }
            else if id < 0 { PAGE.with(|p| p.borrow().as_ref().map(|p| p.items.iter().map(|i| i.id).collect()).unwrap_or_default()) }
            else { vec![id as i64] };
        let name = if id < 0 { ds.get_title() } else {
            let eps = ds.get_episodes();
            (0..eps.row_count()).filter_map(|n| eps.row_data(n)).find(|e| e.id == id).map(|e| e.title).unwrap_or(ds.get_title())
        };
        crate::export::open_ids(&ui, &ids, &format!("Export “{name}”"));
    });
    let w = ui.as_weak();
    ds.on_download_all(move || {
        let Some(ui) = w.upgrade() else { return };
        if is_title() {
            let ds = ui.global::<DetailState>();
            let one = ds.get_episodes().row_count() == 0; // (a season can have more to get)
            if crate::get::go_ahead(&ui, if ds.get_all_offline() { "done" } else if one && ds.get_getting() != "" { "downloading" } else { "" }) { crate::discover::download(&ui, None); }
            return;
        }
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        // The season on screen (or the whole thing when there are no seasons).
        let ids: Vec<i64> = current_ids(&ui).into_iter()
            .filter(|id| engine.app.db.item(*id).is_some_and(|i| i.status != "done")).collect();
        if ids.is_empty() { crate::toast(w.clone(), "Everything here is already offline.".into()); return; }
        // Thirty episodes of an hour, by one tap: asked first.
        let ds = ui.global::<DetailState>();
        let unit = if ds.get_square() || PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.items.iter().any(|i| i.episode.is_some()))) { "episode" } else { "video" };
        if ids.len() <= 8 { return get_all(&ui, ids, unit); }
        let new: Vec<i64> = ds.get_episodes().iter().filter(|e| !e.watched && ids.contains(&(e.id as i64))).map(|e| e.id as i64).collect();
        let five: Vec<i64> = if new.len() >= 5 { &new } else { &ids }.iter().take(5).copied().collect();
        let ic = ui.global::<crate::Icons>();
        let newest = ds.get_can_turn() && !ds.get_turned();
        let rows = vec![crate::menu::row2("five", ic.get_download(), if newest { "The 5 newest" } else { "The next 5" }, if new.len() >= 5 { if ds.get_square() { "That you haven't heard" } else { "That you haven't watched" } } else { "" }),
            crate::menu::row("all", ic.get_done_all(), &format!("All {} {unit}s", ids.len()))];
        crate::menu::open(&ui, "Download", &ds.get_title(), rows, move |ui, k| get_all(ui, if k == "five" { five } else { ids }, unit));
    });
    let w = ui.as_weak();
    ds.on_toggle_follow(move || {
        let Some(ui) = w.upgrade() else { return };
        if is_title() { crate::discover::toggle_follow(&ui); return; }
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let ds = ui.global::<DetailState>();
        let follow = !ds.get_follow();
        ds.set_follow(follow);
        let Some(source) = PAGE.with(|p| p.borrow().as_ref().map(|p| p.source)) else { return };
        let w2 = w.clone();
        crate::rt().spawn(async move {
            let _ = engine.call("POST", &format!("/api/sources/{source}"), Some(serde_json::json!({ "follow": follow }))).await;
            crate::toast(w2, if follow { crate::discover::following().into() } else { "Not following any more".into() });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{how_long, in_groups, one_title};
    use lumen::db::Item;
    #[test]
    fn lengths() {
        for (d, t) in [(48.0, "0:48"), (2472.0, "41 min"), (3600.0, "1 h"), (3900.0, "1 h 5 min"), (3590.0, "1 h")] { assert_eq!(how_long(d), t); }
    }
    #[test]
    fn long_podcasts_go_by_year() {
        let items: Vec<Item> = (0..260).map(|n| Item { id: n, ..Default::default() }).collect();
        assert!(in_groups(&items[..150], &Default::default()).is_empty());
        let g: Vec<(String, usize)> = in_groups(&items, &Default::default()).iter().map(|g| (g.0.clone(), g.1.len())).collect();
        assert_eq!(g, [("1–100".to_string(), 100), ("101–200".into(), 100), ("201–260".into(), 60)]);
        let dates = items.iter().map(|i| (i.id, 1_798_000_000 - i.id * 86_400 * 3)).collect();
        let g: Vec<String> = in_groups(&items, &dates).into_iter().map(|g| g.0).collect();
        assert_eq!(g, ["2026", "2025", "2024"]);
    }
    /// The page of a movie from the library has to be the one with the sources: that's decided here.
    #[test]
    fn what_the_library_has_leads_to_its_title() {
        let t = |v: &[(Option<&str>, Option<&str>)]| one_title(v.iter().copied());
        let movie = |s: &str| Some(("movie".to_string(), s.to_string()));
        assert_eq!(t(&[(Some("movie"), Some("tt1"))]), movie("tt1"));
        assert_eq!(t(&[(Some("movie"), Some("tt1")), (None, None), (Some(""), Some(""))]), movie("tt1"));
        assert_eq!(t(&[(Some("series"), Some("tt9:1:2")), (Some("series"), Some("tt9:2:5"))]), Some(("series".into(), "tt9".into())));
        assert_eq!(t(&[(Some("series"), Some("kitsu:5:1")), (Some("series"), Some("kitsu:5:2"))]), Some(("series".into(), "kitsu:5".into())));
        // your own files, and a list of several movies
        assert_eq!(t(&[(None, None)]), None);
        assert_eq!(t(&[]), None);
        assert_eq!(t(&[(Some("movie"), Some("tt1")), (Some("movie"), Some("tt2"))]), None);
    }
}
