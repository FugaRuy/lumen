//! The YouTube tab: home, subscriptions, history, search, channels, playlists and the watch page.
//! Everything comes straight from YouTube through the engine (no yt-dlp). Pictures load just
//! around where you are and are dropped far behind, so long feeds stay light.

use crate::model;
use crate::{AppWindow, Comment, Icons, PlayerState, Vid, YtPage, YtState, YtWatch};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
struct List {
    items: Vec<Value>,
    next: Option<String>,
    loaded: Vec<bool>,
    busy: bool,
    gen: u64,
    /// The first row on the screen.
    first: usize,
}

/// A page you went on from: Back shows it again as it was.
struct Kept { kind: SharedString, id: String, title: SharedString, subtitle: SharedString, query: SharedString, subscribed: bool, avatar: Option<slint::Image>, tab: i32, how: (i32, i32, i32), items: Vec<Value>, next: Option<String>, down: f32 }

#[derive(Default)]
struct St {
    trail: Vec<Kept>,
    channels: Vec<Value>,
    feed: List,
    page: List,
    related: List,
    page_id: String,
    /// The video on the watch page and its details.
    current: Value,
    /// Playing a playlist: what comes next.
    queue: Vec<Value>,
    /// The playlist it's from, and how to get its next hundred.
    rest: Option<(String, String)>,
    /// What was played, newest last: autoplay doesn't go back to it.
    played: Vec<String>,
    /// The comments on screen, how to get more, and in which order.
    comments: Vec<Value>,
    com_next: Option<String>,
    com_sort: [Option<String>; 2],
    com_gen: u64,
    com_busy: bool,
    suggest_timer: Option<slint::Timer>,
    suggest_gen: u64,
}

thread_local! { static S: RefCell<St> = RefCell::new(St::default()); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

#[derive(Clone, Copy, PartialEq)]
enum Which { Feed, Page, Related }

fn list<R>(w: Which, f: impl FnOnce(&mut List) -> R) -> R {
    with(|s| f(match w { Which::Feed => &mut s.feed, Which::Page => &mut s.page, Which::Related => &mut s.related }))
}
fn listed(ui: &AppWindow, w: Which) -> ModelRc<Vid> {
    match w { Which::Feed => ui.global::<YtState>().get_feed(), Which::Page => ui.global::<YtPage>().get_items(), Which::Related => ui.global::<YtWatch>().get_related() }
}
fn set_model(ui: &AppWindow, w: Which, m: ModelRc<Vid>) {
    match w { Which::Feed => ui.global::<YtState>().set_feed(m), Which::Page => ui.global::<YtPage>().set_items(m), Which::Related => ui.global::<YtWatch>().set_related(m) }
}

fn vid(v: &Value) -> Vid {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let kind = s("kind");
    let meta = match kind.as_str() {
        "channel" => s("subs"),
        "playlist" => s("count"),
        _ => [s("views"), s("published")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
    };
    // Only what can be downloaded gets the button.
    let (status, pct) = if matches!(kind.as_str(), "video" | "short") { crate::get::of_video(&s("id")) } else { ("", 0.0) };
    Vid {
        status: status.into(), pct,
        id: s("id").into(), kind: kind.into(), title: s("title").into(), channel: s("channel").into(), meta: meta.into(),
        duration: s("duration").into(), progress: v["progress"].as_f64().unwrap_or(0.0) as f32, image: Default::default(), has_image: false,
    }
}

/// Puts results into a list (replacing or adding a page).
fn fill(ui: &AppWindow, w: Which, items: Vec<Value>, next: Option<String>, append: bool) {
    let m = listed(ui, w);
    if w == Which::Feed && !append { crate::places::forget(&format!("yt{}", ui.global::<YtState>().get_view())); }
    // no repeats across pages
    let known: std::collections::HashSet<String> = if append { list(w, |l| l.items.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect()) } else { Default::default() };
    let fresh: Vec<Value> = items.into_iter().filter(|x| x["id"].as_str().is_some_and(|id| !known.contains(id))).collect();
    let rows: Vec<Vid> = fresh.iter().map(vid).collect();
    list(w, |l| {
        if !append { l.items.clear(); l.loaded.clear(); l.gen += 1; }
        l.loaded.extend(std::iter::repeat_n(false, fresh.len()));
        l.items.extend(fresh);
        l.next = next;
        l.busy = false;
    });
    // More of it goes under what's there. (A whole new list makes everything on the screen again, in the middle of scrolling.)
    match m.as_any().downcast_ref::<VecModel<Vid>>() {
        Some(old) if append => old.extend(rows),
        _ => set_model(ui, w, model(rows)),
    }
    // (where you are, not where the new ones begin: that took away the pictures you were looking at)
    pictures(ui, w, list(w, |l| if append { l.first } else { 0 }));
}

/// Loads pictures for rows near `first` and drops pictures far away.
fn pictures(ui: &AppWindow, w: Which, first: usize) {
    let Some(engine) = engine() else { return };
    let (items, gen, todo, drop): (Vec<Value>, u64, Vec<usize>, Vec<usize>) = list(w, |l| {
        l.first = first;
        let n = l.items.len();
        let want: Vec<usize> = (first.saturating_sub(3)..(first + 10).min(n)).filter(|i| !l.loaded[*i]).collect();
        for i in &want { l.loaded[*i] = true; }
        // The big pictures take 2 to 4 MB each.
        let (before, after) = if w == Which::Feed { (8, 14) } else { (30, 40) };
        let drop: Vec<usize> = (0..n).filter(|i| l.loaded[*i] && (*i + before < first || *i > first + after)).collect();
        for i in &drop { l.loaded[*i] = false; }
        (want.iter().map(|i| l.items[*i].clone()).collect(), l.gen, want, drop)
    });
    let m = listed(ui, w);
    for i in drop { if let Some(mut v) = m.row_data(i) { v.image = Default::default(); v.has_image = false; m.set_row_data(i, v); } }
    if todo.is_empty() { return; }
    let scale = ui.window().scale_factor();
    let full_w = (ui.window().size().width).clamp(320, 1344);
    let (tw, th) = if w == Which::Feed { (full_w, full_w * 9 / 16) } else { ((160.0 * scale) as u32, (90.0 * scale) as u32) };
    let weak = ui.as_weak();
    crate::rt().spawn(async move {
        let mut set = tokio::task::JoinSet::new();
        // Six pictures at a time. (Waiting for someone's calmer title doesn't count: a slow answer held up the pictures below it.)
        let six = Arc::new(tokio::sync::Semaphore::new(6));
        for (k, i) in todo.into_iter().enumerate() {
            let v = &items[k];
            let channel = v["kind"] == "channel";
            let url = v["thumb"].as_str().unwrap_or("").to_string();
            if url.is_empty() { continue; }
            let (engine, weak) = (engine.clone(), weak.clone());
            let (pw, ph) = if channel { (th.min(320), th.min(320)) } else { (tw, th) };
            let six = six.clone();
            let (vid, title) = (v["id"].as_str().unwrap_or("").to_string(), v["was"].as_str().or(v["title"].as_str()).unwrap_or("").to_string());
            let plain = !matches!(v["kind"].as_str(), Some("video" | "short" | "live"));
            set.spawn(async move {
                // Its calmer title and picture, if viewers wrote one. Its own picture waits a moment for that, not longer.
                let mut own = tokio::spawn({ let (engine, url, six) = (engine.clone(), url, six.clone()); async move { let _one = six.acquire().await; crate::images::bytes(&engine, &url, pw).await.ok() } });
                let (p, asks) = (format!("/api/yt/calm/{vid}?title={}", enc(&title)), engine.clone());
                let ask = async move { if plain { return Value::Null; } tokio::time::timeout(Duration::from_secs(5), asks.call("GET", &p, None)).await.ok().and_then(|r| r.ok()).unwrap_or(Value::Null) };
                tokio::pin!(ask);
                let show = |b: Vec<u8>| { let (weak, six) = (weak.clone(), six.clone()); async move {
                    let _one = six.acquire().await;
                    let Some(px) = tokio::task::spawn_blocking(move || crate::images::prepare(&b, pw, ph, crate::images::Slot::Square)).await.ok().flatten() else { return };
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        if list(w, |l| l.gen) != gen || !list(w, |l| l.loaded.get(i).copied().unwrap_or(false)) { return; }
                        let m = listed(&ui, w);
                        if let Some(mut x) = m.row_data(i) { x.image = px.to_image(); x.has_image = true; m.set_row_data(i, x); }
                    });
                } };
                // `mine`: its own picture, still to be shown.
                let (calm, mine) = tokio::select! {
                    c = &mut ask => (c, own.await.ok().flatten()),
                    b = &mut own => { let b = b.ok().flatten(); match tokio::time::timeout(Duration::from_millis(250), &mut ask).await { Ok(c) => (c, b), Err(_) => { if let Some(b) = b { show(b).await; } (ask.await, None) } } }
                };
                if let Some(t) = calm["title"].as_str().map(String::from) {
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        if list(w, |l| { let ok = l.gen == gen && l.items.get(i).is_some_and(|x| x["id"] == vid.as_str()); if ok { l.items[i]["was"] = json!(title); l.items[i]["title"] = json!(t); } ok }) {
                            let m = listed(&ui, w);
                            if let Some(mut x) = m.row_data(i) { x.title = t.as_str().into(); m.set_row_data(i, x); }
                        }
                    });
                }
                let better = match calm["thumb"].as_str() { Some(u) => tokio::time::timeout(Duration::from_secs(4), engine.bytes(u)).await.ok().and_then(|r| r.ok()).filter(|b| b.len() > 500), None => None };
                if let Some(b) = better.or(mine) { show(b).await; }
            });
        }
        while set.join_next().await.is_some() {}
    });
}

