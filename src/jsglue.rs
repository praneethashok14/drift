//! Browser-side glue for page scripts: delivering input events to a page's script
//! thread and carrying out what scripts ask for (navigation, new windows, alerts…).

use crate::browser::*;
use crate::engine::dom::NodeId;
use crate::js::{JsAction, JsIn};
use crate::net::Url;
use crate::page::Page;
use std::time::Duration;

impl Page {
    /// Fire a DOM event at `node` (-1 = window). With `wait`, block briefly for the
    /// handlers and report whether they called preventDefault().
    pub fn js_event(&self, node: i64, ty: &str, init: &str, wait: bool) -> bool {
        let Some(js) = &self.js else { return false };
        if let Some(doc) = &self.doc {
            if node >= 0 && (node as usize) < doc.nodes.len() && !js.listens(doc, node as NodeId, ty) {
                return false;
            }
        }
        let (rtx, rrx) = std::sync::mpsc::channel();
        let ev = JsIn::Event {
            node,
            ty: ty.to_string(),
            init: if init.is_empty() { "{}".into() } else { init.to_string() },
            values: self.form.values.clone(),
            checked: self.form.checked.clone(),
            focused: self.form.focused,
            reply: if wait { Some(rtx) } else { None },
        };
        if js.tx.send(ev).is_err() {
            return false;
        }
        wait && rrx.recv_timeout(Duration::from_millis(400)).unwrap_or(false)
    }

    /// The deepest DOM node under a point (text runs first, then boxes), for event targets.
    pub fn event_target(&self, x: f32, y: f32) -> Option<NodeId> {
        let l = self.layout.as_ref()?;
        let z = self.zoom();
        let (dx, dy) = (x / z, (y + self.scroll) / z);
        // a form control under the point is the target, whatever text is near it
        if let Some((_, n, _)) = l.out.inputs.iter().rev().find(|(r, _, _)| r.contains(dx, dy)) {
            return Some(*n);
        }
        let mut best: Option<(f32, NodeId)> = None;
        for it in &l.out.items {
            if let crate::engine::layout::Item::Text { x: tx, y: ty, text, size, node, .. } = it {
                let w = text.chars().count() as f32 * size * 0.56;
                if dy >= ty - size * 1.05 && dy <= ty + size * 0.35 && dx >= *tx && dx <= tx + w {
                    if best.map(|(bx, _)| *tx > bx).unwrap_or(true) {
                        best = Some((*tx, *node));
                    }
                }
            }
        }
        if let Some((_, n)) = best {
            // events target elements, not text nodes
            let doc = self.doc.as_ref()?;
            return if doc.element(n).is_some() { Some(n) } else { doc.nodes.get(n).and_then(|nd| nd.parent).or(Some(n)) };
        }
        self.box_at(x, y).map(|(n, _)| n)
    }

    /// The form control a click on `n` activates when `n` is in a <label>: its
    /// `for` control, else the first one inside it.
    pub fn label_control(&self, n: NodeId) -> Option<NodeId> {
        let doc = self.doc.as_ref()?;
        if matches!(doc.tag(n), "input" | "select" | "textarea" | "button") {
            return None;
        }
        let label = std::iter::once(n).chain(doc.ancestors(n)).find(|&a| doc.tag(a) == "label")?;
        if let Some(id) = doc.element(label).and_then(|e| e.attr("for")) {
            return doc.find_id(id);
        }
        let mut stack = doc.nodes[label].children.clone();
        stack.reverse();
        while let Some(c) = stack.pop() {
            if matches!(doc.tag(c), "input" | "select" | "textarea" | "button") {
                return Some(c);
            }
            let mut kids = doc.nodes[c].children.clone();
            kids.reverse();
            stack.extend(kids);
        }
        None
    }

    pub fn js_eval(&self, code: &str) {
        if let Some(js) = &self.js {
            let _ = js.tx.send(JsIn::Eval(code.to_string()));
        }
    }
}

pub fn key_name(k: &K) -> Option<String> {
    Some(match k {
        K::Char(c) => c.to_string(),
        K::Space => " ".into(),
        K::Enter => "Enter".into(),
        K::Esc => "Escape".into(),
        K::Back => "Backspace".into(),
        K::Del => "Delete".into(),
        K::Tab => "Tab".into(),
        K::Left => "ArrowLeft".into(),
        K::Right => "ArrowRight".into(),
        K::Up => "ArrowUp".into(),
        K::Down => "ArrowDown".into(),
        K::Home => "Home".into(),
        K::End => "End".into(),
        K::PgUp => "PageUp".into(),
        K::PgDn => "PageDown".into(),
        _ => return None,
    })
}

