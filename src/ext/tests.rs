//! With a pretend phone: a "source file" here is a piece of JSON that says what the real one would.
use super::*;
use axum::routing::any;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const KEY: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";
const OTHER: &str = "bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22";
pub(crate) type Asked = Arc<Mutex<Vec<Value>>>;

fn answer(q: &Value) -> (Value, Vec<u8>) {
    let apk = || -> Option<Value> { serde_json::from_slice(&std::fs::read(q["path"].as_str()?).ok()?).ok() };
    let none = vec![];
    let v = match q["op"].as_str().unwrap_or("") {
        "read" => match apk() { Some(a) => a, None => json!({ "error": "That isn't an Android app file (.apk), or it's damaged" }) },
        "sources" => match apk() { Some(a) if a["broken"] == true => json!({ "error": "This source needs something Lumen doesn't have (x)" }), Some(a) => json!({ "sources": a["sources"] }), None => json!({ "error": "gone" }) },
        "browse" if q["q"] == "check" => json!({ "error": "site.example wants to check that you're a person", "check": "https://site.example/list" }),
        "browse" => json!({ "next": true, "items": [{ "url": "/m/one", "title": "One", "cover": "https://site.example/one.jpg", "memo": "{\"a\":1}" }, { "url": "", "title": "broken" }] }),
        "manga" => json!({ "manga": { "title": "One", "author": "Mina", "artist": "", "about": "About one", "genres": ["Night"], "status": 1, "cover": "https://site.example/one.jpg", "memo": "" },
            "chapters": [{ "url": "/m/one/1", "name": "Chapter 1", "number": 1.0, "date": 1700000000, "scanlator": "T", "memo": "{\"k\":\"k1\"}" }, { "url": "/m/one/2", "name": "Chapter 2", "number": -1.0, "date": 0, "scanlator": "", "memo": "" }, { "url": "/m/one/1", "name": "twice", "number": 1.0 }] }),
        "pages" => json!({ "pages": [{ "url": "https://site.example/p/1", "image": "" }, { "url": "", "image": "https://site.example/2.png" }] }),
        "image" => return (json!({ "type": "image/png" }), [&b"\x89PNG\r\n\x1a\n"[..], q.to_string().as_bytes()].concat()),
        "address" => json!({ "url": "https://site.example/m/one" }),
        _ => json!({ "error": "unknown" }),
    };
    (v, none)
}