// ---------------------------------------------------------------- feeds

pub fn show(ui: &AppWindow) {
    // (an hour old: other videos, unless you're halfway down the list; from this morning: always)
    let age = FEED_AT.lock().map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let old = age > 3 * 3600 || age > 3600 && ui.global::<crate::Tops>().get_at();
    if old || ui.global::<YtState>().get_feed().row_count() == 0 { load_feed(ui, false); }
}

pub fn page_again(ui: &AppWindow) { load_page(ui, false); }
pub fn reselect(ui: &AppWindow) { load_feed(ui, false); }
/// The internet went or came back: another list.
pub fn forget_feed(ui: &AppWindow) { fill(ui, Which::Feed, vec![], None, false); }

/// The channels you're subscribed to, in a row above their videos.
fn load_channels(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let (w, px) = (ui.as_weak(), (56.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn(async move {
        let l: Vec<Value> = engine.call("GET", "/api/yt/subs/list", None).await.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let same = l.clone();
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with(|s| s.channels == same) && !same.is_empty() && ui.global::<YtState>().get_channels().row_count() > 0 { return; }
            ui.global::<YtState>().set_channels(model(same.iter().map(vid).collect::<Vec<_>>()));
            with(|s| s.channels = same);
        });
        let l = l.iter().enumerate().map(|(i, c)| ((i, c["id"].clone()), c["thumb"].as_str().unwrap_or("").to_string(), (px, px), crate::images::Slot::Square)).collect();
        crate::images::several(&engine, &w, l, move |ui, (i, id), img| {
            if with(|s| s.channels.get(i).is_none_or(|c| c["id"] != id)) { return false; }
            let m = ui.global::<YtState>().get_channels();
            if let Some(mut x) = m.row_data(i) { x.image = img; x.has_image = true; m.set_row_data(i, x); }
            true
        }).await;
    });
}

/// When the list on the YouTube tab was asked for.
static FEED_AT: parking_lot::Mutex<Option<lumen::clock::Since>> = parking_lot::Mutex::new(None);
fn load_feed(ui: &AppWindow, more: bool) {
    if !more { *FEED_AT.lock() = Some(lumen::clock::Since::now()); }
    let Some(engine) = engine() else { return };
    let ys = ui.global::<YtState>();
    let view = ys.get_view();
    if view == 1 && !more && !crate::net::off() { load_channels(ui); }
    let next = list(Which::Feed, |l| { if more && (l.busy || l.next.is_none()) { return None; } l.busy = true; Some(l.next.clone()) });
    let Some(next) = next else { return };
    if more && next.is_none() { return; }
    if !more { ys.set_loading(true); ys.set_note("".into()); }
    // The last home page is there at once, the new one takes its place.
    let mut kept = false;
    if view == 0 && !more && ys.get_feed().row_count() == 0 && !crate::net::off() {
        let l = lumen::yt::kept_home(&engine.app);
        kept = !l.is_empty();
        if kept { fill(ui, Which::Feed, l, None, false); list(Which::Feed, |l| l.busy = true); }
    }
    let gen = list(Which::Feed, |l| l.gen);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let path = match view {
            0 | 1 if crate::net::off() => "/api/yt/phone".to_string(),
            1 => "/api/yt/subs".to_string(),
            2 => "/api/yt/history".to_string(),
            3 => "/api/yt/later".to_string(),
            _ => match (&next, more) { (Some(t), true) => format!("/api/yt/home?next={}", enc(t)), _ => "/api/yt/home".to_string() },
        };
        let r = engine.call("GET", &path, None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ys = ui.global::<YtState>();
            if ys.get_view() != view || list(Which::Feed, |l| l.gen) != gen { list(Which::Feed, |l| l.busy = false); return; }
            ys.set_loading(false);
            match r {
                Ok(v) => {
                    let items = v["items"].as_array().cloned().unwrap_or_default();
                    let next = if view == 0 { v["next"].as_str().map(String::from) } else { None };
                    // (you're looking through the kept ones already: the new ones come after them)
                    let looking = kept && ui.get_tab() == crate::TAB_YOUTUBE && (!ui.global::<crate::Tops>().get_at() || crate::smooth::touched(700));
                    fill(&ui, Which::Feed, items, next, more || looking);
                }
                Err(e) => { list(Which::Feed, |l| l.busy = false); if !more { ys.set_note(lumen::words::once(&format!("Couldn't reach YouTube: {e}")).into()); } }
            }
        });
    });
}

// ---------------------------------------------------------------- pages (search, channel, playlist)

/// YouTube's search for these words, from another search.
pub fn find(ui: &AppWindow, q: &str) {
    open_page(ui, "search", "", "");
    let yp = ui.global::<YtPage>();
    yp.set_query(q.into());
    yp.invoke_search(q.into());
}
fn open_page(ui: &AppWindow, kind: &str, id: &str, title: &str) {
    let yp = ui.global::<YtPage>();
    if !yp.get_open() { with(|s| s.trail.clear()); }
    else if yp.get_items().row_count() > 0 {
        let k = Kept {
            kind: yp.get_kind(), id: with(|s| s.page_id.clone()), title: yp.get_title(), subtitle: yp.get_subtitle(), query: yp.get_query(), subscribed: yp.get_subscribed(),
            avatar: yp.get_has_avatar().then(|| yp.get_avatar()), tab: yp.get_tab(), how: (yp.get_f_sort(), yp.get_f_date(), yp.get_f_long()),
            items: list(Which::Page, |l| l.items.clone()), next: list(Which::Page, |l| l.next.clone()), down: yp.get_down(),
        };
        with(|s| { if s.trail.len() >= 20 { s.trail.remove(0); } s.trail.push(k); });
    }
    yp.set_down(0.0);
    yp.set_open(true);
    yp.set_kind(kind.into());
    yp.set_title(title.into());
    yp.set_subtitle("".into());
    yp.set_has_avatar(false);
    yp.set_tab(0);
    yp.set_typing(false);
    yp.set_note("".into());
    if kind == "search" { yp.set_query("".into()); yp.set_suggestions(ModelRc::default()); }
    with(|s| s.page_id = id.to_string());
    fill(ui, Which::Page, vec![], None, false);
    if kind != "search" { load_page(ui, false); }
}

