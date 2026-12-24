//! The YouTube tab: home, subscriptions, history, search, channels, playlists and the watch page.
//! Everything comes straight from YouTube through the engine (no yt-dlp). Pictures load just
//! around where you are and are dropped far behind, so long feeds stay light.

use crate::{AppWindow, PlayerState, Vid, YtPage, YtState, YtWatch};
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
}

#[derive(Default)]
struct St {
    feed: List,
    page: List,
    related: List,
    page_id: String,
    /// The video on the watch page and its details.
    current: Value,
    /// Playing a playlist: what comes next.
    queue: Vec<Value>,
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
fn model(ui: &AppWindow, w: Which) -> ModelRc<Vid> {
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
    let m = model(ui, w);
    let vm: Rc<VecModel<Vid>> = if append && m.row_count() > 0 {
        let all: Vec<Vid> = m.iter().collect();
        Rc::new(VecModel::from(all))
    } else { Rc::new(VecModel::default()) };
    // no repeats across pages
    let known: std::collections::HashSet<String> = if append { list(w, |l| l.items.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect()) } else { Default::default() };
    let fresh: Vec<Value> = items.into_iter().filter(|x| x["id"].as_str().is_some_and(|id| !known.contains(id))).collect();
    for x in &fresh { vm.push(vid(x)); }
    list(w, |l| {
        if !append { l.items.clear(); l.loaded.clear(); l.gen += 1; }
        l.loaded.extend(std::iter::repeat_n(false, fresh.len()));
        l.items.extend(fresh);
        l.next = next;
        l.busy = false;
    });
    set_model(ui, w, ModelRc::from(vm));
    pictures(ui, w, list(w, |l| if append { l.items.len().saturating_sub(10) } else { 0 }));
}

/// Loads pictures for rows near `first` and drops pictures far away.
fn pictures(ui: &AppWindow, w: Which, first: usize) {
    let Some(engine) = engine() else { return };
    let (items, gen, todo, drop): (Vec<Value>, u64, Vec<usize>, Vec<usize>) = list(w, |l| {
        let n = l.items.len();
        let want: Vec<usize> = (first.saturating_sub(3)..(first + 10).min(n)).filter(|i| !l.loaded[*i]).collect();
        for i in &want { l.loaded[*i] = true; }
        // The big pictures take 2 to 4 MB each.
        let (before, after) = if w == Which::Feed { (8, 14) } else { (30, 40) };
        let drop: Vec<usize> = (0..n).filter(|i| l.loaded[*i] && (*i + before < first || *i > first + after)).collect();
        for i in &drop { l.loaded[*i] = false; }
        (want.iter().map(|i| l.items[*i].clone()).collect(), l.gen, want, drop)
    });
    let m = model(ui, w);
    for i in drop { if let Some(mut v) = m.row_data(i) { v.image = Default::default(); v.has_image = false; m.set_row_data(i, v); } }
    if todo.is_empty() { return; }
    let scale = ui.window().scale_factor();
    let full_w = (ui.window().size().width).clamp(320, 1344);
    let (tw, th) = if w == Which::Feed { (full_w, full_w * 9 / 16) } else { ((160.0 * scale) as u32, (90.0 * scale) as u32) };
    let weak = ui.as_weak();
    crate::rt().spawn(async move {
        let mut set = tokio::task::JoinSet::new();
        for (k, i) in todo.into_iter().enumerate() {
            let v = &items[k];
            let channel = v["kind"] == "channel";
            let url = v["thumb"].as_str().unwrap_or("").to_string();
            if url.is_empty() { continue; }
            let (engine, weak) = (engine.clone(), weak.clone());
            let (pw, ph) = if channel { (th.min(320), th.min(320)) } else { (tw, th) };
            while set.len() >= 6 { set.join_next().await; }
            set.spawn(async move {
                let Ok(b) = crate::images::bytes(&engine, &url, pw).await else { return };
                let Some(px) = tokio::task::spawn_blocking(move || crate::images::prepare(&b, pw, ph, crate::images::Slot::Square)).await.ok().flatten() else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    if list(w, |l| l.gen) != gen || !list(w, |l| l.loaded.get(i).copied().unwrap_or(false)) { return; }
                    let m = model(&ui, w);
                    if let Some(mut x) = m.row_data(i) { x.image = px.to_image(); x.has_image = true; m.set_row_data(i, x); }
                });
            });
        }
        while set.join_next().await.is_some() {}
    });
}

// ---------------------------------------------------------------- feeds

pub fn show(ui: &AppWindow) {
    if ui.global::<YtState>().get_feed().row_count() == 0 { load_feed(ui, false); }
}

pub fn reselect(ui: &AppWindow) { load_feed(ui, false); }
/// The internet went or came back: another list.
pub fn forget_feed(ui: &AppWindow) { fill(ui, Which::Feed, vec![], None, false); }