impl Browser {
    /// Carry out actions queued by page scripts.
    pub fn run_js_actions(&mut self) {
        let mut work: Vec<(Option<TabId>, JsAction)> = vec![];
        for id in self.all_tab_ids() {
            if let Some(p) = self.tab_mut(id).and_then(|t| t.page.as_mut()) {
                for a in p.js_actions.drain(..) {
                    work.push((Some(id), a));
                }
            }
        }
        if let Some(pk) = &mut self.peek {
            for a in pk.page.js_actions.drain(..) {
                work.push((None, a));
            }
        }
        for l in &mut self.little {
            l.page.js_actions.clear();
        }
        for (tid, a) in work {
            self.js_action(tid, a);
        }
    }

    fn js_page(&mut self, tid: Option<TabId>) -> Option<&mut Page> {
        match tid {
            None => self.peek.as_mut().map(|p| &mut p.page),
            Some(id) => self.tab_mut(id).and_then(|t| t.page.as_mut()),
        }
    }

    pub fn js_action(&mut self, tid: Option<TabId>, a: JsAction) {
        match a {
            JsAction::Nav(u) => {
                if let (Some(id), Some(url)) = (tid, Url::parse(&u)) {
                    self.navigate(id, url, "GET", None);
                }
            }
            JsAction::Open(u) => {
                self.new_tab(&u);
            }
            JsAction::SetUrl(u) => {
                if let Some(id) = tid {
                    if let Some(t) = self.tab_mut(id) {
                        t.url = u.clone();
                        if let (Some(p), Some(url)) = (t.page.as_mut(), Url::parse(&u)) {
                            p.url = url;
                        }
                    }
                }
            }
            JsAction::Hist(n) => {
                if tid.is_some() && tid == self.active_id() {
                    if n < 0 {
                        self.go_back();
                    } else if n > 0 {
                        self.go_forward();
                    }
                }
            }
            JsAction::Clip(t) => {
                if let Some(c) = &mut self.clipboard {
                    let _ = c.set_text(t);
                }
            }
            JsAction::Log(level, m) => {
                if level == "alert" {
                    let host = self.js_page(tid).map(|p| p.url.host.clone()).unwrap_or_default();
                    self.toast(&format!("{host} says: {m}"));
                }
            }
            JsAction::Focus(n) => {
                if let Some(p) = self.js_page(tid) {
                    p.form.focused = Some(n);
                    p.dirty = true;
                }
            }
            JsAction::Scroll(n) => {
                if let Some(p) = self.js_page(tid) {
                    if let Some(y) = p.layout.as_ref().and_then(|l| l.out.boxes.iter().find(|(_, b)| *b == n)).map(|(r, _)| r.y) {
                        p.target_scroll = (y * p.zoom() - 20.0).max(0.0);
                    }
                }
            }
            JsAction::PermRequest { key, id } => {
                if let Some(pid) = self.js_page(tid).map(|p| p.id) {
                    self.perm_request(pid, &key, crate::permui::Waiter::Perm(id));
                }
            }
            JsAction::ClipRead { id } => {
                if let Some(pid) = self.js_page(tid).map(|p| p.id) {
                    self.perm_request(pid, "clipboard-read", crate::permui::Waiter::Clip(id));
                }
            }
            JsAction::Notify { title, body } => {
                // The JS side only sends this once notifications are granted; check again.
                let ok = self.js_page(tid).map(|p| {
                    if !p.perm_used.iter().any(|k| k == "notifications") {
                        p.perm_used.push("notifications".into());
                    }
                    (crate::perms::allowed(&p.url, "notifications"), p.url.host.clone())
                });
                if let Some((true, host)) = ok {
                    self.notify(&host, &title, &body);
                }
            }
            JsAction::Fullscreen(on) => {
                let visible = tid.is_some() && tid == self.active_id();
                if on && visible {
                    self.enter_page_fullscreen();
                } else if !on {
                    self.exit_page_fullscreen();
                }
            }
            JsAction::Popup { url, gesture } => {
                let allowed = self.js_page(tid).map(|p| crate::perms::allowed(&p.url, "popups")).unwrap_or(false);
                if gesture || allowed {
                    self.new_tab(&url);
                } else if let Some(p) = self.js_page(tid) {
                    if !p.perm_used.iter().any(|k| k == "popups") {
                        p.perm_used.push("popups".into());
                    }
                    p.blocked_popups.push(url);
                    self.toast("Pop-up blocked");
                }
            }
            JsAction::PostFrame { .. } | JsAction::PostPort { .. } => {
                if let Some(p) = self.js_page(tid) {
                    p.frame_action(a);
                }
            }
            JsAction::PostParent { .. } | JsAction::Loaded => {}
                        JsAction::Submit(n) => {
                let sub = self.js_page(tid).and_then(|p| p.submit_form(n));
                if let (Some(id), Some((u, m, body))) = (tid, sub) {
                    self.navigate(id, u, &m, body);
                }
            }
        }
    }
}