/// The page before this one, as you left it. False: there is none.
fn page_before(ui: &AppWindow) -> bool {
    let Some(k) = with(|s| s.trail.pop()) else { return false };
    let yp = ui.global::<YtPage>();
    yp.set_kind(k.kind);
    yp.set_title(k.title);
    yp.set_subtitle(k.subtitle);
    yp.set_query(k.query);
    yp.set_subscribed(k.subscribed);
    yp.set_has_avatar(k.avatar.is_some());
    if let Some(a) = k.avatar { yp.set_avatar(a); }
    yp.set_tab(k.tab);
    (yp.set_f_sort(k.how.0), yp.set_f_date(k.how.1), yp.set_f_long(k.how.2));
    yp.set_typing(false);
    yp.set_note("".into());
    yp.set_loading(false);
    with(|s| s.page_id = k.id);
    fill(ui, Which::Page, k.items, k.next, false);
    yp.set_down(k.down);
    yp.set_put(yp.get_put() + 1);
    pictures(ui, Which::Page, (k.down / 106.0) as usize);
    true
}

fn load_page(ui: &AppWindow, more: bool) {
    let Some(engine) = engine() else { return };
    let yp = ui.global::<YtPage>();
    let (kind, tab, q) = (yp.get_kind().to_string(), yp.get_tab(), yp.get_query().to_string());
    let id = with(|s| s.page_id.clone());
    let how = format!("&sort={}&date={}&long={}", ["", "new", "views"][yp.get_f_sort().clamp(0, 2) as usize], ["", "today", "week", "month", "year"][yp.get_f_date().clamp(0, 4) as usize], ["", "short", "middle", "long"][yp.get_f_long().clamp(0, 3) as usize]);
    let next = list(Which::Page, |l| { if l.busy { return None; } if more && l.next.is_none() { return None; } l.busy = true; Some(l.next.clone()) });
    let Some(next) = next else { return };
    if !more { yp.set_loading(true); yp.set_note("".into()); yp.set_down(0.0); yp.set_put(yp.get_put() + 1); }
    let gen = list(Which::Page, |l| l.gen);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let cont = if more { next.map(|t| format!("&next={}", enc(&t))).unwrap_or_default() } else { String::new() };
        let path = match kind.as_str() {
            "channel" => format!("/api/yt/channel/{}?tab={}{cont}", enc(&id), ["videos", "shorts", "live", "playlists"][tab.clamp(0, 3) as usize]),
            "playlist" => format!("/api/yt/playlist/{}?x=1{cont}", enc(&id)),
            _ => format!("/api/yt/search?q={}&filter={}{how}{cont}", enc(&q), ["", "videos", "channels", "playlists"][tab.clamp(0, 3) as usize]),
        };
        let r = engine.call("GET", &path, None).await;
        let avatar = r.as_ref().ok().and_then(|v| v["avatar"].as_str()).filter(|a| !a.is_empty() && !more).map(String::from);
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let yp = ui.global::<YtPage>();
            if list(Which::Page, |l| l.gen) != gen { list(Which::Page, |l| l.busy = false); return; }
            yp.set_loading(false);
            match r {
                Ok(v) => {
                    if !more && kind == "channel" {
                        if let Some(t) = v["title"].as_str().filter(|t| !t.is_empty()) { yp.set_title(t.into()); }
                        yp.set_subtitle(v["subs"].as_str().unwrap_or("").into());
                        yp.set_subscribed(v["subscribed"] == true);
                        with(|s| s.current["page_avatar"] = v["avatar"].clone());
                    }
                    if !more && kind == "playlist" {
                        yp.set_title(v["title"].as_str().unwrap_or("").into());
                        let n = v["items"].as_array().map(|a| a.len()).unwrap_or(0);
                        yp.set_subtitle(if v["next"].is_string() { format!("{n}+ videos") } else { format!("{n} videos") }.into());
                    }
                    let items: Vec<Value> = v["items"].as_array().cloned().unwrap_or_default();
                    if !more && items.is_empty() { yp.set_note(if yp.get_kind() == "search" { format!("Nothing found for “{}”", yp.get_query()) } else { "Nothing here".into() }.into()); }
                    fill(&ui, Which::Page, items, v["next"].as_str().map(String::from), more);
                    if more && kind == "playlist" { let n = yp.get_items().row_count(); yp.set_subtitle(if v["next"].is_string() { format!("{n}+ videos") } else { format!("{n} videos") }.into()); }
                }
                Err(e) => { list(Which::Page, |l| l.busy = false); if !more { yp.set_note(if crate::net::off() { "No internet".into() } else { lumen::words::once(&format!("Couldn't reach YouTube: {e}")).into() }); } }
            }
        });
        if let (Some(a), Some(engine)) = (avatar, crate::ENGINE.get().cloned()) {
            let px = (64.0 * scale) as u32;
            if let Some(img) = crate::images::load(&engine, &a, px, px, crate::images::Slot::Square).await {
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { let yp = ui.global::<YtPage>(); yp.set_avatar(img.to_image()); yp.set_has_avatar(true); } });
            }
        }
    });
}

fn suggest(ui: &AppWindow, q: String) {
    let yp = ui.global::<YtPage>();
    yp.set_typing(!q.trim().is_empty());
    if q.trim().is_empty() {
        // An empty field: what you searched for before, not the last search's results.
        with(|s| s.suggest_gen += 1);
        yp.set_suggestions(ModelRc::default());
        fill(ui, Which::Page, vec![], None, false);
        yp.set_loading(false);
        yp.set_note("".into());
        return;
    }
    let gen = with(|s| { s.suggest_gen += 1; s.suggest_gen });
    let low = q.trim().to_lowercase();
    let before: Vec<SharedString> = ui.global::<crate::Past>().get_youtube().iter().filter(|p| p.to_lowercase().contains(&low) && p.to_lowercase() != low).take(3).collect();
    yp.set_suggestions(model(before.clone()));
    let w = ui.as_weak();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, Duration::from_millis(200), move || {
        let Some(engine) = engine() else { return };
        let (q, w, before) = (q.clone(), w.clone(), before.clone());
        crate::rt().spawn(async move {
            let r = engine.call("GET", &format!("/api/yt/suggest?q={}", enc(&q)), None).await.unwrap_or(json!([]));
            let mut list = before;
            for x in r.as_array().into_iter().flatten().filter_map(|x| x.as_str()) { if !list.iter().any(|l| l == x) { list.push(x.into()); } }
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|s| s.suggest_gen) != gen { return; }
                let yp = ui.global::<YtPage>();
                if yp.get_typing() { yp.set_suggestions(model(list)); }
            });
        });
    });
    with(|s| s.suggest_timer = Some(t));
}

// ---------------------------------------------------------------- playing

fn open_value(ui: &AppWindow, v: Value) {
    match v["kind"].as_str().unwrap_or("video") {
        "channel" => open_page(ui, "channel", v["id"].as_str().unwrap_or(""), v["title"].as_str().unwrap_or("")),
        "playlist" => open_page(ui, "playlist", v["id"].as_str().unwrap_or(""), v["title"].as_str().unwrap_or("")),
        _ => { with(|s| { s.queue.clear(); s.rest = None; }); play(ui, v); }
    }
}

/// Plays the playlist on the screen from this video on.
fn play_list_from(ui: &AppWindow, id: &str) {
    let (all, next) = list(Which::Page, |l| (l.items.iter().filter(|x| x["kind"] == "video").cloned().collect::<Vec<_>>(), l.next.clone()));
    let Some(at) = all.iter().position(|v| v["id"] == id) else { return };
    with(|s| { s.queue = all[at + 1..].to_vec(); s.rest = next.map(|n| (s.page_id.clone(), n)); });
    play(ui, all[at].clone());
    show_queue(ui);
    rest_of_list(ui);
}
/// A playlist gives a hundred videos at a time: the next ones come when there are few left.
fn rest_of_list(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let Some((id, next)) = with(|s| if s.queue.len() < 10 { s.rest.take() } else { None }) else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/yt/playlist/{}?x=1&next={}", enc(&id), enc(&next)), None).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            // (without internet for a moment: again after the next video)
            let Ok(v) = r else { with(|s| if s.current["id"].is_string() && s.rest.is_none() { s.rest = Some((id, next)); }); return };
            if !active() { return; }
            with(|s| {
                let new: Vec<Value> = v["items"].as_array().into_iter().flatten().filter(|x| x["kind"] == "video" && !s.queue.iter().any(|q| q["id"] == x["id"]) && s.current["id"] != x["id"]).cloned().collect();
                s.queue.extend(new);
                s.rest = v["next"].as_str().map(|n| (id, n.to_string()));
            });
            show_queue(&ui);
            update_next(&ui);
        });
    });
}

