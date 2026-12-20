//! The desktop app: Lumen's own window (Windows' built-in WebView2 / WebKitGTK on Linux),
//! a tray icon, close-to-tray, and a single running copy.
use crate::Ready;
use std::sync::Mutex;
use tao::{
    dpi::LogicalSize,
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Icon, WindowBuilder},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use wry::{NewWindowResponse, WebViewBuilder};

enum UserEvent {
    Server(Ready),
    Show,
    /// Open a site in its own window so you can pass its "are you human?" check.
    Solve(String),
    SolveUa(String),
    Tray(TrayIconEvent),
    Menu(MenuEvent),
}

const LOADING: &str = r##"<!doctype html><html><body style="margin:0;height:100vh;display:grid;place-items:center;background:#0d1015;color:#e8eaed;font:16px system-ui,Segoe UI,sans-serif">
<div style="text-align:center"><svg width="72" viewBox="0 0 512 512"><circle cx="256" cy="256" r="150" fill="#f5b041"/><path d="M226 186v140l110-70z" fill="#0d1015"/></svg>
<div style="margin-top:14px;opacity:.75">Starting Lumen…</div><div style="margin-top:6px;font-size:13px;opacity:.45">The first start unpacks the built-in tools and takes a few seconds.</div></div></body></html>"##;

/// The Lumen logo drawn at any size: amber disc with a dark play triangle.
fn logo_rgba(n: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    let c = n as f32 / 2.0;
    let r = n as f32 * 0.47;
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
            let alpha = ((r - d) + 0.5).clamp(0.0, 1.0);
            // Play triangle: points (0.40,0.30) (0.40,0.70) (0.72,0.50) in unit space.
            let (u, v) = (fx / n as f32, fy / n as f32);
            let in_tri = u >= 0.40 && u <= 0.72 && (v - 0.5).abs() <= (0.72 - u) * (0.20 / 0.32);
            let (r8, g8, b8) = if in_tri { (13, 16, 21) } else { (245, 176, 65) };
            px.extend_from_slice(&[r8, g8, b8, (alpha * 255.0) as u8]);
        }
    }
    px
}

