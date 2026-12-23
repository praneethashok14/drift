//! Web pages rendered by Servo (https://servo.org), an independent web engine written in
//! Rust. Each page gets a Servo WebView that renders offscreen; Drift copies its frames
//! into the page panes it paints, so Drift's own UI (sidebar, menus, find bar) simply
//! draws on top. Mouse and keyboard input reaches pages through Drift.
//! See webtab.rs for the browser side.

use crate::browser::{Btn, CursorKind, Mods, K};
use crate::webtab::{WebCmd, WebEvt, WebInput, WebSlot};
use servo::{
    Code, Cursor, DeviceIntPoint, DeviceIntRect, DeviceIntSize, DevicePoint, EventLoopWaker, InputEvent, JSValue, Key, KeyState, KeyboardEvent, LoadStatus,
    Location, Modifiers, MouseButton, MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, NamedKey, RenderingContext, Servo,
    ServoBuilder, UserContentManager, UserScript, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint, WheelDelta, WheelEvent,
    WheelMode,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use tiny_skia::Pixmap;
use winit::dpi::PhysicalSize;

/// Runs in every page before its own scripts.
const PAGE_JS: &str = r#"(() => {
  if (window.__drift) return; window.__drift = true;
  // Servo writes an inline <svg>'s namespace twice when an xmlns attribute is present,
  // and the SVG then fails to draw (Google's logo, many icons): drop the attribute.
  const strip = (e) => { for (const a of Array.from(e.attributes)) if (a.localName === 'xmlns' || a.name === 'xmlns') e.removeAttributeNS(a.namespaceURI, a.localName); };
  const fix = (n) => { if (n.nodeType !== 1) return; if (n.localName === 'svg') strip(n); if (n.querySelectorAll) for (const s of n.querySelectorAll('svg')) strip(s); };
  new MutationObserver((ms) => { for (const m of ms) for (const n of m.addedNodes) fix(n); }).observe(document, { childList: true, subtree: true });
  document.addEventListener('DOMContentLoaded', () => fix(document.documentElement));
})();"#;

/// Asks the page for its icon (Drift fetches and shows it in the sidebar).
/// Spots Servo's own error pages (resources neterror.html and badcert.html), so Drift can
/// show its error pages instead. Returns "net\n<reason>", "cert\n<reason>" or "".
const ERR_JS: &str = r#"(() => {
  const b = document.body, t = document.title;
  if (!b) return '';
  const pre = 'Could not load the requested page: ';
  if (t === 'Error loading page' && b.children.length === 1 && b.firstElementChild.tagName === 'P') {
    const s = b.textContent.trim();
    if (s.startsWith(pre)) return 'net\n' + s.slice(pre.length);
  }
  const allow = document.getElementById('allow'), bytes = document.getElementById('bytes');
  if (t === 'Certificate error' && allow && bytes) {
    const p = b.querySelector('p');
    return 'cert\n' + (p ? p.textContent.trim() : '');
  }
  return '';
})()"#;

/// Titles of Servo's error pages, kept out of the tab title.
const SERVO_ERROR_TITLES: [&str; 2] = ["Error loading page", "Certificate error"];

const ICON_JS: &str = r#"(() => { const l = document.querySelector('link[rel~="icon" i]:not([href$=".svg"]), link[rel="shortcut icon" i]'); return l ? l.href : location.origin + '/favicon.ico'; })()"#;

struct View {
    wv: WebView,
    ctx: Rc<dyn RenderingContext>,
    win: Option<u64>,
    /// Physical size of the rendering context.
    size: (u32, u32),
    scale: f32,
    visible: bool,
    /// Where the view was last drawn in its window (logical px), for input.
    origin: (f32, f32),
}

/// Servo calls this from its threads when it has work for the main thread.
struct Wake(crate::page::Waker);

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Wake(self.0.clone()))
    }
    fn wake(&self) {
        (self.0)();
    }
}

