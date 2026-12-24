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
}

struct Page {
    /// Library source id (0 for a Discover title).
    source: i64,
    items: Vec<Item>,
    seasons: Vec<Option<i64>>,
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

fn ep_sub(it: &Item) -> String {
    let mut parts = Vec::new();
    if let Some(e) = it.episode { parts.push(format!("E{e}")); }
    if let Some(d) = it.duration.filter(|d| *d > 0.0) { parts.push(if d >= 3600.0 || d < 60.0 { crate::fmt_duration(d) } else { format!("{} min", (d / 60.0).round()) }); }
    if !it.uploader.is_empty() && it.episode.is_none() { parts.push(it.uploader.clone()); }
    parts.join(" · ")
}

fn episode(it: &Item, now: &mut crate::get::States, old: Option<&Episode>) -> Episode {
    let (status, pct) = now.of_item(it);
    let dur = it.duration.unwrap_or(0.0);
    Episode {
        id: it.id as i32,
        title: it.title.as_str().into(),
        sub: ep_sub(it).into(),
        progress: if dur > 0.0 { (it.position / dur) as f32 } else { 0.0 },
        watched: it.watched,
        status: status.into(),
        pct: pct.clamp(0.0, 1.0),
        image: old.map(|o| o.image.clone()).unwrap_or_default(),
        has_image: old.is_some_and(|o| o.has_image),
    }
}

/// Opens the page for a source (a show, a channel…).
pub fn open(ui: &AppWindow, source: i64) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let ds = ui.global::<DetailState>();
    let Some(src) = engine.app.db.source(source) else { return };
    let items = engine.app.db.items(&ItemQuery { section: None, q: None, source: Some(source), status: None, sort: Some("idx".into()), limit: Some(2000) }).unwrap_or_default();
    let mut items = items;
    items.sort_by_key(|i| (i.season.unwrap_or(0), i.episode.unwrap_or(i.idx), i.id));
    let mut seasons: Vec<Option<i64>> = items.iter().map(|i| i.season).collect();
    seasons.dedup();
    seasons.sort_by_key(|s| match s { Some(0) => i64::MAX, Some(n) => *n, None => -1 }); // specials last
    seasons.dedup();
    let offline = items.iter().filter(|i| i.status == "done").count();
    let kind = match src.kind.as_str() { "show" => "Show", "movie" => "Movie", "podcast" | "feed" => "Podcast", "playlist" => "Playlist", "channel" => "Channel", _ => "" };
    let mut sub = vec![kind.to_string()];
    if seasons.len() > 1 { sub.push(format!("{} seasons", seasons.iter().filter(|s| s.is_some_and(|n| n > 0)).count())); }
    if src.kind != "movie" {
        let unit = if matches!(src.kind.as_str(), "show" | "podcast" | "feed") { "episode" } else { "video" };
        sub.push(format!("{} {unit}{}", items.len(), if items.len() == 1 { "" } else { "s" }));
    }
    if offline > 0 { sub.push(format!("{offline} offline")); }
    sub.retain(|s| !s.is_empty());

    ds.set_title(src.title.as_str().into());
    ds.set_sub(sub.join(" · ").into());
    ds.set_summary("".into());
    ds.set_has_cover(false);
    ds.set_has_backdrop(false);
    ds.set_seasons(ModelRc::from(Rc::new(VecModel::from(seasons.iter().map(|s| SharedString::from(season_name(*s))).collect::<Vec<_>>()))));
    ds.set_removing(false);
    ds.set_can_remove(!src.url.starts_with("local:")); // your own folders: Settings → My files
    ds.set_can_follow(src.kind != "movie");
    ds.set_follow(src.follow);
    ds.set_all_offline(!items.is_empty() && offline == items.len());
    ds.set_getting("".into());
    ds.set_any_offline(offline > 0);
    ds.set_loading(false);
    ds.set_titles(false);
    ds.set_sheet(false);
    ds.set_src_state("".into());

