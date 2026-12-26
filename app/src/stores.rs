//! The stores with sources for manga: search, language, install, update; and the page of an installed one (its own
//! settings), which is a settings page.
use crate::settings::{action, choice_row, header, info, switch, text};
use crate::{AppWindow, SetRow, SettingsState, StoreItem, StoreState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Default)]
struct St { store: String, items: Vec<Value>, langs: Vec<String>, lang: String, n: u64, asked: HashSet<usize>, busy: HashSet<String> }
thread_local! { static S: RefCell<St> = RefCell::default(); static TYPING: RefCell<Option<slint::Timer>> = const { RefCell::new(None) }; }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

/// "en" → "English"; codes nobody knows stay as they are.
pub fn language(l: &str) -> String {
    const L: &[(&str, &str)] = &[("all", "Many languages"), ("en", "English"), ("ja", "Japanese"), ("ko", "Korean"), ("zh", "Chinese"), ("zh-Hans", "Chinese (simplified)"), ("zh-Hant", "Chinese (traditional)"), ("es", "Spanish"), ("es-419", "Spanish (Latin America)"), ("pt", "Portuguese"), ("pt-BR", "Portuguese (Brazil)"),
        ("fr", "French"), ("de", "German"), ("it", "Italian"), ("nl", "Dutch"), ("ru", "Russian"), ("uk", "Ukrainian"), ("pl", "Polish"), ("tr", "Turkish"), ("ar", "Arabic"), ("fa", "Persian"), ("he", "Hebrew"), ("hi", "Hindi"), ("bn", "Bengali"), ("id", "Indonesian"), ("ms", "Malay"), ("vi", "Vietnamese"), ("th", "Thai"), ("fil", "Filipino"), ("tl", "Tagalog"),
        ("ro", "Romanian"), ("hu", "Hungarian"), ("cs", "Czech"), ("bg", "Bulgarian"), ("el", "Greek"), ("sv", "Swedish"), ("da", "Danish"), ("fi", "Finnish"), ("no", "Norwegian"), ("sr", "Serbian"), ("hr", "Croatian"), ("ca", "Catalan"), ("mn", "Mongolian"), ("my", "Burmese"), ("lt", "Lithuanian"), ("other", "Other")];
    L.iter().find(|x| x.0.eq_ignore_ascii_case(l)).map(|x| x.1.to_string()).unwrap_or_else(|| l.to_uppercase())
}

pub fn open(ui: &AppWindow, store: &str) {
    let st = ui.global::<StoreState>();
    with(|x| { *x = St { store: store.to_string(), n: x.n, busy: std::mem::take(&mut x.busy), ..Default::default() }; });
    st.set_query("".into());
    st.set_lang(0);
    st.set_title("Manga sources".into());
    st.set_adult(crate::settings::local()["adult_sources"] == true);
    st.set_items(ModelRc::default());
    st.set_on_top(ui.global::<SettingsState>().get_open() || ui.get_tab() == crate::TAB_SETTINGS);
    st.set_open(true);
    load(ui);
    // New versions since the last time (at most every 6 hours).
    look_again(ui, false);
}
/// Asks the stores what's new. `now`: you tapped the arrow, so also when that was a moment ago.
fn look_again(ui: &AppWindow, now: bool) {
    let (Some(engine), w) = (engine(), ui.as_weak()) else { return };
    if now { ui.global::<StoreState>().set_busy(true); }
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/ext/refresh", Some(json!({ "now": now }))).await.unwrap_or(Value::Null);
        let trouble: Vec<String> = r["trouble"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
        let up = if now { engine.call("GET", "/api/ext", None).await.ok().and_then(|v| v["updates"].as_array().map(Vec::len)).unwrap_or(0) } else { 0 };
        if let Some(t) = trouble.first() { crate::toast(w.clone(), t.clone()); }
        else if now { crate::toast(w.clone(), match up { 0 => "Everything is up to date".into(), 1 => "There's a new version of 1 source".into(), n => format!("There are new versions of {n} sources") }); }
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { if ui.global::<StoreState>().get_open() { load(&ui); } } });
    });
}