/// Receives what Servo reports about the pages, on the main thread.
struct Delegate {
    tx: Sender<(u64, WebEvt)>,
    /// Servo's WebView ids → Drift page ids.
    ids: RefCell<HashMap<servo::WebViewId, u64>>,
    /// Pages with a new frame to copy.
    dirty: RefCell<HashSet<u64>>,
    /// Pages whose icon should be looked up now that they've loaded.
    want_icon: RefCell<HashSet<u64>>,
    /// Views opened by pages (window.open, target=_blank) waiting for their address,
    /// with the page that opened them.
    popups: RefCell<Vec<(WebView, Rc<dyn RenderingContext>, Option<u64>)>>,
    /// Loads Drift fetches itself (sites the user chose to continue to despite a
    /// certificate problem, which Servo's network code won't open), by number.
    loads: RefCell<HashMap<u64, servo::WebResourceLoad>>,
    next_load: std::cell::Cell<u64>,
    fetched: Sender<(u64, Result<crate::net::Response, String>)>,
    wake: crate::page::Waker,
}

impl Delegate {
    fn pid(&self, wv: &WebView) -> Option<u64> {
        self.ids.borrow().get(&wv.id()).copied()
    }
    fn send(&self, wv: &WebView, e: WebEvt) {
        if let Some(pid) = self.pid(wv) {
            if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                eprintln!("web view {pid}: {e:?}");
            }
            let _ = self.tx.send((pid, e));
        }
    }
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, wv: WebView) {
        if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
            eprintln!("frame ready {:?}", self.pid(&wv));
        }
        if let Some(pid) = self.pid(&wv) {
            self.dirty.borrow_mut().insert(pid);
        }
    }
    fn notify_url_changed(&self, wv: WebView, url: url::Url) {
        // a page-opened window: hand its address to Drift as a new tab
        let popup = self.popups.borrow().iter().position(|(p, _, _)| p.id() == wv.id());
        if let Some(i) = popup {
            let u = url.to_string();
            if u != "about:blank" {
                let (_, _, opener) = self.popups.borrow_mut().remove(i);
                if let Some(pid) = opener.or_else(|| self.ids.borrow().values().next().copied()) {
                    let _ = self.tx.send((pid, WebEvt::NewWindow(u)));
                }
            }
            return;
        }
        self.send(&wv, WebEvt::Url(url.to_string()));
    }
    fn notify_page_title_changed(&self, wv: WebView, title: Option<String>) {
        let title = title.unwrap_or_default();
        if SERVO_ERROR_TITLES.contains(&title.as_str()) {
            return;
        }
        self.send(&wv, WebEvt::Title(title));
    }
    fn notify_status_text_changed(&self, wv: WebView, status: Option<String>) {
        self.send(&wv, WebEvt::Status(status.filter(|s| !s.is_empty())));
    }
    fn notify_load_status_changed(&self, wv: WebView, status: LoadStatus) {
        let url = wv.url().map(|u| u.to_string()).unwrap_or_default();
        match status {
            LoadStatus::Started => self.send(&wv, WebEvt::Started(url)),
            LoadStatus::Complete => {
                if let Some(pid) = self.pid(&wv) {
                    self.want_icon.borrow_mut().insert(pid);
                }
                self.send(&wv, WebEvt::Finished(url));
            }
            _ => {}
        }
    }
    fn notify_cursor_changed(&self, wv: WebView, cursor: Cursor) {
        let c = match cursor {
            Cursor::Pointer => CursorKind::Pointer,
            Cursor::Text | Cursor::VerticalText => CursorKind::Text,
            Cursor::EResize | Cursor::WResize | Cursor::EwResize | Cursor::ColResize => CursorKind::ResizeH,
            Cursor::Grab | Cursor::Grabbing | Cursor::Move => CursorKind::Grab,
            _ => CursorKind::Default,
        };
        self.send(&wv, WebEvt::Cursor(c));
    }
    fn load_web_resource(&self, _wv: WebView, load: servo::WebResourceLoad) {
        // Servo's own TLS check knows nothing of the user's "continue anyway" choice
        // (and its page's button for it doesn't get through), so for those sites only,
        // Drift fetches the page itself; its network code honours the exception.
        let u = &load.request.url;
        let host = u.host_str().unwrap_or("").to_string();
        if u.scheme() != "https" || !crate::net::cert_allowed(&host, u.port_or_known_default().unwrap_or(443)) {
            return; // dropping the load lets Servo fetch it as usual
        }
        let Some(url) = crate::net::Url::parse(u.as_str()) else { return };
        let method = load.request.method.as_str().to_string();
        let n = self.next_load.get() + 1;
        self.next_load.set(n);
        self.loads.borrow_mut().insert(n, load);
        let (tx, wake) = (self.fetched.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send((n, crate::net::fetch(&url, &method, None, None)));
            wake();
        });
    }
    fn request_create_new(&self, parent: WebView, request: servo::CreateNewWebViewRequest) {
        // Servo builds the new view; once it knows where it's going, Drift opens that
        // address in a tab of its own.
        let Some(ctx) = crate::gpu::new_context(PhysicalSize::new(64, 64)) else { return };
        let wv = request.builder(ctx.clone()).build();
        let opener = self.pid(&parent);
        self.popups.borrow_mut().push((wv, ctx, opener));
    }
}

