//! Native web views (via wry) placed over Drift's page panes. See webtab.rs for the
//! browser side.

use crate::browser::{Mods, K};
use crate::webtab::{WebCmd, WebEvt, WebSlot};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use winit::window::Window;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

/// Runs in every page: hands Drift's shortcuts back to Drift (the page has the keyboard
/// while it's focused) and reports the page's icon.
const PAGE_JS: &str = r#"(() => {
  if (window.__drift) return; window.__drift = true;
  const post = (o) => { try { window.ipc.postMessage(JSON.stringify(o)); } catch (_) {} };
  const PAGE_KEYS = new Set(['c', 'v', 'x', 'a', 'z', 'y']);
  addEventListener('keydown', (e) => {
    const k = e.key || '';
    if (['Control', 'Shift', 'Alt', 'Meta', 'AltGraph'].includes(k)) return;
    // Drift's find bar is open: all typing goes to it
    if (window.top.__driftGrab) {
      if (k.length === 1 && !e.ctrlKey && !e.metaKey) post({ t: 'text', s: k });
      else post({ t: 'key', key: k, ctrl: e.ctrlKey, shift: e.shiftKey, alt: e.altKey, meta: e.metaKey });
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    const fkey = /^F([1-9]|1[0-2])$/.test(k);
    if (!(e.ctrlKey || e.metaKey || e.altKey || fkey)) return;
    // copy, paste, cut, select all, undo, redo stay with the page
    if ((e.ctrlKey || e.metaKey) && !e.altKey && PAGE_KEYS.has(k.toLowerCase())) return;
    post({ t: 'key', key: k, ctrl: e.ctrlKey, shift: e.shiftKey, alt: e.altKey, meta: e.metaKey });
    e.preventDefault();
    e.stopPropagation();
  }, true);
  if (window.top === window) {
    const icon = () => {
      const l = document.querySelector('link[rel~="icon" i]:not([href$=".svg"]), link[rel="shortcut icon" i]');
      post({ t: 'icon', href: l ? l.href : location.origin + '/favicon.ico' });
    };
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', icon); else icon();
  }
})();"#;

struct View {
    wv: WebView,
    win: Option<u64>,
    visible: bool,
    rect: (i32, i32, i32, i32),
    /// The shape last given to the view's window: (width, height, left cut), physical px.
    shape: (i32, i32, i32),
}

pub struct WebHost {
    views: HashMap<u64, View>,
    /// Commands for pages whose view doesn't exist yet: the URL to open and a zoom.
    pending_url: HashMap<u64, String>,
    pending_zoom: HashMap<u64, f64>,
    /// One cookie/storage profile per Space. Must outlive the views made from it.
    contexts: HashMap<u64, WebContext>,
    tx: Sender<(u64, WebEvt)>,
    pub rx: Receiver<(u64, WebEvt)>,
    wake: crate::page::Waker,
}

fn key_of(name: &str) -> Option<K> {
    Some(match name {
        "Enter" => K::Enter,
        "Escape" => K::Esc,
        "Backspace" => K::Back,
        "Delete" => K::Del,
        "Tab" => K::Tab,
        "ArrowLeft" => K::Left,
        "ArrowRight" => K::Right,
        "ArrowUp" => K::Up,
        "ArrowDown" => K::Down,
        "Home" => K::Home,
        "End" => K::End,
        "PageUp" => K::PgUp,
        "PageDown" => K::PgDn,
        " " => K::Space,
        "F5" => K::F5,
        "F6" => K::F6,
        s if s.chars().count() == 1 => K::Char(s.chars().next()?.to_ascii_lowercase()),
        _ => return None,
    })
}

fn parse_ipc(body: &str) -> Option<WebEvt> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    match v.get("t")?.as_str()? {
        "key" => {
            let b = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
            let k = key_of(v.get("key")?.as_str()?)?;
            Some(WebEvt::Key(k, Mods { ctrl: b("ctrl"), shift: b("shift"), alt: b("alt"), meta: b("meta") }))
        }
        "icon" => Some(WebEvt::Icon(v.get("href")?.as_str()?.to_string())),
        "find" => Some(WebEvt::Found(v.get("n")?.as_u64()? as usize)),
        "text" => Some(WebEvt::Text(v.get("s")?.as_str()?.to_string())),
        _ => None,
    }
}