fn load(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let st = ui.global::<StoreState>();
    st.set_busy(true);
    let n = with(|x| { x.n += 1; x.n });
    let path = with(|x| format!("/api/ext/list?q={}&lang={}&store={}&adult={}", enc(&st.get_query()), enc(&x.lang), enc(&x.store), st.get_adult() as u8));
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let (l, all) = tokio::join!(engine.call("GET", &path, None), engine.call("GET", "/api/ext", None));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|x| x.n) != n { return; }
            let st = ui.global::<StoreState>();
            st.set_busy(false);
            let all = all.unwrap_or(Value::Null);
            let stores = all["stores"].as_array().cloned().unwrap_or_default();
            st.set_updates(all["updates"].as_array().map_or(0, Vec::len) as i32);
            let one = with(|x| stores.iter().find(|s| s["url"] == x.store.as_str()).map(|v| s(v, "name").to_string()));
            st.set_title(one.unwrap_or_else(|| "Manga sources".into()).into());
            let Ok(l) = l else { return };
            let items = l["items"].as_array().cloned().unwrap_or_default();
            let langs: Vec<String> = l["langs"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            // The list of languages stays as it is while you search.
            with(|x| if x.langs.is_empty() || x.langs.len() < langs.len() { x.langs = langs; });
            let names: Vec<SharedString> = std::iter::once("All".into()).chain(with(|x| x.langs.clone()).iter().map(|l| language(l).into())).collect();
            st.set_langs(ModelRc::from(Rc::new(VecModel::from(names))));
            let h = l["hidden"].as_u64().unwrap_or(0);
            st.set_hidden(if h > 0 { if h == 1 { "1 source with only 18+ content is hidden".into() } else { format!("{h} sources with only 18+ content are hidden") }.into() } else { "".into() });
            st.set_note(if stores.is_empty() { "".into() } else { "Nothing found".into() });
            with(|x| { x.items = items; x.asked.clear(); });
            let rows: Vec<StoreItem> = with(|x| x.items.iter().map(|e| row(e, x.busy.contains(s(e, "pkg")))).collect());
            st.set_items(ModelRc::from(Rc::new(VecModel::from(rows))));
            icons(&ui, 0);
        });
    });
}

fn row(e: &Value, busy: bool) -> StoreItem {
    let mut sub = vec![language(s(e, "lang"))];
    if e["count"].as_u64().unwrap_or(0) > 1 && s(e, "lang") != "all" { sub.push(format!("{} sources", e["count"])); }
    if e["adult"] == 2 { sub.push("18+".into()); } else if e["adult"] == 1 { sub.push("Some 18+".into()); }
    if e["update"] == true { sub.push(format!("{} → {}", s(e, "have"), s(e, "version"))); } else { sub.push(s(e, "version").to_string()); }
    if e["fits"] != true { sub = vec!["Made for an old Mihon".into(), s(e, "version").to_string()]; }
    let state = if busy { "busy" } else if e["update"] == true { "update" } else if e["installed"] == true { "done" } else if e["fits"] != true { "old" } else { "get" };
    StoreItem { key: s(e, "pkg").into(), name: s(e, "name").into(), sub: sub.join(" · ").into(), letter: s(e, "name").chars().next().unwrap_or('?').to_uppercase().to_string().into(), state: state.into(), ..Default::default() }
}

