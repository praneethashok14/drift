//! JavaScript for Drift, built on Boa (an independent JavaScript engine written in Rust).
//!
//! Each page with scripts gets its own JS thread that owns a Boa `Context` and a working
//! copy of the page's DOM. Scripts mutate that copy through a small set of native
//! operations (`__n.*`, see `prelude.js` for the Web APIs built on top). Whenever the DOM
//! changes the thread sends a fresh snapshot back to the page, which restyles and lays
//! it out again. Clicks, typing and form submits are delivered to the thread as events.

mod modules;

use crate::engine::css;
use crate::engine::dom::{Document, Element, NodeId, NodeKind};
use crate::net::{self, Jar, Url};
use crate::page::{LoadKind, LoadMsg, Waker};
use boa_engine::object::builtins::JsArray;
use boa_engine::object::ObjectInitializer;
use boa_engine::property::Attribute;
use boa_engine::{Context, JsArgs, JsResult, JsString, JsValue, NativeFunction, Source};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PRELUDE: &str = include_str!("prelude.js");
const INTL: &str = include_str!("intl.js");

/// Layout facts the page shares with its script thread.
#[derive(Default)]
pub struct Shared {
    pub rects: HashMap<NodeId, (f32, f32, f32, f32)>,
    /// Computed styles from the last layout, by node id, for getComputedStyle.
    pub styles: Vec<Arc<crate::engine::style::Style>>,
    pub vw: f32,
    pub vh: f32,
    /// (node id or -2 for window, event type) pairs with listeners.
    pub listeners: HashSet<(i64, String)>,
}

/// What the page holds to talk to its script thread.
#[derive(Clone)]
pub struct JsHandle {
    pub tx: Sender<JsIn>,
    pub shared: Arc<Mutex<Shared>>,
}

pub enum JsIn {
    Event {
        node: i64,
        ty: String,
        init: String,
        values: HashMap<NodeId, String>,
        checked: HashMap<NodeId, bool>,
        focused: Option<NodeId>,
        reply: Option<Sender<bool>>,
    },
    /// Run code in the page (javascript: URLs).
    Eval(String),
    /// Settle a pending promise created by a request to the browser (JSON value).
    Resolve { id: u32, value: String },
    /// A stylesheet fetched on a worker (None: it failed).
    Css { url: String, text: Option<String> },
    /// A postMessage from another frame: `data` and `ports` are JSON, `source` is
    /// -1 for the parent window, else the node of the iframe it came from.
    Message { data: String, origin: String, source: i64, ports: String },
    /// A message for the `side` end of the port pair `id`, if it's held here.
    Port { id: String, side: String, data: String, ports: String },
}

/// Things scripts ask the browser to do.
#[derive(Clone, Debug)]
pub enum JsAction {
    Nav(String),
    Open(String),
    SetUrl(String),
    Hist(i32),
    Clip(String),
    Log(String, String),
    Focus(NodeId),
    Scroll(NodeId),
    Submit(NodeId),
    /// A script asks for a permission; answer with `JsIn::Resolve { id, .. }`.
    PermRequest { key: String, id: u32 },
    /// A permitted notification.
    Notify { title: String, body: String },
    /// Read the clipboard for a permitted page; answer with `JsIn::Resolve`.
    ClipRead { id: u32 },
    Fullscreen(bool),
    /// window.open; `gesture` = during a click/keypress.
    Popup { url: String, gesture: bool },
    /// postMessage to the window of the iframe at `node`.
    PostFrame { node: NodeId, data: String, origin: String, ports: String },
    /// postMessage from a frame to the page around it.
    PostParent { data: String, origin: String, ports: String },
    /// A message on a port whose other end (the side that isn't `side`) is in another frame.
    PostPort { id: String, side: String, data: String, ports: String },
    /// The page's load event has run (an iframe's parent then gets its own).
    Loaded,
}

/// Pages shown in an iframe: their scripts see `window.parent` as another window.
static FRAMED: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

pub fn mark_framed(page: u64) {
    FRAMED.lock().unwrap().get_or_insert_with(HashSet::new).insert(page);
}

fn is_framed(page: u64) -> bool {
    FRAMED.lock().unwrap().as_ref().is_some_and(|s| s.contains(&page))
}

