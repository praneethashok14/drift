//! First-run walkthrough: a welcome splash, then two-panel cards for the default browser
//! and bookmark import, the search engine, favourite sites and the space's colours, and
//! a closing heart. Every choice here changes a real setting; "Skip" leaves it alone.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{self, Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::picker::PickTarget;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SH {
    Card,
    Arrow,
    Primary,
    Skip,
    Default(bool),
    Import,
    Engine(u8),
    Key(u8),
}

pub struct Setup {
    pub step: u8,
    pub t0: Instant,
    pub make_default: bool,
    pub engine: usize,
    pub keys: [bool; 9],
    /// Bookmarks found in another browser: (browser name, [(title, url)]).
    pub import: Option<(String, Vec<(String, String)>)>,
    pub do_import: bool,
    pub note: String,
    pub finish: Option<Instant>,
}

/// Suggested favourites: name, URL, badge hue.
pub const KEY_SITES: [(&str, &str, f32); 9] = [
    ("GitHub", "https://github.com/", 250.0),
    ("Wikipedia", "https://en.wikipedia.org/", 210.0),
    ("YouTube", "https://www.youtube.com/", 0.0),
    ("Gmail", "https://mail.google.com/", 12.0),
    ("Reddit", "https://www.reddit.com/", 18.0),
    ("Hacker News", "https://news.ycombinator.com/", 28.0),
    ("Calendar", "https://calendar.google.com/", 215.0),
    ("Maps", "https://www.openstreetmap.org/", 120.0),
    ("PyPI", "https://pypi.org/", 200.0),
];

const LAST: u8 = 5;

fn host_of(u: &str) -> String {
    crate::net::Url::parse(u).map(|u| u.host).unwrap_or_default()
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn fade(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a.clamp(0.0, 1.0)) as u8, ..c }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::rgba(r, g, b, 255)
}