/// Plays a video on its watch page: small player on top, details and related videos below.
pub fn play(ui: &AppWindow, v: Value) { play_from(ui, v, None) }

/// `at`: go on at this second (back from listening); without it, where you left off.
pub fn play_from(ui: &AppWindow, v: Value, at: Option<f64>) { crate::player::stays_small(false); begin(ui, v, at) }
/// (the next one by itself stays as big as the last one was)
fn begin(ui: &AppWindow, v: Value, at: Option<f64>) {
    let Some(engine) = engine() else { return };
    let id = v["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() { return; }
    with(|s| {
        s.current = v.clone();
        if let Some(id) = v["id"].as_str() { s.played.retain(|p| p != id); s.played.push(id.into()); if s.played.len() > 100 { s.played.remove(0); } }
    });
    // the watch page straight away, with what we already know
    let yw = ui.global::<YtWatch>();
    yw.set_id(id.as_str().into());
    let (st, pct) = crate::get::of_video(&id);
    yw.set_get_status(st.into());
    yw.set_get_pct(pct);
    yw.set_title(v["title"].as_str().unwrap_or("").into());
    yw.set_meta([v["views"].as_str().unwrap_or(""), v["published"].as_str().unwrap_or("")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ").into());
    yw.set_channel(v["channel"].as_str().unwrap_or("").into());
    yw.set_subs("".into());
    yw.set_has_avatar(false);
    yw.set_description(Default::default());
    yw.set_has_description(false);
    yw.set_desc_open(false);
    yw.set_likes("".into());
    yw.set_dislikes("".into());
    yw.set_original(v["was"].as_str().unwrap_or("").into());
    yw.set_later(false);
    yw.set_comments_open(false);
    yw.set_can_comment(false);
    with(|s| { s.comments.clear(); s.com_next = None; s.com_sort = [None, None]; s.com_gen += 1; s.com_busy = false; });
    yw.set_comments(ModelRc::default());
    show_queue(ui);
    yw.set_skipped(0);
    yw.set_loading(true);
    fill(ui, Which::Related, vec![], None, false);
    let ps = ui.global::<PlayerState>();
    ps.set_as_page(true);
    ps.set_as_can_shrink(false);
    let turn = crate::player::show_loading(ui, true, v["title"].as_str().unwrap_or(""), "Loading…");
    crate::player::layout(ui);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let body = json!({ "id": id, "title": v["title"], "channel": v["channel"], "thumb": v["thumb"], "duration": v["duration"] });
        let vpath = format!("/api/yt/video/{}", enc(&id));
        // The video starts right away; the page around it (description, related videos) follows when it's there.
        let start = async {
            match engine.call("POST", "/api/yt/open", Some(body)).await.ok().and_then(|o| o["item"].as_i64()) {
                Some(item) => crate::player::open_turn(w.clone(), item, turn, at),
                None => crate::player::fail_turn(w.clone(), "Couldn't open this video".into(), turn),
            }
        };
        let ((), mut details) = tokio::join!(start, engine.call("GET", &vpath, None));
        // (the video plays on what was loaded; what's under it is asked for again when the connection is better)
        if details.is_err() && crate::net::off() { let id = id.clone(); let _ = w.upgrade_in_event_loop(move |ui| if with(|s| s.current["id"].as_str() == Some(id.as_str())) { ui.global::<YtWatch>().set_loading(false); }); }
        for wait in [3, 10, 30] {
            if details.is_ok() { break; }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if lumen::jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) { continue; }
            details = engine.call("GET", &vpath, None).await;
        }
        let avatar = details.as_ref().ok().and_then(|d| d["avatar"].as_str()).map(String::from);
        // The title without the shouting, and about how many didn't like it: both come after the page, not before it.
        {
            let (e, w, id) = (engine.clone(), w.clone(), id.clone());
            let title = details.as_ref().ok().and_then(|d| d["title"].as_str()).unwrap_or("").to_string();
            crate::rt().spawn(async move {
                let (cp, dp) = (format!("/api/yt/calm/{}?title={}", enc(&id), enc(&title)), format!("/api/yt/dislikes/{}", enc(&id)));
                let (c, d) = tokio::join!(e.call("GET", &cp, None), e.call("GET", &dp, None));
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if with(|s| s.current["id"].as_str() != Some(id.as_str())) { return; }
                    let yw = ui.global::<YtWatch>();
                    if let Some(t) = c.ok().and_then(|c| c["title"].as_str().map(String::from)).filter(|_| !title.is_empty()) {
                        yw.set_title(t.as_str().into());
                        yw.set_original(title.as_str().into());
                        ui.global::<PlayerState>().set_title(t.into());
                    }
                    if let Some(n) = d.ok().and_then(|d| d["dislikes"].as_str().map(String::from)) { yw.set_dislikes(n.into()); }
                });
            });
        }
        let w2 = w.clone();
        let id2 = id.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if with(|s| s.current["id"].as_str() != Some(id2.as_str())) { return; }
            let yw = ui.global::<YtWatch>();
            yw.set_loading(false);
            let Ok(d) = details else { return };
            if let Some(t) = d["title"].as_str().filter(|t| !t.is_empty()) { yw.set_title(t.into()); ui.global::<PlayerState>().set_title(t.into()); }
            let meta = [d["views"].as_str().unwrap_or(""), d["relative_date"].as_str().filter(|x| !x.is_empty()).or(d["date"].as_str()).unwrap_or("")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            if !meta.is_empty() { yw.set_meta(meta.into()); }
            yw.set_channel(d["channel"].as_str().unwrap_or("").into());
            yw.set_subs(d["subs"].as_str().unwrap_or("").into());
            yw.set_subscribed(d["subscribed"] == true);
            let about = d["description"].as_str().unwrap_or("").trim();
            yw.set_description(said(about));
            yw.set_has_description(!about.is_empty());
            crate::player::youtube_chapters(&ui, &id2, &d["chapters"]);
            yw.set_likes(d["likes"].as_str().unwrap_or("").into());
            yw.set_later(d["later"] == true);
            yw.set_can_comment(d["comments"].is_string());
            with(|s| { s.com_next = d["comments"].as_str().map(String::from); });
            if yw.get_comments_open() { load_comments(&ui); }
            with(|s| { for k in ["channel", "channel_id", "avatar", "subs"] { s.current[k] = d[k].clone(); } });
            let related: Vec<Value> = d["related"].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["kind"] != "short").collect();
            fill(&ui, Which::Related, related, d["next"].as_str().map(String::from), false);
            update_next(&ui);
        });
        if let Some(a) = avatar.filter(|a| !a.is_empty()) {
            let px = (40.0 * scale) as u32;
            if let Some(img) = crate::images::load(&engine, &a, px, px, crate::images::Slot::Square).await {
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { let yw = ui.global::<YtWatch>(); yw.set_avatar(img.to_image()); yw.set_has_avatar(true); } });
            }
        }
    });
}

/// What plays after this video: the playlist's next, else the first related video (autoplay).
fn next_video() -> Option<Value> {
    with(|s| {
        if !s.queue.is_empty() { return Some(s.queue[0].clone()); }
        let mut videos = s.related.items.iter().filter(|x| x["kind"] == "video");
        let first = videos.clone().next();
        videos.find(|x| x["id"].as_str().is_none_or(|i| !s.played.iter().any(|p| p == i))).or(first).cloned()
    })
}

fn update_next(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    let n = next_video();
    ps.set_has_next(n.is_some());
    ps.set_next_title(n.and_then(|v| v["title"].as_str().map(String::from)).unwrap_or_default().into());
}