pub struct WebHost {
    servo: Servo,
    delegate: Rc<Delegate>,
    content: Rc<UserContentManager>,
    views: HashMap<u64, View>,
    /// Commands for pages whose view doesn't exist yet: the URL to open and a zoom.
    pending_url: HashMap<u64, String>,
    pending_zoom: HashMap<u64, f32>,
    pub rx: Receiver<(u64, WebEvt)>,
    fetched_rx: Receiver<(u64, Result<crate::net::Response, String>)>,
}

impl WebHost {
    pub fn new(wake: crate::page::Waker) -> WebHost {
        let (tx, rx) = channel();
        // IndexedDB is off in Servo by default, but sites use it (Piano Marvel's
        // "Remember me" opens one to check for private browsing and unticks the box
        // when it can't). Cookies and site storage live in the profile so logins
        // survive a restart; Servo writes them when it shuts down.
        let mut prefs = servo::Preferences::default();
        prefs.dom_indexeddb_enabled = true;
        let mut opts = servo::Opts::default();
        let dir = crate::platform::data_dir().join("servo");
        if std::fs::create_dir_all(&dir).is_ok() {
            opts.config_dir = Some(dir);
        }
        let servo = ServoBuilder::default().preferences(prefs).opts(opts).event_loop_waker(Box::new(Wake(wake.clone()))).build();
        // Servo's own log, for debugging: RUST_LOG=warn drift
        if std::env::var_os("RUST_LOG").is_some() {
            servo.setup_logging();
        }
        let content = Rc::new(UserContentManager::new(&servo));
        content.add_script(Rc::new(UserScript::new(PAGE_JS.to_string(), None)));
        let (fetched, fetched_rx) = channel();
        let delegate = Rc::new(Delegate { tx, ids: RefCell::default(), dirty: RefCell::default(), want_icon: RefCell::default(), popups: RefCell::default(), loads: RefCell::default(), next_load: Default::default(), fetched, wake: wake.clone() });
        WebHost { servo, delegate, content, views: HashMap::new(), pending_url: HashMap::new(), pending_zoom: HashMap::new(), rx, fetched_rx }
    }

