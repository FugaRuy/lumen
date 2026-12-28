//! "Look around": the lists of your add-ons (popular, new, best rated), for movies or series, by genre, as far down as they go.
//! From the arrow next to a row in Watch, and from the genres in its search.
use crate::images::Slot;
use crate::{discover, engine, model, AppWindow, Card, ExploreState, SearchState, Word};
use lumen::words::enc;
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, collections::HashSet, rc::Rc, time::Duration};

#[derive(Default)]
struct St { lists: Vec<Value>, types: Vec<String>, typ: usize, key: String, genre: String, metas: Vec<discover::Meta>, seen: HashSet<String>, next: Option<u64>, busy: bool, missed: u32, asked: HashSet<usize>, n: u64 }
thread_local! { static S: RefCell<St> = RefCell::default(); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
const ALL: &str = "All genres";

fn name_of(typ: &str) -> String {
    match typ { "movie" => "Movies".into(), "series" => "Series".into(), "anime" => "Anime".into(), "tv" => "Live TV".into(), "channel" => "Channels".into(), t => { let mut c = t.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() } }
}
/// (lists of years look like this)
fn years(l: &Value) -> bool { l["genres"].as_array().is_some_and(|g| !g.is_empty() && g.iter().all(|g| g.as_str().is_some_and(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_digit())))) }
fn list_name(l: &Value) -> String { match l["name"].as_str().unwrap_or("").trim() { "" => "Popular".into(), n => n.to_string() } }