/// Ask the already-running Lumen to show its window.
fn poke_existing(url: &str) {
    use std::io::Write;
    let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse::<u16>().ok()).unwrap_or(8686);
    if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
        let _ = write!(s, "POST /api/app/show HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = s.flush();
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn is_lumen_url(url: &str) -> bool {
    url.starts_with("http://localhost:") || url.starts_with("http://127.0.0.1:") || url.starts_with("http://[::1]:")
        || url.starts_with("data:") || url.starts_with("about:")
}

pub fn run(rt: tokio::runtime::Runtime) -> anyhow::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // The server runs on its own thread; it reports back when it's ready (or already running).
    {
        let p = Mutex::new(proxy.clone());
        std::thread::spawn(move || {
            let _ = rt.block_on(crate::server(Box::new(move |r| {
                let _ = p.lock().unwrap().send_event(UserEvent::Server(r));
            })));
            // Keep the runtime (downloads, torrents) alive for as long as the window lives.
            loop { std::thread::park(); }
        });
    }
    {
        let p: Mutex<EventLoopProxy<UserEvent>> = Mutex::new(proxy.clone());
        let _ = crate::SHOW_WINDOW.set(Box::new(move || { let _ = p.lock().unwrap().send_event(UserEvent::Show); }));
    }
    {
        let p: Mutex<EventLoopProxy<UserEvent>> = Mutex::new(proxy.clone());
        let _ = crate::SOLVE_SITE.set(Box::new(move |u: String| { let _ = p.lock().unwrap().send_event(UserEvent::Solve(u)); }));
    }
    {
        let p = Mutex::new(proxy.clone());
        TrayIconEvent::set_event_handler(Some(move |e| { let _ = p.lock().unwrap().send_event(UserEvent::Tray(e)); }));
        let p = Mutex::new(proxy.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| { let _ = p.lock().unwrap().send_event(UserEvent::Menu(e)); })));
    }

    let icon = Icon::from_rgba(logo_rgba(64), 64, 64).ok();
    let window = WindowBuilder::new()
        .with_title("Lumen")
        .with_inner_size(LogicalSize::new(1320.0, 840.0))
        .with_min_inner_size(LogicalSize::new(420.0, 560.0))
        .with_window_icon(icon)
        .build(&event_loop)?;

    let builder = WebViewBuilder::new()
        .with_html(LOADING)
        .with_clipboard(true)
        .with_devtools(cfg!(debug_assertions))
        .with_background_color((13, 16, 21, 255))
        // Links to other websites open in your normal browser, never inside Lumen.
        .with_new_window_req_handler(|url, _| {
            if !is_lumen_url(&url) { let _ = open::that(&url); }
            NewWindowResponse::Deny
        })
        .with_navigation_handler(|url| {
            if is_lumen_url(&url) { true } else { let _ = open::that(&url); false }
        });

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let webview = builder.build(&window)?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().expect("gtk window"))?
    };

    let open_item = MenuItem::new("Open Lumen", true, None);
    let quit_item = MenuItem::new("Quit Lumen", true, None);
    let mut tray = None;
    // The "pass the check" window, while it's open: (window, webview, site address, browser identity).
    let mut solve: Option<(tao::window::Window, wry::WebView, String, String)> = None;
    let ua_proxy = Mutex::new(proxy.clone());
    let ua_proxy = std::sync::Arc::new(ua_proxy);

    event_loop.run(move |event, target, control_flow| {
        *control_flow = if solve.is_some() {
            ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(1000))
        } else { ControlFlow::Wait };
        // Has the site handed out its "you passed" cookie yet? Then keep the cookies and close.
        let mut finish_solve = |solve: &mut Option<(tao::window::Window, wry::WebView, String, String)>, closing: bool| -> bool {
            let Some((_, wv, url, ua)) = solve.as_ref() else { return false };
            let cookies: Vec<(String, String)> = wv.cookies_for_url(url).unwrap_or_default().iter().map(|c| (c.name().to_string(), c.value().to_string())).collect();
            let passed = cookies.iter().any(|c| c.0 == "cf_clearance");
            if passed || (closing && !cookies.is_empty()) {
                let ua = if ua.is_empty() { crate::msrc::UA.to_string() } else { ua.clone() };
                crate::msrc::site_passed(url, cookies, &ua);
            }
            if passed || closing { solve.take(); true } else { false }
        };
        let show = |w: &tao::window::Window| {
            w.set_visible(true);
            w.set_minimized(false);
            w.set_focus();
        };
        match event {
            Event::NewEvents(StartCause::Init) => {
                let menu = Menu::new();
                let _ = menu.append_items(&[&open_item, &PredefinedMenuItem::separator(), &quit_item]);
                tray = tray_icon::Icon::from_rgba(logo_rgba(32), 32, 32).ok().and_then(|i| {
                    TrayIconBuilder::new()
                        .with_icon(i)
                        .with_tooltip("Lumen")
                        .with_menu(Box::new(menu))
                        .with_menu_on_left_click(false)
                        .build()
                        .ok()
                });
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if finish_solve(&mut solve, false) { show(&window); }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if solve.as_ref().is_some_and(|s| s.0.id() == window_id) => {
                finish_solve(&mut solve, true);
                show(&window);
            }
            Event::UserEvent(UserEvent::SolveUa(ua)) => {
                if let Some(s) = solve.as_mut() { s.3 = ua; }
            }
            Event::UserEvent(UserEvent::Solve(url)) => {
                if let Some(s) = solve.as_ref() {
                    let _ = s.1.load_url(&url);
                    s.0.set_focus();
                    if let Some(s) = solve.as_mut() { s.2 = url; }
                } else if let Ok(w) = WindowBuilder::new()
                    .with_title(format!("Pass the check — {}", crate::msrc::host_of(&url)))
                    .with_inner_size(LogicalSize::new(900.0, 760.0))
                    .with_window_icon(Icon::from_rgba(logo_rgba(64), 64, 64).ok())
                    .build(target)
                {
                    let p = ua_proxy.clone();
                    let b = WebViewBuilder::new()
                        .with_url(&url)
                        .with_initialization_script("window.addEventListener('DOMContentLoaded',()=>{try{window.ipc.postMessage(navigator.userAgent)}catch(e){}})")
                        .with_ipc_handler(move |req| { let _ = p.lock().unwrap().send_event(UserEvent::SolveUa(req.body().clone())); })
                        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny);
                    #[cfg(any(target_os = "windows", target_os = "macos"))]
                    let wv = b.build(&w);
                    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                    let wv = {
                        use tao::platform::unix::WindowExtUnix;
                        use wry::WebViewBuilderExtUnix;
                        b.build_gtk(w.default_vbox().expect("gtk window"))
                    };
                    if let Ok(wv) = wv {
                        solve = Some((w, wv, url, String::new()));
                        *control_flow = ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(1000));
                    }
                }
            }
            // Closing the window keeps Lumen running in the tray (downloads continue).
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if tray.is_some() {
                    window.set_visible(false);
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::Server(Ready::Url(u))) => {
                let _ = webview.load_url(&u);
            }
            Event::UserEvent(UserEvent::Server(Ready::Busy(u))) => {
                poke_existing(&u);
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::Server(Ready::Failed(e))) => {
                let msg = e.replace('<', "&lt;");
                let _ = webview.load_html(&format!(
                    "<body style='background:#0d1015;color:#e8eaed;font:15px system-ui;padding:40px'><h2>Lumen couldn't start</h2><pre style='white-space:pre-wrap;color:#f06a6a'>{msg}</pre></body>"
                ));
            }
            Event::UserEvent(UserEvent::Show) => show(&window),
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }))
            | Event::UserEvent(UserEvent::Tray(TrayIconEvent::DoubleClick { .. })) => show(&window),
            Event::UserEvent(UserEvent::Menu(e)) => {
                if e.id == *open_item.id() {
                    show(&window);
                } else if e.id == *quit_item.id() {
                    tray.take();
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}
