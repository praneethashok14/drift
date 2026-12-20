//! Permission UI: the request prompt, the address-bar indicator, the Site Settings
//! popover and in-window notifications. Every control here reads from and writes to
//! the permission store in `perms.rs`; nothing is drawn that doesn't change behaviour.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{self, Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::icons::{self, Icon};
use crate::js::JsIn;
use crate::page::Page;
use crate::perms::{self, Setting, State};
use std::time::Instant;

/// Who is waiting for the answer to a prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum Waiter {
    /// A promise from `Notification.requestPermission`, `permissions`-gated fetch, ...
    Perm(u32),
    /// `navigator.clipboard.readText()`: gets the text when allowed.
    Clip(u32),
}

pub struct PermPrompt {
    pub page: u64,
    pub origin: String,
    pub host: String,
    pub key: String,
    pub waiters: Vec<Waiter>,
    pub shown: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PermHit {
    /// 0 = Block, 1 = Allow this time, 2 = Allow, 3 = dismiss (no decision saved)
    Answer(u8),
    Card,
    Indicator,
    Panel,
    Set(String, Setting),
    Reset,
    All,
    Reload,
    OpenPopup(usize),
    CloseNote(usize),
}

const INK: Color = Color { r: 24, g: 24, b: 34, a: 255 };
const SUB: Color = Color { r: 120, g: 120, b: 132, a: 255 };

fn darken(c: Color, f: f32) -> Color {
    let k = 1.0 - f;
    Color::rgba((c.r as f32 * k) as u8, (c.g as f32 * k) as u8, (c.b as f32 * k) as u8, c.a)
}

fn black(a: u8) -> Color {
    Color::rgba(0, 0, 0, a)
}

pub fn icon_for(key: &str) -> Icon {
    match key {
        "notifications" => Icon::Bell,
        "clipboard-read" | "clipboard-write" => Icon::Clipboard,
        "local-network-access" => Icon::Network,
        "automatic-downloads" => Icon::Download2,
        "popups" => Icon::Popup,
        "images" => Icon::Camera,
        "javascript" => Icon::Command,
        "third-party-cookies" => Icon::Globe,
        _ => Icon::Sliders,
    }
}

/// What the prompt says the site wants to do.
pub fn ask_text(key: &str) -> &'static str {
    match key {
        "notifications" => "Show notifications",
        "clipboard-read" => "See text you copy to the clipboard",
        "local-network-access" => "Access devices on your local network",
        "automatic-downloads" => "Download multiple files",
        _ => "Use a browser feature",
    }
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

impl Browser {
    /// Every live page: tabs in all spaces, favorites, Peek and Little Drift windows.
    pub fn all_pages(&mut self) -> Vec<&mut Page> {
        let mut v: Vec<&mut Page> = vec![];
        for t in self.favorites.iter_mut() {
            if let Some(p) = t.page.as_mut() {
                v.push(p);
            }
        }
        for s in self.spaces.iter_mut() {
            for e in s.pinned.iter_mut() {
                match e {
                    Entry::Tab(t) => {
                        if let Some(p) = t.page.as_mut() {
                            v.push(p);
                        }
                    }
                    Entry::Folder(f) => {
                        for t in f.tabs.iter_mut() {
                            if let Some(p) = t.page.as_mut() {
                                v.push(p);
                            }
                        }
                    }
                }
            }
            for t in s.today.iter_mut() {
                if let Some(p) = t.page.as_mut() {
                    v.push(p);
                }
            }
        }
        if let Some(pk) = self.peek.as_mut() {
            v.push(&mut pk.page);
        }
        for l in self.little.iter_mut() {
            v.push(&mut l.page);
        }
        v
    }

    fn send_js(&mut self, page: u64, m: JsIn) {
        if let Some(p) = self.all_pages().into_iter().find(|p| p.id == page) {
            if let Some(j) = &p.js {
                let _ = j.tx.send(m);
            }
        }
    }