fn hsl(h: f32, s: f32, l: f32) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    rgb(((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

struct Pal {
    left: Color,
    right: Color,
    ink: Color,
    sub: Color,
    line: Color,
    tile: Color,
    btn: Color,
    btn_ink: Color,
    sel: Color,
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal { left: rgb(28, 28, 31), right: rgb(44, 44, 48), ink: rgb(240, 238, 244), sub: rgb(150, 148, 158), line: rgb(70, 70, 76), tile: rgb(54, 54, 59), btn: rgb(240, 218, 213), btn_ink: rgb(32, 28, 28), sel: rgb(230, 228, 236) }
    } else {
        Pal { left: rgb(252, 252, 253), right: rgb(239, 238, 243), ink: rgb(30, 28, 36), sub: rgb(110, 107, 122), line: rgb(214, 212, 222), tile: rgb(252, 252, 253), btn: rgb(30, 28, 36), btn_ink: rgb(250, 249, 252), sel: rgb(30, 28, 36) }
    }
}

/// Word-wraps `s` to `w` px.
fn wrap(fonts: &gfx::Fonts, font: gfx::FontId, size: f32, s: &str, w: f32) -> Vec<String> {
    let mut out = vec![];
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && fonts.measure(font, size, &cand) > w {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        out.push(line);
    }
    out
}

/// Bookmarks from a Chromium-family browser on this computer, if any.
pub fn find_bookmarks() -> Option<(String, Vec<(String, String)>)> {
    let home = crate::platform::home();
    let mut cands: Vec<(&str, std::path::PathBuf)> = vec![];
    if cfg!(target_os = "macos") {
        let s = home.join("Library/Application Support");
        cands.push(("Chrome", s.join("Google/Chrome/Default/Bookmarks")));
        cands.push(("Brave", s.join("BraveSoftware/Brave-Browser/Default/Bookmarks")));
        cands.push(("Edge", s.join("Microsoft Edge/Default/Bookmarks")));
        cands.push(("Vivaldi", s.join("Vivaldi/Default/Bookmarks")));
        cands.push(("Chromium", s.join("Chromium/Default/Bookmarks")));
    } else if cfg!(windows) {
        let l = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| home.join("AppData/Local"));
        cands.push(("Chrome", l.join("Google/Chrome/User Data/Default/Bookmarks")));
        cands.push(("Edge", l.join("Microsoft/Edge/User Data/Default/Bookmarks")));
        cands.push(("Brave", l.join("BraveSoftware/Brave-Browser/User Data/Default/Bookmarks")));
        cands.push(("Vivaldi", l.join("Vivaldi/User Data/Default/Bookmarks")));
        cands.push(("Chromium", l.join("Chromium/User Data/Default/Bookmarks")));
    } else {
        let c = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home.join(".config"));
        cands.push(("Chrome", c.join("google-chrome/Default/Bookmarks")));
        cands.push(("Chromium", c.join("chromium/Default/Bookmarks")));
        cands.push(("Brave", c.join("BraveSoftware/Brave-Browser/Default/Bookmarks")));
        cands.push(("Edge", c.join("microsoft-edge/Default/Bookmarks")));
        cands.push(("Vivaldi", c.join("vivaldi/Default/Bookmarks")));
    }
    for (name, p) in cands {
        let Ok(data) = std::fs::read_to_string(&p) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else { continue };
        let mut out = vec![];
        fn walk(v: &serde_json::Value, out: &mut Vec<(String, String)>) {
            if v.get("type").and_then(|t| t.as_str()) == Some("url") {
                if let (Some(n), Some(u)) = (v.get("name").and_then(|x| x.as_str()), v.get("url").and_then(|x| x.as_str())) {
                    if u.starts_with("http") {
                        out.push((n.to_string(), u.to_string()));
                    }
                }
            }
            if let Some(ch) = v.get("children").and_then(|c| c.as_array()) {
                for c in ch {
                    walk(c, out);
                }
            }
        }
        if let Some(roots) = v.get("roots").and_then(|r| r.as_object()) {
            for r in roots.values() {
                walk(r, &mut out);
            }
        }
        if !out.is_empty() {
            return Some((name.to_string(), out));
        }
    }
    None
}

/// Asks the system to make Drift the default browser. Returns what happened, in words.
fn make_default_browser() -> String {
    use std::process::Command;
    if cfg!(windows) {
        // Windows only lets the user choose; open the page where they do.
        // Windows only lists browsers that registered themselves; then the user picks.
        if let Err(e) = crate::platform::register_windows(false) {
            return format!("Couldn't register Drift with Windows ({e}).");
        }
        return match Command::new("cmd").args(["/C", "start", "", "ms-settings:defaultapps?registeredAppUser=Drift"]).spawn() {
            Ok(_) => "Windows Settings is open: pick Drift under Web browser.".into(),
            Err(e) => format!("Couldn't open Windows Settings ({e})."),
        };
    }
    if cfg!(target_os = "macos") {
        return match Command::new("open").arg("x-apple.systempreferences:com.apple.Desktop-Settings.extension").spawn() {
            Ok(_) => "System Settings is open: pick Drift under Default web browser.".into(),
            Err(e) => format!("Couldn't open System Settings ({e})."),
        };
    }
    match Command::new("xdg-settings").args(["set", "default-web-browser", "drift.desktop"]).output() {
        Ok(o) if o.status.success() => "Drift is now your default browser.".into(),
        Ok(_) => "Couldn't set Drift as default: install it with install.sh first, then try again in Settings.".into(),
        Err(_) => "Couldn't set Drift as default: xdg-settings isn't installed.".into(),
    }
}

impl Setup {
    pub fn new(b: &Browser) -> Setup {
        let mut keys = [false; 9];
        for (i, k) in KEY_SITES.iter().enumerate() {
            let h = host_of(k.1);
            keys[i] = b.favorites.iter().any(|f| host_of(&f.url) == h);
        }
        let import = find_bookmarks();
        Setup {
            step: 0,
            t0: Instant::now(),
            make_default: true,
            engine: SEARCH_ENGINES.iter().position(|e| e.0 == b.search).unwrap_or(0),
            keys,
            do_import: import.is_some(),
            import,
            note: String::new(),
            finish: None,
        }
    }
}