/// Pictures for the rows on the screen.
fn icons(ui: &AppWindow, first: usize) {
    let Some(engine) = engine() else { return };
    let (n, want) = with(|x| {
        let l: Vec<(usize, String)> = (first.saturating_sub(4)..(first + 16).min(x.items.len())).filter(|i| x.asked.insert(*i)).map(|i| (i, s(&x.items[i], "pkg").to_string())).collect();
        (x.n, l)
    });
    if want.is_empty() { return; }
    let (w, px) = (ui.as_weak(), (48.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn(async move {
        let mut set = tokio::task::JoinSet::new();
        for (i, pkg) in want {
            while set.len() >= 6 { set.join_next().await; }
            let (engine, w) = (engine.clone(), w.clone());
            set.spawn(async move {
                let Some(img) = crate::images::load(&engine, &format!("/api/ext/icon/{pkg}"), px, px, crate::images::Slot::Square).await else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if with(|x| x.n) != n { return; }
                    let m = ui.global::<StoreState>().get_items();
                    if let Some(mut r) = m.row_data(i).filter(|r| r.key == pkg.as_str()) { r.image = img.to_image(); r.has_image = true; m.set_row_data(i, r); }
                });
            });
        }
        while set.join_next().await.is_some() {}
    });
}

/// "Paper Lantern installed: it's in Read → Browse", and what came along with it.
pub fn said(v: &Value) -> String {
    let n = v["from_backup"].as_u64().unwrap_or(0);
    let more = match n { 0 => String::new(), 1 => ". One manga from your Mihon backup works again".into(), n => format!(". {n} manga from your Mihon backup work again") };
    if v["updated"] == true { format!("{} updated to {}{more}", s(v, "name"), s(v, "version")) } else { format!("{} installed: see Read → Manga → Browse{more}", s(v, "name")) }
}

fn get(ui: &AppWindow, i: usize) {
    let (Some(engine), Some(e)) = (engine(), with(|x| x.items.get(i).cloned())) else { return };
    let pkg = s(&e, "pkg").to_string();
    if !with(|x| x.busy.insert(pkg.clone())) { return; }
    mark(ui, &pkg);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/ext/install", Some(json!({ "store": e["store"], "pkg": pkg }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            with(|x| {
                x.busy.remove(&pkg);
                if let (Ok(v), Some(it)) = (&r, x.items.iter_mut().find(|e| s(e, "pkg") == pkg)) { it["installed"] = json!(true); it["update"] = json!(false); it["have"] = v["version"].clone(); }
            });
            mark(&ui, &pkg);
            let st = ui.global::<StoreState>();
            match r {
                Ok(v) => { if v["updated"] == true { st.set_updates((st.get_updates() - 1).max(0)); } crate::toast(ui.as_weak(), said(&v)); if ui.get_tab() == crate::TAB_READ { crate::read::refresh(&ui); } }
                Err(e) => crate::toast(ui.as_weak(), crate::manga::plain(&e.to_string())),
            }
        });
    });
}
/// The row of a source shows its state again.
fn mark(ui: &AppWindow, pkg: &str) {
    let m = ui.global::<StoreState>().get_items();
    let Some((i, new)) = with(|x| x.items.iter().position(|e| s(e, "pkg") == pkg).map(|i| (i, row(&x.items[i], x.busy.contains(pkg))))) else { return };
    if let Some(mut r) = m.row_data(i).filter(|r| r.key == pkg) { r.state = new.state; r.sub = new.sub; m.set_row_data(i, r); }
}