thread_local! {
    static THIS_PAGE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl JsHandle {
    /// Does anything on the path from `node` up to the window listen for `ty`?
    pub fn listens(&self, doc: &Document, node: NodeId, ty: &str) -> bool {
        let s = self.shared.lock().unwrap();
        let on = format!("on{ty}");
        std::iter::once(node).chain(doc.ancestors(node)).any(|n| s.listeners.contains(&(n as i64, ty.to_string())) || doc.element(n).map(|e| e.attr(&on).is_some()).unwrap_or(false))
            || s.listeners.contains(&(-2, ty.to_string()))
    }
}

struct St {
    /// This script thread's own inbox (workers post finished fetches to it).
    self_tx: Option<Sender<JsIn>>,
    /// A reply waiting for its promise: JSON text, read by N.takeReply.
    reply: Option<String>,
    doc: Document,
    dirty: bool,
    url: Url,
    jar: Option<Jar>,
    shared: Arc<Mutex<Shared>>,
    actions: Vec<JsAction>,
    current_script: Option<NodeId>,
    write_after: Option<NodeId>,
    ready: &'static str,
    start: Instant,
    local: HashMap<String, String>,
    local_path: std::path::PathBuf,
    session: HashMap<String, String>,
    values: HashMap<NodeId, String>,
    checked: HashMap<NodeId, bool>,
    form_dirty: bool,
    focused: Option<NodeId>,
    css_sig: String,
    css_cache: HashMap<String, String>,
    /// Stylesheets being fetched on a worker (their links fire `load` when they arrive).
    css_pending: HashSet<String>,
    seen_imgs: HashSet<String>,
    policy: crate::perms::Policy,
    /// Transient user activation (Chrome keeps it for 5 s after a click or key press).
    activation: Option<Instant>,
    images: bool,
}

fn has_gesture(st: &St) -> bool {
    st.activation.map(|t| t.elapsed() < Duration::from_secs(5)).unwrap_or(false)
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> R {
    ST.with(|s| f(s.borrow_mut().as_mut().expect("js state")))
}

// ---------------- argument helpers ----------------
fn s(a: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<String> {
    let v = a.get_or_undefined(i);
    if v.is_null_or_undefined() {
        return Ok(String::new());
    }
    Ok(v.to_string(ctx)?.to_std_string_escaped())
}
fn n(a: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<i64> {
    Ok(a.get_or_undefined(i).to_number(ctx)? as i64)
}
fn id(a: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<Option<NodeId>> {
    let v = n(a, i, ctx)?;
    Ok(with(|st| if v >= 0 && (v as usize) < st.doc.nodes.len() { Some(v as usize) } else { None }))
}
fn jstr(s: &str) -> JsValue {
    JsValue::from(JsString::from(s))
}
fn ids(v: Vec<NodeId>, ctx: &mut Context) -> JsValue {
    JsArray::from_iter(v.into_iter().map(|i| JsValue::from(i as f64)), ctx).into()
}
fn strs(v: Vec<String>, ctx: &mut Context) -> JsValue {
    JsArray::from_iter(v.into_iter().map(|s| jstr(&s)), ctx).into()
}

fn sel_matches(doc: &Document, node: NodeId, sel: &str) -> bool {
    css::split_top(sel, ',').iter().any(|p| css::parse_selector(p.trim()).map(|s| css::selector_matches(doc, node, &s)).unwrap_or(false))
}
fn descendants(doc: &Document, root: NodeId) -> Vec<NodeId> {
    let mut out = vec![];
    let mut stack: Vec<NodeId> = doc.nodes[root].children.iter().rev().copied().collect();
    while let Some(x) = stack.pop() {
        if doc.element(x).is_some() {
            out.push(x);
        }
        for &c in doc.nodes[x].children.iter().rev() {
            stack.push(c);
        }
    }
    out
}

// ---------------- natives ----------------
macro_rules! native {
    ($name:ident, |$a:ident, $ctx:ident| $body:block) => {
        fn $name(_this: &JsValue, $a: &[JsValue], $ctx: &mut Context) -> JsResult<JsValue> $body
    };
}

native!(n_ntype, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| match i.map(|i| &st.doc.nodes[i].kind) {
        Some(NodeKind::Document) => 9,
        Some(NodeKind::Text(_)) => 3,
        Some(NodeKind::Comment(_)) => 8,
        Some(NodeKind::Element(e)) if e.tag == "#fragment" => 11,
        Some(_) => 1,
        None => 0,
    })))
});
native!(n_tag, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(jstr(&with(|st| i.map(|i| st.doc.tag(i).to_string()).unwrap_or_default())))
});
native!(n_parent, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| i.and_then(|i| st.doc.nodes[i].parent).map(|p| p as f64).unwrap_or(-1.0))))
});
native!(n_kids, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let k = with(|st| i.map(|i| st.doc.nodes[i].children.clone()).unwrap_or_default());
    Ok(ids(k, ctx))
});
native!(n_connected, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| i.map(|i| i == 0 || st.doc.ancestors(i).any(|x| x == 0)).unwrap_or(false))))
});
native!(n_text, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(jstr(&with(|st| i.map(|i| st.doc.text_content(i)).unwrap_or_default())))
});
native!(n_set_text, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let t = s(a, 1, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.doc.set_text(i, &t);
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_insert, |a, ctx| {
    let p = id(a, 0, ctx)?;
    let c = id(a, 1, ctx)?;
    let r = id(a, 2, ctx)?;
    with(|st| {
        if let (Some(p), Some(c)) = (p, c) {
            if st.doc.element(c).map(|e| e.tag == "#fragment").unwrap_or(false) {
                for k in st.doc.nodes[c].children.clone() {
                    st.doc.insert_before(p, k, r);
                }
            } else {
                st.doc.insert_before(p, c, r);
            }
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_detach, |a, ctx| {
    let i = id(a, 0, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.doc.detach(i);
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_clone, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let deep = a.get_or_undefined(1).to_boolean();
    Ok(JsValue::from(with(|st| {
        i.map(|i| {
            let copy = st.doc.clone();
            st.doc.import(&copy, i, deep) as f64
        })
        .unwrap_or(-1.0)
    })))
});
native!(n_contains, |a, ctx| {
    let x = id(a, 0, ctx)?;
    let y = id(a, 1, ctx)?;
    Ok(JsValue::from(with(|st| matches!((x, y), (Some(x), Some(y)) if st.doc.contains(x, y)))))
});
native!(n_get_a, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let k = s(a, 1, ctx)?;
    Ok(with(|st| i.and_then(|i| st.doc.element(i)).and_then(|e| e.attr(&k)).map(jstr).unwrap_or(JsValue::null())))
});
native!(n_set_a, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let k = s(a, 1, ctx)?;
    let v = s(a, 2, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.doc.set_attr(i, &k, &v);
            if k == "value" && !st.values.contains_key(&i) {
                st.values.insert(i, v.clone());
                st.form_dirty = true;
            }
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_rem_a, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let k = s(a, 1, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.doc.remove_attr(i, &k);
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_attrs, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let v = with(|st| i.and_then(|i| st.doc.element(i)).map(|e| e.attrs.iter().flat_map(|(k, v)| [k.clone(), v.clone()]).collect()).unwrap_or_default());
    Ok(strs(v, ctx))
});
native!(n_html, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let outer = a.get_or_undefined(1).to_boolean();
    Ok(jstr(&with(|st| i.map(|i| st.doc.serialize(i, outer)).unwrap_or_default())))
});
native!(n_set_html, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let h = s(a, 1, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.doc.set_inner_html(i, &h);
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_qs, |a, ctx| {
    let r = id(a, 0, ctx)?.unwrap_or(0);
    let sel = s(a, 1, ctx)?;
    Ok(JsValue::from(with(|st| descendants(&st.doc, r).into_iter().find(|&x| sel_matches(&st.doc, x, &sel)).map(|x| x as f64).unwrap_or(-1.0))))
});
native!(n_qsa, |a, ctx| {
    let r = id(a, 0, ctx)?.unwrap_or(0);
    let sel = s(a, 1, ctx)?;
    let v = with(|st| descendants(&st.doc, r).into_iter().filter(|&x| sel_matches(&st.doc, x, &sel)).collect());
    Ok(ids(v, ctx))
});
native!(n_matches, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let sel = s(a, 1, ctx)?;
    Ok(JsValue::from(with(|st| i.map(|i| sel_matches(&st.doc, i, &sel)).unwrap_or(false))))
});
native!(n_by_id, |a, ctx| {
    let k = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| {
        descendants(&st.doc, 0).into_iter().find(|&x| st.doc.element(x).and_then(|e| e.id.as_deref()) == Some(k.as_str())).map(|x| x as f64).unwrap_or(-1.0)
    })))
});
native!(n_by_tag, |a, ctx| {
    let t = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| st.doc.find_tag(0, &t).map(|x| x as f64).unwrap_or(-1.0))))
});
native!(n_doc_el, |_a, _ctx| { Ok(JsValue::from(with(|st| st.doc.find_tag(0, "html").map(|x| x as f64).unwrap_or(-1.0)))) });
native!(n_create, |a, ctx| {
    let t = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| st.doc.add_detached(NodeKind::Element(Element::new(t, vec![]))) as f64)))
});
native!(n_create_text, |a, ctx| {
    let t = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| st.doc.add_detached(NodeKind::Text(t)) as f64)))
});
native!(n_create_comment, |a, ctx| {
    let t = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| st.doc.add_detached(NodeKind::Comment(t)) as f64)))
});
native!(n_rect, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let r = with(|st| i.and_then(|i| st.shared.lock().unwrap().rects.get(&i).copied()).unwrap_or((0.0, 0.0, 0.0, 0.0)));
    Ok(JsArray::from_iter([r.0, r.1, r.2, r.3].into_iter().map(|x| JsValue::from(x as f64)), ctx).into())
});
// getComputedStyle(el)[prop]: the value from the last layout, as CSS text ("" if unknown)
native!(n_cstyle, |a, ctx| {
    use crate::engine::style::{Display, Position};
    let i = id(a, 0, ctx)?;
    let prop = s(a, 1, ctx)?;
    let st = with(|st| i.and_then(|i| st.shared.lock().unwrap().styles.get(i).cloned()));
    let Some(c) = st else { return Ok(jstr("")) };
    let col = |c: crate::engine::style::Color| if c.a == 255 { format!("rgb({}, {}, {})", c.r, c.g, c.b) } else { format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, (c.a as f32 / 255.0 * 100.0).round() / 100.0) };
    let px = |v: f32| format!("{}px", (v * 100.0).round() / 100.0);
    let v = match prop.as_str() {
        "display" => match c.display {
            Display::None => "none", Display::Block => "block", Display::Inline => "inline", Display::InlineBlock => "inline-block",
            Display::ListItem => "list-item", Display::Table => "table", Display::TableRowGroup => "table-row-group", Display::TableRow => "table-row",
            Display::TableCell => "table-cell", Display::Flex => "flex", Display::InlineFlex => "inline-flex", Display::Grid => "grid",
            Display::InlineGrid => "inline-grid", Display::Contents => "contents",
        }.to_string(),
        "position" => match c.position { Position::Static => "static", Position::Relative => "relative", Position::Absolute => "absolute", Position::Fixed => "fixed", Position::Sticky => "sticky" }.to_string(),
        "visibility" => if c.visible { "visible" } else { "hidden" }.to_string(),
        "opacity" => format!("{}", c.opacity),
        "color" => col(c.color),
        "background-color" | "backgroundColor" => col(c.background),
        "font-size" | "fontSize" => px(c.font_size),
        "font-weight" | "fontWeight" => c.font_weight.to_string(),
        "font-style" | "fontStyle" => if c.italic { "italic" } else { "normal" }.to_string(),
        "overflow" => if c.overflow_hidden { "hidden" } else { "visible" }.to_string(),
        "box-sizing" | "boxSizing" => if c.border_box { "border-box" } else { "content-box" }.to_string(),
        "border-top-width" | "borderTopWidth" => px(c.border_w[0]),
        "border-right-width" | "borderRightWidth" => px(c.border_w[1]),
        "border-bottom-width" | "borderBottomWidth" => px(c.border_w[2]),
        "border-left-width" | "borderLeftWidth" => px(c.border_w[3]),
        "line-height" | "lineHeight" => c.line_height.map(px).unwrap_or_else(|| "normal".into()),
        "flex-direction" | "flexDirection" => if c.flex_column { "column" } else { "row" }.to_string(),
        _ => String::new(),
    };
    Ok(jstr(&v))
});
native!(n_scroll_to, |a, ctx| {
    if let Some(i) = id(a, 0, ctx)? {
        with(|st| st.actions.push(JsAction::Scroll(i)));
    }
    Ok(JsValue::undefined())
});
native!(n_focus, |a, ctx| {
    if let Some(i) = id(a, 0, ctx)? {
        with(|st| {
            st.focused = Some(i);
            st.actions.push(JsAction::Focus(i))
        });
    }
    Ok(JsValue::undefined())
});
native!(n_focused, |_a, _ctx| { Ok(JsValue::from(with(|st| st.focused.map(|f| f as f64).unwrap_or(-1.0)))) });
native!(n_val, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(jstr(&with(|st| {
        let Some(i) = i else { return String::new() };
        if let Some(v) = st.values.get(&i) {
            return v.clone();
        }
        let d = &st.doc;
        match d.tag(i) {
            "textarea" => d.text_content(i),
            "select" => {
                let opts: Vec<NodeId> = descendants(d, i).into_iter().filter(|&o| d.tag(o) == "option").collect();
                let pick = opts.iter().find(|&&o| d.element(o).and_then(|e| e.attr("selected")).is_some()).or(opts.first()).copied();
                pick.map(|o| d.element(o).and_then(|e| e.attr("value")).map(|s| s.to_string()).unwrap_or_else(|| d.text_content(o).trim().to_string())).unwrap_or_default()
            }
            _ => d.element(i).and_then(|e| e.attr("value")).unwrap_or("").to_string(),
        }
    })))
});
native!(n_set_val, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let v = s(a, 1, ctx)?;
    with(|st| {
        if let Some(i) = i {
            st.values.insert(i, v);
            st.form_dirty = true;
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_checked, |a, ctx| {
    let i = id(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| i.map(|i| st.checked.get(&i).copied().unwrap_or_else(|| st.doc.element(i).and_then(|e| e.attr("checked")).is_some())).unwrap_or(false))))
});
native!(n_set_checked, |a, ctx| {
    let i = id(a, 0, ctx)?;
    let v = a.get_or_undefined(1).to_boolean();
    with(|st| {
        if let Some(i) = i {
            st.checked.insert(i, v);
            st.form_dirty = true;
            st.dirty = true;
        }
    });
    Ok(JsValue::undefined())
});
native!(n_submit, |a, ctx| {
    if let Some(i) = id(a, 0, ctx)? {
        with(|st| st.actions.push(JsAction::Submit(i)));
    }
    Ok(JsValue::undefined())
});
native!(n_resolve, |a, ctx| {
    let h = s(a, 0, ctx)?;
    Ok(jstr(&with(|st| st.url.resolve(&h).map(|u| u.to_string()).unwrap_or(h))))
});
native!(n_title, |_a, _ctx| { Ok(jstr(&with(|st| st.doc.title().unwrap_or_default()))) });
native!(n_set_title, |a, ctx| {
    let t = s(a, 0, ctx)?;
    with(|st| {
        let tn = match st.doc.find_tag(0, "title") {
            Some(t) => t,
            None => {
                let head = st.doc.find_tag(0, "head").unwrap_or(0);
                let t = st.doc.add_detached(NodeKind::Element(Element::new("title".into(), vec![])));
                st.doc.insert_before(head, t, None);
                t
            }
        };
        st.doc.set_text(tn, &t);
        st.dirty = true;
    });
    Ok(JsValue::undefined())
});
native!(n_ready, |_a, _ctx| { Ok(jstr(with(|st| st.ready))) });
native!(n_cookie, |_a, _ctx| {
    Ok(jstr(&with(|st| st.jar.as_ref().and_then(|j| j.lock().unwrap().cookie_string(&st.url.host)).unwrap_or_default())))
});
native!(n_set_cookie, |a, ctx| {
    let c = s(a, 0, ctx)?;
    with(|st| {
        if let Some(j) = &st.jar {
            j.lock().unwrap().set_cookie_string(&st.url.host, &c);
        }
    });
    Ok(JsValue::undefined())
});
native!(n_current_script, |_a, _ctx| { Ok(JsValue::from(with(|st| st.current_script.map(|x| x as f64).unwrap_or(-1.0)))) });
native!(n_write, |a, ctx| {
    let h = s(a, 0, ctx)?;
    with(|st| {
        let frag = crate::engine::html::parse(&format!("<body>{h}</body>"));
        let body = frag.find_tag(0, "body").unwrap_or(0);
        let (parent, mut after) = match st.write_after.and_then(|w| st.doc.nodes[w].parent.map(|p| (p, w))) {
            Some((p, w)) => (p, Some(w)),
            None => (st.doc.find_tag(0, "body").unwrap_or(0), None),
        };
        for &c in &frag.nodes[body].children {
            let nn = st.doc.import(&frag, c, true);
            let before = after.and_then(|w| {
                let sibs = &st.doc.nodes[parent].children;
                sibs.iter().position(|&x| x == w).and_then(|p| sibs.get(p + 1).copied())
            });
            st.doc.insert_before(parent, nn, before);
            after = Some(nn);
        }
        st.write_after = after;
        st.dirty = true;
    });
    Ok(JsValue::undefined())
});
native!(n_listen, |a, ctx| {
    let i = n(a, 0, ctx)?;
    let t = s(a, 1, ctx)?;
    with(|st| st.shared.lock().unwrap().listeners.insert((i, t)));
    Ok(JsValue::undefined())
});
native!(n_now, |_a, _ctx| { Ok(JsValue::from(with(|st| st.start.elapsed().as_secs_f64() * 1000.0))) });
native!(n_log, |a, ctx| {
    let lvl = s(a, 0, ctx)?;
    let m = s(a, 1, ctx)?;
    if std::env::var("DRIFT_DEBUG").is_ok() {
        eprintln!("[js {lvl}] {m}");
    }
    if js_debug() {
        eprintln!("[console.{lvl}] {}", m.chars().take(8000).collect::<String>());
    }
    with(|st| st.actions.push(JsAction::Log(lvl, m)));
    Ok(JsValue::undefined())
});
native!(n_vw, |_a, _ctx| { Ok(JsValue::from(with(|st| st.shared.lock().unwrap().vw as f64))) });
native!(n_vh, |_a, _ctx| { Ok(JsValue::from(with(|st| st.shared.lock().unwrap().vh as f64))) });
native!(n_media, |a, ctx| {
    let q = s(a, 0, ctx)?;
    let vw = with(|st| st.shared.lock().unwrap().vw);
    Ok(JsValue::from(css::media_matches(&q, vw)))
});
native!(n_open, |a, ctx| {
    let u = s(a, 0, ctx)?;
    with(|st| {
        let gesture = has_gesture(st);
        if gesture {
            st.activation = None; // a pop-up consumes the activation
        }
        st.actions.push(JsAction::Popup { url: u, gesture })
    });
    Ok(JsValue::undefined())
});
// --- permissions ---
native!(n_perm, |a, ctx| {
    let key = s(a, 0, ctx)?;
    Ok(jstr(&with(|st| {
        let o = crate::perms::origin_of(&st.url);
        let c = crate::perms::cap(&key);
        match c {
            Some(c) if c.policy && !st.policy.allows(&key, &o) => "denied".to_string(),
            _ => match crate::perms::state(&st.url, &key) {
                Some(x) => x.js().to_string(),
                None => "unsupported".to_string(),
            },
        }
    })))
});
native!(n_perm_ask, |a, ctx| {
    let key = s(a, 0, ctx)?;
    let id = n(a, 1, ctx)? as u32;
    with(|st| st.actions.push(JsAction::PermRequest { key, id }));
    Ok(JsValue::undefined())
});
native!(n_policy, |a, ctx| {
    let f = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| st.policy.allows(&f, &crate::perms::origin_of(&st.url)))))
});
native!(n_policy_list, |_a, ctx| {
    let v: Vec<String> = with(|st| crate::perms::CAPS.iter().filter(|c| c.policy && st.policy.allows(c.key, &crate::perms::origin_of(&st.url))).map(|c| c.key.to_string()).collect());
    Ok(strs(v, ctx))
});
native!(n_secure, |_a, _ctx| { Ok(JsValue::from(with(|st| crate::perms::is_secure(&st.url)))) });
native!(n_gesture, |_a, _ctx| { Ok(JsValue::from(with(|st| has_gesture(st)))) });
native!(n_lna, |a, ctx| {
    // Local network access: a public page reaching a local/loopback address
    let target = s(a, 0, ctx)?;
    Ok(jstr(&with(|st| {
        let Some(t) = st.url.resolve(&target) else { return "ok".to_string() };
        let from_public = !st.url.host.is_empty() && !crate::perms::is_local_host(&st.url.host) && st.url.scheme != "file";
        if !from_public || !crate::perms::is_local_host(&t.host) {
            return "ok".to_string();
        }
        if !st.policy.allows("local-network-access", &crate::perms::origin_of(&st.url)) {
            return "blocked".to_string();
        }
        match crate::perms::state(&st.url, "local-network-access") {
            Some(crate::perms::State::Granted) => "ok",
            Some(crate::perms::State::Prompt) => "prompt",
            _ => "blocked",
        }
        .to_string()
    })))
});
native!(n_notify, |a, ctx| {
    let title = s(a, 0, ctx)?;
    let body = s(a, 1, ctx)?;
    let ok = with(|st| crate::perms::allowed(&st.url, "notifications"));
    if ok {
        with(|st| st.actions.push(JsAction::Notify { title, body }));
    }
    Ok(JsValue::from(ok))
});
native!(n_clip_read, |a, ctx| {
    let id = n(a, 0, ctx)? as u32;
    with(|st| st.actions.push(JsAction::ClipRead { id }));
    Ok(JsValue::undefined())
});
native!(n_fullscreen, |a, ctx| {
    let on = a.get_or_undefined(0).to_boolean();
    Ok(jstr(with(|st| {
        if on {
            if !st.policy.allows("fullscreen", &crate::perms::origin_of(&st.url)) {
                return "policy";
            }
            if !has_gesture(st) {
                return "gesture";
            }
        }
        st.actions.push(JsAction::Fullscreen(on));
        "ok"
    })))
});
native!(n_origin, |_a, _ctx| { Ok(jstr(&with(|st| origin(&st.url)))) });
native!(n_href, |_a, _ctx| { Ok(jstr(&with(|st| st.url.to_string()))) });
native!(n_nav, |a, ctx| {
    let u = s(a, 0, ctx)?;
    with(|st| st.actions.push(JsAction::Nav(u)));
    Ok(JsValue::undefined())
});
native!(n_url_part, |a, ctx| {
    let k = s(a, 0, ctx)?;
    let parts = with(|st| url_parts(&st.url));
    let i = ["href", "protocol", "host", "hostname", "port", "pathname", "search", "hash", "origin"].iter().position(|x| *x == k).unwrap_or(0);
    Ok(jstr(&parts[i]))
});
native!(n_set_hash, |a, ctx| {
    let h = s(a, 0, ctx)?;
    with(|st| {
        st.url.fragment = Some(h.trim_start_matches('#').to_string());
        st.actions.push(JsAction::SetUrl(st.url.to_string()));
    });
    Ok(JsValue::undefined())
});
native!(n_set_url, |a, ctx| {
    let u = s(a, 0, ctx)?;
    with(|st| {
        if let Some(p) = Url::parse(&u) {
            st.url = p;
        }
        st.actions.push(JsAction::SetUrl(u));
    });
    Ok(JsValue::undefined())
});
native!(n_hist_go, |a, ctx| {
    let d = n(a, 0, ctx)? as i32;
    with(|st| st.actions.push(JsAction::Hist(d)));
    Ok(JsValue::undefined())
});
native!(n_ua, |_a, _ctx| { Ok(jstr(net::USER_AGENT)) });
native!(n_platform, |_a, _ctx| {
    Ok(jstr(if cfg!(target_os = "windows") {
        "Win32"
    } else if cfg!(target_os = "macos") {
        "MacIntel"
    } else {
        "Linux x86_64"
    }))
});
native!(n_clip, |a, ctx| {
    let t = s(a, 0, ctx)?;
    Ok(JsValue::from(with(|st| {
        let o = crate::perms::origin_of(&st.url);
        let ok = st.policy.allows("clipboard-write", &o) && crate::perms::allowed(&st.url, "clipboard-write");
        if ok {
            st.actions.push(JsAction::Clip(t));
        }
        ok
    })))
});
native!(n_store, |a, ctx| {
    let op = s(a, 0, ctx)?;
    let kind = s(a, 1, ctx)?;
    let k = s(a, 2, ctx)?;
    let v = s(a, 3, ctx)?;
    Ok(with(|st| {
        let local = kind == "local";
        let m = if local { &mut st.local } else { &mut st.session };
        let r = match op.as_str() {
            "get" => m.get(&k).map(|v| jstr(v)).unwrap_or(JsValue::null()),
            "set" => {
                m.insert(k, v);
                JsValue::undefined()
            }
            "del" => {
                m.remove(&k);
                JsValue::undefined()
            }
            _ => {
                m.clear();
                JsValue::undefined()
            }
        };
        if local && op != "get" {
            if let Some(dir) = st.local_path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&st.local_path, serde_json::to_string(&st.local).unwrap_or_default());
        }
        r
    }))
});
native!(n_store_keys, |a, ctx| {
    let kind = s(a, 0, ctx)?;
    let mut v: Vec<String> = with(|st| if kind == "local" { st.local.keys().cloned().collect() } else { st.session.keys().cloned().collect() });
    v.sort();
    Ok(strs(v, ctx))
});
/// One HTTP request for page scripts, as `fetch` and XHR make it: returns
/// [status, text, final url, content type, headers JSON, reason] (status 0 on failure).
fn page_fetch(method: &str, url: &str, body: &str, hjson: &str, base: &Url, jar: Option<&Jar>) -> (u16, String, String, String, String, String) {
    let headers: Vec<(String, String)> = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(hjson)
        .map(|m| m.into_iter().map(|(k, v)| (k, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect())
        .unwrap_or_default();
    let r = base.resolve(url).map(|u| {
        let jar = crate::perms::jar_for(base, &u, jar);
        let site = net::fetch_site(base, &u);
        let mut browser = vec![
            ("Sec-Fetch-Site".to_string(), site.to_string()),
            ("Sec-Fetch-Mode".to_string(), "cors".to_string()),
            ("Sec-Fetch-Dest".to_string(), "empty".to_string()),
        ];
        if !base.host.is_empty() {
            // strict-origin-when-cross-origin: the full page URL same-origin, else its origin
            let page = base.to_string();
            let origin = format!("{}://{}{}", base.scheme, base.host, if base.port == 443 || base.port == 80 { String::new() } else { format!(":{}", base.port) });
            browser.push(("Referer".into(), if site == "same-origin" { page.split('#').next().unwrap_or("").to_string() } else { format!("{origin}/") }));
            if site != "same-origin" || !matches!(method.to_ascii_uppercase().as_str(), "GET" | "HEAD") {
                browser.push(("Origin".into(), origin));
            }
        }
        let bytes: Vec<u8> = match body.strip_prefix("\u{0}b64:") {
            Some(b) => b64_decode(b),
            None => body.as_bytes().to_vec(),
        };
        net::fetch_as(&u, method, if bytes.is_empty() { None } else { Some(&bytes) }, &headers, &browser, jar.as_ref())
    });
    if js_debug() {
        let st = match &r { Some(Ok(x)) => x.status.to_string(), Some(Err(e)) => e.clone(), None => "bad url".into() };
        eprintln!("[fetch] {method} {} -> {st}  headers {hjson}{}", url.chars().take(600).collect::<String>(), if body.is_empty() { String::new() } else if body.starts_with('\u{0}') { format!("  body <{} bytes>", body.len() * 3 / 4) } else { format!("  body {}", body.chars().take(600).collect::<String>()) });
    }
    match r {
        Some(Ok(resp)) => {
            let ct = resp.content_type();
            // response headers for JS (cookies stay with the browser)
            let mut hm = serde_json::Map::new();
            for (k, v) in &resp.headers {
                if k == "set-cookie" || k == "set-cookie2" {
                    continue;
                }
                match hm.get_mut(k) {
                    Some(serde_json::Value::String(old)) => {
                        old.push_str(", ");
                        old.push_str(v);
                    }
                    _ => {
                        hm.insert(k.clone(), serde_json::Value::String(v.clone()));
                    }
                }
            }
            (resp.status, net::decode_text(&resp.body, &ct), resp.url.to_string(), ct, serde_json::Value::Object(hm).to_string(), resp.reason.clone())
        }
        _ => (0, String::new(), url.to_string(), String::new(), "{}".into(), String::new()),
    }
}

native!(n_fetch, |a, ctx| {
    let method = s(a, 0, ctx)?;
    let url = s(a, 1, ctx)?;
    let body = s(a, 2, ctx)?;
    let hjson = if a.len() > 3 { s(a, 3, ctx)? } else { String::new() };
    let (jar, base) = with(|st| (st.jar.clone(), st.url.clone()));
    let (status, text, u, ct, hs, reason) = page_fetch(&method, &url, &body, &hjson, &base, jar.as_ref());
    let out: Vec<JsValue> = vec![JsValue::from(status as f64), jstr(&text), jstr(&u), jstr(&ct), jstr(&hs), jstr(&reason)];
    Ok(JsArray::from_iter(out, ctx).into())
});

// `fetch` without blocking the script thread: the request runs on a worker and its
// result settles browser request `id` ([status, text, url, type, headers, reason]).
native!(n_fetch_async, |a, ctx| {
    let method = s(a, 0, ctx)?;
    let url = s(a, 1, ctx)?;
    let body = s(a, 2, ctx)?;
    let hjson = s(a, 3, ctx)?;
    let id = a.get_or_undefined(4).to_number(ctx)? as u32;
    let (jar, base, tx) = with(|st| (st.jar.clone(), st.url.clone(), st.self_tx.clone()));
    std::thread::spawn(move || {
        let (status, text, u, ct, hs, reason) = page_fetch(&method, &url, &body, &hjson, &base, jar.as_ref());
        let value = serde_json::json!([status, text, u, ct, hs, reason]).to_string();
        if let Some(tx) = tx {
            let _ = tx.send(JsIn::Resolve { id, value });
        }
    });
    Ok(JsValue::undefined())
});
// CompressionStream / DecompressionStream: (base64 bytes, format, compress) -> base64, or null on bad data
native!(n_zip, |a, ctx| {
    use std::io::{Read, Write};
    let data = b64_decode(&s(a, 0, ctx)?);
    let fmt = s(a, 1, ctx)?;
    let compress = a.get_or_undefined(2).to_boolean();
    let lvl = flate2::Compression::default();
    let out: std::io::Result<Vec<u8>> = (|| {
        Ok(match (fmt.as_str(), compress) {
            ("gzip", true) => { let mut e = flate2::write::GzEncoder::new(Vec::new(), lvl); e.write_all(&data)?; e.finish()? }
            ("deflate", true) => { let mut e = flate2::write::ZlibEncoder::new(Vec::new(), lvl); e.write_all(&data)?; e.finish()? }
            ("deflate-raw", true) => { let mut e = flate2::write::DeflateEncoder::new(Vec::new(), lvl); e.write_all(&data)?; e.finish()? }
            ("gzip", false) => { let mut v = vec![]; flate2::read::MultiGzDecoder::new(&data[..]).read_to_end(&mut v)?; v }
            ("deflate", false) => { let mut v = vec![]; flate2::read::ZlibDecoder::new(&data[..]).read_to_end(&mut v)?; v }
            ("deflate-raw", false) => { let mut v = vec![]; flate2::read::DeflateDecoder::new(&data[..]).read_to_end(&mut v)?; v }
            _ => return Err(std::io::Error::other("format")),
        })
    })();
    Ok(match out {
        Ok(v) => jstr(&b64_encode(&v)),
        Err(_) => JsValue::null(),
    })
});
native!(n_framed, |_a, _ctx| { Ok(JsValue::from(is_framed(THIS_PAGE.with(|p| p.get())))) });
native!(n_port_id, |_a, _ctx| {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(jstr(&format!("p{}.{n}", std::process::id())))
});
native!(n_post_frame, |a, ctx| {
    let node = a.first().and_then(|v| v.as_number()).unwrap_or(-1.0);
    let (data, origin, ports) = (s(a, 1, ctx)?, s(a, 2, ctx)?, s(a, 3, ctx)?);
    if node >= 0.0 {
        with(|st| st.actions.push(JsAction::PostFrame { node: node as NodeId, data, origin, ports }));
    }
    Ok(JsValue::undefined())
});
native!(n_post_parent, |a, ctx| {
    let (data, origin, ports) = (s(a, 0, ctx)?, s(a, 1, ctx)?, s(a, 2, ctx)?);
    with(|st| st.actions.push(JsAction::PostParent { data, origin, ports }));
    Ok(JsValue::undefined())
});
native!(n_post_port, |a, ctx| {
    let (id, side, data, ports) = (s(a, 0, ctx)?, s(a, 1, ctx)?, s(a, 2, ctx)?, s(a, 3, ctx)?);
    with(|st| st.actions.push(JsAction::PostPort { id, side, data, ports }));
    Ok(JsValue::undefined())
});
native!(n_take_reply, |_a, _ctx| {
    Ok(jstr(&with(|st| st.reply.take()).unwrap_or_else(|| "null".into())))
});
native!(n_parse_url, |a, ctx| {
    let u = s(a, 0, ctx)?;
    let b = s(a, 1, ctx)?;
    let parsed = if b.is_empty() { Url::parse(&u).filter(|x| !x.scheme.is_empty() && u.contains(':')) } else { Url::parse(&b).and_then(|bu| bu.resolve(&u)) };
    Ok(match parsed {
        Some(p) => strs(url_parts(&p), ctx),
        None => JsValue::null(),
    })
});
native!(n_b64, |a, ctx| {
    let t = s(a, 0, ctx)?;
    let enc = a.get_or_undefined(1).to_boolean();
    Ok(jstr(&if enc { b64_encode(&t.chars().map(|c| c as u32 as u8).collect::<Vec<u8>>()) } else { b64_decode(&t).into_iter().map(|b| b as char).collect() }))
});

pub fn origin(u: &Url) -> String {
    if u.host.is_empty() {
        return "null".into();
    }
    let def = (u.scheme == "https" && u.port == 443) || (u.scheme == "http" && u.port == 80);
    if def { format!("{}://{}", u.scheme, u.host) } else { format!("{}://{}:{}", u.scheme, u.host, u.port) }
}

fn url_parts(u: &Url) -> Vec<String> {
    let def = (u.scheme == "https" && u.port == 443) || (u.scheme == "http" && u.port == 80) || u.port == 0;
    let port = if def { String::new() } else { u.port.to_string() };
    let host = if port.is_empty() { u.host.clone() } else { format!("{}:{}", u.host, port) };
    let (path, query) = match u.path.split_once('?') {
        Some((p, q)) => (p.to_string(), format!("?{q}")),
        None => (u.path.clone(), String::new()),
    };
    let hash = u.fragment.as_ref().filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default();
    vec![u.to_string(), format!("{}:", u.scheme), host, u.host.clone(), port, if path.is_empty() { "/".into() } else { path }, query, hash, origin(u)]
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
pub(crate) fn b64_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    };
    let mut out = vec![];
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        let Some(v) = val(c) else { continue };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn install(ctx: &mut Context) {
    let fns: &[(&str, fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>, usize)] = &[
        ("ntype", n_ntype, 1), ("tag", n_tag, 1), ("parent", n_parent, 1), ("kids", n_kids, 1), ("connected", n_connected, 1),
        ("text", n_text, 1), ("setText", n_set_text, 2), ("insert", n_insert, 3), ("detach", n_detach, 1), ("clone", n_clone, 2),
        ("contains", n_contains, 2), ("getA", n_get_a, 2), ("setA", n_set_a, 3), ("remA", n_rem_a, 2), ("attrs", n_attrs, 1),
        ("html", n_html, 2), ("setHtml", n_set_html, 2), ("qs", n_qs, 2), ("qsa", n_qsa, 2), ("matches", n_matches, 2),
        ("byId", n_by_id, 1), ("byTag", n_by_tag, 1), ("docEl", n_doc_el, 0), ("create", n_create, 1), ("createText", n_create_text, 1), ("createComment", n_create_comment, 1),
        ("rect", n_rect, 1), ("cstyle", n_cstyle, 2), ("scrollTo", n_scroll_to, 1), ("focus", n_focus, 1), ("focused", n_focused, 0), ("val", n_val, 1),
        ("setVal", n_set_val, 2), ("checked", n_checked, 1), ("setChecked", n_set_checked, 2), ("submit", n_submit, 1),
        ("resolve", n_resolve, 1), ("title", n_title, 0), ("setTitle", n_set_title, 1), ("ready", n_ready, 0), ("cookie", n_cookie, 0),
        ("setCookie", n_set_cookie, 1), ("currentScript", n_current_script, 0), ("write", n_write, 1), ("listen", n_listen, 2),
        ("now", n_now, 0), ("log", n_log, 2), ("vw", n_vw, 0), ("vh", n_vh, 0), ("media", n_media, 1), ("open", n_open, 1),
        ("origin", n_origin, 0), ("href", n_href, 0), ("nav", n_nav, 1), ("urlPart", n_url_part, 1), ("setHash", n_set_hash, 1),
        ("setUrl", n_set_url, 1), ("histGo", n_hist_go, 1), ("ua", n_ua, 0), ("platform", n_platform, 0), ("clip", n_clip, 1),
        ("perm", n_perm, 1), ("permAsk", n_perm_ask, 2), ("policy", n_policy, 1), ("policyList", n_policy_list, 0), ("secure", n_secure, 0),
        ("gesture", n_gesture, 0), ("lna", n_lna, 1), ("notify", n_notify, 2), ("clipRead", n_clip_read, 1), ("fullscreen", n_fullscreen, 1),
        ("store", n_store, 4), ("storeKeys", n_store_keys, 1), ("fetch", n_fetch, 4), ("fetchAsync", n_fetch_async, 5), ("takeReply", n_take_reply, 0), ("framed", n_framed, 0), ("portId", n_port_id, 0), ("postFrame", n_post_frame, 4), ("postParent", n_post_parent, 3), ("postPort", n_post_port, 4), ("zip", n_zip, 3), ("parseUrl", n_parse_url, 2), ("debug", n_debug, 0), ("bt", n_bt, 0), ("moduleInline", n_module_inline, 2), ("cssState", n_css_state, 1), ("setCurrentScript", n_set_current_script, 1), ("tz", n_tz, 0), ("validSelector", n_valid_selector, 1), ("b64", n_b64, 2),
    ];
    let mut init = ObjectInitializer::new(ctx);
    for (name, f, len) in fns {
        init.function(NativeFunction::from_fn_ptr(*f), JsString::from(*name), *len);
    }
    let obj = init.build();
    let _ = ctx.register_global_property(JsString::from("__n"), obj, Attribute::all());
}

fn n_valid_selector(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let sel = a.get_or_undefined(0).to_string(ctx)?.to_std_string_escaped();
    Ok(JsValue::from(css::selector_ok(&sel)))
}

/// The machine's IANA time zone name ("UTC" if it can't be told).
fn n_tz(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    static TZ: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let tz = TZ.get_or_init(|| {
        if let Ok(t) = std::env::var("TZ") {
            let t = t.trim_start_matches(':').to_string();
            if t.contains('/') || t == "UTC" {
                return t;
            }
        }
        if let Ok(t) = std::fs::read_to_string("/etc/timezone") {
            if !t.trim().is_empty() {
                return t.trim().to_string();
            }
        }
        std::fs::read_link("/etc/localtime")
            .ok()
            .and_then(|p| p.to_string_lossy().split("zoneinfo/").nth(1).map(str::to_string))
            .unwrap_or_else(|| "UTC".into())
    });
    Ok(jstr(tz))
}

/// "loaded", "pending" or "none" for a stylesheet URL.
fn n_css_state(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let u = a.get_or_undefined(0).to_string(ctx)?.to_std_string_escaped();
    Ok(jstr(with(|st| if st.css_cache.contains_key(&u) { "loaded" } else if st.css_pending.contains(&u) { "pending" } else { "none" })))
}

fn n_set_current_script(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let v = a.get_or_undefined(0).to_number(ctx)?;
    with(|st| st.current_script = if v >= 0.0 { Some(v as NodeId) } else { None });
    Ok(JsValue::undefined())
}

/// Runs an inline module script that a script added (evaluated as the page's jobs run).
fn n_module_inline(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let code = a.get_or_undefined(0).to_string(ctx)?.to_std_string_escaped();
    let id = a.get_or_undefined(1).to_number(ctx)? as u64;
    let url = with(|st| st.url.clone());
    // a path of its own, so relative imports resolve against the page
    let path = format!("{}#inline-module-{id}", url.to_string().split('#').next().unwrap_or(""));
    match boa_engine::module::Module::parse(Source::from_bytes(code.as_bytes()).with_path(std::path::Path::new(&path)), None, ctx) {
        Ok(m) => {
            let p = m.load_link_evaluate(ctx);
            // report a failed import or a throw, as for page modules
            let report = NativeFunction::from_fn_ptr(|_, a, ctx| {
                let e = a.get_or_undefined(0);
                let msg = e.to_string(ctx).map(|s| s.to_std_string_escaped()).unwrap_or_default();
                module_error(&msg);
                Ok(JsValue::undefined())
            });
            let _ = p.then(None, Some(report.to_js_function(ctx.realm())), ctx);
        }
        Err(e) => module_error(&e.to_string()),
    }
    Ok(JsValue::undefined())
}

/// A job (microtask) that failed outside any promise: report it like an uncaught error.
pub(crate) fn job_error(m: &str) {
    if std::env::var("DRIFT_DEBUG").is_ok() || js_debug() {
        eprintln!("[js error] (job) {m}");
    }
    with(|st| st.actions.push(JsAction::Log("error".into(), m.to_string())));
}

fn n_bt(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    if js_debug() {
        let b = std::backtrace::Backtrace::force_capture().to_string();
        let keep: Vec<&str> = b.lines().filter(|l| l.contains("drift::") || l.contains("boa_engine::")).take(80).collect();
        eprintln!("[bt]\n{}", keep.join("\n"));
    }
    Ok(JsValue::undefined())
}

fn n_debug(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(js_debug()))
}

fn run(ctx: &mut Context, code: &str) {
    if let Err(e) = ctx.eval(Source::from_bytes(code)) {
        let m = e.to_string();
        if std::env::var("DRIFT_DEBUG").is_ok() || js_debug() {
            eprintln!("[js error] {m}");
        }
        with(|st| st.actions.push(JsAction::Log("error".into(), m)));
    }
    let _ = ctx.run_jobs();
}

/// A classic script Drift runs. (`nomodule` ones are for browsers without modules.)
fn is_js(e: &Element) -> bool {
    if e.attr("nomodule").is_some() {
        return false;
    }
    match e.attr("type").map(|t| t.trim().to_ascii_lowercase()) {
        None => true,
        Some(t) => t.is_empty() || t.contains("javascript") || t.contains("ecmascript") || t == "text/jscript",
    }
}

fn script_type(e: &Element) -> String {
    e.attr("type").map(|t| t.trim().to_ascii_lowercase()).unwrap_or_default()
}

/// Any script Drift runs: classic or module.
fn is_runnable(e: &Element) -> bool {
    is_js(e) || script_type(e) == "module"
}

/// Parses and evaluates a module script (inline or fetched) at `url`, running jobs until
/// its top-level code (and anything it awaits that settles now) is done.
fn run_module(ctx: &mut Context, loader: &modules::DriftLoader, code: Option<&str>, url: &Url) {
    let m = match code {
        Some(c) => boa_engine::module::Module::parse(Source::from_bytes(c.as_bytes()).with_path(std::path::Path::new(&url.to_string())), None, ctx),
        None => loader.fetch(url, false, ctx),
    };
    let m = match m {
        Ok(m) => m,
        Err(e) => return module_error(&e.to_string()),
    };
    let p = m.load_link_evaluate(ctx);
    let _ = ctx.run_jobs();
    if let boa_engine::builtins::promise::PromiseState::Rejected(e) = p.state() {
        let mut msg = e.to_string(ctx).map(|s| s.to_std_string_escaped()).unwrap_or_else(|_| "module failed".into());
        if js_debug() {
            if let Some(o) = e.as_object() {
                if let Ok(st) = o.get(boa_engine::js_string!("stack"), ctx) {
                    if !st.is_undefined() {
                        msg = format!("{msg}\n{}", st.to_string(ctx).map(|s| s.to_std_string_escaped()).unwrap_or_default());
                    }
                }
            }
        }
        module_error(&msg);
    }
}

fn module_error(m: &str) {
    if std::env::var("DRIFT_DEBUG").is_ok() || js_debug() {
        eprintln!("[js error] {m}");
    }
    with(|st| st.actions.push(JsAction::Log("error".into(), m.to_string())));
}

/// Start the script thread for a freshly loaded document. Returns false if there is
/// nothing to run.
#[allow(clippy::too_many_arguments)]
pub fn spawn(page: u64, load: u64, url: Url, doc: Document, css: Vec<(String, String)>, vw: f32, jar: Option<Jar>, tx: Sender<LoadMsg>, wake: Waker, policy: crate::perms::Policy) {
    let has_scripts = doc.find_all("script").iter().any(|&s| doc.element(s).map(is_runnable).unwrap_or(false))
        || (0..doc.nodes.len()).any(|i| doc.element(i).map(|e| e.attrs.iter().any(|(k, _)| k.starts_with("on"))).unwrap_or(false));
    if !has_scripts {
        return;
    }
    let shared = Arc::new(Mutex::new(Shared { vw, vh: 800.0, ..Default::default() }));
    let (in_tx, in_rx) = channel::<JsIn>();
    let self_tx = in_tx.clone();
    let handle = JsHandle { tx: in_tx, shared: shared.clone() };
    let send = {
        let tx = tx.clone();
        let wake = wake.clone();
        move |k: LoadKind| {
            let _ = tx.send(LoadMsg { page, load, kind: k });
            wake();
        }
    };
    send(LoadKind::JsReady(handle));
    let _ = std::thread::Builder::new().name("drift-js".into()).stack_size(64 << 20).spawn(move || {
        THIS_PAGE.with(|p| p.set(page));
        let local_path = crate::state::data_dir().join("storage").join(format!("{}.json", url.host.replace(':', "_")));
        let local: HashMap<String, String> = std::fs::read_to_string(&local_path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let seen_imgs: HashSet<String> = doc.find_all("img").iter().filter_map(|&i| doc.element(i).and_then(|e| e.attr("src")).map(|s| s.to_string())).collect();
        let sig = style_sig(&doc);
        ST.with(|s| {
            *s.borrow_mut() = Some(St {
                doc,
                dirty: false,
                url: url.clone(),
                jar: jar.clone(),
                self_tx: Some(self_tx.clone()),
                reply: None,
                shared,
                actions: vec![],
                current_script: None,
                write_after: None,
                ready: "loading",
                start: Instant::now(),
                local,
                local_path,
                session: HashMap::new(),
                values: HashMap::new(),
                checked: HashMap::new(),
                form_dirty: false,
                focused: None,
                css_sig: sig,
                css_cache: css.into_iter().collect(),
                css_pending: HashSet::new(),
                seen_imgs,
                policy,
                activation: None,
                images: crate::perms::allowed(&url, "images"),
            })
        });
        let loader = std::rc::Rc::new(modules::DriftLoader::default());
        modules::LOADER.with(|l| *l.borrow_mut() = Some(loader.clone()));
        let mut ctx = Context::builder().module_loader(loader.clone()).job_executor(std::rc::Rc::new(modules::DriftJobs::default())).build().unwrap_or_default();
        ctx.runtime_limits_mut().set_loop_iteration_limit(20_000_000);
        // Browsers allow ~10k nested calls. boa's value stack (registers of every active
        // frame) defaults to 10k values, which deep React trees overflow mid-commit: the
        // error can't be caught, skips `finally` blocks and leaves the framework stuck.
        ctx.runtime_limits_mut().set_recursion_limit(10_000);
        ctx.runtime_limits_mut().set_stack_size_limit(8 << 20);
        install(&mut ctx);
        run(&mut ctx, PRELUDE);
        run(&mut ctx, INTL);
        // debugging: a script of your own that runs before the page's (DRIFT_JSPRE=file)
        if let Some(pre) = std::env::var_os("DRIFT_JSPRE").and_then(|p| std::fs::read_to_string(p).ok()) {
            run(&mut ctx, &pre);
        }
        // classic scripts in document order (defer ones after the rest)
        // import maps first: they must be in place before any module resolves
        with(|st| {
            let base = st.url.clone();
            for s in st.doc.find_all("script") {
                if st.doc.element(s).map(|e| script_type(e) == "importmap").unwrap_or(false) {
                    loader.map.borrow_mut().add_json(&st.doc.text_content(s), &base);
                }
            }
        });
        let scripts: Vec<NodeId> = with(|st| st.doc.find_all("script").into_iter().filter(|&s| st.doc.element(s).map(is_runnable).unwrap_or(false)).collect());
        // start downloading every module script (and what they import) at once
        let module_srcs: Vec<Url> = with(|st| {
            scripts.iter().filter_map(|&s| st.doc.element(s).filter(|e| script_type(e) == "module").and_then(|e| e.attr("src")).and_then(|h| st.url.resolve(h))).collect()
        });
        for u in &module_srcs {
            loader.prefetch(u);
        }
        // classic scripts run in order; defer scripts and modules (deferred by default)
        // after them, in document order
        let (deferred, normal): (Vec<NodeId>, Vec<NodeId>) = with(|st| {
            scripts.iter().partition(|&&s| st.doc.element(s).map(|e| script_type(e) == "module" || (e.attr("defer").is_some() && e.attr("src").is_some())).unwrap_or(false))
        });
        let mut last_flush = Instant::now();
        for s in normal.into_iter().chain(deferred) {
            let is_module = with(|st| st.doc.element(s).map(|e| script_type(e) == "module").unwrap_or(false));
            if is_module {
                let (src, inline, page_url) = with(|st| {
                    st.current_script = None;
                    st.write_after = None;
                    let e = st.doc.element(s).unwrap();
                    (e.attr("src").and_then(|h| st.url.resolve(h)), st.doc.text_content(s), st.url.clone())
                });
                let t = Instant::now();
                match &src {
                    Some(u) => run_module(&mut ctx, &loader, None, u),
                    None => run_module(&mut ctx, &loader, Some(&inline), &page_url),
                }
                if js_debug() {
                    eprintln!("[js] module {:6.0} ms  rss {:5} MB  {}", t.elapsed().as_secs_f64() * 1000.0, rss_mb(), src.as_ref().map(|u| u.to_string()).unwrap_or_else(|| "(inline module)".into()).chars().take(90).collect::<String>());
                }
                if last_flush.elapsed() > Duration::from_millis(250) {
                    flush(&send, page, load, &tx, &wake);
                    last_flush = Instant::now();
                }
                continue;
            }
            let (src, inline) = with(|st| {
                st.current_script = Some(s);
                st.write_after = Some(s);
                let e = st.doc.element(s).unwrap();
                (e.attr("src").and_then(|h| st.url.resolve(h)), st.doc.text_content(s))
            });
            let code = match &src {
                Some(u) => match net::fetch(u, "GET", None, crate::perms::jar_for(&url, u, jar.as_ref()).as_ref()) {
                    Ok(r) if r.status < 400 => net::decode_text(&r.body, "text/javascript"),
                    _ => continue,
                },
                None => inline,
            };
            let t = Instant::now();
            run(&mut ctx, &code);
            if js_debug() {
                eprintln!("[js] {:7} KB  {:6.0} ms  rss {:5} MB  {}", code.len() / 1024, t.elapsed().as_secs_f64() * 1000.0, rss_mb(), src.as_ref().map(|u| u.to_string()).unwrap_or_else(|| "(inline)".into()).chars().take(90).collect::<String>());
            }
            if last_flush.elapsed() > Duration::from_millis(250) {
                flush(&send, page, load, &tx, &wake);
                last_flush = Instant::now();
            }
        }
        with(|st| {
            st.current_script = None;
            st.write_after = None;
            st.ready = "interactive";
        });
        run(&mut ctx, "__drift_dispatch(0,'readystatechange',{});__drift_dispatch(0,'DOMContentLoaded',{bubbles:true})");
        with(|st| st.ready = "complete");
        run(&mut ctx, "__drift_dispatch(0,'readystatechange',{});__drift_dispatch(-1,'load',{});__drift_dispatch(-1,'pageshow',{})");
        with(|st| st.actions.push(JsAction::Loaded));
        flush(&send, page, load, &tx, &wake);
        event_loop(&mut ctx, in_rx, &send, page, load, &tx, &wake);
    });
}

/// DRIFT_JSDEBUG=1 logs each page script with its size, time and the process's memory.
fn js_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DRIFT_JSDEBUG").is_some())
}

/// Resident memory of this process in MB (Linux; 0 elsewhere).
pub fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok())).map(|pages| pages * 4096 / (1 << 20)).unwrap_or(0)
}