impl Browser {
    pub fn start_setup(&mut self) {
        self.setup = Some(Setup::new(self));
        self.theme_picker = false;
        self.cmd = None;
    }

    /// The last half-second, when the card dissolves into the browser drawn behind it.
    pub fn setup_fading(&self) -> bool {
        self.setup.as_ref().and_then(|s| s.finish).map(|f| f.elapsed().as_secs_f32() > 2.0).unwrap_or(false)
    }

    pub fn setup_animating(&self) -> bool {
        match &self.setup {
            Some(s) => s.finish.is_some() || s.t0.elapsed().as_secs_f32() < 1.8,
            None => false,
        }
    }

    fn setup_advance(&mut self, apply: bool) {
        let Some(s) = self.setup.as_mut() else { return };
        if s.finish.is_some() {
            return;
        }
        let step = s.step;
        if apply {
            self.setup_apply(step);
        }
        let s = self.setup.as_mut().unwrap();
        if step >= LAST {
            s.finish = Some(Instant::now());
        } else {
            s.step += 1;
            s.t0 = Instant::now();
        }
    }

    fn setup_apply(&mut self, step: u8) {
        let Some(s) = self.setup.as_ref() else { return };
        match step {
            1 => {
                let mut notes = vec![];
                if s.make_default {
                    notes.push(make_default_browser());
                }
                if let (true, Some((name, list))) = (s.do_import, s.import.clone()) {
                    let fid = self.id();
                    let mut tabs = vec![];
                    for (t, u) in list.iter().take(500) {
                        let id = self.id();
                        let mut tab = Tab::new(id, u);
                        tab.title = t.clone();
                        tab.home_url = Some(u.clone());
                        tabs.push(tab);
                    }
                    let n = tabs.len();
                    if let Some(sp) = self.spaces.first_mut() {
                        sp.pinned.push(Entry::Folder(Folder { id: fid, name: format!("Imported from {name}"), open: false, tabs }));
                    }
                    notes.push(format!("Imported {n} bookmarks from {name}."));
                }
                if let Some(s) = self.setup.as_mut() {
                    s.note = notes.join(" ");
                }
            }
            2 => self.search = SEARCH_ENGINES[s.engine].0.to_string(),
            3 => {
                let keys = s.keys;
                for (i, k) in KEY_SITES.iter().enumerate() {
                    let h = host_of(k.1);
                    let has = self.favorites.iter().any(|f| host_of(&f.url) == h);
                    if keys[i] && !has {
                        let id = self.id();
                        let mut t = Tab::new(id, k.1);
                        t.title = k.0.to_string();
                        t.home_url = Some(k.1.to_string());
                        self.favorites.push(t);
                    } else if !keys[i] && has {
                        self.favorites.retain(|f| host_of(&f.url) != h);
                    }
                }
            }
            _ => {}
        }
        self.setup_done = step >= LAST || self.setup_done;
        self.dirty_state = true;
    }

    pub fn setup_down(&mut self, hit: &Option<Hit>, x: f32, y: f32) {
        if let Some(Hit::Pick(t, h)) = hit {
            if self.setup.as_ref().map(|s| s.step == 4).unwrap_or(false) {
                self.pick_down(*t, *h, x, y);
            }
            return;
        }
        let Some(Hit::Setup(h)) = hit else { return };
        let h = *h;
        let Some(s) = self.setup.as_mut() else { return };
        match h {
            SH::Card => {}
            SH::Arrow | SH::Primary => self.setup_advance(true),
            SH::Skip => self.setup_advance(false),
            SH::Default(v) => s.make_default = v,
            SH::Import => s.do_import = !s.do_import,
            SH::Engine(i) => s.engine = i as usize,
            SH::Key(i) => s.keys[i as usize] = !s.keys[i as usize],
        }
    }