pub fn wire(ui: &AppWindow) {
    let st = ui.global::<StoreState>();
    let w = ui.as_weak();
    st.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<StoreState>().set_open(false); ui.invoke_focus_keys(); crate::settings::reload(ui.as_weak()); } });
    let w = ui.as_weak();
    st.on_typed(move |_| {
        let w = w.clone();
        TYPING.with(|t| { let mut t = t.borrow_mut(); let t = t.get_or_insert_with(slint::Timer::default); t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(250), move || { if let Some(ui) = w.upgrade() { load(&ui); } }); });
    });
    let w = ui.as_weak();
    st.on_pick_lang(move |i| { if let Some(ui) = w.upgrade() { ui.global::<StoreState>().set_lang(i); with(|x| x.lang = if i > 0 { x.langs.get(i as usize - 1).cloned().unwrap_or_default() } else { String::new() }); load(&ui); } });
    let w = ui.as_weak();
    st.on_set_adult(move |on| { if let Some(ui) = w.upgrade() { ui.global::<StoreState>().set_adult(on); crate::settings::keep("adult_sources", json!(on)); with(|x| x.langs.clear()); load(&ui); } });
    let w = ui.as_weak();
    st.on_get(move |i| { if let Some(ui) = w.upgrade() { get(&ui, i as usize); } });
    let w = ui.as_weak();
    st.on_open_item(move |i| {
        let (Some(ui), Some(e)) = (w.upgrade(), with(|x| x.items.get(i as usize).cloned())) else { return };
        if e["installed"] == true { ui.global::<StoreState>().set_on_top(false); crate::settings::open_page(&ui, &format!("manga-ext:{}", s(&e, "pkg"))); }
        else if e["fits"] != true { crate::toast(ui.as_weak(), format!("“{}” is made for Mihon's older sources (version {}). Lumen and today's Mihon use {}", s(&e, "name"), s(&e, "lib"), lumen::ext::LIB)); }
        else {
            let l: Vec<String> = e["sources"].as_array().into_iter().flatten().map(|x| format!("{} ({}){}", s(x, "name"), language(s(x, "lang")), if s(x, "base").is_empty() { String::new() } else { format!(", {}", s(x, "base").split("://").last().unwrap_or("").trim_end_matches('/')) })).collect();
            let more = if l.len() > 6 { format!("\nand {} more", l.len() - 6) } else { String::new() };
            crate::backup::ask(&ui, &format!("store-get:{}", s(&e, "pkg")), s(&e, "name"), &format!("{}{more}\n\nVersion {}, from {}", l.iter().take(6).cloned().collect::<Vec<_>>().join("\n"), s(&e, "version"), s(&e, "store_name")), "Install");
        }
    });
    let w = ui.as_weak();
    st.on_update_all(move || { if let Some(ui) = w.upgrade() { update_all(&ui); } });
    let w = ui.as_weak();
    st.on_look_again(move || { if let Some(ui) = w.upgrade() { look_again(&ui, true); } });
    let w = ui.as_weak();
    st.on_add_store(move || { if let Some(ui) = w.upgrade() { crate::connect::open(&ui, ""); } });
    let w = ui.as_weak();
    st.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { icons(&ui, i.max(0) as usize); } });
}

fn update_all(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let st = ui.global::<StoreState>();
    if st.get_updating() { return; }
    st.set_updating(true);
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/ext/update", Some(json!({}))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let st = ui.global::<StoreState>();
            st.set_updating(false);
            let say = match r {
                Ok(v) => { let t: Vec<&str> = v["trouble"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect(); if t.is_empty() { format!("{} updated", if v["done"] == 1 { "1 source".into() } else { format!("{} sources", v["done"]) }) } else { t.join("\n") } }
                Err(e) => crate::manga::plain(&e.to_string()),
            };
            crate::toast(ui.as_weak(), say);
            crate::settings::reload(ui.as_weak());
            if st.get_open() { load(&ui); }
        });
    });
}

// ---------------------------------------------------------------- settings pages

/// Settings → Manga → Manga sources: the stores and what's installed from them.
pub fn rows(d: &Value, ic: &crate::Icons, v: &mut Vec<SetRow>) {
    let list = |k: &str| d[k].as_array().cloned().unwrap_or_default();
    if d["supported"] != true { return; }
    let (stores, mine, up) = (list("stores"), list("installed"), list("updates").len());
    v.push(header("Stores"));
    if up > 0 { v.push(action("store-update", &if up == 1 { "1 update".to_string() } else { format!("{up} updates") }, "New versions of your sources", "Update", false)); }
    for x in &stores { v.push(crate::settings::page_row(&format!("manga-store:{}", s(x, "url")), ic.get_storage(), s(x, "name"), &(if x["count"] == 1 { "1 source".to_string() } else { format!("{} sources", x["count"]) }))); }
    if stores.is_empty() { v.push(info("No stores yet", "With Add a source above, paste the link of a store with sources for Mihon.")); }
    if !mine.is_empty() { v.push(header("Installed from a store")); }
    for x in &mine {
        let mut sub = vec![x["store_name"].as_str().unwrap_or("From a file").to_string(), s(x, "version").to_string()];
        if x["adult"] == 2 { sub.push("18+".into()); }
        if x["missing"] == true { sub = vec!["Its file is gone: install it again from its store".into()]; }
        v.push(crate::settings::page_row(&format!("manga-ext:{}", s(x, "pkg")), ic.get_extension(), s(x, "name"), &sub.join(" · ")));
    }
}