/// Called by the player when a YouTube video ends (autoplay) or Next is pressed. False = nothing.
pub fn play_next(ui: &AppWindow, by_user: bool) -> bool {
    if !by_user && !crate::settings::yt_autoplay() { return false; }
    let Some(v) = next_video() else { return false };
    with(|s| { if !s.queue.is_empty() { s.queue.remove(0); } });
    rest_of_list(ui);
    show_queue(ui);
    let page = ui.global::<PlayerState>().get_page();
    crate::player::stays_small(ui.global::<PlayerState>().get_small());
    begin(ui, v, None);
    if !page { ui.global::<PlayerState>().set_as_page(false); crate::player::layout(ui); }
    true
}

/// It plays on the TV, and its page was closed here: that page again (from the bar at the bottom). False = it isn't YouTube's.
pub fn page_on_tv(ui: &AppWindow, item: i64) -> bool {
    if !is(item) { return false; }
    let v = with(|s| s.current.clone());
    if v["id"].as_str() != Some(ui.global::<YtWatch>().get_id().as_str()) { begin(ui, v, None); return true; } // (another one by now)
    let ps = ui.global::<PlayerState>();
    ps.set_as_page(true);
    ps.set_as_can_shrink(false);
    crate::player::remote(ui, item);
    crate::player::layout(ui);
    update_next(ui);
    true
}
/// The next one on the TV while its page is closed: nothing opens here.
pub fn next_on_tv(ui: &AppWindow) -> bool {
    if !crate::settings::yt_autoplay() { return false; }
    let (Some(v), Some(engine)) = (next_video(), engine()) else { return false };
    let id = v["id"].as_str().unwrap_or("").to_string();
    with(|s| { if !s.queue.is_empty() { s.queue.remove(0); } s.current = v.clone(); s.played.retain(|p| *p != id); s.played.push(id.clone()); });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let body = json!({ "id": id, "title": v["title"], "channel": v["channel"], "thumb": v["thumb"], "duration": v["duration"] });
        let Some(item) = engine.call("POST", "/api/yt/open", Some(body)).await.ok().and_then(|o| o["item"].as_i64()) else { return };
        let _ = w.upgrade_in_event_loop(move |ui| if with(|s| s.current["id"].as_str() == Some(id.as_str())) { crate::cast::send_quietly(&ui, item); });
    });
    true
}
/// Is this item the video that's open?
pub fn is(item: i64) -> bool {
    let Some(id) = with(|s| s.current["id"].as_str().map(String::from)) else { return false };
    engine().and_then(|e| e.app.db.item(item)).and_then(|i| lumen::yt::video_id(&i.url)).is_some_and(|v| v == id)
}

/// Is a YouTube video open on a watch page (or full screen from one)?
pub fn active() -> bool { with(|s| s.current["id"].is_string()) }

/// Something that isn't YouTube's opens: nothing is left of the page (its video, title, comments, what comes next).
pub fn gone(ui: &AppWindow) {
    closed();
    let yw = ui.global::<YtWatch>();
    if yw.get_id().is_empty() { return; }
    with(|s| { s.comments.clear(); s.com_next = None; s.com_sort = [None, None]; s.com_gen += 1; s.com_busy = false; });
    for set in [YtWatch::set_id, YtWatch::set_title, YtWatch::set_meta, YtWatch::set_channel, YtWatch::set_subs, YtWatch::set_likes, YtWatch::set_dislikes, YtWatch::set_original] { set(&yw, "".into()); }
    yw.set_description(Default::default());
    yw.set_has_description(false);
    yw.set_has_avatar(false);
    yw.set_comments_open(false);
    yw.set_comments(ModelRc::default());
    show_queue(ui);
    fill(ui, Which::Related, vec![], None, false);
}
pub fn closed() { with(|s| { s.current = Value::Null; s.queue.clear(); s.rest = None; }); }

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    let ys = ui.global::<YtState>();
    let w = ui.as_weak();
    ys.on_pick_view(move |v| { if let Some(ui) = w.upgrade() { ui.global::<YtState>().set_view(v); fill(&ui, Which::Feed, vec![], None, false); load_feed(&ui, false); } });
    let w = ui.as_weak();
    ys.on_refresh(move || { if let Some(ui) = w.upgrade() { load_feed(&ui, false); } });
    let w = ui.as_weak();
    ys.on_more(move || { if let Some(ui) = w.upgrade() { load_feed(&ui, true); } });
    let w = ui.as_weak();
    ys.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { pictures(&ui, Which::Feed, i.max(0) as usize); } });
    let w = ui.as_weak();
    ys.on_open(move |i| { if let Some(ui) = w.upgrade() { if let Some(v) = list(Which::Feed, |l| l.items.get(i as usize).cloned()) { open_value(&ui, v); } } });
    let w = ui.as_weak();
    ys.on_get(move |i| { if let Some(ui) = w.upgrade() { if let Some(v) = list(Which::Feed, |l| l.items.get(i as usize).cloned()) { crate::get::video(&ui, &v, false); } } });
    let w = ui.as_weak();
    ys.on_open_channel(move |i| { if let Some(ui) = w.upgrade() { if let Some(c) = with(|s| s.channels.get(i as usize).cloned()) { open_value(&ui, c); } } });
    let w = ui.as_weak();
    ys.on_search(move || { if let Some(ui) = w.upgrade() { open_page(&ui, "search", "", ""); } });

    let yp = ui.global::<YtPage>();
    let w = ui.as_weak();
    yp.on_back(move || {
        let Some(ui) = w.upgrade() else { return };
        let yp = ui.global::<YtPage>();
        if yp.get_kind() == "search" && yp.get_typing() && yp.get_items().row_count() > 0 { yp.set_typing(false); return; }
        if page_before(&ui) { ui.invoke_focus_keys(); return; }
        yp.set_open(false);
        ui.invoke_focus_keys();
    });
    let w = ui.as_weak();
    yp.on_open_item(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(v) = list(Which::Page, |l| l.items.get(i as usize).cloned()) else { return };
        // A video in a playlist: the playlist goes on after it.
        if ui.global::<YtPage>().get_kind() == "playlist" && v["kind"] == "video" { play_list_from(&ui, v["id"].as_str().unwrap_or("")) } else { open_value(&ui, v); }
    });
    let w = ui.as_weak();
    yp.on_get(move |i| { if let Some(ui) = w.upgrade() { if let Some(v) = list(Which::Page, |l| l.items.get(i as usize).cloned()) { crate::get::video(&ui, &v, false); } } });
    let w = ui.as_weak();
    yp.on_more(move || { if let Some(ui) = w.upgrade() { load_page(&ui, true); } });
    let w = ui.as_weak();
    yp.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { pictures(&ui, Which::Page, i.max(0) as usize); } });
    let w = ui.as_weak();
    yp.on_pick_tab(move |t| { if let Some(ui) = w.upgrade() { ui.global::<YtPage>().set_tab(t); fill(&ui, Which::Page, vec![], None, false); load_page(&ui, false); } });
    let w = ui.as_weak();
    yp.on_typed(move |q| { if let Some(ui) = w.upgrade() { suggest(&ui, q.to_string()); } });
    let w = ui.as_weak();
    yp.on_search(move |q| {
        let Some(ui) = w.upgrade() else { return };
        let q = q.trim().to_string();
        if q.is_empty() { return; }
        crate::past::add(&ui, "youtube", &q);
        // a pasted YouTube link plays straight away
        if let Some(id) = lumen::yt::video_id(&q) {
            let yp = ui.global::<YtPage>();
            yp.set_query("".into()); yp.set_typing(false); with(|s| s.suggest_gen += 1);
            play(&ui, json!({ "kind": "video", "id": id, "title": "" }));
            return;
        }
        if is_page(&q) { ui.global::<YtPage>().set_query("".into()); ui.global::<YtPage>().set_typing(false); with(|s| s.suggest_gen += 1); ui.invoke_focus_keys(); go_to(&ui, q); return; }
        let yp = ui.global::<YtPage>();
        yp.set_query(q.as_str().into());
        yp.set_typing(false);
        with(|s| s.suggest_gen += 1);
        ui.invoke_focus_keys();
        fill(&ui, Which::Page, vec![], None, false);
        load_page(&ui, false);
    });
    let w = ui.as_weak();
    yp.on_subscribe(move || {
        let Some(ui) = w.upgrade() else { return };
        let yp = ui.global::<YtPage>();
        let on = !yp.get_subscribed();
        yp.set_subscribed(on);
        let id = with(|s| s.page_id.clone());
        let avatar = with(|s| s.current["page_avatar"].clone());
        subscribe(&ui, json!({ "id": id, "title": yp.get_title().as_str(), "avatar": avatar, "on": on }));
    });
    let w = ui.as_weak();
    yp.on_play_all(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(first) = list(Which::Page, |l| l.items.iter().find(|x| x["kind"] == "video").and_then(|x| x["id"].as_str()).map(String::from)) else { return };
        play_list_from(&ui, &first);
    });

        let yw = ui.global::<YtWatch>();
    let w = ui.as_weak();
    yw.on_open(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(v) = list(Which::Related, |l| l.items.get(i as usize).cloned()) { with(|s| { s.queue.retain(|x| x["mine"] == true); s.rest = None; }); play(&ui, v); }
    });
    wire_more(ui);
    let w = ui.as_weak();
    yw.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { pictures(&ui, Which::Related, i.max(0) as usize); } });
    let w = ui.as_weak();
    yw.on_open_channel(move || {
        let Some(ui) = w.upgrade() else { return };
        let (id, title) = with(|s| (s.current["channel_id"].as_str().unwrap_or("").to_string(), s.current["channel"].as_str().unwrap_or("").to_string()));
        if id.is_empty() { return; }
        crate::player::make_small(&ui);
        open_page(&ui, "channel", &id, &title);
    });
    let w = ui.as_weak();
    yw.on_subscribe(move || {
        let Some(ui) = w.upgrade() else { return };
        let yw = ui.global::<YtWatch>();
        let on = !yw.get_subscribed();
        yw.set_subscribed(on);
        let c = with(|s| s.current.clone());
        subscribe(&ui, json!({ "id": c["channel_id"], "title": c["channel"], "avatar": c["avatar"], "on": on }));
    });
    let w = ui.as_weak();
    yw.on_download(move || { if let Some(ui) = w.upgrade() { let c = with(|s| s.current.clone()); crate::get::video(&ui, &c, false); } });
    let w = ui.as_weak();
    yw.on_get(move |i| { if let Some(ui) = w.upgrade() { if let Some(v) = list(Which::Related, |l| l.items.get(i as usize).cloned()) { crate::get::video(&ui, &v, false); } } });
    let w = ui.as_weak();
    yw.on_listen(move || {
        let Some(ui) = w.upgrade() else { return };
        // keep listening as audio (screen off, other apps) from where the video is
        let c = with(|s| s.current.clone());
        let pos = crate::player::position();
        crate::player::close(&ui);
        crate::music::play_video_sound(&ui, c, pos);
    });
    let w = ui.as_weak();
    { let w = w.clone(); yw.on_share(move || {
        let Some(ui) = w.upgrade() else { return };
        let v = with(|s| s.current.clone());
        share(&ui, v["title"].as_str().unwrap_or(""), &address("video", v["id"].as_str().unwrap_or("")));
    }); }
    yw.on_copy_link(move || {
        let Some(ui) = w.upgrade() else { return };
        let id = with(|s| s.current["id"].as_str().unwrap_or("").to_string());
        crate::jvm::set_clipboard(&address("video", &id));
        crate::toast(ui.as_weak(), "Link copied".into());
    });
}