    pub fn setup_key_enter(&mut self) {
        self.setup_advance(true);
    }

    // ---------------- painting ----------------

    pub fn paint_setup(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let (w, h) = (self.w, self.h);
        let dark = th.dark;
        let p = pal(dark);
        let Some(s) = self.setup.as_ref() else { return };
        let step = s.step;
        let t = s.t0.elapsed().as_secs_f32();
        let fin = s.finish.map(|f| f.elapsed().as_secs_f32());

        let fading = fin.map(|f| f > 2.0).unwrap_or(false);
        let out = fin.map(|f| ease((f - 2.0) / 0.5)).unwrap_or(0.0);
        let cw = (w - 80.0).clamp(520.0, 880.0).min(w - 20.0);
        let ch = (h - 80.0).clamp(380.0, 540.0).min(h - 20.0);
        let (cx, cy) = ((w - cw) / 2.0, (h - ch) / 2.0);
        if fading {
            // The browser is already painted underneath.
            cv.shadow(cx, cy + 10.0, cw, ch, 16.0, 40.0, Color::rgba(0, 0, 0, ((if dark { 120.0 } else { 55.0 }) * (1.0 - out)) as u8));
            cv.fill_rrect(cx, cy, cw, ch, 16.0, fade(p.left, 1.0 - out));
            paint_heart(cv, w / 2.0, h / 2.0, 34.0, fade(p.ink, 1.0 - out), fade(p.left, 1.0 - out));
            if out >= 1.0 {
                self.setup = None;
                self.setup_done = true;
                self.dirty_state = true;
            }
            return;
        }
        // Backdrop: the space's own gradient, softened.
        cv.stops_rect(0.0, 0.0, w, h, 0.0, &th.stops[..th.nstops as usize]);
        if let Some(tile) = self.grain_tile.clone() {
            cv.grain(&tile, 0.0, 0.0, w, h, 0.0, 0.25);
        }
        cv.fill_rect(0.0, 0.0, w, h, if dark { Color::rgba(0, 0, 0, 90) } else { Color::rgba(255, 255, 255, 40) });
        self.hits.push((R::new(0.0, 0.0, w, h), Hit::Setup(SH::Card)));
        cv.shadow(cx, cy + 10.0, cw, ch, 16.0, 40.0, Color::rgba(0, 0, 0, if dark { 120 } else { 55 }));

        // Closing heart, then fade into the browser.
        if let Some(ft) = fin {
            cv.fill_rrect(cx, cy, cw, ch, 16.0, p.left);
            let a = ease((ft - 0.2) / 0.6);
            let grow = 0.7 + 0.3 * ease((ft - 0.2) / 0.9);
            let beat = 1.0 + 0.06 * ((ft - 1.1).max(0.0) * 7.0).sin() * (-(ft - 1.1).max(0.0) * 2.0).exp();
            paint_heart(cv, w / 2.0, h / 2.0, 34.0 * grow * beat, fade(p.ink, a), p.left);
            return;
        }

        if step == 0 {
            cv.fill_rrect(cx, cy, cw, ch, 16.0, p.left);
            let a1 = ease((t - 0.25) / 0.8);
            let a2 = ease((t - 0.75) / 0.8);
            let a3 = ease((t - 1.35) / 0.5);
            let size = (ch * 0.11).clamp(36.0, 58.0);
            let l1 = "Welcome to";
            let l2 = "a gentler web";
            let mid = cy + ch * 0.44;
            let w1 = fonts.measure(gfx::DISPLAY_SERIF, size, l1);
            let w2 = fonts.measure(gfx::DISPLAY_SERIF, size, l2);
            cv.text(w / 2.0 - w1 / 2.0, mid - size * 1.05 + (1.0 - a1) * 10.0, l1, gfx::DISPLAY_SERIF, size, fade(p.ink, a1));
            cv.text(w / 2.0 - w2 / 2.0, mid + (1.0 - a2) * 10.0, l2, gfx::DISPLAY_SERIF, size, fade(p.ink, a2));
            if a3 > 0.0 {
                let (bw, bh) = (56.0, 30.0);
                let (bx, by) = (w / 2.0 - bw / 2.0, cy + ch * 0.6);
                let hov = R::new(bx, by, bw, bh).contains(self.mouse.0, self.mouse.1);
                cv.fill_rrect(bx, by, bw, bh, 7.0, fade(if hov { darken(p.btn, 0.08) } else { p.btn }, a3));
                let (ax, ay) = (w / 2.0, by + bh / 2.0);
                let c = fade(p.btn_ink, a3);
                cv.line(ax - 8.0, ay, ax + 8.0, ay, 1.8, c);
                cv.polyline(&[(ax + 3.0, ay - 5.0), (ax + 8.0, ay), (ax + 3.0, ay + 5.0)], 1.8, c);
                self.hits.push((R::new(bx, by, bw, bh), Hit::Setup(SH::Arrow)));
            }
            return;
        }

        // Two panels.
        let lw = (cw * 0.36).round();
        cv.fill_rrect(cx, cy, cw, ch, 16.0, p.right);
        cv.fill_rrect(cx, cy, lw + 16.0, ch, 16.0, p.left);
        cv.fill_rect(cx + lw, cy, 16.0, ch, p.right);
        cv.fill_rect(cx + lw, cy, 1.0, ch, if dark { Color::rgba(255, 255, 255, 10) } else { Color::rgba(0, 0, 0, 14) });

        let a = ease(t / 0.45);
        let dy = (1.0 - a) * 8.0;
        let pad = 30.0;
        let (title, desc, primary, skip): (&str, String, &str, bool) = match step {
            1 => ("A fresh start, with your things", "Drift can open links from your other apps, and bring along the bookmarks you already have.\n\nYou can change both later in Settings.".into(), "Continue", true),
            2 => ("Your search engine", "Anything you type that isn't an address is searched here. You can switch at any time.".into(), "Next", false),
            3 => ("Your key sites, always close", "Favourites sit at the top of the sidebar in every space, one click away. Pick a few to start with.".into(), "Next", true),
            4 => ("Your space, your colours", "Each space has its own gradient. Drag the dot around and the window follows; add more dots for a blend.".into(), "Next", false),
            _ => ("All set. Let's drift.", {
                let mut d = "Ctrl+T opens a new tab, Ctrl+S hides the sidebar and Ctrl+, opens Settings.".to_string();
                if let Some(s) = &self.setup {
                    if !s.note.is_empty() {
                        d = format!("{}\n\n{}", s.note, d);
                    }
                }
                d
            }, "Start browsing", false),
        };
        let tx = cx + pad;
        let tw = lw - pad * 2.0;
        let mut ty = cy + pad + 24.0 + dy;
        for line in wrap(&fonts, UI_SEMIBOLD, 22.0, title, tw) {
            cv.text(tx, ty, &line, UI_SEMIBOLD, 22.0, fade(p.ink, a));
            ty += 28.0;
        }
        ty += 4.0;
        for line in wrap(&fonts, gfx::SANS, 12.5, &desc, tw) {
            if !line.is_empty() {
                cv.text(tx, ty, &line, gfx::SANS, 12.5, fade(p.sub, a));
            }
            ty += 18.0;
        }
        let by = cy + ch - pad - if skip { 64.0 } else { 38.0 };
        let br = R::new(tx, by, tw, 36.0);
        let hov = br.contains(self.mouse.0, self.mouse.1);
        cv.fill_rrect(br.x, br.y, br.w, br.h, 8.0, fade(if hov { darken(p.btn, 0.07) } else { p.btn }, a));
        let pw = fonts.measure(UI_SEMIBOLD, 13.0, primary);
        cv.text_mid(tx + tw / 2.0 - pw / 2.0, by, 36.0, primary, UI_SEMIBOLD, 13.0, fade(p.btn_ink, a));
        self.hits.push((br, Hit::Setup(SH::Primary)));
        if skip {
            let sw = fonts.measure(UI_MEDIUM, 12.5, "Skip");
            let sr = R::new(tx + tw / 2.0 - sw / 2.0 - 12.0, by + 42.0, sw + 24.0, 24.0);
            let sh = sr.contains(self.mouse.0, self.mouse.1);
            cv.text_mid(tx + tw / 2.0 - sw / 2.0, sr.y, 24.0, "Skip", UI_MEDIUM, 12.5, fade(if sh { p.ink } else { p.sub }, a));
            self.hits.push((sr, Hit::Setup(SH::Skip)));
        }

        // Right side.
        let (rx, rw) = (cx + lw, cw - lw);
        let rcx = rx + rw / 2.0;
        let rcy = cy + ch / 2.0 + dy;
        let s = self.setup.as_ref().unwrap();
        match step {
            1 => {
                let ow = (rw - 120.0).min(300.0);
                let opts = [(true, "Make Drift my default browser"), (false, "Not now")];
                let mut oy = rcy - if s.import.is_some() { 74.0 } else { 46.0 };
                for (v, label) in opts {
                    let r = R::new(rcx - ow / 2.0, oy, ow, 38.0);
                    let on = s.make_default == v;
                    radio_card(cv, &fonts, &p, &r, label, on, a, self.mouse);
                    self.hits.push((r, Hit::Setup(SH::Default(v))));
                    oy += 48.0;
                }
                if let Some((name, list)) = &s.import {
                    oy += 12.0;
                    let r = R::new(rcx - ow / 2.0, oy, ow, 38.0);
                    let label = format!("Bring {} bookmarks from {}", list.len(), name);
                    check_card(cv, &fonts, &p, &r, &label, s.do_import, a, self.mouse);
                    self.hits.push((r, Hit::Setup(SH::Import)));
                }
            }
            2 => {
                let (tw2, th2, gap) = (104.0, 84.0, 14.0);
                let gx = rcx - (tw2 * 3.0 + gap * 2.0) / 2.0;
                let gy = rcy - (th2 * 2.0 + gap) / 2.0;
                let hues = [18.0, 220.0, 195.0, 15.0, 265.0, 150.0];
                for (i, e) in SEARCH_ENGINES.iter().enumerate() {
                    let r = R::new(gx + (i % 3) as f32 * (tw2 + gap), gy + (i / 3) as f32 * (th2 + gap), tw2, th2);
                    let on = s.engine == i;
                    let hov = r.contains(self.mouse.0, self.mouse.1);
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, fade(p.tile, a));
                    cv.stroke_rrect(r.x, r.y, r.w, r.h, 10.0, if on { 2.0 } else { 1.0 }, fade(if on { p.sel } else if hov { p.sub } else { p.line }, a));
                    if let Some(img) = engine_icon(i) {
                        // fit in 28×28, keeping the logo's shape
                        let k = 28.0 / img.width().max(img.height()) as f32;
                        let (iw, ih) = (img.width() as f32 * k, img.height() as f32 * k);
                        cv.image(img, r.x + r.w / 2.0 - iw / 2.0, r.y + 30.0 - ih / 2.0, iw, ih);
                    } else {
                        let bc = hsl(hues[i], 0.62, if dark { 0.6 } else { 0.5 });
                        cv.circle(r.x + r.w / 2.0, r.y + 30.0, 13.0, fade(bc, a));
                    }
                    let nw = fonts.measure(UI_MEDIUM, 11.5, e.1);
                    cv.text(r.x + r.w / 2.0 - nw / 2.0, r.y + 56.0, e.1, UI_MEDIUM, 11.5, fade(p.ink, a));
                    self.hits.push((r, Hit::Setup(SH::Engine(i as u8))));
                }
            }
            3 => {
                // A small sidebar, as it will look.
                let (sw, sh) = (210.0, (ch - 70.0).min(300.0));
                let (sx, sy) = (rcx - sw / 2.0, rcy - sh / 2.0);
                cv.fill_rrect(sx, sy, sw, sh, 12.0, fade(if dark { rgb(34, 34, 38) } else { rgb(248, 247, 251) }, a));
                cv.stroke_rrect(sx, sy, sw, sh, 12.0, 1.0, fade(p.line, a));
                for (i, c) in [rgb(255, 95, 87), rgb(254, 188, 46), rgb(40, 200, 64)].iter().enumerate() {
                    cv.circle(sx + 16.0 + i as f32 * 13.0, sy + 15.0, 4.0, fade(*c, a));
                }
                let (tw3, gap) = ((sw - 28.0 - 16.0) / 3.0, 8.0);
                for (i, k) in KEY_SITES.iter().enumerate() {
                    let r = R::new(sx + 14.0 + (i % 3) as f32 * (tw3 + gap), sy + 32.0 + (i / 3) as f32 * (40.0 + gap), tw3, 40.0);
                    let on = s.keys[i];
                    let hov = r.contains(self.mouse.0, self.mouse.1);
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, fade(if on { if dark { rgb(70, 70, 78) } else { rgb(228, 226, 236) } } else if dark { rgb(46, 46, 51) } else { rgb(240, 239, 244) }, a));
                    if on || hov {
                        cv.stroke_rrect(r.x, r.y, r.w, r.h, 8.0, if on { 1.6 } else { 1.0 }, fade(if on { p.sel } else { p.line }, a));
                    }
                    let bc = hsl(k.2, 0.6, if dark { 0.58 } else { 0.5 });
                    let bc = if on { bc } else { fade(bc, 0.45) };
                    cv.fill_rrect(r.x + r.w / 2.0 - 9.0, r.y + r.h / 2.0 - 9.0, 18.0, 18.0, 5.0, fade(bc, a));
                    let l = &k.0[..1];
                    let lw3 = fonts.measure(UI_SEMIBOLD, 10.5, l);
                    cv.text_mid(r.x + r.w / 2.0 - lw3 / 2.0, r.y + r.h / 2.0 - 9.0, 18.0, l, UI_SEMIBOLD, 10.5, fade(rgb(255, 255, 255), a));
                    self.hits.push((r, Hit::Setup(SH::Key(i as u8))));
                }
                // Names of what's picked, under the grid, like tabs in the sidebar.
                let mut ly = sy + 32.0 + 3.0 * 48.0 + 6.0;
                let picked: Vec<&str> = KEY_SITES.iter().zip(s.keys.iter()).filter(|(_, on)| **on).map(|(k, _)| k.0).collect();
                let lines = ((sy + sh - ly - 8.0) / 26.0).floor().max(0.0) as usize;
                for i in 0..lines.min(3) {
                    let r = R::new(sx + 14.0, ly, sw - 28.0, 22.0);
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 6.0, fade(if dark { rgb(46, 46, 51) } else { rgb(240, 239, 244) }, a));
                    if let Some(n) = picked.get(i) {
                        cv.text_mid(r.x + 10.0, r.y, 22.0, n, UI_MEDIUM, 11.0, fade(p.sub, a));
                    }
                    ly += 26.0;
                }
            }
            4 => {
                let pw = (rw - 90.0).min(300.0);
                let fh = (ch - 190.0).clamp(150.0, 250.0);
                let py = rcy - (fh + 110.0) / 2.0;
                let px = rcx - pw / 2.0;
                self.paint_picker(cv, PickTarget::Theme, px, py, pw, fh, dark);
            }
            _ => {
                paint_heart(cv, rcx, rcy, 30.0, fade(p.sub, a * 0.5), p.right);
            }
        }
    }
}

