//! Web pages through Servo. Drift keeps its tabs, history, Spaces and UI; for http(s)
//! pages it records where each page goes (a slot), the app renders the page there with
//! Servo (see webhost.rs), and Servo reports back what happens in it.

use crate::browser::*;
use crate::engine::layout::R;
use crate::net::Url;
use crate::page::{LoadKind, Page};
use std::sync::Arc;

/// What the browser asks a page's web view to do.
#[derive(Debug, Clone)]
pub enum WebCmd {
    Load(String),
    Reload,
    Zoom(f64),
    Eval(String),
    /// Find in page: the text and which match to show.
    Find(String, usize),
    Input(WebInput),
}

/// Mouse and keyboard input for a page; positions in logical px of its window.
#[derive(Debug, Clone)]
pub enum WebInput {
    Move(f32, f32),
    Down(Btn, f32, f32),
    Up(Btn, f32, f32),
    /// dx, dy (Drift's sign: positive = towards the top), at x, y
    Wheel(f32, f32, f32, f32, Mods),
    Leave,
    Key(K, Mods, bool),
    Text(String),
}

/// What a web view reports.
#[derive(Debug, Clone)]
pub enum WebEvt {
    Started(String),
    /// The page's address changed (a link, a redirect, history.pushState).
    Url(String),
    /// The link under the mouse.
    Status(Option<String>),
    Cursor(CursorKind),
    Finished(String),
    Title(String),
    /// target=_blank and window.open
    NewWindow(String),
    Icon(String),
    /// Find in page: how many matches.
    Found(usize),
    /// The page couldn't load (no connection, DNS, refused): url, reason.
    Failed(String, String),
    Download { url: String, path: Option<String>, ok: bool },
}

/// Where a web view should be this frame: window (None = main, Some = Little Drift id),
/// page id, rectangle in that window, the page's URL, and its profile (Space id).
#[derive(Debug, Clone)]
pub struct WebSlot {
    pub win: Option<u64>,
    pub page: u64,
    pub r: R,
    pub url: String,
    pub profile: u64,
}

/// Find-in-page for a web view: counts matches, marks match `idx`, scrolls to it and
/// returns the count.
pub fn find_js(q: &str, idx: usize) -> String {
    let q = serde_json::to_string(q).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  const q = {q}.toLowerCase(); const want = {idx};
  let mark = document.getElementById('__drift_find');
  if (mark) mark.remove();
  if (!q || !document.body) return 0;
  const tw = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let n = 0, hit = null;
  for (let t = tw.nextNode(); t; t = tw.nextNode()) {{
    const p = t.parentElement; if (!p || p.closest('script,style,noscript')) continue;
    const s = t.data.toLowerCase();
    for (let i = s.indexOf(q); i !== -1; i = s.indexOf(q, i + q.length)) {{ if (n === want) hit = [t, i]; n++; }}
  }}
  if (hit) {{
    const r = document.createRange(); r.setStart(hit[0], hit[1]); r.setEnd(hit[0], hit[1] + q.length);
    let b = r.getBoundingClientRect();
    if (b.top < 80 || b.bottom > innerHeight - 40) {{ scrollBy(0, b.top - innerHeight / 3); b = r.getBoundingClientRect(); }}
    mark = document.createElement('div'); mark.id = '__drift_find';
    mark.style.cssText = `position:absolute;left:${{b.left + scrollX - 2}}px;top:${{b.top + scrollY - 1}}px;width:${{b.width + 4}}px;height:${{b.height + 2}}px;background:rgba(255,200,0,.45);border-radius:3px;pointer-events:none;z-index:2147483647`;
    document.documentElement.appendChild(mark);
  }}
  return n;
}})()"#
    )
}

pub fn is_web_url(url: &Url) -> bool {
    url.scheme == "http" || url.scheme == "https"
}

impl Browser {
    /// Hands an http(s) load to the page's web view. Returns false for pages Drift's own
    /// engine draws (drift://, error pages, Fishing, or when the web engine is off).
    /// `prev` is the address the page showed before this load (the same one: a reload).
    pub fn web_load(&mut self, page: &mut Page, url: &Url, prev: &str) -> bool {
        if !self.web_engine || !is_web_url(url) {
            page.web = false;
            return false;
        }
        let same = page.web && prev == url.to_string() && page.doc.is_none();
        page.web = true;
        page.web_expect = true;
        page.doc = None;
        page.layout = None;
        page.error = None;
        page.loading = true;
        page.progress = 0.15;
        page.url = url.clone();
        page.find.clear();
        let cmd = if same { WebCmd::Reload } else { WebCmd::Load(url.to_string()) };
        self.web_cmds.push((page.id, cmd));
        let z = page.zoom() as f64;
        if (z - 1.0).abs() > 0.001 {
            self.web_cmds.push((page.id, WebCmd::Zoom(z)));
        }
        true
    }