/// The address of a video, a channel or a playlist.
fn address(kind: &str, id: &str) -> String {
    match kind { "channel" => format!("https://www.youtube.com/channel/{id}"), "playlist" => format!("https://www.youtube.com/playlist?list={id}"), _ => format!("https://youtu.be/{id}") }
}

/// To a friend, a note or another app: Android's own sheet.
fn share(ui: &AppWindow, title: &str, link: &str) {
    if !crate::jvm::share_text(format!("{title}\n{link}").trim_start()) { crate::jvm::set_clipboard(link); crate::toast(ui.as_weak(), "Link copied".into()); }
}

// ---------------------------------------------------------------- hold a video: next, later, download…

fn show_queue(ui: &AppWindow) {
    let l: Vec<Vid> = with(|s| in_line(s).into_iter().map(|i| vid(&s.queue[i])).collect());
    ui.global::<YtWatch>().set_queue(model(l));
    if active() { update_next(ui); }
}
/// The place in the line of the n-th one you added yourself.
/// What's under "Next in line": what you put there, and the next three of a playlist.
fn in_line(s: &St) -> Vec<usize> {
    let of = |mine: bool| s.queue.iter().enumerate().filter(move |x| (x.1["mine"] == true) == mine).map(|x| x.0);
    of(true).chain(of(false).take(3)).collect()
}
fn mine_at(s: &St, i: usize) -> Option<usize> { in_line(s).get(i).copied() }

fn line_up(ui: &AppWindow, mut v: Value, first: bool) {
    if !active() { play(ui, v); return; }
    v["mine"] = json!(true);
    let title = v["title"].as_str().unwrap_or("").to_string();
    with(|s| {
        s.queue.retain(|x| x["id"] != v["id"]);
        // (yours go before the rest of a playlist)
        let at = if first { 0 } else { s.queue.iter().rposition(|x| x["mine"] == true).map_or(0, |p| p + 1) };
        s.queue.insert(at, v);
    });
    show_queue(ui);
    crate::toast(ui.as_weak(), if first { format!("Plays next: {title}") } else { format!("In line: {title}") });
}

fn set_later(ui: &AppWindow, v: Value, on: bool) {
    let Some(engine) = engine() else { return };
    // (an undo puts it back where it was)
    let mut v = v;
    if !on { if let Some(p) = lumen::ytmore::later(&engine.app).iter().position(|x| x["id"] == v["id"]) { v["at"] = json!(p); } }
    lumen::ytmore::set_later(&engine.app, &v, on);
    if with(|s| s.current["id"] == v["id"]) { ui.global::<YtWatch>().set_later(on); }
    if ui.global::<YtState>().get_view() == 3 { load_feed(ui, false); }
    if on { crate::toast(ui.as_weak(), "Saved for later. It's in YouTube → Later".into()); }
    else { crate::toast_with(ui.as_weak(), "Taken off your list".into(), "Undo", move |ui| {
        if let Some(e) = engine_of() { lumen::ytmore::set_later(&e.app, &v, true); }
        if with(|s| s.current["id"] == v["id"]) { ui.global::<YtWatch>().set_later(true); }
        if ui.global::<YtState>().get_view() == 3 { load_feed(ui, false); }
    }); }
}
fn engine_of() -> Option<Arc<lumen::Embedded>> { engine() }