/// One pretend phone for all tests (there's only one per Lumen).
pub(crate) fn phone() -> Asked {
    static P: OnceLock<Asked> = OnceLock::new();
    P.get_or_init(|| {
        let asked: Asked = Default::default();
        let sock = std::env::temp_dir().join(format!("lumen-ext-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let (a, s) = (asked.clone(), sock.clone());
        let started = AtomicBool::new(false);
        set_host(Host { socket: sock, stop: Box::new(|| {}), start: Box::new(move || {
            if started.swap(true, Relaxed) { return true; }
            let (a, s) = (a.clone(), s.clone());
            // It takes a moment to start, like the real one.
            std::thread::spawn(move || tokio::runtime::Runtime::new().unwrap().block_on(async move {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let l = tokio::net::UnixListener::bind(&s).unwrap();
                loop {
                    let (mut c, _) = l.accept().await.unwrap();
                    let a = a.clone();
                    tokio::spawn(async move {
                        let n = c.read_u32().await.unwrap() as usize;
                        let mut b = vec![0; n];
                        c.read_exact(&mut b).await.unwrap();
                        let q: Value = serde_json::from_slice(&b).unwrap();
                        let (v, pic) = answer(&q);
                        a.lock().push(q);
                        let j = v.to_string().into_bytes();
                        c.write_u32(j.len() as u32).await.unwrap(); c.write_all(&j).await.unwrap();
                        c.write_u32(pic.len() as u32).await.unwrap(); c.write_all(&pic).await.unwrap();
                    });
                }
            }));
            true
        }) });
        asked
    }).clone()
}

fn apk(pkg: &str, code: i64, key: &str, id: &str) -> Value {
    json!({ "pkg": pkg, "name": "Lantern", "version": format!("1.6.{code}"), "code": code, "lib": "1.6", "fits": true, "adult": 0, "keys": [key],
        "sources": [{ "id": id, "name": "Lantern", "lang": "en", "base": "https://site.example", "latest": false, "settings": true }] })
}

/// A web server with these files; its address.
pub(crate) async fn serve(files: HashMap<String, Vec<u8>>) -> (String, Arc<Mutex<HashMap<String, Vec<u8>>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let f = Arc::new(Mutex::new(files));
    let f2 = f.clone();
    let r = Router::new().fallback(any(move |u: axum::http::Uri| { let f = f2.clone(); async move { match f.lock().get(u.path()) { Some(b) => b.clone().into_response(), None => StatusCode::NOT_FOUND.into_response() } } }));
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    (base, f)
}
pub(crate) fn old_store(pkg: &str, code: i64, key: &str, id: &str) -> HashMap<String, Vec<u8>> {
    HashMap::from([
        ("/s/index.min.json".to_string(), json!([{ "name": "Tachiyomi: Lantern", "pkg": pkg, "apk": "lantern.apk", "lang": "en", "code": code, "version": format!("1.6.{code}"), "nsfw": 0, "sources": [{ "id": id, "name": "Lantern", "lang": "en", "baseUrl": "https://site.example" }] },
            { "name": "Tachiyomi: Dusty", "pkg": "a.dusty", "apk": "dusty.apk", "lang": "en", "code": 9, "version": "1.4.9", "nsfw": 0, "sources": [] },
            { "name": "Tachiyomi: Midnight", "pkg": "a.midnight", "apk": "midnight.apk", "lang": "fr", "code": 9, "version": "1.6.9", "nsfw": 1, "sources": [] },
            { "name": "Tachiyomi: Climber", "pkg": "a.climber", "apk": "../../x.apk", "lang": "fr", "code": 9, "version": "1.6.9", "nsfw": 0, "sources": [] }]).to_string().into_bytes()),
        ("/s/repo.json".into(), json!({ "meta": { "name": "Lantern Store", "shortName": "L", "website": "https://x", "signingKeyFingerprint": KEY } }).to_string().into_bytes()),
        ("/s/apk/lantern.apk".into(), apk(pkg, code, key, id).to_string().into_bytes()),
        ("/s/icon/".to_string() + pkg + ".png", b"\x89PNG\r\n\x1a\nicon".to_vec()),
    ])
}

#[test]
fn links() {
    assert_eq!(store_link("tachiyomi://add-repo?url=https%3A%2F%2Fa.example%2Findex.min.json"), ["https://a.example/index.min.json"]);
    assert_eq!(store_link("mihon://extension-store/add?url=https://a.example/index.pb"), ["https://a.example/index.pb"]);
    assert_eq!(store_link("https://github.com/me/mine/blob/repo/index.min.json"), ["https://raw.githubusercontent.com/me/mine/repo/index.min.json"]);
    assert_eq!(store_link("https://github.com/me/mine")[0], "https://raw.githubusercontent.com/me/mine/repo/index.pb");
    assert!(store_link("ftp://x/y").is_empty() && store_link("hello").is_empty());
    assert!(looks_like_store("https://a.example/index.pb?x=1") && looks_like_store("tachiyomi://add-repo?url=x") && !looks_like_store("https://a.example/manifest.json"));
}

#[test]
fn new_form() {
    fn vint(mut n: u64) -> Vec<u8> { let mut o = vec![]; loop { let b = (n & 127) as u8; n >>= 7; o.push(b | if n > 0 { 128 } else { 0 }); if n == 0 { return o; } } }
    fn num(f: u64, v: u64) -> Vec<u8> { [vint(f << 3), vint(v)].concat() }
    fn txt(f: u64, v: &[u8]) -> Vec<u8> { [vint(f << 3 | 2), vint(v.len() as u64), v.to_vec()].concat() }
    let src = [num(1, 9_000_000_000_000_000_001), txt(2, b"Lantern"), txt(3, b"mul"), txt(4, b"https://site.example")].concat();
    let ext = [txt(1, b"Lantern"), txt(2, b"a.lantern"), txt(3, &[txt(1, b"https://x/l.apk"), txt(2, b"https://x/l.png")].concat()), txt(4, b"1.6"), num(5, 12), txt(6, b"1.6.12"), num(7, 3), txt(8, &src)].concat();
    let (s, more) = from_pb(&[txt(1, b"Store"), txt(2, b"S"), txt(3, KEY.as_bytes()), txt(4, &txt(1, b"https://me")), txt(101, &txt(1, &ext))].concat()).unwrap();
    assert_eq!((s.name.as_str(), s.key.as_str(), s.site.as_str(), more.as_str()), ("Store", KEY, "https://me", ""));
    let e = &s.list[0];
    assert_eq!((e["pkg"].as_str(), e["apk"].as_str(), e["code"].as_i64(), e["adult"].as_i64(), e["lang"].as_str()), (Some("a.lantern"), Some("https://x/l.apk"), Some(12), Some(2), Some("all")));
    assert_eq!(e["sources"][0]["id"], "9000000000000000001"); // (too big for a JavaScript number: kept as text)
    assert!(from_pb(b"hello there").is_err());
}

#[tokio::test]
async fn install_update_and_read() {
    let asked = phone();
    let app = crate::test_app();
    let (base, files) = serve(old_store("a.lantern", 3, KEY, "2001")).await;
    // a web page, something else, and the store
    files.lock().insert("/page.html".into(), b"<html>".to_vec());
    files.lock().insert("/s/other.json".into(), b"{\"a\":1}".to_vec());
    assert!(read_store(&format!("{base}/page.html")).await.unwrap_err().to_string().contains("web page"));
    assert!(read_store(&format!("{base}/s/other.json")).await.is_err() && read_store(&format!("{base}/nothing")).await.is_err());
    let s = read_store(&format!("{base}/s/index.min.json")).await.unwrap();
    assert_eq!((s.name.as_str(), s.list.len()), ("Lantern Store", 3), "a file outside the store's folder isn't listed");
    save_store(&app, &s);
    let e = |n: &str| s.list.iter().find(|e| e["name"] == n).unwrap().clone();
    assert!(install(&app, &e("Dusty"), &s).await.unwrap_err().to_string().contains("another version of Mihon"));
    let r = install(&app, &e("Lantern"), &s).await.unwrap();
    assert_eq!((r["version"].as_str(), r["updated"].as_bool()), (Some("1.6.3"), Some(false)));
    assert!(std::fs::metadata(file(&app, "a.lantern")).unwrap().permissions().readonly());
    let src = crate::manga::get_source(&app, "x2001").unwrap();
    assert!(is(&src) && src.base == "https://site.example" && !src.has_latest);

    // the store has a newer one: an update, but only when the same people signed it
    let mut newer = old_store("a.lantern", 4, OTHER, "2001");
    files.lock().extend(newer.drain());
    assert!(refresh_stores(&app, 0).await.is_empty());
    let up = updates(&app);
    assert_eq!(up.len(), 1);
    assert!(install(&app, &up[0].0, &up[0].1).await.unwrap_err().to_string().contains("isn't signed by the store"));
    let mut broken = apk("a.lantern", 4, KEY, "2001");
    broken["broken"] = json!(true);
    files.lock().insert("/s/apk/lantern.apk".into(), broken.to_string().into_bytes());
    assert!(install(&app, &up[0].0, &up[0].1).await.unwrap_err().to_string().contains("doesn't work in Lumen"));
    assert_eq!(installed(&app)["a.lantern"].code, 3, "the version you had stays");
    assert!(std::fs::read_to_string(file(&app, "a.lantern")).unwrap().contains("1.6.3"));
    files.lock().insert("/s/apk/lantern.apk".into(), apk("a.lantern", 4, KEY, "2001").to_string().into_bytes());
    assert_eq!(install(&app, &up[0].0, &up[0].1).await.unwrap()["updated"], true);
    assert!(updates(&app).is_empty());
    // the store suddenly signs with another key: the old list stays
    files.lock().insert("/s/repo.json".into(), json!({ "meta": { "name": "Lantern Store", "signingKeyFingerprint": OTHER } }).to_string().into_bytes());
    assert!(refresh_stores(&app, 0).await[0].contains("another key"));

    // browsing, opening, chapters, pages, pictures
    let src = crate::manga::get_source(&app, "x2001").unwrap();
    let (cards, next) = browse(&app, &src, "popular", "", 1, &Value::Null).await.unwrap();
    assert_eq!((cards.len(), cards[0].url.as_str(), next), (1, "x2001:/m/one", true));
    let e = browse(&app, &src, "search", "check", 1, &Value::Null).await.unwrap_err();
    assert!(e.to_string().contains("[check:https://site.example/list]"), "{e}");
    let id = crate::manga::open(&app, &src.id, &cards[0].url, &cards[0].title, &cards[0].cover).unwrap();
    assert_eq!(crate::manga::refresh(&app, id, true, true).await.unwrap().total, 2);
    let q = asked.lock().iter().rev().find(|q| q["op"] == "manga").cloned().unwrap();
    assert_eq!((q["url"].as_str(), q["memo"].as_str(), q["id"].as_str()), (Some("/m/one"), Some("{\"a\":1}"), Some("2001")), "the source gets its own address and note back");
    let ch = q_rows(&app, "SELECT url, title, chap_num FROM items WHERE source_id=?1 ORDER BY idx", &[&id], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<f64>>(2)?])));
    assert_eq!(ch, vec![json!(["x2001:/m/one/1", "Chapter 1", 1.0]), json!(["x2001:/m/one/2", "Chapter 2", 2.0])]);
    let p = pages(&app, &src, "x2001:/m/one/1").await.unwrap();
    let q = asked.lock().iter().rev().find(|q| q["op"] == "pages").cloned().unwrap();
    assert_eq!((p.len(), q["url"].as_str(), q["memo"].as_str(), q["name"].as_str()), (2, Some("/m/one/1"), Some("{\"k\":\"k1\"}"), Some("Chapter 1")));
    let (b, mime) = picture(&src, &p[0]).await.unwrap();
    assert!(mime == "image/png" && String::from_utf8_lossy(&b).contains("https://site.example/p/1"));
    assert!(String::from_utf8_lossy(&picture(&src, "https://site.example/one.jpg").await.unwrap().0).contains("\"cover\":\"https://site.example/one.jpg\""));
    assert_eq!(address(&app, &src, Some("x2001:/m/one"), None).await.unwrap(), "https://site.example/m/one");

    // a backup put back on a new phone: the list is there, the files aren't
    let f = file(&app, "a.lantern");
    std::fs::remove_file(&f).unwrap();
    assert_eq!(bring_back(&app).await, 1);
    assert!(f.exists() && bring_back(&app).await == 0);
}