pub async fn fetch(at: &str) -> Value {
    let Some(e) = engine() else { return Value::Null };
    if let Some(url) = at.strip_prefix("manga-store:") { let a = e.call("GET", "/api/ext", None).await.unwrap_or(Value::Null); return a["stores"].as_array().into_iter().flatten().find(|x| x["url"] == url).cloned().unwrap_or(Value::Null); }
    let Some(pkg) = at.strip_prefix("manga-ext:") else { return Value::Null };
    let mut v = match e.call("GET", &format!("/api/ext/pkg/{pkg}"), None).await { Ok(v) => v, Err(_) => return Value::Null };
    let srcs = e.call("GET", "/api/manga/sources", None).await.unwrap_or(Value::Null);
    let mut out = vec![];
    for x in v["sources"].as_array().cloned().unwrap_or_default() {
        let id = format!("x{}", s(&x, "id"));
        let mut o = srcs["sources"].as_array().into_iter().flatten().find(|y| y["id"] == id.as_str()).cloned().unwrap_or(json!({ "id": id, "name": x["name"], "lang": x["lang"] }));
        // (many languages in one file: their settings are the same, the first one's are enough)
        if x["settings"] == true && out.len() < 3 { match e.call("GET", &format!("/api/ext/src/{id}/prefs"), None).await { Ok(p) => o["prefs"] = p["prefs"].clone(), Err(x) => o["trouble"] = json!(crate::manga::plain(&x.to_string())) } }
        out.push(o);
    }
    v["list"] = json!(out);
    v
}