    /// Script that puts the page's boost (or nothing) into a web view.
    pub fn web_boost_js(p: &Page) -> String {
        let css = serde_json::to_string(&p.boost.web_css()).unwrap_or_else(|_| "\"\"".into());
        format!(
            "(() => {{ const css = {css}; let s = document.getElementById('__drift_boost'); \
             if (!css) {{ if (s) s.remove(); return; }} \
             if (!s) {{ s = document.createElement('style'); s.id = '__drift_boost'; (document.head || document.documentElement).appendChild(s); }} \
             s.textContent = css; }})()"
        )
    }

    /// Re-applies boosts (CSS and zoom) to the web views of pages on `host`.
    pub fn web_reboost(&mut self, host: &str) {
        let mut cmds = vec![];
        let mut add = |p: &Page| {
            if p.web && p.url.host == host {
                cmds.push((p.id, WebCmd::Eval(Self::web_boost_js(p))));
                cmds.push((p.id, WebCmd::Zoom(p.zoom() as f64)));
            }
        };
        for id in self.all_tab_ids() {
            if let Some(p) = self.tab(id).and_then(|t| t.page.as_ref()) {
                add(p);
            }
        }
        if let Some(pk) = &self.peek {
            add(&pk.page);
        }
        for l in &self.little {
            add(&l.page);
        }
        self.web_cmds.extend(cmds);
    }

    /// Page ids that still exist (their web views are kept; the rest are dropped).
    pub fn live_pages(&self) -> Vec<u64> {
        let mut v: Vec<u64> = vec![];
        for id in self.all_tab_ids() {
            if let Some(p) = self.tab(id).and_then(|t| t.page.as_ref()) {
                v.push(p.id);
            }
        }
        if let Some(pk) = &self.peek {
            v.push(pk.page.id);
        }
        v.extend(self.little.iter().map(|l| l.page.id));
        v
    }