#[tokio::test]
async fn from_a_mihon_backup() {
    phone();
    let app = crate::test_app();
    let id = crate::manga::open(&app, "", "mihon:Lantern:/m/one", "One", "").unwrap();
    exec(&app, "UPDATE sources SET in_library=1 WHERE id=?1", &[&id]);
    exec(&app, "INSERT INTO xmemo(url, memo) VALUES('mihon:Lantern:/m/one', '3001')", &[]);
    exec(&app, "INSERT INTO items(source_id, url, title, idx, added_at, section, preset, watched) VALUES(?1, 'mihon:Lantern:/m/one/1', 'Chapter 1', 0, 0, 'manga', 'msrc', 1)", &[&id]);
    // the same name, but another number (another language): not this one
    let f = app.data.join("b.apk");
    std::fs::write(&f, apk("b.lantern", 1, OTHER, "3002").to_string()).unwrap();
    assert_eq!(place(&app, &f, None, None, "").await.unwrap()["from_backup"], 0);
    std::fs::write(&f, apk("c.lantern", 1, OTHER, "3001").to_string()).unwrap();
    assert_eq!(place(&app, &f, None, None, "").await.unwrap()["from_backup"], 1);
    crate::manga::refresh(&app, id, true, true).await.unwrap();
    let ch = q_rows(&app, "SELECT url, watched FROM items WHERE source_id=?1 ORDER BY idx", &[&id], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?])));
    assert_eq!(ch, vec![json!(["x3001:/m/one/1", 1]), json!(["x3001:/m/one/2", 0])], "what was read stays read");
}