fn load_feed(ui: &AppWindow, more: bool) {
    let Some(engine) = engine() else { return };
    let ys = ui.global::<YtState>();
    let view = ys.get_view();
    let next = list(Which::Feed, |l| { if more && (l.busy || l.next.is_none()) { return None; } l.busy = true; Some(l.next.clone()) });
    let Some(next) = next else { return };
    if more && next.is_none() { return; }
    if !more { ys.set_loading(true); ys.set_note("".into()); }
    let gen = list(Which::Feed, |l| l.gen);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let path = match view {
            0 | 1 if crate::net::off() => "/api/yt/phone".to_string(),
            1 => "/api/yt/subs".to_string(),
            2 => "/api/yt/history".to_string(),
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
                    fill(&ui, Which::Feed, items, next, more);
                }
                Err(e) => { list(Which::Feed, |l| l.busy = false); if !more { ys.set_note(format!("Couldn't reach YouTube: {e}").into()); } }
            }
        });
    });
}

// ---------------------------------------------------------------- pages (search, channel, playlist)

fn open_page(ui: &AppWindow, kind: &str, id: &str, title: &str) {
    let yp = ui.global::<YtPage>();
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

fn load_page(ui: &AppWindow, more: bool) {
    let Some(engine) = engine() else { return };
    let yp = ui.global::<YtPage>();
    let (kind, tab, q) = (yp.get_kind().to_string(), yp.get_tab(), yp.get_query().to_string());
    let id = with(|s| s.page_id.clone());
    let next = list(Which::Page, |l| { if l.busy { return None; } if more && l.next.is_none() { return None; } l.busy = true; Some(l.next.clone()) });
    let Some(next) = next else { return };
    if !more { yp.set_loading(true); yp.set_note("".into()); }
    let gen = list(Which::Page, |l| l.gen);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let cont = if more { next.map(|t| format!("&next={}", enc(&t))).unwrap_or_default() } else { String::new() };
        let path = match kind.as_str() {
            "channel" => format!("/api/yt/channel/{}?tab={}{cont}", enc(&id), ["videos", "shorts", "live", "playlists"][tab.clamp(0, 3) as usize]),
            "playlist" => format!("/api/yt/playlist/{}?x=1{cont}", enc(&id)),
            _ => format!("/api/yt/search?q={}&filter={}{cont}", enc(&q), ["", "videos", "channels", "playlists"][tab.clamp(0, 3) as usize]),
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
                        yp.set_title(v["title"].as_str().unwrap_or("").into());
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
                    if !more && items.is_empty() { yp.set_note("Nothing found".into()); }
                    fill(&ui, Which::Page, items, v["next"].as_str().map(String::from), more);
                }
                Err(e) => { list(Which::Page, |l| l.busy = false); if !more { yp.set_note(if crate::net::off() { "No internet".into() } else { format!("Couldn't reach YouTube: {e}").into() }); } }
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
    let w = ui.as_weak();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, Duration::from_millis(200), move || {
        let Some(engine) = engine() else { return };
        let (q, w) = (q.clone(), w.clone());
        crate::rt().spawn(async move {
            let r = engine.call("GET", &format!("/api/yt/suggest?q={}", enc(&q)), None).await.unwrap_or(json!([]));
            let list: Vec<SharedString> = r.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(SharedString::from)).collect();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|s| s.suggest_gen) != gen { return; }
                let yp = ui.global::<YtPage>();
                if yp.get_typing() { yp.set_suggestions(ModelRc::from(Rc::new(VecModel::from(list)))); }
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
        _ => { with(|s| s.queue.clear()); play(ui, v); }
    }
}

/// Plays a video on its watch page: small player on top, details and related videos below.
pub fn play(ui: &AppWindow, v: Value) { play_from(ui, v, None) }

/// `at`: go on at this second (back from listening); without it, where you left off.
pub fn play_from(ui: &AppWindow, v: Value, at: Option<f64>) {
    let Some(engine) = engine() else { return };
    let id = v["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() { return; }
    with(|s| s.current = v.clone());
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
    yw.set_description("".into());
    yw.set_desc_open(false);
    yw.set_likes("".into());
    yw.set_skipped(0);
    yw.set_loading(true);
    fill(ui, Which::Related, vec![], None, false);
    let ps = ui.global::<PlayerState>();
    ps.set_page(true);
    ps.set_can_shrink(false);
    let turn = crate::player::show_loading(ui, v["title"].as_str().unwrap_or(""), "Loading…");
    crate::jvm::immersive(false);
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
        let ((), details) = tokio::join!(start, engine.call("GET", &vpath, None));
        let avatar = details.as_ref().ok().and_then(|d| d["avatar"].as_str()).map(String::from);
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
            yw.set_description(d["description"].as_str().unwrap_or("").into());
            crate::player::youtube_chapters(&ui, &id2, &d["chapters"]);
            yw.set_likes(d["likes"].as_str().unwrap_or("").into());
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
        s.related.items.iter().find(|x| x["kind"] == "video").cloned()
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
    if !by_user && !crate::settings::engine_flag("autoplay_next") { return false; }
    let Some(v) = next_video() else { return false };
    with(|s| { if !s.queue.is_empty() { s.queue.remove(0); } });
    let page = ui.global::<PlayerState>().get_page();
    play(ui, v);
    if !page { ui.global::<PlayerState>().set_page(false); crate::player::layout(ui); }
    true
}

/// Is a YouTube video open on a watch page (or full screen from one)?
pub fn active() -> bool { with(|s| s.current["id"].is_string()) }

pub fn closed() { with(|s| { s.current = Value::Null; s.queue.clear(); }); }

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
    ys.on_search(move || { if let Some(ui) = w.upgrade() { open_page(&ui, "search", "", ""); } });

    let yp = ui.global::<YtPage>();
    let w = ui.as_weak();
    yp.on_back(move || {
        let Some(ui) = w.upgrade() else { return };
        let yp = ui.global::<YtPage>();
        if yp.get_kind() == "search" && yp.get_typing() && yp.get_items().row_count() > 0 { yp.set_typing(false); return; }
        yp.set_open(false);
        ui.invoke_focus_keys();
    });
    let w = ui.as_weak();
    yp.on_open_item(move |i| { if let Some(ui) = w.upgrade() { if let Some(v) = list(Which::Page, |l| l.items.get(i as usize).cloned()) { open_value(&ui, v); } } });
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
        if let Some(id) = lumen::yt::video_id(&q) { play(&ui, json!({ "kind": "video", "id": id, "title": "" })); return; }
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
        let all: Vec<Value> = list(Which::Page, |l| l.items.iter().filter(|x| x["kind"] == "video").cloned().collect());
        if all.is_empty() { return; }
        with(|s| s.queue = all[1..].to_vec());
        play(&ui, all[0].clone());
    });

    let yw = ui.global::<YtWatch>();
    let w = ui.as_weak();
    yw.on_open(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(v) = list(Which::Related, |l| l.items.get(i as usize).cloned()) { with(|s| s.queue.clear()); play(&ui, v); }
    });
    let w = ui.as_weak();
    yw.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { pictures(&ui, Which::Related, i.max(0) as usize); } });
    let w = ui.as_weak();
    yw.on_open_channel(move || {
        let Some(ui) = w.upgrade() else { return };
        let (id, title) = with(|s| (s.current["channel_id"].as_str().unwrap_or("").to_string(), s.current["channel"].as_str().unwrap_or("").to_string()));
        if id.is_empty() { return; }
        crate::player::close(&ui);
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
    yw.on_copy_link(move || {
        let Some(ui) = w.upgrade() else { return };
        let id = with(|s| s.current["id"].as_str().unwrap_or("").to_string());
        crate::jvm::set_clipboard(&format!("https://youtu.be/{id}"));
        crate::toast(ui.as_weak(), "Link copied".into());
    });
}

fn subscribe(ui: &AppWindow, body: Value) {
    let Some(engine) = engine() else { return };
    let on = body["on"] != false;
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/yt/subscribe", Some(body)).await {
            Ok(_) => crate::toast(w, if on { "Subscribed — new videos show in Subscriptions".into() } else { "Unsubscribed".into() }),
            Err(e) => crate::toast(w, format!("{e}")),
        }
    });
}