    /// Prepares the process for Servo: one TLS provider for the whole process.
    pub fn init_platform() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    }

    pub fn has_views(&self) -> bool {
        !self.views.is_empty()
    }

    /// Lets Servo do the work it woke the app for. Returns the windows with new frames.
    pub fn pump(&mut self) -> Vec<Option<u64>> {
        self.servo.spin_event_loop();
        // answer the loads Drift fetched itself
        while let Ok((n, res)) = self.fetched_rx.try_recv() {
            let Some(load) = self.delegate.loads.borrow_mut().remove(&n) else { continue };
            match res {
                Ok(r) => {
                    let mut headers = http::HeaderMap::new();
                    // the body is already decoded and whole, so only pass headers that still hold
                    for (k, v) in &r.headers {
                        let lk = k.to_ascii_lowercase();
                        if matches!(lk.as_str(), "content-encoding" | "content-length" | "transfer-encoding" | "connection") {
                            continue;
                        }
                        if let (Ok(k), Ok(v)) = (http::HeaderName::from_bytes(k.as_bytes()), http::HeaderValue::from_str(v)) {
                            headers.append(k, v);
                        }
                    }
                    let fallback = load.request.url.clone().into_url();
                    let url = url::Url::parse(&r.url.to_string()).unwrap_or(fallback);
                    let status = http::StatusCode::from_u16(r.status).unwrap_or(http::StatusCode::OK);
                    // Drift's status pages, as with Drift's own engine: an error with no real
                    // page of its own (:( for 4xx, ;) for 5xx, 💥 404, teapot 418), or an
                    // empty successful page (:D).
                    let mut r = r;
                    if load.request.is_for_main_frame {
                        let ct = r.content_type();
                        let ours = if r.status >= 400 {
                            !(ct.contains("html") && crate::page::substantial_html(&crate::net::decode_text(&r.body, &ct)))
                        } else {
                            // :D "Everything went fine": a successful page that came back empty
                            (200..300).contains(&r.status) && load.request.method == http::Method::GET && r.body.iter().all(|b| b.is_ascii_whitespace())
                        };
                        if ours {
                            let says = crate::errpages::website_says(r.status, &r.reason, r.header("server"));
                            r.body = crate::errpages::page(crate::errpages::Problem::Status(r.status, Some(&says)), &r.url.to_string()).into_bytes();
                            headers.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("text/html; charset=utf-8"));
                        }
                    }
                    let mut il = load.intercept(servo::WebResourceResponse::new(url).headers(headers).status_code(status).status_message(status.canonical_reason().unwrap_or("").as_bytes().to_vec()));
                    il.send_body_data(r.body);
                    il.finish();
                }
                Err(_) => {
                    let u = load.request.url.clone().into_url();
                    let il = load.intercept(servo::WebResourceResponse::new(u));
                    il.cancel();
                }
            }
        }
        // pages that finished loading: ask for their icon
        let icons: Vec<u64> = self.delegate.want_icon.borrow_mut().drain().collect();
        for pid in icons {
            if let Some(v) = self.views.get(&pid) {
                // Servo's error pages → Drift's
                let (tx, u) = (self.delegate.tx.clone(), v.wv.url().map(|u| u.to_string()).unwrap_or_default());
                v.wv.evaluate_javascript(ERR_JS, move |r| {
                    if let Ok(JSValue::String(s)) = r {
                        if let Some((kind, reason)) = s.split_once('\n') {
                            // a certificate reason must say so, for Drift's certificate page
                            let reason = if kind == "cert" && !reason.to_lowercase().contains("certificate") { format!("certificate: {reason}") } else { reason.to_string() };
                            if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                                eprintln!("web view {pid}: Servo error page ({kind}): {reason}");
                            }
                            let _ = tx.send((pid, WebEvt::Failed(u, reason)));
                        }
                    }
                });
                let tx = self.delegate.tx.clone();
                v.wv.evaluate_javascript(ICON_JS, move |r| {
                    if let Ok(JSValue::String(href)) = r {
                        let _ = tx.send((pid, WebEvt::Icon(href)));
                    }
                });
            }
        }
        let mut wins: Vec<Option<u64>> = vec![];
        for pid in self.delegate.dirty.borrow().iter() {
            if let Some(v) = self.views.get(pid) {
                if v.visible && !wins.contains(&v.win) {
                    wins.push(v.win);
                }
            }
        }
        wins
    }

    /// Copies the new frames of window `win`'s pages into `frames`.
    pub fn frames(&mut self, win: Option<u64>, frames: &mut HashMap<u64, Arc<Pixmap>>) {
        let ready: Vec<u64> = self.delegate.dirty.borrow().iter().copied().filter(|pid| self.views.get(pid).map(|v| v.win == win && v.visible).unwrap_or(false)).collect();
        for pid in ready {
            self.delegate.dirty.borrow_mut().remove(&pid);
            let Some(v) = self.views.get(&pid) else { continue };
            let t0 = std::time::Instant::now();
            let _ = v.ctx.make_current();
            v.wv.paint();
            crate::page::timing("srvpnt", t0, 0);
            let (w, h) = v.size;
            let rect = DeviceIntRect::from_origin_and_size(DeviceIntPoint::new(0, 0), DeviceIntSize::new(w as i32, h as i32));
            let Some(img) = v.ctx.read_to_image(rect) else {
                if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                    eprintln!("web view {pid}: no image");
                }
                continue;
            };
            if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                eprintln!("web view {pid}: frame {:?}", img.dimensions());
            }
            crate::page::timing("srvread", t0, 0);
            let (iw, ih) = img.dimensions();
            let mut data = img.into_raw();
            // pages are opaque; Servo leaves alpha undefined in places
            for px in data.chunks_exact_mut(4) {
                px[3] = 255;
            }
            if let Some(pm) = tiny_skia::IntSize::from_wh(iw, ih).and_then(|s| Pixmap::from_vec(data, s)) {
                if let Some(d) = std::env::var_os("DRIFT_WEBDUMP") {
                    let _ = pm.save_png(std::path::Path::new(&d).join(format!("frame{pid}.png")));
                }
                crate::page::timing("srvfrm", t0, 0);
                frames.insert(pid, Arc::new(pm));
            }
        }
    }

    pub fn apply(&mut self, cmds: Vec<(u64, WebCmd)>) {
        for (pid, cmd) in cmds {
            if std::env::var_os("DRIFT_WEBDEBUG").is_some() && !matches!(cmd, WebCmd::Input(WebInput::Move(..))) {
                eprintln!("web cmd {pid}: {cmd:?}");
            }
            let v = self.views.get(&pid);
            match cmd {
                WebCmd::Load(u) => match (v, url::Url::parse(&u)) {
                    (Some(v), Ok(url)) => v.wv.load(url),
                    _ => {
                        self.pending_url.insert(pid, u);
                    }
                },
                WebCmd::Reload => {
                    if let Some(v) = v {
                        v.wv.reload();
                    }
                }
                WebCmd::Zoom(z) => match v {
                    Some(v) => v.wv.set_page_zoom(z as f32),
                    None => {
                        self.pending_zoom.insert(pid, z as f32);
                    }
                },
                WebCmd::Eval(js) => {
                    if let Some(v) = v {
                        v.wv.evaluate_javascript(js, |_| {});
                    }
                }
                WebCmd::Find(q, idx) => {
                    if let Some(v) = v {
                        let tx = self.delegate.tx.clone();
                        v.wv.evaluate_javascript(crate::webtab::find_js(&q, idx), move |r| {
                            if let Ok(JSValue::Number(n)) = r {
                                let _ = tx.send((pid, WebEvt::Found(n.max(0.0) as usize)));
                            }
                        });
                    }
                }
                WebCmd::Input(WebInput::Text(t)) => {
                    if let Some(v) = v {
                        for c in t.chars() {
                            v.wv.notify_input_event(InputEvent::Keyboard(char_event(c, true)));
                            v.wv.notify_input_event(InputEvent::Keyboard(char_event(c, false)));
                        }
                    }
                }
                WebCmd::Input(inp) => {
                    if let Some(v) = v {
                        if let Some(e) = to_servo(&inp, v.origin, v.scale) {
                            v.wv.notify_input_event(e);
                        }
                    }
                }
            }
        }
    }

    /// Drops the views of pages that no longer exist.
    pub fn retain(&mut self, live: &[u64]) {
        let gone: Vec<u64> = self.views.keys().copied().filter(|p| !live.contains(p)).collect();
        for pid in gone {
            if let Some(v) = self.views.remove(&pid) {
                self.delegate.ids.borrow_mut().remove(&v.wv.id());
                self.delegate.dirty.borrow_mut().remove(&pid);
            }
        }
        self.pending_url.retain(|p, _| live.contains(p));
        self.pending_zoom.retain(|p, _| live.contains(p));
    }

    pub fn close_window(&mut self, win: Option<u64>) {
        let gone: Vec<u64> = self.views.iter().filter(|(_, v)| v.win == win).map(|(p, _)| *p).collect();
        for pid in gone {
            if let Some(v) = self.views.remove(&pid) {
                self.delegate.ids.borrow_mut().remove(&v.wv.id());
            }
        }
    }

    /// Sizes window `win`'s views to where this frame's slots put them; makes views for
    /// new pages and lets the others rest. Returns true when a new frame will follow.
    pub fn sync(&mut self, win: Option<u64>, scale: f32, slots: &[WebSlot]) -> bool {
        let mut shown: HashSet<u64> = HashSet::new();
        let mut changed = false;
        for s in slots.iter().filter(|s| s.win == win) {
            // a page moved to another window (Little Drift → tab)
            if let Some(v) = self.views.get_mut(&s.page) {
                if v.win != win {
                    v.win = win;
                    v.visible = false;
                }
            }
            let size = (((s.r.w * scale).round() as u32).max(1), ((s.r.h * scale).round() as u32).max(1));
            if !self.views.contains_key(&s.page) {
                let url = self.pending_url.remove(&s.page).unwrap_or_else(|| s.url.clone());
                if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                    eprintln!("web view {} created {:?} for {url}", s.page, size);
                }
                let Some(v) = self.build(s.page, &url, win, size, scale) else { continue };
                if let Some(z) = self.pending_zoom.remove(&s.page) {
                    v.wv.set_page_zoom(z);
                }
                self.views.insert(s.page, v);
                changed = true;
            }
            let v = self.views.get_mut(&s.page).unwrap();
            v.origin = (s.r.x, s.r.y);
            if v.size != size {
                v.size = size;
                let _ = v.ctx.make_current();
                v.wv.resize(PhysicalSize::new(size.0, size.1));
                changed = true;
            }
            if (v.scale - scale).abs() > 0.001 {
                v.scale = scale;
                v.wv.set_hidpi_scale_factor(euclid::Scale::new(scale));
            }
            if !v.visible {
                v.wv.show();
                v.visible = true;
                self.delegate.dirty.borrow_mut().insert(s.page);
                changed = true;
            }
            shown.insert(s.page);
        }
        for (pid, v) in self.views.iter_mut() {
            if v.win == win && v.visible && !shown.contains(pid) {
                v.wv.hide();
                v.visible = false;
            }
        }
        changed
    }

    fn build(&mut self, pid: u64, url: &str, win: Option<u64>, size: (u32, u32), scale: f32) -> Option<View> {
        let Some(ctx) = crate::gpu::new_context(PhysicalSize::new(size.0, size.1)) else {
            eprintln!("drift: couldn't start a page renderer");
            return None;
        };
        let _ = ctx.make_current();
        let mut b = WebViewBuilder::new(&self.servo, ctx.clone())
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .user_content_manager(self.content.clone())
            .delegate(self.delegate.clone());
        if let Ok(u) = url::Url::parse(url) {
            b = b.url(u);
        }
        let wv = b.build();
        self.delegate.ids.borrow_mut().insert(wv.id(), pid);
        wv.show();
        wv.set_focused(true);
        Some(View { wv, ctx, win, size, scale, visible: true, origin: (0.0, 0.0) })
    }
}