    /// Tell every page of `origin` that its permissions changed (fires PermissionStatus `change`).
    fn perm_changed(&mut self, origin: &str) {
        for p in self.all_pages() {
            if perms::origin_of(&p.url) == origin {
                if let Some(j) = &p.js {
                    let _ = j.tx.send(JsIn::Eval("__drift_perm_changed && __drift_perm_changed()".into()));
                }
            }
        }
    }

    fn answer(&mut self, page: u64, w: &Waiter, st: Option<State>, dismissed: bool) {
        let value = match w {
            Waiter::Perm(_) => json_str(match (st, dismissed) {
                (Some(State::Granted), _) => "granted",
                (_, true) => "default",
                _ => "denied",
            }),
            Waiter::Clip(_) => {
                if st == Some(State::Granted) {
                    let t = self.clipboard.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
                    json_str(&t)
                } else {
                    "null".into()
                }
            }
        };
        let id = match w {
            Waiter::Perm(i) | Waiter::Clip(i) => *i,
        };
        self.send_js(page, JsIn::Resolve { id, value });
    }

    /// A script asked for `key`. Answers at once when the user already decided; otherwise
    /// queues a prompt. Nothing is ever granted without a stored or explicit decision.
    pub fn perm_request(&mut self, page_id: u64, key: &str, w: Waiter) {
        let Some((url, host)) = self.all_pages().into_iter().find(|p| p.id == page_id).map(|p| {
            if !p.perm_used.iter().any(|k| k == key) {
                p.perm_used.push(key.to_string());
            }
            let host = if p.url.host.is_empty() {
                let f = p.url.path.rsplit('/').next().unwrap_or("").to_string();
                if f.is_empty() { "This page".to_string() } else { f }
            } else {
                p.url.host.clone()
            };
            (p.url.clone(), host)
        }) else {
            return;
        };
        match perms::state(&url, key) {
            Some(State::Prompt) => {
                let origin = perms::origin_of(&url);
                if let Some(pp) = self.perm_prompts.iter_mut().find(|pp| pp.page == page_id && pp.key == key) {
                    pp.waiters.push(w);
                } else {
                    self.perm_prompts.push(PermPrompt { page: page_id, origin, host, key: key.to_string(), waiters: vec![w], shown: Instant::now() });
                }
            }
            st => self.answer(page_id, &w, st, false),
        }
    }

    pub fn visible_page_id(&mut self) -> Option<u64> {
        self.active_page_mut().map(|p| p.id)
    }

    /// Index of the prompt to show for the visible page; drops prompts whose page left.
    pub fn visible_prompt(&mut self) -> Option<usize> {
        let live: Vec<(u64, String, bool)> = self.all_pages().into_iter().map(|p| (p.id, perms::origin_of(&p.url), p.js.is_some())).collect();
        self.perm_prompts.retain(|pp| live.iter().any(|(id, o, js)| *id == pp.page && *o == pp.origin && *js));
        let vis = self.visible_page_id()?;
        self.perm_prompts.iter().position(|pp| pp.page == vis)
    }

    pub fn perm_answer(&mut self, choice: u8) {
        let Some(i) = self.visible_prompt() else { return };
        let pp = self.perm_prompts.remove(i);
        match choice {
            0 => perms::set_site(&pp.origin, &pp.key, Some(Setting::Block)),
            1 => perms::grant_once(&pp.origin, &pp.key),
            2 => perms::set_site(&pp.origin, &pp.key, Some(Setting::Allow)),
            _ => {}
        }
        let dismissed = choice == 3;
        let url = crate::net::Url::parse(&format!("{}/", pp.origin));
        let st = url.as_ref().and_then(|u| perms::state(u, &pp.key));
        for w in &pp.waiters {
            self.answer(pp.page, w, st, dismissed);
        }
        if !dismissed {
            // Other tabs of the same site waiting on the same question get the same answer.
            let same: Vec<PermPrompt> = {
                let mut v = vec![];
                let mut k = 0;
                while k < self.perm_prompts.len() {
                    if self.perm_prompts[k].origin == pp.origin && self.perm_prompts[k].key == pp.key {
                        v.push(self.perm_prompts.remove(k));
                    } else {
                        k += 1;
                    }
                }
                v
            };
            for o in same {
                for w in &o.waiters {
                    self.answer(o.page, w, st, false);
                }
            }
            self.perm_changed(&pp.origin);
        }
    }