/// Sample watch page (desktop preview only, for checking the layout without YouTube).
pub fn demo_page(ui: &AppWindow) {
    let yw = ui.global::<YtWatch>();
    yw.set_title("A sample video title that is long enough to wrap onto a second line".into());
    yw.set_meta("1.2M views · 3 days ago".into());
    yw.set_channel("Sample Channel".into());
    yw.set_subs("4.5M subscribers".into());
    yw.set_description("This is the description.\nIt has a few lines.".into());
    yw.set_likes("52K".into());
    yw.set_skipped(1);
    with(|s| s.current = json!({ "id": "demodemo123", "title": "A sample video title that is long enough to wrap onto a second line", "channel": "Sample Channel", "duration": "40:00", "thumb": std::env::var("LUMEN_DEMO_THUMB").unwrap_or_default() }));
    let items: Vec<Value> = (0..8).map(|i| json!({ "kind": "video", "id": format!("d{i}"), "title": format!("Related video number {i} with a title"), "channel": "Another channel", "views": "12K views", "published": "1 week ago", "duration": "12:34", "thumb": "" })).collect();
    fill(ui, Which::Related, items, None, false);
    let ps = ui.global::<PlayerState>();
    ps.set_page(true);
    ps.set_marks(ModelRc::from(Rc::new(VecModel::from(vec![0.2f32, 0.3]))));
    crate::player::layout(ui);
}

/// Back inside YouTube; true if handled.
pub fn back(ui: &AppWindow) -> bool {
    let yp = ui.global::<YtPage>();
    if yp.get_open() { yp.invoke_back(); return true; }
    false
}