/// Turns Drift's input (logical px in the window) into Servo's (device px in the view).
fn to_servo(inp: &WebInput, origin: (f32, f32), scale: f32) -> Option<InputEvent> {
    let pt = |x: f32, y: f32| WebViewPoint::Device(DevicePoint::new((x - origin.0) * scale, (y - origin.1) * scale));
    let btn = |b: &Btn| match b {
        Btn::Left => MouseButton::Primary,
        Btn::Middle => MouseButton::Auxiliary,
        Btn::Right => MouseButton::Secondary,
    };
    Some(match inp {
        WebInput::Move(x, y) => InputEvent::MouseMove(MouseMoveEvent::new(pt(*x, *y))),
        WebInput::Down(b, x, y) => InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Down, btn(b), pt(*x, *y))),
        WebInput::Up(b, x, y) => InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Up, btn(b), pt(*x, *y))),
        WebInput::Leave => InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()),
        WebInput::Wheel(dx, dy, x, y, m) => InputEvent::Wheel(WheelEvent::new(
            WheelDelta { x: (-dx * scale) as f64, y: (-dy * scale) as f64, z: 0.0, mode: WheelMode::DeltaPixel },
            pt(*x, *y),
            mods(m),
        )),
        WebInput::Key(k, m, down) => InputEvent::Keyboard(key_event(k, m, *down)),
        WebInput::Text(_) => return None,
    })
}