/// The genres to look by, for the search: those of the first list of movies that has them.
pub fn genres(e: &lumen::Embedded) -> Vec<String> {
    let l = lumen::addons::lists(&e.app);
    let of = |t: Option<&str>| l.iter().find(|l| t.is_none_or(|t| l["type"] == t) && !years(l) && l["genres"].as_array().is_some_and(|g| g.len() > 2)).map(|l| l["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str().map(String::from)).take(24).collect::<Vec<_>>());
    of(Some("movie")).or_else(|| of(Some("series"))).or_else(|| of(None)).unwrap_or_default()
}

/// Opens it at a list (its key), or at the first one that has a genre.
pub fn open(ui: &AppWindow, key: &str, genre: &str) {
    let Some(e) = engine() else { return };
    let lists = lumen::addons::lists(&e.app);
    if lists.is_empty() { return; }
    let mut types: Vec<String> = vec![];
    for t in ["movie", "series", "anime"] { if lists.iter().any(|l| l["type"] == t) { types.push(t.into()); } }
    for l in &lists { let t = l["type"].as_str().unwrap_or("").to_string(); if !types.contains(&t) { types.push(t); } }
    let has = |l: &&Value| l["genres"].as_array().is_some_and(|g| g.iter().any(|g| g == genre));
    let Some(at) = lists.iter().find(|l| l["key"] == key).or_else(|| lists.iter().filter(|l| l["type"] == types[0].as_str()).find(has)).or_else(|| lists.iter().find(has)).or(lists.first()).cloned() else { return };
    let typ = types.iter().position(|t| at["type"] == t.as_str()).unwrap_or(0);
    let s = ui.global::<ExploreState>();
    s.set_types(model(types.iter().enumerate().map(|(n, t)| Word { n: n as i32, text: name_of(t).into() }).collect()));
    with(|x| { let n = x.n; *x = St { lists, types, typ, n, ..Default::default() }; });
    s.set_open(true);
    ui.invoke_focus_keys();
    take(ui, &at, genre);
}

/// Shows this list, narrowed down to a genre if it has that one.
fn take(ui: &AppWindow, l: &Value, genre: &str) {
    let all: Vec<&str> = l["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).collect();
    let genre = if all.contains(&genre) { genre } else if l["needs"] == true { all.first().copied().unwrap_or("") } else { "" }.to_string();
    let several = with(|x| {
        x.typ = x.types.iter().position(|t| l["type"] == t.as_str()).unwrap_or(0);
        (x.key, x.genre) = (l["key"].as_str().unwrap_or("").into(), genre.clone());
        x.lists.iter().filter(|o| o["type"] == l["type"]).count() > 1
    });
    let s = ui.global::<ExploreState>();
    s.set_type(with(|x| x.typ) as i32);
    s.set_list(list_name(l).into());
    s.set_several(several);
    s.set_genres(!all.is_empty());
    s.set_genre(if genre.is_empty() { ALL.into() } else { genre.as_str().into() });
    start(ui);
}
fn start(ui: &AppWindow) {
    let s = ui.global::<ExploreState>();
    with(|x| { x.n += 1; x.metas.clear(); x.seen.clear(); x.asked.clear(); x.next = Some(0); x.busy = false; x.missed = 0; });
    s.set_cards(ModelRc::from(Rc::new(VecModel::<Card>::default())));
    s.set_at(0.0);
    s.set_note("".into());
    more(ui);
}
/// Again, after it didn't work.
pub fn again(ui: &AppWindow) { start(ui); }

fn more(ui: &AppWindow) {
    let (Some(e), Some((n, from, key, genre))) = (engine(), with(|x| { if x.busy { return None; } let f = x.next?; x.busy = true; Some((x.n, f, x.key.clone(), x.genre.clone())) })) else { return };
    let s = ui.global::<ExploreState>();
    s.set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = e.call("GET", &format!("/api/discover/list?key={}&genre={}&from={from}", enc(&key), enc(&genre)), None).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with(|x| x.n) != n { return; }
            let s = ui.global::<ExploreState>();
            with(|x| x.busy = false);
            s.set_busy(false);
            let v = match r {
                Ok(v) => v,
                Err(e) if from == 0 => { let t = crate::manga::plain(&e.to_string()); s.set_note(if t.starts_with("Couldn't") || t.starts_with("No ") { t } else { format!("Couldn't open this list. {t}") }.into()); return; }
                // (further down: again in a moment, the list doesn't just end)
                Err(_) => {
                    let k = with(|x| { x.missed += 1; x.missed });
                    let w = ui.as_weak();
                    if k < 6 { slint::Timer::single_shot(Duration::from_secs(3 * k as u64), move || { if let Some(ui) = w.upgrade() { if with(|x| x.n) == n { more(&ui); } } }); }
                    return;
                }
            };
            let typ = with(|x| x.types.get(x.typ).cloned()).unwrap_or_default();
            let cards = s.get_cards();
            let Some(cards) = cards.as_any().downcast_ref::<VecModel<Card>>() else { return };
            let fresh = with(|x| {
                x.missed = 0;
                let mut fresh = 0;
                for m in v["metas"].as_array().into_iter().flatten().filter_map(|m| discover::meta_of(m, &typ)) {
                    if !x.seen.insert(discover::id_of(&m).to_string()) { continue; }
                    let (title, sub) = discover::card_of(&m);
                    cards.push(Card { id: x.metas.len() as i32, title: title.into(), sub: sub.into(), ..Default::default() });
                    x.metas.push(m);
                    fresh += 1;
                }
                // (a list that gives the same page over and over is at its end)
                x.next = v["next"].as_u64().filter(|_| fresh > 0);
                fresh
            });
            if fresh == 0 && cards.row_count() == 0 { s.set_note("Nothing in this list".into()); }
            near(&ui, with(|x| x.asked.iter().max().map(|m| m.saturating_sub(24))).unwrap_or(0));
        });
    });
}

/// These are on the screen now: their pictures, and the next page when the end comes near.
fn near(ui: &AppWindow, first: usize) {
    let Some(e) = engine() else { return };
    let (n, want, left) = with(|x| {
        let l: Vec<(usize, String)> = (first.saturating_sub(6)..(first + 24).min(x.metas.len())).filter(|i| x.asked.insert(*i)).map(|i| (i, discover::poster_of(&x.metas[i]).to_string())).filter(|p| !p.1.is_empty()).collect();
        (x.n, l, x.metas.len().saturating_sub(first))
    });
    if left < 60 { more(ui); }
    if want.is_empty() { return; }
    let (w, scale) = (ui.as_weak(), ui.window().scale_factor());
    crate::rt().spawn(async move {
        let l = want.into_iter().map(|(i, p)| { let (pw, ph, slot): (u32, u32, Slot) = crate::watch::slot_px("poster", scale); (i, p, (pw, ph), slot) }).collect();
        crate::images::several(&e, &w, l, move |ui, i: usize, img| {
            if with(|x| x.n) != n { return false; }
            let c = ui.global::<ExploreState>().get_cards();
            if let Some(mut r) = c.row_data(i) { r.image = img; r.has_image = true; c.set_row_data(i, r); }
            true
        }).await;
    });
}