    pub fn notify(&mut self, host: &str, title: &str, body: &str) {
        self.notes.push((host.to_string(), title.to_string(), body.to_string(), Instant::now()));
        if self.notes.len() > 4 {
            self.notes.remove(0);
        }
    }

    pub fn perm_animating(&self) -> bool {
        !self.notes.is_empty() || self.perm_prompts.iter().any(|p| p.shown.elapsed().as_secs_f32() < 0.3)
    }

    // ---------------- painting ----------------

    pub fn paint_perm_layers(&mut self, cv: &mut Canvas, th: &Theme) {
        if self.site_panel {
            self.paint_site_panel(cv, th);
        }
        if let Some(i) = self.visible_prompt() {
            self.paint_prompt(cv, th, i);
        }
        self.paint_notes(cv, th);
    }

    /// Where popovers hang from: the content's top-left corner, next to the address bar.
    fn pop_origin(&self) -> (f32, f32) {
        let (x0, y0, _, _) = self.content_rect();
        (x0 + 10.0, y0 + 10.0)
    }

    fn button(&mut self, cv: &mut Canvas, r: R, label: &str, primary: bool, th: &Theme, hit: PermHit) {
        let hov = r.contains(self.mouse.0, self.mouse.1);
        let bg = if primary {
            if hov { darken(th.accent, 0.08) } else { th.accent }
        } else {
            black(if hov { 22 } else { 12 })
        };
        cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, bg);
        let fonts = self.fonts.clone();
        let tw = fonts.measure(UI_SEMIBOLD, 12.5, label);
        cv.text_mid(r.x + (r.w - tw) / 2.0, r.y, r.h, label, UI_SEMIBOLD, 12.5, if primary { Color::WHITE } else { INK });
        self.hits.push((r, Hit::Perm(hit)));
    }