    /// The web page under (x, y) in the main window, if nothing of Drift's is on top.
    pub fn web_at(&self, x: f32, y: f32) -> Option<u64> {
        let top = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| h.clone());
        if !matches!(top, Some(Hit::Page) | Some(Hit::Pane(_))) {
            return None;
        }
        self.web_slots.iter().rev().find(|s| s.win.is_none() && s.r.contains(x, y)).map(|s| s.page)
    }

    /// Sends input to page `pid`.
    pub fn web_input(&mut self, pid: u64, inp: WebInput) {
        self.web_cmds.push((pid, WebCmd::Input(inp)));
    }

    /// Records where a web-view page goes this frame.
    pub fn web_slot(&mut self, win: Option<u64>, info: Option<(u64, String)>, r: R) {
        if let Some((page, url)) = info {
            let profile = self.space().id;
            self.web_slots.push(WebSlot { win, page, r, url, profile });
        }
    }

    /// (page id, URL) of a page that a web view shows.
    pub fn web_info(p: &Page) -> Option<(u64, String)> {
        p.web.then(|| (p.id, p.url.to_string()))
    }

    /// Applies an event from page `pid`'s web view.
    pub fn web_event(&mut self, pid: u64, ev: WebEvt) {
        match ev {
            WebEvt::Status(s) => {
                if self.web_at(self.mouse.0, self.mouse.1) == Some(pid) {
                    self.hover_link = s.clone();
                }
                self.web_hover = s;
                return;
            }
            WebEvt::Cursor(c) => {
                if self.web_at(self.mouse.0, self.mouse.1) == Some(pid) {
                    self.cursor = c;
                }
                self.web_cursor = c;
                return;
            }
            WebEvt::Found(n) => {
                if let Some(p) = self.active_page_mut().filter(|p| p.id == pid) {
                    p.find = vec![R::default(); n];
                    if p.find_idx >= n {
                        p.find_idx = 0;
                    }
                }
                return;
            }
            WebEvt::Failed(u, err) => {
                let tab = self.all_tab_ids().into_iter().find(|&id| self.tab(id).and_then(|t| t.page.as_ref()).map(|p| p.id) == Some(pid));
                match tab {
                    Some(id) => {
                        let (vw, _) = self.view_size();
                        self.show_offline(id, &u, &err, vw);
                    }
                    None => self.toast(&format!("Couldn't load {u}")),
                }
                return;
            }
            WebEvt::NewWindow(u) => {
                if !u.is_empty() && u != "about:blank" {
                    self.new_tab(&u);
                }
                return;
            }
            WebEvt::Download { url, path, ok } => {
                if ok {
                    let path = path.unwrap_or_default();
                    let name = std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| url.clone());
                    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    self.downloads.insert(0, crate::state::DownloadS { path, url, time: crate::state::now(), bytes: bytes as usize });
                    self.toast(&format!("Downloaded {name}"));
                    self.dirty_state = true;
                } else {
                    self.toast("Download failed");
                }
                return;
            }
            _ => {}
        }
        // the page is ready for its boost
        if matches!(ev, WebEvt::Icon(_) | WebEvt::Finished(_)) {
            let mut found: Option<String> = None;
            if let Some(pk) = self.peek.as_ref().filter(|pk| pk.page.id == pid) {
                found = Some(Self::web_boost_js(&pk.page));
            } else if let Some(l) = self.little.iter().find(|l| l.page.id == pid) {
                found = Some(Self::web_boost_js(&l.page));
            } else {
                for id in self.all_tab_ids() {
                    if let Some(p) = self.tab(id).and_then(|t| t.page.as_ref()).filter(|p| p.id == pid) {
                        found = Some(Self::web_boost_js(p));
                    }
                }
            }
            if let Some(js) = found {
                self.web_cmds.push((pid, WebCmd::Eval(js)));
            }
        }
        // peek and Little Drift keep their own small history
        if let Some(pk) = &mut self.peek {
            if pk.page.id == pid {
                let cur = pk.page.url.to_string();
                Self::web_apply(&mut pk.page, &ev, |u| {
                    if u != cur {
                        pk.back.push(cur.clone());
                    }
                });
                return;
            }
        }
        if let Some(l) = self.little.iter_mut().find(|l| l.page.id == pid) {
            let cur = l.page.url.to_string();
            let mut pushed = false;
            Self::web_apply(&mut l.page, &ev, |u| {
                if u != cur {
                    l.back.push(cur.clone());
                    pushed = true;
                }
            });
            if pushed {
                l.fwd.clear();
            }
            if let WebEvt::Title(t) = &ev {
                self.requests.push(Req::LittleTitle(l.wid, format!("{t} — Little Drift")));
            }
            return;
        }
        let Some(id) = self.all_tab_ids().into_iter().find(|&id| self.tab(id).and_then(|t| t.page.as_ref()).map(|p| p.id) == Some(pid)) else { return };
        let active = self.active_id() == Some(id);
        let jar = self.jar();
        let (tx, wake) = (self.tx.clone(), self.waker.clone());
        let Some(t) = self.tab_mut(id) else { return };
        let Some(p) = &mut t.page else { return };
        let before = t.url.clone();
        let mut pushed = false;
        Self::web_apply(p, &ev, |u| {
            if u != before {
                t.back.push((before.clone(), 0.0));
                pushed = true;
            }
        });
        if pushed {
            t.fwd.clear();
        }
        t.url = p.url.to_string();
        if !p.title.is_empty() {
            t.title = p.title.clone();
        }
        let (u, ti) = (t.url.clone(), t.title.clone());
        match &ev {
            WebEvt::Finished(_) => {
                self.record_history(&u, &ti);
                self.dirty_state = true;
            }
            WebEvt::Title(_) if active => self.requests.push(Req::Title(format!("{ti} — Drift"))),
            WebEvt::Icon(href) => {
                if let Some(iu) = Url::parse(href) {
                    let load = p.load_id;
                    std::thread::spawn(move || {
                        if let Ok(r) = crate::net::fetch(&iu, "GET", None, Some(&jar)) {
                            if r.status < 400 {
                                if let Some(img) = crate::page::decode_image(&r.body) {
                                    let _ = tx.send(crate::page::LoadMsg { page: pid, load, kind: LoadKind::Favicon(Arc::new(img)) });
                                    wake();
                                }
                            }
                        }
                    });
                }
            }
            _ => {}
        }
    }

    /// Updates a page from a web-view event. `navigated` is called with a new URL the
    /// user reached inside the page (a link, a form), so the caller can record history.
    fn web_apply(p: &mut Page, ev: &WebEvt, mut navigated: impl FnMut(&str)) {
        match ev {
            WebEvt::Started(_) => {
                p.loading = true;
                p.progress = 0.3;
            }
            WebEvt::Url(u) => {
                if std::mem::take(&mut p.web_expect) {
                    // the load Drift itself asked for (or its redirect)
                } else {
                    navigated(u);
                    p.title.clear();
                }
                if let Some(url) = Url::parse(u) {
                    p.url = url;
                }
            }
            WebEvt::Finished(u) => {
                p.web_expect = false;
                if let Some(url) = Url::parse(u).filter(|_| !u.is_empty()) {
                    p.url = url;
                }
                p.loading = false;
                p.progress = 1.0;
            }
            WebEvt::Title(t) => p.title = t.clone(),
            _ => {}
        }
    }
}