/// One store, or one installed source with its own settings.
pub fn page(at: &str, d: &Value, v: &mut Vec<SetRow>) -> String {
    if let Some(url) = at.strip_prefix("manga-store:") {
        if d.is_null() { v.push(info("This store is gone", "")); return "Store".into(); }
        v.push(action(&format!("store-open:{url}"), "Its sources", &format!("{} to choose from", d["count"]), "Open", false));
        v.push(info("Link", url));
        if !s(d, "site").is_empty() { v.push(info("Website", s(d, "site"))); }
        v.push(action(&format!("store-del:{url}"), "Remove this store", "Sources you installed from it stay, but get no updates", "Remove", true));
        return s(d, "name").to_string();
    }
    let pkg = at.strip_prefix("manga-ext:").unwrap_or("");
    if d.is_null() { v.push(info("This source isn't installed any more", "")); return "Source".into(); }
    let list = d["list"].as_array().cloned().unwrap_or_default();
    for x in &list {
        let id = s(x, "id");
        if list.len() > 1 { v.push(header(&format!("{}, {}", s(x, "name"), language(s(x, "lang"))))); }
        v.push(switch(&format!("manga-src-on:{id}"), "Use this source", "Shown in Browse and searched", x["enabled"] != false));
        v.push(switch(&format!("manga-src-pin:{id}"), "Keep at the top", "First in Browse", x["pinned"] == true));
        if !s(x, "trouble").is_empty() { v.push(info("Its settings can't be shown", s(x, "trouble"))); }
        for p in x["prefs"].as_array().into_iter().flatten() { if let Some(r) = pref(id, p) { v.push(r); } }
        if !s(x, "base").is_empty() { v.push(action(&format!("ext-forget:{id}"), "Forget the site's cookies", &format!("Sign-ins and passed checks for {}", s(x, "base").split("://").last().unwrap_or("").trim_end_matches('/')), "Forget", false)); }
    }
    v.push(header("Its closed box"));
    v.push(info("Cut off from the rest", "It can't open your files, your library or your sign-ins, and can't see other sources. It only learns what you search for, open and fill in here."));
    let hosts: Vec<&str> = d["hosts"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    v.push(info("Sites it went to", &match hosts.len() { 0 => "None yet".to_string(), 1..=12 => hosts.join(", "), n => format!("{}, and {} more", hosts[..12].join(", "), n - 12) }));
    v.push(header("About"));
    v.push(info("Version", &format!("{}, {}", s(d, "version"), d["store_name"].as_str().map(|n| format!("from {n}")).unwrap_or("from a file".into()))));
    let n = d["in_library"].as_u64().unwrap_or(0);
    v.push(action(&format!("ext-del:{pkg}"), "Remove", &match n { 0 => "None of your manga come from it".to_string(), 1 => "One manga in your library comes from it. It stays, but gets no new chapters".into(), n => format!("{n} manga in your library come from it. They stay, but get no new chapters") }, "Remove", true));
    s(d, "name").to_string()
}

/// A setting of the source itself, as a row of Lumen's own.
fn pref(id: &str, p: &Value) -> Option<SetRow> {
    let key = format!("xpref:{id}\n{}", s(p, "key"));
    let (t, sub) = (s(p, "title"), s(p, "sub"));
    let at = |v: &str| p["values"].as_array().and_then(|l| l.iter().position(|x| x == v)).and_then(|i| p["options"][i].as_str()).unwrap_or("").to_string();
    Some(match s(p, "type") {
        "header" => if t.is_empty() { return None } else { header(t) },
        "switch" | "check" => switch(&key, t, sub, p["value"] == true),
        "one" => { let now = at(s(p, "value")); let opts: Vec<String> = p["options"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(); choice_row(&key, t, if sub == now { "" } else { sub }, &now, &opts) }
        "many" => {
            let on: Vec<String> = p["value"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(at).collect();
            action(&key, t, &if on.is_empty() { if sub.is_empty() { "None chosen".to_string() } else { sub.to_string() } } else { on.join(", ") }, "Choose", false)
        }
        "text" => text(&key, t, sub, s(p, "value")),
        "secret" => text(&key, t, if p["has"] == true { "Saved. Type a new one to change it" } else { sub }, ""),
        "button" => action(&key, t, sub, "", false),
        _ => if t.is_empty() && sub.is_empty() { return None } else { info(t, sub) },
    })
}

thread_local! { static MANY: RefCell<Option<(String, String, Vec<(String, String, bool)>)>> = const { RefCell::new(None) }; }

/// A setting of a source changed: tells it, and shows the page again (one can depend on another).
pub fn set_pref(ui: &AppWindow, key: &str, value: Value) {
    let (Some(engine), Some((id, k))) = (engine(), key.strip_prefix("xpref:").and_then(|r| r.split_once('\n')).map(|x| (x.0.to_string(), x.1.to_string()))) else { return };
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        // A choice comes back as what's written on it.
        let mut value = value;
        if let Some(t) = value.as_str().map(String::from) {
            let p = engine.call("GET", &format!("/api/ext/src/{id}/prefs"), None).await.unwrap_or(Value::Null);
            if let Some(p) = p["prefs"].as_array().into_iter().flatten().find(|p| s(p, "key") == k && s(p, "type") == "one") {
                if let Some(i) = p["options"].as_array().and_then(|l| l.iter().position(|x| x == t.as_str())) { value = p["values"][i].clone(); }
            }
        }
        if let Err(e) = engine.call("POST", &format!("/api/ext/src/{id}/prefs"), Some(json!({ "key": k, "value": value }))).await { crate::toast(w.clone(), crate::manga::plain(&e.to_string())); }
        crate::settings::reload(w);
    });
}

/// What the buttons on these pages do. True when it was one of them.
pub fn act(ui: &AppWindow, key: &str) -> bool {
    let Some(engine) = engine() else { return false };
    let go = |ui: &AppWindow, method: &'static str, path: String, body: Value, ok: &'static str, leave: bool| {
        if leave { crate::settings::leave_page(); }
        let w = ui.as_weak();
        let engine = engine.clone();
        crate::rt().spawn(async move {
            if method == "DELETE" { crate::undo::call(w, method, &path, Some(body), move |_| ok.into(), |ui| { crate::settings::reload(ui.as_weak()); crate::read::refresh(ui); }).await; return; }
            crate::toast(w.clone(), match engine.call(method, &path, Some(body)).await { Ok(_) => ok.into(), Err(e) => crate::manga::plain(&e.to_string()) });
            crate::settings::reload(w.clone());
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { crate::read::refresh(&ui); } });
        });
    };
    match key {
        "connect" => { crate::connect::open(ui, ""); return true; }
        "store-update" => { update_all(ui); return true; }
        "store-all" => { open(ui, ""); return true; }
        "xmany-done" => { many_done(ui); return true; }
        _ => {}
    }
    let Some((what, id)) = key.split_once(':') else { return false };
    match what {
        "store-open" => open(ui, id),
        "store-get" => { if let Some(i) = with(|x| x.items.iter().position(|e| s(e, "pkg") == id)) { get(ui, i); } }
        "catalog-del" => go(ui, "DELETE", format!("/api/catalogs/{id}"), Value::Null, "Catalog removed", false),
        "store-del" => go(ui, "DELETE", "/api/ext/stores".into(), json!({ "url": id }), "Store removed", true),
        "ext-del" => go(ui, "DELETE", format!("/api/ext/pkg/{id}"), Value::Null, "Source removed", true),
        "ext-forget" => go(ui, "POST", format!("/api/ext/src/{id}/forget"), json!({}), "Forgotten", false),
        "xpref" => {
            // A list to choose several from, or a button of the source's own.
            let Some((src, k)) = id.split_once('\n').map(|x| (x.0.to_string(), x.1.to_string())) else { return true };
            let (w, engine) = (ui.as_weak(), engine.clone());
            crate::rt().spawn(async move {
                let p = engine.call("GET", &format!("/api/ext/src/{src}/prefs"), None).await.unwrap_or(Value::Null);
                let Some(p) = p["prefs"].as_array().into_iter().flatten().find(|p| s(p, "key") == k).cloned() else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if s(&p, "type") != "many" { set_pref(&ui, &format!("xpref:{src}\n{k}"), Value::Null); return; }
                    let on: Vec<&str> = p["value"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                    let l: Vec<(String, String, bool)> = p["values"].as_array().into_iter().flatten().enumerate().map(|(i, v)| { let v = v.as_str().unwrap_or("").to_string(); (v.clone(), p["options"][i].as_str().unwrap_or("").to_string(), on.contains(&v.as_str())) }).collect();
                    MANY.with(|m| *m.borrow_mut() = Some((format!("xpref:{src}\n{k}"), s(&p, "title").to_string(), l)));
                    crate::settings::push_page(&ui, "manga-many");
                });
            });
        }
        _ => return false,
    }
    true
}

pub fn many_rows(v: &mut Vec<SetRow>) -> String {
    MANY.with(|m| match &*m.borrow() { Some((_, t, l)) => { for (i, x) in l.iter().enumerate() { v.push(switch(&format!("xmany:{i}"), &x.1, "", x.2)); } t.clone() } None => String::new() })
}
pub fn many_set(ui: &AppWindow, i: usize, on: bool) {
    MANY.with(|m| if let Some((_, _, l)) = &mut *m.borrow_mut() { if let Some(x) = l.get_mut(i) { x.2 = on; } });
    many_done(ui);
}
fn many_done(ui: &AppWindow) {
    let Some((key, v)) = MANY.with(|m| m.borrow().as_ref().map(|(k, _, l)| (k.clone(), l.iter().filter(|x| x.2).map(|x| json!(x.0)).collect::<Vec<_>>()))) else { return };
    set_pref(ui, &key, json!(v));
}