fn darken(c: Color, k: f32) -> Color {
    let f = |v: u8| -> u8 {
        if v > 128 { (v as f32 * (1.0 - k)) as u8 } else { (v as f32 + (255.0 - v as f32) * k * 1.4) as u8 }
    };
    Color { r: f(c.r), g: f(c.g), b: f(c.b), a: c.a }
}

#[allow(clippy::too_many_arguments)]
fn radio_card(cv: &mut Canvas, fonts: &gfx::Fonts, p: &Pal, r: &R, label: &str, on: bool, a: f32, mouse: (f32, f32)) {
    let hov = r.contains(mouse.0, mouse.1);
    cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, fade(p.tile, a));
    cv.stroke_rrect(r.x, r.y, r.w, r.h, 8.0, if on { 1.6 } else { 1.0 }, fade(if on { p.sel } else if hov { p.sub } else { p.line }, a));
    cv.stroke_circle(r.x + 18.0, r.y + r.h / 2.0, 6.0, 1.3, fade(if on { p.sel } else { p.sub }, a));
    if on {
        cv.circle(r.x + 18.0, r.y + r.h / 2.0, 3.2, fade(p.sel, a));
    }
    let _ = fonts;
    cv.text_mid(r.x + 34.0, r.y, r.h, label, UI_MEDIUM, 12.5, fade(p.ink, a));
}