fn held(ui: &AppWindow, w: Which, i: i32) {
    let (Some(engine), Some(v)) = (engine(), list(w, |l| l.items.get(i.max(0) as usize).cloned())) else { return };
    let kind = v["kind"].as_str().unwrap_or("").to_string();
    let ic = ui.global::<Icons>();
    let mut rows = vec![];
    use crate::menu::{row, row2};
    let video = matches!(kind.as_str(), "video" | "short" | "live");
    let later = lumen::ytmore::later(&engine.app).iter().any(|x| x["id"] == v["id"]);
    if video {
        if active() {
            rows.push(row("next", ic.get_queue_play_next(), "Play next"));
            rows.push(row("last", ic.get_playlist_add(), "Put it in line"));
        }
        rows.push(if later { row("unlater", ic.get_check(), "Take it off Later") } else { row("later", ic.get_schedule(), "Watch later") });
        if kind != "live" { rows.push(row("get", ic.get_download(), "Download")); rows.push(row("listen", ic.get_headphones(), "Listen")); }
    }
    if v["channel_id"].as_str().is_some_and(|c| !c.is_empty()) { rows.push(row2("channel", ic.get_person(), "Go to the channel", v["channel"].as_str().unwrap_or(""))); }
    rows.push(row("share", ic.get_share(), "Share"));
    rows.push(row("link", ic.get_link(), "Copy link"));
    let history = w == Which::Feed && ui.global::<YtState>().get_view() == 2;
    if history { rows.push(crate::menu::danger("forget", ic.get_delete(), "Take it out of History", "")); }
    let sub = v["channel"].as_str().unwrap_or("").to_string();
    let title = v["title"].as_str().unwrap_or("").to_string();
    crate::menu::open(ui, &title, &sub, rows, move |ui, k| match k {
        "next" => line_up(ui, v, true),
        "last" => line_up(ui, v, false),
        "later" => set_later(ui, v, true),
        "unlater" => set_later(ui, v, false),
        "get" => crate::get::video(ui, &v, false),
        "listen" => { crate::player::close(ui); crate::music::play_video_sound(ui, v, 0.0); }
        "channel" => {
            crate::player::make_small(ui);
            open_page(ui, "channel", v["channel_id"].as_str().unwrap_or(""), v["channel"].as_str().unwrap_or(""));
        }
        "share" => share(ui, v["title"].as_str().unwrap_or(""), &address(&kind, v["id"].as_str().unwrap_or(""))),
        "link" => {
            crate::jvm::set_clipboard(&address(&kind, v["id"].as_str().unwrap_or("")));
            crate::toast(ui.as_weak(), "Link copied".into());
        }
        "forget" => {
            let Some(e) = engine_of() else { return };
            let url = format!("https://www.youtube.com/watch?v={}", v["id"].as_str().unwrap_or(""));
            let Some(it) = e.app.db.item_by_url(&url).and_then(|i| e.app.db.item(i)) else { return };
            let _ = e.app.db.conn().execute("UPDATE items SET last_played=0 WHERE id=?1", [it.id]);
            load_feed(ui, false);
            let (id, at) = (it.id, it.last_played);
            crate::toast_with(ui.as_weak(), "Taken out of History".into(), "Undo", move |ui| { if let Some(e) = engine_of() { let _ = e.app.db.conn().execute(&format!("UPDATE items SET last_played={at} WHERE id=?1"), [id]); } load_feed(ui, false); });
        }
        _ => {}
    });
}

// ---------------------------------------------------------------- comments

/// A description or a comment: a time in it ("2:14") goes there, a link opens.
fn said(t: &str) -> slint::StyledText { slint::StyledText::from_markdown(&with_links(t)).unwrap_or_else(|_| slint::StyledText::from_plain_text(t)) }
fn with_links(t: &str) -> String {
    let mut o = String::with_capacity(t.len() * 5 / 4);
    for (n, line) in t.lines().enumerate() {
        if n > 0 { o.push('\n'); }
        if line.trim().is_empty() { o.push('\u{2060}'); continue; } // (an empty line would start another paragraph)
        let mut at = 0;
        for m in lumen::re!(r"https?://[^\s<>]*[^\s<>.,;:!?)\]]|\b(?:\d{1,2}:)?\d{1,2}:\d{2}\b").find_iter(line) {
            o += &crate::book::plain(&line[at..m.start()]);
            at = m.end();
            let x = m.as_str();
            let to = if x.starts_with("http") { x.replace('(', "%28").replace(')', "%29") } else { format!("t:{}", x.split(':').fold(0u32, |a, p| a * 60 + p.parse::<u32>().unwrap_or(0))) };
            o += &format!("[{}]({to})", crate::book::plain(x));
        }
        o += &crate::book::plain(&line[at..]);
    }
    o
}
/// One of those was tapped.
fn follow(ui: &AppWindow, l: &str) {
    if let Some(t) = l.strip_prefix("t:").and_then(|t| t.parse::<f32>().ok()) {
        let ps = ui.global::<PlayerState>();
        if ps.get_duration() > 0.0 && t < ps.get_duration() { ps.invoke_seek(t); }
        return;
    }
    // (another video, a channel or a playlist opens here, anything else in your browser)
    match lumen::yt::video_id(l) { Some(id) => play(ui, json!({ "kind": "video", "id": id, "title": "", "channel": "" })), None if is_page(l) => go_to(ui, l.to_string()), None => crate::jvm::open_url(l) }
}

/// A link to a channel or a playlist on YouTube.
fn is_page(l: &str) -> bool { l.contains("youtube.com/") && !l.contains(char::is_whitespace) && ["/@", "/channel/", "/c/", "/user/", "list="].iter().any(|p| l.contains(p)) }
/// Opens that page here (your browser, if YouTube doesn't know it).
fn go_to(ui: &AppWindow, l: String) {
    let (Some(engine), w) = (engine(), ui.as_weak()) else { return };
    crate::rt().spawn(async move {
        let r = lumen::yt::place(&engine.app, &l).await;
        let _ = w.upgrade_in_event_loop(move |ui| match r {
            Ok(Some((kind, id))) => {
                crate::player::make_small(&ui);
                open_page(&ui, kind, &id, "");
            }
            Ok(None) => crate::jvm::open_url(&l),
            Err(e) => crate::toast(ui.as_weak(), lumen::words::clear(&format!("{e:#}"))),
        });
    });
}

fn comment(c: &Value) -> Comment {
    let s = |k: &str| c[k].as_str().unwrap_or("");
    let n = s("answers");
    Comment {
        by: s("by").into(), when: s("when").into(), text: said(s("text")), likes: s("likes").into(),
        answers: if c["shown"] == true { "Hide answers".into() } else if !c["more"].is_string() { "".into() } else if n == "1" { "1 answer".into() } else if n.is_empty() { "Answers".into() } else if n == "More" { "More answers".into() } else { format!("{n} answers").into() },
        photo: Default::default(), has_photo: false, answer: c["answer"] == true, pinned: c["pinned"] == true, maker: c["maker"] == true, open: false,
    }
}
fn comment_model(ui: &AppWindow) -> Rc<VecModel<Comment>> {
    let m = ui.global::<YtWatch>().get_comments();
    if let Some(v) = m.as_any().downcast_ref::<VecModel<Comment>>() { if v.row_count() == with(|s| s.comments.len()) { let all: Vec<Comment> = v.iter().collect(); let r = Rc::new(VecModel::from(all)); return r; } }
    Rc::new(VecModel::default())
}
/// Puts comments in at a place, and gets the little photos of who wrote them.
fn put_comments(ui: &AppWindow, at: usize, items: Vec<Value>) {
    let vm = comment_model(ui);
    let at = at.min(vm.row_count());
    for (k, c) in items.iter().enumerate() { vm.insert(at + k, comment(c)); }
    with(|s| { let at = at.min(s.comments.len()); s.comments.splice(at..at, items.iter().cloned()); });
    ui.global::<YtWatch>().set_comments(ModelRc::from(vm));
    let Some(engine) = engine() else { return };
    let gen = with(|s| s.com_gen);
    let px = (36.0 * ui.window().scale_factor()) as u32;
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let l = items.iter().filter_map(|c| Some((c["id"].as_str()?.to_string(), c["photo"].as_str()?.to_string(), (px, px), crate::images::Slot::Square))).collect();
        crate::images::several(&engine, &w, l, move |ui, id, img| {
            if with(|s| s.com_gen) != gen { return false; }
            if let Some(i) = with(|s| s.comments.iter().position(|x| x["id"] == id.as_str())) {
                let m = ui.global::<YtWatch>().get_comments();
                if let Some(mut r) = m.row_data(i) { r.photo = img; r.has_photo = true; m.set_row_data(i, r); }
            }
            true
        }).await;
    });
}
/// The next page of comments (or the first).
fn load_comments(ui: &AppWindow) {
    let yw = ui.global::<YtWatch>();
    let Some(engine) = engine() else { return };
    let Some((next, gen, first)) = with(|s| { if s.com_busy { return None; } let n = s.com_next.take()?; s.com_busy = true; Some((n, s.com_gen, s.comments.is_empty())) }) else { return };
    yw.set_comments_busy(true);
    yw.set_comments_note("".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/yt/comments?next={}", enc(&next)), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|s| s.com_gen) != gen { return; }
            let yw = ui.global::<YtWatch>();
            with(|s| s.com_busy = false);
            yw.set_comments_busy(false);
            match r {
                Ok(v) => {
                    with(|s| {
                        s.com_next = v["next"].as_str().map(String::from);
                        if first { for (k, n) in ["top", "newest"].iter().enumerate() { if s.com_sort[k].is_none() { s.com_sort[k] = v[*n].as_str().map(String::from); } } }
                    });
                    if let Some(c) = v["count"].as_str().filter(|c| !c.is_empty()) { yw.set_comments_title(c.into()); }
                    let n = with(|s| s.comments.len());
                    put_comments(&ui, n, v["items"].as_array().cloned().unwrap_or_default());
                }
                Err(e) => { with(|s| s.com_next = Some(next)); if first { yw.set_comments_note(lumen::words::once(&format!("Couldn't get the comments: {e}")).into()); } }
            }
        });
    });
}