    fn paint_prompt(&mut self, cv: &mut Canvas, th: &Theme, i: usize) {
        let fonts = self.fonts.clone();
        let (host, key, age) = {
            let p = &self.perm_prompts[i];
            (p.host.trim_start_matches("www.").to_string(), p.key.clone(), p.shown.elapsed().as_secs_f32())
        };
        let once = perms::cap(&key).map(|c| c.once).unwrap_or(false);
        let a = (age / 0.18).min(1.0);
        let (x, y0) = self.pop_origin();
        let y = y0 - (1.0 - a) * 8.0;
        let w = 352.0;
        let h = 132.0;
        cv.shadow(x, y, w, h, 14.0, 24.0, black((70.0 * a) as u8));
        cv.fill_rrect(x, y, w, h, 14.0, Color::rgb(252, 252, 253));
        self.hits.push((R::new(x, y, w, h), Hit::Perm(PermHit::Card)));
        // site + request
        let t = format!("{host} wants to");
        cv.text_mid(x + 18.0, y + 14.0, 22.0, &fonts.ellipsize(UI_SEMIBOLD, 14.0, &t, w - 70.0), UI_SEMIBOLD, 14.0, INK);
        let ar = R::new(x + 18.0, y + 44.0, w - 36.0, 34.0);
        cv.fill_rrect(ar.x, ar.y, ar.w, ar.h, 9.0, black(7));
        cv.fill_rrect(ar.x + 6.0, ar.y + 5.0, 24.0, 24.0, 7.0, th.accent.with_alpha(0.16));
        icons::draw(cv, icon_for(&key), ar.x + 18.0, ar.y + 17.0, 14.0, darken(th.accent, 0.15));
        cv.text_mid(ar.x + 40.0, ar.y, ar.h, ask_text(&key), UI_MEDIUM, 13.0, INK);
        // close = dismiss
        let cr = R::new(x + w - 38.0, y + 12.0, 26.0, 26.0);
        if cr.contains(self.mouse.0, self.mouse.1) {
            cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 7.0, black(12));
        }
        icons::draw(cv, Icon::Close, cr.x + 13.0, cr.y + 13.0, 10.0, Color::rgb(80, 80, 90));
        self.hits.push((cr, Hit::Perm(PermHit::Answer(3))));
        // Block · Allow this time · Allow
        let by = y + h - 44.0;
        let mut bx = x + w - 18.0;
        let mut btns: Vec<(&str, u8, bool)> = vec![("Allow", 2, true)];
        if once {
            btns.push(("Allow this time", 1, false));
        }
        btns.push(("Block", 0, false));
        for (label, c, primary) in btns {
            let bw = fonts.measure(UI_SEMIBOLD, 12.5, label) + 28.0;
            bx -= bw;
            self.button(cv, R::new(bx, by, bw, 30.0), label, primary, th, PermHit::Answer(c));
            bx -= 8.0;
        }
    }

    fn paint_notes(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        self.notes.retain(|n| n.3.elapsed().as_secs_f32() < 7.0);
        let (x0, y0, cw, _) = self.content_rect();
        let w = 320.0;
        let x = x0 + cw - w - 12.0;
        let mut y = y0 + 12.0;
        let notes = self.notes.clone();
        for (i, (host, title, body, at)) in notes.iter().enumerate().rev() {
            let el = at.elapsed().as_secs_f32();
            let a = if el > 6.6 { (7.0 - el) / 0.4 } else { (el / 0.2).min(1.0) };
            let h = if body.is_empty() { 58.0 } else { 76.0 };
            let xx = x + (1.0 - a) * 24.0;
            cv.shadow(xx, y, w, h, 14.0, 20.0, black((60.0 * a) as u8));
            cv.fill_rrect(xx, y, w, h, 14.0, Color::rgba(252, 252, 253, (255.0 * a) as u8));
            cv.fill_rrect(xx + 12.0, y + 14.0, 30.0, 30.0, 8.0, th.accent);
            icons::draw(cv, Icon::Bell, xx + 27.0, y + 29.0, 15.0, Color::WHITE);
            let tw = w - 72.0;
            cv.text_mid(xx + 54.0, y + 8.0, 18.0, &fonts.ellipsize(gfx::SANS, 11.5, host.trim_start_matches("www."), tw), gfx::SANS, 11.5, SUB);
            cv.text_mid(xx + 54.0, y + 25.0, 20.0, &fonts.ellipsize(UI_SEMIBOLD, 13.5, title, tw), UI_SEMIBOLD, 13.5, INK);
            if !body.is_empty() {
                cv.text_mid(xx + 54.0, y + 45.0, 20.0, &fonts.ellipsize(gfx::SANS, 12.5, body, tw), gfx::SANS, 12.5, Color::rgb(70, 70, 82));
            }
            let r = R::new(xx, y, w, h);
            self.hits.push((r, Hit::Perm(PermHit::CloseNote(i))));
            y += h + 8.0;
        }
    }

    /// Address-bar indicator: drawn at `r` inside the URL pill. Shows when the page used
    /// or was refused something, or on hover.
    pub fn paint_perm_indicator(&mut self, cv: &mut Canvas, th: &Theme, r: R, pill_hover: bool) {
        let (used, blocked, secure) = match self.active_page_mut() {
            Some(p) => {
                let blocked = !p.blocked_popups.is_empty() || p.perm_used.iter().any(|k| perms::state(&p.url, k) == Some(State::Denied));
                (!p.perm_used.is_empty() || !p.blocked_popups.is_empty(), blocked, perms::is_secure(&p.url))
            }
            None => return,
        };
        let hov = r.contains(self.mouse.0, self.mouse.1);
        if !(used || pill_hover || self.site_panel || !secure) {
            self.hits.push((r, Hit::Perm(PermHit::Indicator)));
            return;
        }
        if hov || self.site_panel {
            cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, th.hover);
        }
        let ic = if !secure { Icon::Unlock } else { Icon::Sliders };
        icons::draw(cv, ic, r.x + 13.0, r.y + 13.0, 14.0, if used { th.text } else { th.sub });
        if blocked {
            cv.circle(r.x + 20.0, r.y + 6.0, 3.5, Color::rgb(235, 72, 60));
        } else if used {
            cv.circle(r.x + 20.0, r.y + 6.0, 3.5, th.accent);
        }
        self.hits.push((r, Hit::Perm(PermHit::Indicator)));
    }

    pub fn site_panel_rect(&mut self) -> R {
        let (x, y) = self.pop_origin();
        let n = perms::controllable().count() as f32;
        let pops = self.active_page_mut().map(|p| p.blocked_popups.len().min(3)).unwrap_or(0) as f32;
        let h = 74.0 + n * 46.0 + if pops > 0.0 { 34.0 + pops * 30.0 } else { 0.0 } + 62.0;
        R::new(x, y, 372.0, h)
    }

    fn paint_site_panel(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let Some((url, popups, used)) = self.active_page_mut().map(|p| (p.url.clone(), p.blocked_popups.clone(), p.perm_used.clone())) else {
            self.site_panel = false;
            return;
        };
        let origin = perms::origin_of(&url);
        let pr = self.site_panel_rect();
        let (x, y, w, h) = (pr.x, pr.y, pr.w, pr.h);
        cv.shadow(x, y, w, h, 14.0, 24.0, black(70));
        cv.fill_rrect(x, y, w, h, 14.0, Color::rgb(252, 252, 253));
        self.hits.push((pr, Hit::Perm(PermHit::Panel)));
        // header
        let secure = perms::is_secure(&url);
        cv.fill_rrect(x + 16.0, y + 16.0, 34.0, 34.0, 9.0, if secure { th.accent.with_alpha(0.14) } else { Color::rgba(235, 72, 60, 36) });
        icons::draw(cv, if secure { Icon::Lock } else { Icon::Unlock }, x + 33.0, y + 33.0, 15.0, if secure { darken(th.accent, 0.15) } else { Color::rgb(200, 50, 40) });
        let host = if url.host.is_empty() { url.to_string() } else { url.host.trim_start_matches("www.").to_string() };
        cv.text_mid(x + 60.0, y + 14.0, 20.0, &fonts.ellipsize(UI_SEMIBOLD, 14.5, &host, w - 120.0), UI_SEMIBOLD, 14.5, INK);
        let sec = match url.scheme.as_str() {
            "https" => "Connection is secure",
            "file" => "File on this computer",
            "drift" => "Drift page",
            _ if secure => "Local address",
            _ => "Not secure — some permissions are unavailable",
        };
        cv.text_mid(x + 60.0, y + 33.0, 18.0, sec, gfx::SANS, 12.0, SUB);
        let cr = R::new(x + w - 38.0, y + 14.0, 26.0, 26.0);
        if cr.contains(self.mouse.0, self.mouse.1) {
            cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 7.0, black(12));
        }
        icons::draw(cv, Icon::Close, cr.x + 13.0, cr.y + 13.0, 10.0, Color::rgb(80, 80, 90));
        self.hits.push((cr, Hit::Perm(PermHit::Indicator)));
        cv.fill_rect(x + 16.0, y + 64.0, w - 32.0, 1.0, black(14));
        // one row per controllable permission / site setting
        let mut ry = y + 72.0;
        for c in perms::controllable() {
            let cur = perms::setting(&origin, c.key);
            let exception = perms::site_setting(&origin, c.key).is_some();
            let once = perms::has_session_grant(&origin, c.key);
            let insecure = c.secure && !secure;
            let in_use = used.iter().any(|k| k == c.key);
            cv.fill_rrect(x + 16.0, ry + 8.0, 28.0, 28.0, 8.0, if in_use { th.accent } else { black(10) });
            icons::draw(cv, icon_for(c.key), x + 30.0, ry + 22.0, 14.0, if in_use { Color::WHITE } else { Color::rgb(70, 70, 82) });
            cv.text_mid(x + 54.0, ry + 4.0, 20.0, c.label, UI_SEMIBOLD, 13.0, INK);
            let sub = if insecure {
                "Needs a secure (https) connection".to_string()
            } else if once {
                "Allowed this time".to_string()
            } else if exception {
                format!("{} for this site", cur.label())
            } else {
                format!("Default: {}", cur.label())
            };
            cv.text_mid(x + 54.0, ry + 22.0, 18.0, &sub, gfx::SANS, 11.5, SUB);
            // segmented control
            let seg_w = 46.0;
            let n = c.choices.len() as f32;
            let sx = x + w - 16.0 - seg_w * n;
            let sr = R::new(sx, ry + 10.0, seg_w * n, 26.0);
            cv.fill_rrect(sr.x, sr.y, sr.w, sr.h, 8.0, black(if insecure { 5 } else { 10 }));
            for (k, ch) in c.choices.iter().enumerate() {
                let r = R::new(sx + k as f32 * seg_w + 2.0, sr.y + 2.0, seg_w - 4.0, 22.0);
                let on = !insecure && *ch == cur && !once;
                if on {
                    cv.shadow(r.x, r.y, r.w, r.h, 6.0, 4.0, black(22));
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 6.0, Color::WHITE);
                } else if !insecure && r.contains(self.mouse.0, self.mouse.1) {
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 6.0, black(10));
                }
                let lbl = ch.label();
                let tw = fonts.measure(UI_MEDIUM, 11.5, lbl);
                let col = if insecure { Color::rgb(180, 180, 188) } else if on { if *ch == Setting::Block { Color::rgb(200, 50, 40) } else { INK } } else { SUB };
                cv.text_mid(r.x + (r.w - tw) / 2.0, r.y, r.h, lbl, UI_MEDIUM, 11.5, col);
                if !insecure {
                    self.hits.push((r, Hit::Perm(PermHit::Set(c.key.to_string(), *ch))));
                }
            }
            ry += 46.0;
        }
        if !popups.is_empty() {
            cv.fill_rect(x + 16.0, ry + 2.0, w - 32.0, 1.0, black(14));
            cv.text_mid(x + 18.0, ry + 8.0, 22.0, &format!("Pop-ups blocked on this page ({})", popups.len()), UI_SEMIBOLD, 12.5, INK);
            ry += 34.0;
            for (k, u) in popups.iter().take(3).enumerate() {
                let r = R::new(x + 12.0, ry, w - 24.0, 28.0);
                if r.contains(self.mouse.0, self.mouse.1) {
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, black(8));
                }
                icons::draw(cv, Icon::Popup, r.x + 14.0, r.y + 14.0, 12.0, SUB);
                cv.text_mid(r.x + 30.0, r.y, r.h, &fonts.ellipsize(gfx::SANS, 12.0, u, r.w - 90.0), gfx::SANS, 12.0, Color::rgb(60, 60, 72));
                cv.text_mid(r.x + r.w - 44.0, r.y, r.h, "Open", UI_SEMIBOLD, 12.0, darken(th.accent, 0.1));
                self.hits.push((r, Hit::Perm(PermHit::OpenPopup(k))));
                ry += 30.0;
            }
        }
        // footer
        let fy = y + h - 50.0;
        cv.fill_rect(x + 16.0, fy - 6.0, w - 32.0, 1.0, black(14));
        let has_any = perms::sites().iter().any(|(o, _)| *o == origin);
        if self.site_reload {
            self.button(cv, R::new(x + 16.0, fy + 4.0, 92.0, 30.0), "Reload", true, th, PermHit::Reload);
        } else if has_any {
            self.button(cv, R::new(x + 16.0, fy + 4.0, 136.0, 30.0), "Reset permissions", false, th, PermHit::Reset);
        }
        let lbl = "All site settings…";
        let tw = fonts.measure(UI_SEMIBOLD, 12.5, lbl) + 28.0;
        self.button(cv, R::new(x + w - 16.0 - tw, fy + 4.0, tw, 30.0), lbl, false, th, PermHit::All);
    }

    // ---------------- input ----------------

    /// Returns true when the click was consumed by permission UI.
    pub fn perm_down(&mut self, hit: &Option<Hit>, x: f32, y: f32) -> bool {
        if let Some(Hit::Perm(h)) = hit {
            match h.clone() {
                PermHit::Answer(c) => self.perm_answer(c),
                PermHit::Card | PermHit::Panel => {}
                PermHit::Indicator => {
                    self.site_panel = !self.site_panel;
                    self.site_reload = false;
                    self.boost_panel = false;
                }
                PermHit::Set(key, v) => {
                    let Some(url) = self.active_page_mut().map(|p| p.url.clone()) else { return true };
                    let origin = perms::origin_of(&url);
                    let def = perms::default_setting(&key);
                    perms::set_site(&origin, &key, if v == def { None } else { Some(v) });
                    if matches!(key.as_str(), "javascript" | "images" | "third-party-cookies") {
                        self.site_reload = true;
                    }
                    self.perm_changed(&origin);
                }
                PermHit::Reset => {
                    if let Some(url) = self.active_page_mut().map(|p| p.url.clone()) {
                        let origin = perms::origin_of(&url);
                        perms::clear_site(&origin);
                        self.site_reload = true;
                        self.perm_changed(&origin);
                        self.toast("Permissions reset for this site");
                    }
                }
                PermHit::All => {
                    self.site_panel = false;
                    self.new_tab("drift://settings/permissions");
                }
                PermHit::Reload => {
                    self.site_panel = false;
                    self.site_reload = false;
                    self.reload();
                }
                PermHit::OpenPopup(k) => {
                    let u = self.active_page_mut().and_then(|p| if k < p.blocked_popups.len() { Some(p.blocked_popups.remove(k)) } else { None });
                    if let Some(u) = u {
                        self.site_panel = false;
                        self.new_tab(&u);
                    }
                }
                PermHit::CloseNote(i) => {
                    if i < self.notes.len() {
                        self.notes.remove(i);
                    }
                }
            }
            return true;
        }
        if self.site_panel {
            let r = self.site_panel_rect();
            if !r.contains(x, y) {
                self.site_panel = false;
                return true;
            }
        }
        false
    }

    /// Esc: dismiss the prompt / close Site Settings / leave page fullscreen.
    pub fn perm_esc(&mut self) -> bool {
        if self.site_panel {
            self.site_panel = false;
            return true;
        }
        if self.visible_prompt().is_some() {
            self.perm_answer(3);
            return true;
        }
        if self.page_fullscreen.is_some() {
            self.exit_page_fullscreen();
            return true;
        }
        false
    }

    pub fn enter_page_fullscreen(&mut self) {
        if self.page_fullscreen.is_none() {
            self.page_fullscreen = Some(self.sidebar_visible);
            self.sidebar_visible = false;
            self.requests.push(Req::Fullscreen(true));
            self.toast("Press Esc to exit full screen");
        }
    }

    pub fn exit_page_fullscreen(&mut self) {
        if let Some(sb) = self.page_fullscreen.take() {
            self.sidebar_visible = sb;
            self.requests.push(Req::Fullscreen(false));
            if let Some(p) = self.active_page_mut() {
                if let Some(j) = &p.js {
                    let _ = j.tx.send(JsIn::Eval("__drift_fullscreen_exited()".into()));
                }
            }
        }
    }
}