fn mods(m: &Mods) -> Modifiers {
    let mut r = Modifiers::empty();
    if m.ctrl {
        r |= Modifiers::CONTROL;
    }
    if m.shift {
        r |= Modifiers::SHIFT;
    }
    if m.alt {
        r |= Modifiers::ALT;
    }
    if m.meta {
        r |= Modifiers::META;
    }
    r
}

fn key_event(k: &K, m: &Mods, down: bool) -> KeyboardEvent {
    let (key, code) = match k {
        K::Enter => (Key::Named(NamedKey::Enter), Code::Enter),
        K::Esc => (Key::Named(NamedKey::Escape), Code::Escape),
        K::Back => (Key::Named(NamedKey::Backspace), Code::Backspace),
        K::Del => (Key::Named(NamedKey::Delete), Code::Delete),
        K::Tab => (Key::Named(NamedKey::Tab), Code::Tab),
        K::Left => (Key::Named(NamedKey::ArrowLeft), Code::ArrowLeft),
        K::Right => (Key::Named(NamedKey::ArrowRight), Code::ArrowRight),
        K::Up => (Key::Named(NamedKey::ArrowUp), Code::ArrowUp),
        K::Down => (Key::Named(NamedKey::ArrowDown), Code::ArrowDown),
        K::Home => (Key::Named(NamedKey::Home), Code::Home),
        K::End => (Key::Named(NamedKey::End), Code::End),
        K::PgUp => (Key::Named(NamedKey::PageUp), Code::PageUp),
        K::PgDn => (Key::Named(NamedKey::PageDown), Code::PageDown),
        K::Space => (Key::Character(" ".into()), Code::Space),
        K::F5 => (Key::Named(NamedKey::F5), Code::F5),
        K::F6 => (Key::Named(NamedKey::F6), Code::F6),
        K::Char(c) => (Key::Character(c.to_string()), char_code(*c)),
    };
    KeyboardEvent::new_without_event(if down { KeyState::Down } else { KeyState::Up }, key, code, Location::Standard, mods(m), false, false)
}

/// A typed character as a key press (Servo turns key presses into text).
fn char_event(c: char, down: bool) -> KeyboardEvent {
    KeyboardEvent::new_without_event(if down { KeyState::Down } else { KeyState::Up }, Key::Character(c.to_string()), char_code(c), Location::Standard, Modifiers::empty(), false, false)
}

fn char_code(c: char) -> Code {
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    const DIGITS: [Code; 10] = [Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5, Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9];
    let l = c.to_ascii_lowercase();
    match l {
        'a'..='z' => LETTERS[(l as u8 - b'a') as usize],
        '0'..='9' => DIGITS[(l as u8 - b'0') as usize],
        ' ' => Code::Space,
        _ => Code::Unidentified,
    }
}