#[allow(clippy::too_many_arguments)]
fn check_card(cv: &mut Canvas, fonts: &gfx::Fonts, p: &Pal, r: &R, label: &str, on: bool, a: f32, mouse: (f32, f32)) {
    let hov = r.contains(mouse.0, mouse.1);
    cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, fade(p.tile, a));
    cv.stroke_rrect(r.x, r.y, r.w, r.h, 8.0, if on { 1.6 } else { 1.0 }, fade(if on { p.sel } else if hov { p.sub } else { p.line }, a));
    let (bx, by) = (r.x + 12.0, r.y + r.h / 2.0 - 6.5);
    if on {
        cv.fill_rrect(bx, by, 13.0, 13.0, 3.5, fade(p.sel, a));
        cv.polyline(&[(bx + 3.0, by + 6.8), (bx + 5.6, by + 9.4), (bx + 10.2, by + 3.8)], 1.6, fade(p.tile, a));
    } else {
        cv.stroke_rrect(bx, by, 13.0, 13.0, 3.5, 1.3, fade(p.sub, a));
    }
    let l = fonts.ellipsize(UI_MEDIUM, 12.5, label, r.w - 46.0);
    cv.text_mid(r.x + 34.0, r.y, r.h, &l, UI_MEDIUM, 12.5, fade(p.ink, a));
}

/// An outlined heart with a small sparkle, centred on (cx, cy).
pub fn paint_heart(cv: &mut Canvas, cx: f32, cy: f32, s: f32, c: Color, bg: Color) {
    if c.a == 0 {
        return;
    }
    let k = s / 17.0;
    let pts: Vec<(f32, f32)> = (0..=96)
        .map(|i| {
            let t = i as f32 / 96.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            (cx + x * k, cy - y * k - 1.5 * k)
        })
        .collect();
    cv.polyline(&pts, (s * 0.11).max(1.5), c);
    // sparkle at the lower right
    let (sx, sy, r) = (cx + 12.5 * k, cy + 8.0 * k, 5.5 * k);
    let star: Vec<(f32, f32)> = (0..8)
        .map(|i| {
            let ang = i as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
            let rr = if i % 2 == 0 { r } else { r * 0.32 };
            (sx + ang.cos() * rr, sy + ang.sin() * rr)
        })
        .collect();
    // clear a gap in the outline around the sparkle
    cv.circle(sx, sy, r * 1.05, bg);
    cv.polygon(&star, c);
}