    // Start at the season of the episode you'd continue with.
    let resume = resume_item(&items);
    let start_season = resume.and_then(|r| seasons.iter().position(|s| *s == r.season)).unwrap_or(0);
    ds.set_season(start_season as i32);
    ds.set_resume_label(resume_label(&items).into());
    crate::look::page(ui, "title", None);
    ds.set_open(true);

    let timer = slint::Timer::default();
    let w = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || { if let Some(ui) = w.upgrade() { update(&ui); } });
    PAGE.with(|p| *p.borrow_mut() = Some(Page { source, items, seasons, title: None, _timer: timer, looking: false }));
    show_season(ui, start_season);

    // Pictures: the cover (poster + backdrop) and each episode's picture.
    let scale = ui.window().scale_factor();
    let w = ui.as_weak();
    let e2 = engine.clone();
    crate::rt().spawn(async move {
        let path = format!("/api/cover/s/{source}");
        let poster = images::load(&e2, &path, (120.0 * scale) as u32, (180.0 * scale) as u32, Slot::Shaped).await;
        let back = images::load(&e2, &path, (412.0 * scale).min(1440.0) as u32, (220.0 * scale).min(769.0) as u32, Slot::Square).await;
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() {
                let ds = ui.global::<DetailState>();
                if let Some(p) = poster { ds.set_cover(p.to_image()); ds.set_has_cover(true); crate::look::page(&ui, "title", Some(&p)); }
                if let Some(b) = back { ds.set_backdrop(b.to_image()); ds.set_has_backdrop(true); }
            }
        });
    });
}

fn resume_item(items: &[Item]) -> Option<&Item> {
    items.iter().filter(|i| !i.watched && i.position > 10.0).max_by_key(|i| i.last_played)
        .or_else(|| items.iter().find(|i| !i.watched))
        .or_else(|| items.first())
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
    let (list, source) = PAGE.with(|p| {
        let p = p.borrow();
        let Some(p) = p.as_ref() else { return (vec![], 0) };
        let want = p.seasons.get(i).copied().flatten();
        let all = p.seasons.len() <= 1;
        (p.items.iter().filter(|it| all || it.season == want).take(400).cloned().collect::<Vec<_>>(), p.source)
    });
    let eps: Vec<Episode> = list.iter().map(|it| episode(it, &mut now, None)).collect();
    let model = Rc::new(VecModel::from(eps));
    ui.global::<DetailState>().set_episodes(ModelRc::from(model));
    // pictures
    let scale = ui.window().scale_factor();
    let w = ui.as_weak();
    let ids: Vec<i64> = list.iter().map(|i| i.id).collect();
    let statuses: Vec<String> = list.iter().map(|i| i.status.clone()).collect();
    crate::rt().spawn(async move {
        for (n, (id, st)) in ids.into_iter().zip(statuses).enumerate() {
            let path = format!("/api/cover/i/{id}?v={st}");
            if let Some(px) = images::load(&engine, &path, (114.0 * scale) as u32, (64.0 * scale) as u32, Slot::Shaped).await {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let ds = ui.global::<DetailState>();
                    if PAGE.with(|p| p.borrow().as_ref().map(|p| p.source)) != Some(source) { return; }
                    let eps = ds.get_episodes();
                    if let Some(mut e) = eps.row_data(n) { if e.id as i64 == id { e.image = px.to_image(); e.has_image = true; eps.set_row_data(n, e); } }
                });
            }
        }
    });
}