/// Gives Drift's own window the keyboard. On X11 a web view is a child window that keeps
/// the input focus until it's moved explicitly; elsewhere focus_parent() is enough.
fn take_focus(window: &Window) {
    #[cfg(target_os = "linux")]
    {
        use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
        let (Ok(d), Ok(w)) = (window.display_handle(), window.window_handle()) else { return };
        let xid = match w.as_raw() {
            RawWindowHandle::Xlib(h) => h.window,
            RawWindowHandle::Xcb(h) => h.window.get() as _,
            _ => return,
        };
        let RawDisplayHandle::Xlib(dh) = d.as_raw() else { return };
        let Some(dpy) = dh.display else { return };
        thread_local! {
            static XLIB: Option<x11_dl::xlib::Xlib> = x11_dl::xlib::Xlib::open().ok();
        }
        XLIB.with(|x| {
            if let Some(x) = x {
                unsafe {
                    (x.XSetInputFocus)(dpy.as_ptr() as _, xid, x11_dl::xlib::RevertToParent, x11_dl::xlib::CurrentTime);
                    (x.XFlush)(dpy.as_ptr() as _);
                }
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = window;
}

/// Corner radius of a web view, matching Drift's page panes.
#[cfg(target_os = "linux")]
const CORNER: f64 = 10.0;

#[cfg(target_os = "linux")]
fn bounds_w(b: &Rect) -> i32 {
    match b.size {
        wry::dpi::Size::Physical(p) => p.width as i32,
        wry::dpi::Size::Logical(l) => l.width as i32,
    }
}

#[cfg(target_os = "linux")]
fn bounds_h(b: &Rect) -> i32 {
    match b.size {
        wry::dpi::Size::Physical(p) => p.height as i32,
        wry::dpi::Size::Logical(l) => l.height as i32,
    }
}

/// Gives a web view's X window rounded corners and cuts its left `cut` pixels away, so
/// Drift's floating sidebar shows (and takes clicks) on top of the page without the page
/// being resized. Uses an XFixes region for both the drawn shape and the input shape.
#[cfg(target_os = "linux")]
fn shape_view(wv: &WebView, (w, h, cut): (i32, i32, i32), radius: i32) {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::WidgetExt;
    use wry::WebViewExtUnix;
    use x11_dl::xlib::XRectangle;
    extern "C" {
        fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> std::os::raw::c_ulong;
    }
    struct X {
        xlib: x11_dl::xlib::Xlib,
        fixes: x11_dl::xfixes::Xlib,
        dpy: *mut x11_dl::xlib::Display,
    }
    thread_local! {
        static X11: Option<X> = (|| {
            let xlib = x11_dl::xlib::Xlib::open().ok()?;
            let fixes = x11_dl::xfixes::Xlib::open().ok()?;
            let dpy = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
            if dpy.is_null() {
                return None;
            }
            Some(X { xlib, fixes, dpy })
        })();
    }
    let Some(top) = wv.webview().toplevel() else { return };
    let Some(gw) = top.window() else { return };
    let ptr: *mut gtk::gdk::ffi::GdkWindow = gw.to_glib_none().0;
    let xid = unsafe { gdk_x11_window_get_xid(ptr) };
    if xid == 0 {
        return;
    }
    let left = cut.clamp(0, w);
    let r = radius.min((w - left) / 2).min(h / 2).max(0);
    let mut rects: Vec<XRectangle> = Vec::new();
    // corner rows: inset per row from the circle; the left corners stay square where
    // the sidebar sits against them
    for y in 0..r {
        let d = (r - y) as f64 - 0.5;
        let inset = (r as f64 - ((r * r) as f64 - d * d).max(0.0).sqrt()).round() as i32;
        let li = if left > 0 { 0 } else { inset };
        let x0 = left + li;
        let x1 = w - inset;
        if x1 > x0 {
            rects.push(XRectangle { x: x0 as i16, y: y as i16, width: (x1 - x0) as u16, height: 1 });
            rects.push(XRectangle { x: x0 as i16, y: (h - 1 - y) as i16, width: (x1 - x0) as u16, height: 1 });
        }
    }
    if w > left && h > 2 * r {
        rects.push(XRectangle { x: left as i16, y: r as i16, width: (w - left) as u16, height: (h - 2 * r) as u16 });
    }
    X11.with(|x| {
        let Some(x) = x else { return };
        unsafe {
            let region = (x.fixes.XFixesCreateRegion)(x.dpy, rects.as_mut_ptr(), rects.len() as i32);
            // ShapeBounding = 0, ShapeInput = 2
            (x.fixes.XFixesSetWindowShapeRegion)(x.dpy, xid, 0, 0, 0, region);
            (x.fixes.XFixesSetWindowShapeRegion)(x.dpy, xid, 2, 0, 0, region);
            (x.fixes.XFixesDestroyRegion)(x.dpy, region);
            (x.xlib.XFlush)(x.dpy);
        }
    });
}

impl WebHost {
    pub fn new(wake: crate::page::Waker) -> WebHost {
        let (tx, rx) = channel();
        WebHost { views: HashMap::new(), pending_url: HashMap::new(), pending_zoom: HashMap::new(), contexts: HashMap::new(), tx, rx, wake }
    }

    pub fn has_views(&self) -> bool {
        !self.views.is_empty()
    }

    /// Prepares the platform: on Linux, GTK runs alongside winit and web views need X11.
    pub fn init_platform() {
        #[cfg(target_os = "linux")]
        {
            // wry embeds GTK web views into X11 windows; under Wayland, use XWayland.
            if std::env::var_os("GDK_BACKEND").is_none() {
                std::env::set_var("GDK_BACKEND", "x11");
            }
            if gtk::init().is_err() {
                eprintln!("drift: GTK failed to start; web pages need a desktop session");
            }
            winit::platform::x11::register_xlib_error_hook(Box::new(|_display, error| {
                let error = error as *mut x11_dl::xlib::XErrorEvent;
                // BadWindow races while GTK reparents its window are harmless
                (unsafe { (*error).error_code }) == 170
            }));
        }
    }

    /// Runs GTK's pending work (Linux); call from the event loop.
    pub fn pump(&self) {
        #[cfg(target_os = "linux")]
        {
            let mut n = 0;
            while gtk::events_pending() && n < 200 {
                gtk::main_iteration_do(false);
                n += 1;
            }
        }
    }

    pub fn apply(&mut self, cmds: Vec<(u64, WebCmd)>) {
        for (pid, c) in cmds {
            let v = self.views.get(&pid);
            match c {
                WebCmd::Load(u) => match v {
                    Some(v) => {
                        let _ = v.wv.load_url(&u);
                    }
                    None => {
                        self.pending_url.insert(pid, u);
                    }
                },
                WebCmd::Reload => {
                    if let Some(v) = v {
                        let _ = v.wv.reload();
                    }
                }
                WebCmd::Zoom(z) => match v {
                    Some(v) => {
                        let _ = v.wv.zoom(z);
                    }
                    None => {
                        self.pending_zoom.insert(pid, z);
                    }
                },
                WebCmd::Eval(js) => {
                    if let Some(v) = v {
                        let _ = v.wv.evaluate_script(&js);
                    }
                }
            }
        }
    }

    /// Drops the views of pages that no longer exist.
    pub fn retain(&mut self, live: &[u64]) {
        let live: HashSet<u64> = live.iter().copied().collect();
        self.views.retain(|k, _| live.contains(k));
        self.pending_url.retain(|k, _| live.contains(k));
        self.pending_zoom.retain(|k, _| live.contains(k));
    }

    /// Drops every view in window `win` (it closed).
    pub fn close_window(&mut self, win: Option<u64>) {
        self.views.retain(|_, v| v.win != win);
    }

    /// Hands the keyboard back to Drift's own window.
    pub fn unfocus(&self, win: Option<u64>, window: &Window) {
        let mut any = false;
        for v in self.views.values().filter(|v| v.win == win) {
            let _ = v.wv.focus_parent();
            any = true;
        }
        if any {
            take_focus(window);
        }
    }

    /// Places window `win`'s web views where this frame's slots say; hides the rest.
    pub fn sync(&mut self, win: Option<u64>, window: &Rc<Window>, slots: &[WebSlot], hide_all: bool) {
        let mut shown: HashSet<u64> = HashSet::new();
        for s in slots.iter().filter(|s| s.win == win) {
            if hide_all {
                break;
            }
            // a page moved to another window (Little Drift → tab): start it again there
            if self.views.get(&s.page).map(|v| v.win != win).unwrap_or(false) {
                if let Some(v) = self.views.remove(&s.page) {
                    let url = v.wv.url().unwrap_or_else(|_| s.url.clone());
                    self.pending_url.insert(s.page, url);
                }
            }
            let mut r = s.r;
            // without window shapes the covered part has to go: the page gets narrower
            if !cfg!(target_os = "linux") && s.cut > 0.0 {
                r.x += s.cut;
                r.w -= s.cut;
            }
            let rect = (r.x.round() as i32, r.y.round() as i32, r.w.round().max(1.0) as i32, r.h.round().max(1.0) as i32);
            // physical pixels: wry would otherwise guess the scale from the screen's DPI
            let sf = window.scale_factor();
            let bounds = Rect {
                position: PhysicalPosition::new((rect.0 as f64 * sf).round() as i32, (rect.1 as f64 * sf).round() as i32).into(),
                size: PhysicalSize::new((rect.2 as f64 * sf).round() as u32, (rect.3 as f64 * sf).round() as u32).into(),
            };
            if !self.views.contains_key(&s.page) {
                let url = self.pending_url.remove(&s.page).unwrap_or_else(|| s.url.clone());
                if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                    eprintln!("web view {} created at {:?} for {url}", s.page, rect);
                }
                match self.build(s.page, s.profile, &url, window, bounds) {
                    Some(wv) => {
                        if let Some(z) = self.pending_zoom.remove(&s.page) {
                            let _ = wv.zoom(z);
                        }
                        self.views.insert(s.page, View { wv, win, visible: true, rect, shape: (0, 0, -1) });
                    }
                    None => continue,
                }
            }
            let v = self.views.get_mut(&s.page).unwrap();
            if v.rect != rect {
                if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                    eprintln!("web view {} bounds {:?}", s.page, rect);
                }
                let _ = v.wv.set_bounds(bounds);
                v.rect = rect;
            }
            #[cfg(target_os = "linux")]
            {
                let shape = (bounds_w(&bounds), bounds_h(&bounds), (s.cut as f64 * sf).round() as i32);
                if v.shape != shape {
                    v.shape = shape;
                    shape_view(&v.wv, shape, (CORNER * sf).round() as i32);
                }
            }
            if !v.visible {
                let _ = v.wv.set_visible(true);
                v.visible = true;
            }
            shown.insert(s.page);
        }
        let mut hid = false;
        for (pid, v) in self.views.iter_mut() {
            if v.win == win && v.visible && !shown.contains(pid) {
                let _ = v.wv.set_visible(false);
                let _ = v.wv.focus_parent();
                v.visible = false;
                hid = true;
            }
        }
        if hid {
            // the hidden view may still hold the keyboard (the command bar needs it)
            take_focus(window);
        }
    }

    fn build(&mut self, pid: u64, profile: u64, url: &str, window: &Rc<Window>, bounds: Rect) -> Option<WebView> {
        let ctx = self.contexts.entry(profile).or_insert_with(|| WebContext::new(Some(crate::state::data_dir().join("web").join(profile.to_string()))));
        let send = {
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            move |e: WebEvt| {
                if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                    eprintln!("web view {pid}: {e:?}");
                }
                let _ = tx.send((pid, e));
                wake();
            }
        };
        let (s1, s2, s3, s4, s5) = (send.clone(), send.clone(), send.clone(), send.clone(), send.clone());
        let downloads = crate::page::downloads_dir();
        // set when a navigation turned into a download (WebKit then reports the load "interrupted")
        let downloading = std::rc::Rc::new(std::cell::Cell::new(false));
        let dl_flag = downloading.clone();
        let builder = WebViewBuilder::new_with_web_context(ctx)
            .with_url(url)
            .with_bounds(bounds)
            .with_initialization_script(PAGE_JS)
            .with_clipboard(true)
            .with_devtools(true)
            .with_ipc_handler(move |req| {
                if let Some(e) = parse_ipc(req.body()) {
                    s1(e);
                }
            })
            .with_on_page_load_handler(move |ev, u| {
                s2(match ev {
                    PageLoadEvent::Started => WebEvt::Started(u),
                    PageLoadEvent::Finished => WebEvt::Finished(u),
                })
            })
            .with_document_title_changed_handler(move |t| s3(WebEvt::Title(t)))
            .with_new_window_req_handler(move |u, _| {
                s4(WebEvt::NewWindow(u));
                NewWindowResponse::Deny
            })
            .with_download_started_handler(move |u, path| {
                dl_flag.set(true);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .or_else(|| u.split(['?', '#']).next().and_then(|p| p.rsplit('/').next()).filter(|n| !n.is_empty()).map(|n| n.to_string()))
                    .unwrap_or_else(|| "download".into());
                let _ = std::fs::create_dir_all(&downloads);
                *path = downloads.join(name);
                true
            })
            .with_download_completed_handler(move |url, path, ok| s5(WebEvt::Download { url, path: path.map(|p| p.to_string_lossy().to_string()), ok }));
        match builder.build_as_child(&**window) {
            Ok(wv) => {
                #[cfg(target_os = "linux")]
                {
                    // wry has no failure callback; WebKitGTK's own signal shows Drift's offline page
                    use webkit2gtk::WebViewExt;
                    use wry::WebViewExtUnix;
                    let fail = send.clone();
                    let downloading = downloading.clone();
                    wv.webview().connect_load_failed(move |_, _, uri, err| {
                        let msg = err.message().to_string();
                        if std::env::var_os("DRIFT_WEBDEBUG").is_some() {
                            eprintln!("load-failed {uri}: {msg}");
                        }
                        let lower = msg.to_ascii_lowercase();
                        // a cancelled load, or a link that became a download
                        if lower.contains("cancel") || (lower.contains("interrupted") && downloading.replace(false)) {
                            return false;
                        }
                        fail(WebEvt::Failed(uri.to_string(), msg));
                        true
                    });
                }
                Some(wv)
            }
            Err(e) => {
                eprintln!("drift: couldn't open a web view: {e}");
                None
            }
        }
    }
}