fn wire_more(ui: &AppWindow) {
    let (ys, yp, yw) = (ui.global::<YtState>(), ui.global::<YtPage>(), ui.global::<YtWatch>());
    let w = ui.as_weak();
    ys.on_held(move |i| { if let Some(ui) = w.upgrade() { held(&ui, Which::Feed, i); } });
    let w = ui.as_weak();
    yp.on_held(move |i| { if let Some(ui) = w.upgrade() { held(&ui, Which::Page, i); } });
    let w = ui.as_weak();
    yw.on_held(move |i| { if let Some(ui) = w.upgrade() { held(&ui, Which::Related, i); } });
    let w = ui.as_weak();
    yp.on_filter(move |a, b, c| {
        let Some(ui) = w.upgrade() else { return };
        let yp = ui.global::<YtPage>();
        yp.set_f_sort(a); yp.set_f_date(b); yp.set_f_long(c);
        list(Which::Page, |l| l.busy = false);
        fill(&ui, Which::Page, vec![], None, false);
        if !yp.get_query().is_empty() { load_page(&ui, false); }
    });
    let w = ui.as_weak();
    yw.on_toggle_later(move || { if let Some(ui) = w.upgrade() { let on = !ui.global::<YtWatch>().get_later(); let c = with(|s| s.current.clone()); set_later(&ui, c, on); } });
    let w = ui.as_weak();
    yw.on_open_queued(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let v = with(|s| mine_at(s, i as usize).map(|p| {
            let v = s.queue.remove(p);
            // (the third of a playlist: it goes on after that one)
            if v["mine"] != true { let mut n = 0; s.queue.retain(|x| { n += 1; n > p || x["mine"] == true }); }
            v
        }));
        if let Some(v) = v { play(&ui, v); show_queue(&ui); rest_of_list(&ui); }
    });
    let w = ui.as_weak();
    yw.on_drop_queued(move |i| {
        let Some(ui) = w.upgrade() else { return };
        with(|s| { if let Some(p) = mine_at(s, i as usize) { s.queue.remove(p); } });
        show_queue(&ui);
    });
    let w = ui.as_weak();
    yw.on_open_comments(move || {
        let Some(ui) = w.upgrade() else { return };
        let yw = ui.global::<YtWatch>();
        yw.set_comments_open(true);
        if with(|s| s.comments.is_empty()) {
            yw.set_comments_title("Comments".into());
            yw.set_comments_sort(0);
            yw.set_comments_note(if yw.get_loading() || yw.get_can_comment() { "" } else { "Comments are off for this video" }.into());
            load_comments(&ui);
        }
    });
    let w = ui.as_weak();
    yw.on_more_comments(move || { if let Some(ui) = w.upgrade() { if with(|s| !s.comments.is_empty()) { load_comments(&ui); } } });
    let w = ui.as_weak();
    yw.on_sort_comments(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(t) = with(|s| s.com_sort.get(i as usize).cloned().flatten()) else { return };
        with(|s| { s.comments.clear(); s.com_gen += 1; s.com_busy = false; s.com_next = Some(t); });
        let yw = ui.global::<YtWatch>();
        yw.set_comments(ModelRc::default());
        yw.set_comments_sort(i);
        load_comments(&ui);
    });
    let w = ui.as_weak();
    yw.on_link(move |l| if let Some(ui) = w.upgrade() { follow(&ui, &l); });
    let w = ui.as_weak();
    yw.on_answers(move |i| {
        let (Some(ui), Some(engine)) = (w.upgrade(), engine()) else { return };
        let i = i.max(0) as usize;
        // Shown already: they go away again.
        if with(|s| s.comments.get(i).is_some_and(|c| c["shown"] == true)) {
            let n = with(|s| { let n = s.comments[i + 1..].iter().take_while(|c| c["answer"] == true).count(); s.comments.drain(i + 1..i + 1 + n); let c = &mut s.comments[i]; c["shown"] = json!(false); c["more"] = c["kept"].take(); n });
            let m = ui.global::<YtWatch>().get_comments();
            let mut rows: Vec<Comment> = m.iter().collect();
            if rows.len() > i + n { rows.drain(i + 1..i + 1 + n); rows[i].answers = with(|s| comment(&s.comments[i])).answers; }
            ui.global::<YtWatch>().set_comments(model(rows));
            return;
        }
        let Some((id, next, gen)) = with(|s| { let gen = s.com_gen; let c = s.comments.get_mut(i)?; let n = c["more"].as_str()?.to_string(); c["more"] = Value::Null; Some((c["id"].clone(), n, gen)) }) else { return };
        let m = ui.global::<YtWatch>().get_comments();
        if let Some(mut r) = m.row_data(i) { r.answers = "".into(); m.set_row_data(i, r); }
        let w = ui.as_weak();
        crate::rt().spawn(async move {
            let r = engine.call("GET", &format!("/api/yt/comments?next={}", enc(&next)), None).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|s| s.com_gen) != gen { return; }
                let Some(at) = with(|s| s.comments.iter().position(|c| c["id"] == id)) else { return };
                match r {
                    Ok(v) => {
                        let mut l: Vec<Value> = v["items"].as_array().cloned().unwrap_or_default();
                        for c in &mut l { c["answer"] = json!(true); }
                        // More of them: the last one offers it.
                        if let (Some(n), Some(c)) = (v["next"].as_str(), l.last_mut()) { c["more"] = json!(n); c["answers"] = json!("More"); }
                        put_comments(&ui, at + 1, l);
                        if with(|s| { let c = &mut s.comments[at]; let first = c["answer"] != true; if first { c["shown"] = json!(true); c["kept"] = json!(next); } first }) {
                            let m = ui.global::<YtWatch>().get_comments();
                            if let Some(mut r) = m.row_data(at) { r.answers = "Hide answers".into(); m.set_row_data(at, r); }
                        }
                    }
                    Err(e) => {
                        // (the button is there again)
                        with(|s| s.comments[at]["more"] = json!(next));
                        let m = ui.global::<YtWatch>().get_comments();
                        if let Some(mut r) = m.row_data(at) { r.answers = with(|s| comment(&s.comments[at])).answers; m.set_row_data(at, r); }
                        crate::toast(ui.as_weak(), format!("Couldn't get the answers: {e}"));
                    }
                }
            });
        });
    });
}

fn subscribe(ui: &AppWindow, body: Value) {
    let Some(engine) = engine() else { return };
    let on = body["on"] != false;
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/yt/subscribe", Some(body)).await {
            Ok(_) => crate::toast(w, if on { "Subscribed. New videos show in Subscriptions".into() } else { "Unsubscribed".into() }),
            Err(e) => crate::toast(w, format!("{e}")),
        }
    });
}

/// Back inside YouTube; true if handled.
pub fn back(ui: &AppWindow) -> bool {
    let yp = ui.global::<YtPage>();
    if yp.get_open() { yp.invoke_back(); return true; }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_and_links_in_words() {
        let t = super::with_links("0:00 Start\n1:02:03 *The* end_\n\nMore: https://example.org/a_(b)?x=1. At 12:5 no");
        assert_eq!(t, "[0\\:00](t:0) Start\n[1\\:02\\:03](t:3723) \\*The\\* end\\_\n\u{2060}\nMore\\: [https\\:\\/\\/example\\.org\\/a\\_\\(b\\)\\?x\\=1](https://example.org/a_%28b%29?x=1)\\. At 12\\:5 no");
        for x in [t.as_str(), &super::with_links("🎵 a [b](c) <i> # x\n- 1. y\n> z `q`"), ""] { assert!(slint::StyledText::from_markdown(x).is_ok(), "{x}"); }
    }
}