pub fn back(ui: &AppWindow) -> bool {
    let s = ui.global::<ExploreState>();
    if !s.get_open() { return false; }
    s.set_open(false);
    with(|x| { x.n += 1; x.metas.clear(); });
    s.set_cards(ModelRc::default());
    true
}

pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.on_look_around(move |k| { if let Some(ui) = w.upgrade() { open(&ui, &k, ""); } });
    let ss = ui.global::<SearchState>();
    let w = ui.as_weak();
    ss.on_look_around(move |k| { if let Some(ui) = w.upgrade() { open(&ui, &k, ""); } });
    let w = ui.as_weak();
    ss.on_genre(move |g| { if let Some(ui) = w.upgrade() { open(&ui, "", &g); } });
    let s = ui.global::<ExploreState>();
    let w = ui.as_weak();
    s.on_back(move || { if let Some(ui) = w.upgrade() { back(&ui); } });
    let w = ui.as_weak();
    s.on_again(move || { if let Some(ui) = w.upgrade() { again(&ui); } });
    let w = ui.as_weak();
    s.on_near(move |i| { if let Some(ui) = w.upgrade() { near(&ui, i.max(0) as usize); } });
    let w = ui.as_weak();
    s.on_pick_type(move |n| {
        let Some(ui) = w.upgrade() else { return };
        // The same kind of list and the same genre there, if it has them.
        let Some((l, g)) = with(|x| {
            let t = x.types.get(n as usize)?.clone();
            let now = x.lists.iter().find(|l| l["key"] == x.key.as_str()).map(list_name).unwrap_or_default();
            let mut of = x.lists.iter().filter(|l| l["type"] == t.as_str());
            let l = of.clone().find(|l| list_name(l) == now).or_else(|| of.next())?.clone();
            Some((l, x.genre.clone()))
        }) else { return };
        take(&ui, &l, &g);
    });
    let w = ui.as_weak();
    s.on_choose_list(move || {
        let Some(ui) = w.upgrade() else { return };
        let ic = ui.global::<crate::Icons>();
        let (rows, several) = with(|x| {
            let l: Vec<&Value> = x.lists.iter().filter(|l| x.types.get(x.typ).is_some_and(|t| l["type"] == t.as_str())).collect();
            let mut of: Vec<&str> = l.iter().filter_map(|l| l["addon"].as_str()).collect();
            of.dedup();
            let rows = l.iter().map(|l| (l["key"].as_str().unwrap_or("").to_string(), list_name(l), l["addon"].as_str().unwrap_or("").to_string(), l["key"] == x.key.as_str())).collect::<Vec<_>>();
            (rows, of.len() > 1)
        });
        let rows = rows.into_iter().map(|(k, t, a, on)| { let mut r = crate::menu::choice(&k, ic.get_movie(), &t, on); if several { r.sub = a.into(); } r }).collect();
        crate::menu::open(&ui, "Which list?", "", rows, |ui, k| { let (l, g) = with(|x| (x.lists.iter().find(|l| l["key"] == k).cloned(), x.genre.clone())); if let Some(l) = l { take(ui, &l, &g); } });
    });
    let w = ui.as_weak();
    s.on_choose_genre(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some((l, now)) = with(|x| Some((x.lists.iter().find(|l| l["key"] == x.key.as_str())?.clone(), x.genre.clone()))) else { return };
        let none = slint::Image::default;
        let mut rows = vec![];
        if l["needs"] != true { rows.push(crate::menu::choice(" ", none(), ALL, now.is_empty())); }
        for g in l["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()) { rows.push(crate::menu::choice(g, none(), g, g == now)); }
        crate::menu::open(&ui, if years(&l) { "Which year?" } else { "Which genre?" }, "", rows, move |ui, g| take(ui, &l, g.trim()));
    });
    let w = ui.as_weak();
    s.on_open_card(move |c| { if let (Some(ui), Some(m)) = (w.upgrade(), with(|x| x.metas.get(c.id as usize).cloned())) { discover::open_saved(&ui, m); } });
    let w = ui.as_weak();
    s.on_held(move |c| { if let (Some(ui), Some(m)) = (w.upgrade(), with(|x| x.metas.get(c.id as usize).cloned())) { discover::held_title(&ui, m); } });
}