fn event_loop(ctx: &mut Context, rx: Receiver<JsIn>, send: &impl Fn(LoadKind), page: u64, load: u64, tx: &Sender<LoadMsg>, wake: &Waker) {
    let mut last_flush = Instant::now();
    loop {
        let next = tick(ctx);
        let pending = with(|st| st.dirty || st.form_dirty || !st.actions.is_empty());
        if pending && last_flush.elapsed() > Duration::from_millis(33) {
            flush(send, page, load, tx, wake);
            last_flush = Instant::now();
        }
        let pending = with(|st| st.dirty || st.form_dirty || !st.actions.is_empty());
        let mut wait = if next < 0.0 { Duration::from_secs(5) } else { Duration::from_millis((next as u64).clamp(1, 5000)) };
        if pending {
            wait = wait.min(Duration::from_millis(34));
        }
        match rx.recv_timeout(wait) {
            Ok(JsIn::Event { node, ty, init, values, checked, focused, reply }) => {
                with(|st| {
                    for (k, v) in values {
                        st.values.insert(k, v);
                    }
                    for (k, v) in checked {
                        st.checked.insert(k, v);
                    }
                    st.focused = focused;
                    if matches!(ty.as_str(), "click" | "mousedown" | "mouseup" | "keydown" | "keyup" | "pointerup" | "submit") {
                        st.activation = Some(Instant::now());
                    }
                });
                let code = format!("__drift_dispatch({node}, {ty:?}, {init})");
                let ok = match ctx.eval(Source::from_bytes(&code)) {
                    Ok(v) => v.to_boolean(),
                    Err(e) => {
                        with(|st| st.actions.push(JsAction::Log("error".into(), e.to_string())));
                        true
                    }
                };
                let _ = ctx.run_jobs();
                if let Some(r) = reply {
                    let _ = r.send(!ok);
                }
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Ok(JsIn::Css { url, text }) => {
                let ok = text.is_some();
                with(|st| {
                    st.css_pending.remove(&url);
                    st.css_cache.insert(url.clone(), text.unwrap_or_default());
                    // send the stylesheets again on the next flush
                    st.css_sig.clear();
                    st.dirty = true;
                });
                run(ctx, &format!("__drift_link_loaded({}, {ok})", serde_json::Value::String(url)));
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Ok(JsIn::Resolve { id, value }) => {
                // handed over as a string and JSON-parsed: pasting a 10 MB reply into
                // source code makes the parser chew through it as a literal
                with(|st| st.reply = Some(value));
                run(ctx, &format!("__drift_resolve({id}, JSON.parse(__n.takeReply()))"));
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Ok(JsIn::Message { data, origin, source, ports }) => {
                with(|st| st.reply = Some(data));
                let q = |v: &str| serde_json::Value::String(v.to_string()).to_string();
                run(ctx, &format!("__drift_message(__n.takeReply(), {}, {source}, {})", q(&origin), q(&ports)));
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Ok(JsIn::Port { id, side, data, ports }) => {
                with(|st| st.reply = Some(data));
                let q = |v: &str| serde_json::Value::String(v.to_string()).to_string();
                run(ctx, &format!("__drift_port({}, {}, __n.takeReply(), {})", q(&id), q(&side), q(&ports)));
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Ok(JsIn::Eval(code)) => {
                run(ctx, &code);
                flush(send, page, load, tx, wake);
                last_flush = Instant::now();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let _ = ctx.run_jobs();
        if last_flush.elapsed() > Duration::from_millis(33) {
            flush(send, page, load, tx, wake);
            last_flush = Instant::now();
        }
    }
}

fn tick(ctx: &mut Context) -> f64 {
    let r = match ctx.eval(Source::from_bytes("__drift_tick()")) {
        Ok(v) => v.as_number().unwrap_or(-1.0),
        // only errors scripts can't catch get here (runtime limits)
        Err(e) => {
            job_error(&e.to_string());
            0.0
        }
    };
    let _ = ctx.run_jobs();
    r
}

fn style_sig(doc: &Document) -> String {
    let mut s = String::new();
    for n in descendants(doc, 0) {
        match doc.tag(n) {
            "style" => s.push_str(&format!("s{}:{};", n, doc.text_content(n).len())),
            "link" => {
                if let Some(h) = doc.element(n).and_then(|e| e.attr("href")) {
                    if doc.element(n).and_then(|e| e.attr("rel")).map(|r| r.contains("stylesheet")).unwrap_or(false) {
                        s.push_str(&format!("l{h};"));
                    }
                }
            }
            _ => {}
        }
    }
    s
}

/// Send the DOM (and any queued actions) back to the page.
fn flush(send: &impl Fn(LoadKind), page: u64, load: u64, tx: &Sender<LoadMsg>, wake: &Waker) {
    let (msg, actions, imgs, jar, base) = with(|st| {
        let actions = std::mem::take(&mut st.actions);
        if !st.dirty && !st.form_dirty {
            return (None, actions, vec![], None, st.url.clone());
        }
        st.dirty = false;
        crate::page::script_svgs(&mut st.doc);
        // stylesheets changed?
        let sig = style_sig(&st.doc);
        let css = if sig != st.css_sig {
            st.css_sig = sig;
            let mut out = vec![];
            for n in descendants(&st.doc, 0) {
                match st.doc.tag(n) {
                    "style" => out.push(st.doc.text_content(n)),
                    "link" => {
                        let e = st.doc.element(n).unwrap();
                        if e.attr("rel").map(|r| r.contains("stylesheet")).unwrap_or(false) {
                            if let Some(u) = e.attr("href").and_then(|h| st.url.resolve(h)) {
                                let key = u.to_string();
                                match st.css_cache.get(&key) {
                                    Some(t) => out.push(t.clone()),
                                    // fetch on a worker; it's styled in when it arrives
                                    None => {
                                        if st.css_pending.insert(key.clone()) {
                                            let jar = crate::perms::jar_for(&st.url, &u, st.jar.as_ref());
                                            let tx = st.self_tx.clone();
                                            std::thread::spawn(move || {
                                                let t = crate::page::fetch_css(&u, jar.as_ref(), 0);
                                                if let Some(tx) = tx {
                                                    let _ = tx.send(JsIn::Css { url: key, text: t });
                                                }
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(out)
        } else {
            None
        };
        let mut imgs = vec![];
        for i in st.doc.find_all("img").into_iter().chain(st.doc.find_all("svg")).filter(|_| st.images) {
            // at most 64 loads per flush; the rest stay unseen and go out with the next one
            if imgs.len() >= 64 {
                break;
            }
            if let Some(src) = st.doc.element(i).and_then(|e| e.attr("src")) {
                if !src.is_empty() && st.seen_imgs.insert(src.to_string()) {
                    imgs.push(src.to_string());
                }
            }
        }
        if imgs.len() >= 64 {
            // more images wait: flush again shortly
            st.dirty = true;
        }
        let form = if st.form_dirty {
            st.form_dirty = false;
            Some((st.values.clone(), st.checked.clone()))
        } else {
            None
        };
        let title = st.doc.title();
        (Some(LoadKind::Dom { doc: Arc::new(st.doc.clone()), css, title, form }), actions, imgs, st.jar.clone(), st.url.clone())
    });
    if let Some(m) = msg {
        send(m);
    }
    for a in actions {
        send(LoadKind::Js(a));
    }
    for src in imgs {
        let (tx, wake, jar, base) = (tx.clone(), wake.clone(), jar.clone(), base.clone());
        std::thread::spawn(move || {
            let Some(u) = base.resolve(&src) else { return };
            if let Ok(r) = net::fetch(&u, "GET", None, crate::perms::jar_for(&base, &u, jar.as_ref()).as_ref()) {
                if r.status < 400 {
                    if let Some(img) = crate::page::decode_image(&r.body) {
                        let _ = tx.send(LoadMsg { page, load, kind: LoadKind::Image { src, img: Arc::new(img) } });
                        wake();
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn b64_roundtrip() {
        let s = b"hello drift";
        assert_eq!(super::b64_decode(&super::b64_encode(s)), s);
    }
}