/// Every 2 s while open: download progress, watched marks, positions.
fn update(ui: &AppWindow) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let ds = ui.global::<DetailState>();
    if !ds.get_open() { return; }
    if PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.title.is_some())) { crate::discover::update(ui); return; }
    let Some(mut now) = crate::get::States::now() else { return };
    let eps = ds.get_episodes();
    let mut all_done = true;
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        // (one question to the library, not one for each of up to 2000 videos)
        let mut fresh: std::collections::HashMap<i64, Item> = engine.app.db.items(&ItemQuery { source: Some(p.source), limit: Some(2000), ..Default::default() }).unwrap_or_default().into_iter().map(|i| (i.id, i)).collect();
        for it in p.items.iter_mut() {
            if let Some(f) = fresh.remove(&it.id) { *it = f; }
            all_done &= it.status == "done";
        }
        for n in 0..eps.row_count() {
            let Some(old) = eps.row_data(n) else { continue };
            if let Some(it) = p.items.iter().find(|i| i.id == old.id as i64) {
                let new = episode(it, &mut now, Some(&old));
                if new.status != old.status || (new.pct - old.pct).abs() > 0.005 || new.watched != old.watched || (new.progress - old.progress).abs() > 0.01 {
                    eps.set_row_data(n, new);
                }
            }
        }
        ds.set_resume_label(resume_label(&p.items).into());
    });
    ds.set_all_offline(all_done);
    ds.set_any_offline(PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.items.iter().any(|i| i.status == "done"))));
}

fn is_title() -> bool { PAGE.with(|p| p.borrow().as_ref().is_some_and(|p| p.title.is_some())) }

/// Opens the page for a Discover title (the page's look and actions are shared).
pub fn open_title(ui: &AppWindow, title: crate::discover::Title) {
    let timer = slint::Timer::default();
    let w = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || { if let Some(ui) = w.upgrade() { update(&ui); } });
    PAGE.with(|p| *p.borrow_mut() = Some(Page { source: 0, items: vec![], seasons: vec![], title: Some(title), _timer: timer, looking: false }));
    ui.global::<DetailState>().set_can_remove(false);
    ui.global::<DetailState>().set_removing(false);
    ui.global::<DetailState>().set_open(true);
}

/// The page on screen was only opened to look at (a podcast from a search).
pub fn only_looking() { PAGE.with(|p| if let Some(p) = p.borrow_mut().as_mut() { p.looking = true; }); }

/// Takes it out of the library again if nothing was followed, played or downloaded.
fn forget_if_unused(p: &Page) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    if !p.looking || engine.app.db.source(p.source).is_none_or(|s| s.follow) { return; }
    let jobs = engine.app.jobs.snapshot();
    let used = p.items.iter().any(|i| engine.app.db.item(i.id).is_some_and(|i| i.status != "remote" || i.last_played > 0 || i.watched)
        || jobs.iter().any(|j| j.item_id == Some(i.id)));
    if !used { let _ = engine.app.db.delete_source(p.source); }
}

/// The open Discover title, if any (to read or change it).
pub fn with_title<R>(f: impl FnOnce(&mut crate::discover::Title) -> R) -> Option<R> {
    PAGE.with(|p| p.borrow_mut().as_mut().and_then(|p| p.title.as_mut()).map(f))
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
    ds.on_remove(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let Some((source, items)) = PAGE.with(|p| p.borrow().as_ref().map(|p| (p.source, p.items.iter().map(|i| i.id).collect::<Vec<_>>()))) else { return };
        // Downloads that are still going stop first, so nothing is left behind.
        for j in engine.app.jobs.snapshot() {
            if j.finished == 0 && j.item_id.is_some_and(|i| items.contains(&i)) { engine.app.jobs.cancel(j.id); }
        }
        crate::music::stop_if(&ui, &items);
        let name = ui.global::<DetailState>().get_title();
        PAGE.with(|p| *p.borrow_mut() = None);
        ui.global::<DetailState>().set_open(false);
        let w = ui.as_weak();
        crate::rt().spawn(async move {
            match engine.call("DELETE", &format!("/api/sources/{source}?files=true"), None).await {
                Ok(_) => crate::toast(w.clone(), format!("Removed “{name}”")),
                Err(e) => crate::toast(w.clone(), format!("Couldn't remove it: {e}")),
            }
            crate::watch::refresh(w);
        });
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
        let n = ids.len();
        let w2 = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/items/bulk", Some(serde_json::json!({ "ids": ids, "action": "download" }))).await {
                Ok(_) => crate::toast(w2, format!("Downloading {n} {}", if n == 1 { "video" } else { "videos" })),
                Err(e) => crate::toast(w2, format!("Couldn't download: {e}")),
            }
        });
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
