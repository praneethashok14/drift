//! A loaded web page: background loading pipeline, layout cache, painting, hit-testing.

use crate::engine::css::{self, Stylesheet};
use crate::engine::dom::{Document, NodeId, NodeKind};
use crate::engine::layout::{FormState, InputKind, Item, Layout, LayoutResult, R};
use crate::engine::style::{self, BgSize, Color, Len, Style};
use crate::engine::html;
use crate::gfx::{Canvas, Fonts, GradShape};
use crate::net::{self, Jar, Url};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use tiny_skia::Pixmap;

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub enum LoadKind {
    Doc { url: Url, doc: Arc<Document>, css: Vec<String>, title: Option<String> },
    Image { src: String, img: Arc<Pixmap> },
    Favicon(Arc<Pixmap>),
    Download { path: String, url: String, bytes: usize },
    Error { url: Url, msg: String },
    /// The page's script thread is running.
    JsReady(crate::js::JsHandle),
    /// Scripts changed the DOM.
    Dom { doc: Arc<Document>, css: Option<Vec<String>>, title: Option<String>, form: Option<(HashMap<NodeId, String>, HashMap<NodeId, bool>)> },
    /// Scripts asked the browser to do something.
    Js(crate::js::JsAction),
}

pub struct LoadMsg {
    pub page: u64,
    pub load: u64,
    pub kind: LoadKind,
}

pub enum Source {
    Net { url: Url, method: String, body: Option<Vec<u8>> },
    Html { url: Url, html: String },
}

#[derive(Clone, Default)]
pub struct Boost {
    pub night: bool,
    pub font: u8, // 0 default, 1 sans, 2 serif, 3 mono
    pub zaps: Vec<String>,
    pub custom_css: String,
    pub zoom: f32,
    pub reader: bool,
    /// Arc-style colour boost: recolour the whole site toward (hue, strength 0..1).
    pub tint: Option<(f32, f32)>,
}

impl Boost {
    /// Apply this boost's colour transforms (Night, then tint) to one colour.
    pub fn color(&self, c: Color) -> Color {
        let c = if self.night { night(c) } else { c };
        match self.tint {
            Some((h, a)) => tint(c, h, a),
            None => c,
        }
    }
    pub fn stylesheet(&self, vw: f32) -> Option<Stylesheet> {
        let mut css = String::new();
        for z in &self.zaps {
            css.push_str(&format!("{} {{ display: none !important }}\n", z));
        }
        match self.font {
            1 => css.push_str("* { font-family: sans-serif !important }\n"),
            2 => css.push_str("* { font-family: serif !important }\n"),
            3 => css.push_str("* { font-family: monospace !important }\n"),
            _ => {}
        }
        css.push_str(&self.custom_css);
        if css.trim().is_empty() {
            return None;
        }
        let mut sheet = css::parse_stylesheet(&css, vw);
        for r in &mut sheet.rules {
            let d: Vec<css::Decl> = r.decls.iter().map(|d| css::Decl { important: true, ..d.clone() }).collect();
            r.decls = Arc::new(d);
        }
        Some(sheet)
    }
    /// The boost as CSS for a page the system web engine shows.
    pub fn web_css(&self) -> String {
        let mut css = String::new();
        for z in &self.zaps {
            css.push_str(&format!("{z} {{ display: none !important }}\n"));
        }
        match self.font {
            1 => css.push_str("* { font-family: system-ui, sans-serif !important }\n"),
            2 => css.push_str("* { font-family: Georgia, serif !important }\n"),
            3 => css.push_str("* { font-family: ui-monospace, monospace !important }\n"),
            _ => {}
        }
        if self.night {
            // invert the page, then invert media back so photos keep their colours
            css.push_str("html { filter: invert(1) hue-rotate(180deg) !important; background: #fff !important }\n");
            css.push_str("img, video, picture, canvas, iframe, [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg) !important }\n");
        }
        if let Some((h, a)) = self.tint {
            // recolour everything toward the hue, like Arc's colour boost
            css.push_str(&format!(
                "html::after {{ content: \"\"; position: fixed; inset: 0; pointer-events: none; z-index: 2147483647; background: hsl({h:.0} 75% 50% / {:.2}); mix-blend-mode: color }}\n",
                a.clamp(0.0, 1.0)
            ));
        }
        css.push_str(&self.custom_css);
        css
    }
    pub fn is_active(&self) -> bool {
        self.night || self.tint.is_some() || self.reader || self.font != 0 || !self.zaps.is_empty() || !self.custom_css.trim().is_empty()
    }
}

pub fn spawn_load(page: u64, load: u64, src: Source, vw: f32, jar: Option<Jar>, tx: Sender<LoadMsg>, wake: Waker, want_favicon: bool, run_js: bool) {
    std::thread::spawn(move || {
        let send = |k: LoadKind| {
            let _ = tx.send(LoadMsg { page, load, kind: k });
            wake();
        };
        let mut policy_hdr = String::new();
        let (url, text) = match src {
            Source::Html { url, html } => (url, html),
            Source::Net { url, method, body } => match net::fetch(&url, &method, body.as_deref(), jar.as_ref()) {
                Ok(resp) => {
                    policy_hdr = resp.header("permissions-policy").unwrap_or("").to_string();
                    let ct = resp.content_type();
                    let mut final_url = resp.url.clone();
                    if final_url.fragment.is_none() {
                        final_url.fragment = url.fragment.clone();
                    }
                    // Drift's own status pages: for errors with no real page of their own,
                    // and for successful responses that came back empty.
                    let blank = resp.body.iter().all(|b| b.is_ascii_whitespace());
                    let show_ours = if resp.status >= 400 {
                        !(ct.contains("html") && substantial_html(&net::decode_text(&resp.body, &ct)))
                    } else {
                        blank && (200..300).contains(&resp.status) && method == "GET"
                    };
                    if show_ours {
                        let says = crate::errpages::website_says(resp.status, &resp.reason, resp.header("server"));
                        let html = crate::errpages::page(crate::errpages::Problem::Status(resp.status, Some(&says)), &final_url.to_string());
                        (final_url, html)
                    } else if ct.starts_with("image/") && (!ct.contains("svg") || is_svg(&resp.body)) {
                        let src = final_url.to_string();
                        if let Some(img) = decode_image(&resp.body) {
                            let (w, h) = (img.width(), img.height());
                            send(LoadKind::Image { src: src.clone(), img: Arc::new(img) });
                            let html = format!("<html><head><title>{} ({}×{})</title><style>body{{margin:0;background:#1c1c1e;text-align:center}} img{{max-width:100%}}</style></head><body><img src=\"{}\"></body></html>", file_name(&final_url), w, h, src);
                            (final_url, html)
                        } else {
                            send(LoadKind::Error { url: final_url, msg: "This image couldn't be decoded.".into() });
                            return;
                        }
                    } else if ct.contains("html") || ct.contains("xml") || (ct.is_empty() && looks_html(&resp.body)) {
                        (final_url, net::decode_text(&resp.body, &ct))
                    } else if ct.starts_with("text/") || ct.contains("json") || ct.contains("javascript") {
                        let t = net::decode_text(&resp.body, &ct);
                        let esc = t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                        (final_url.clone(), format!("<html><head><title>{}</title></head><body style=\"margin:12px\"><pre style=\"white-space:pre-wrap;font-size:13px\">{}</pre></body></html>", file_name(&final_url), esc))
                    } else {
                        // Download
                        let dir = downloads_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let mut name = file_name(&final_url);
                        if name.is_empty() {
                            name = "download".into();
                        }
                        let mut path = dir.join(&name);
                        let mut k = 1;
                        while path.exists() {
                            path = dir.join(format!("{k}-{name}"));
                            k += 1;
                        }
                        match std::fs::write(&path, &resp.body) {
                            Ok(_) => send(LoadKind::Download { path: path.to_string_lossy().to_string(), url: final_url.to_string(), bytes: resp.body.len() }),
                            Err(e) => send(LoadKind::Error { url: final_url, msg: format!("Download failed: {e}") }),
                        }
                        return;
                    }
                }
                Err(e) => {
                    send(LoadKind::Error { url, msg: e });
                    return;
                }
            },
        };
        let mut doc = html::parse(&text);
        inline_svgs(&mut doc);
        // <base href>
        let mut base = url.clone();
        if let Some(b) = doc.find_tag(0, "base") {
            if let Some(h) = doc.element(b).and_then(|e| e.attr("href")) {
                if let Some(u) = url.resolve(h) {
                    base = u;
                }
            }
        }
        // stylesheets in document order
        let mut sheets: Vec<String> = vec![];
        // linked stylesheets by URL, handed to the script thread so it needn't fetch them again
        let mut linked: Vec<(String, String)> = vec![];
        let mut order: Vec<NodeId> = vec![];
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            let t = doc.tag(n);
            if t == "style" || t == "link" {
                order.push(n);
            }
            for &c in doc.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        let mut fetched = 0;
        for n in order {
            let e = doc.element(n).unwrap();
            let media_ok = e.attr("media").map(|m| css::media_matches(m, vw)).unwrap_or(true);
            if !media_ok {
                continue;
            }
            if e.tag == "style" {
                let text = doc.text_content(n);
                let s = css::parse_stylesheet(&text, vw);
                for imp in &s.imports {
                    if let Some(u) = base.resolve(imp) {
                        if let Some(sheet) = fetch_css(&u, crate::perms::jar_for(&url, &u, jar.as_ref()).as_ref(), 0) {
                            sheets.push(sheet);
                        }
                    }
                }
                sheets.push(text);
            } else if e.attr("rel").map(|r| r.to_ascii_lowercase().split_whitespace().any(|x| x == "stylesheet")).unwrap_or(false)
                && !e.attr("rel").unwrap_or("").contains("alternate")
                && fetched < 24
            {
                if let Some(u) = e.attr("href").and_then(|h| base.resolve(h)) {
                    fetched += 1;
                    if let Some(sheet) = fetch_css(&u, crate::perms::jar_for(&url, &u, jar.as_ref()).as_ref(), 0) {
                        linked.push((u.to_string(), sheet.clone()));
                        sheets.push(sheet);
                    }
                }
            }
        }
        let title = doc.title();
        let doc = Arc::new(doc);
        send(LoadKind::Doc { url: url.clone(), doc: doc.clone(), css: sheets.clone(), title });
        // Site settings: JavaScript and images can be turned off per site.
        if run_js && crate::perms::allowed(&url, "javascript") {
            let policy = crate::perms::Policy::parse(&policy_hdr);
            crate::js::spawn(page, load, url.clone(), (*doc).clone(), linked, vw, jar.clone(), tx.clone(), wake.clone(), policy);
        }
        let images_ok = url.scheme == "drift" || url.scheme == "data" || crate::perms::allowed(&url, "images");

        // images
        let mut srcs: Vec<String> = vec![];
        for n in doc.find_all("img").into_iter().chain(doc.find_all("svg")) {
            let e = doc.element(n).unwrap();
            let src = e.attr("src").or_else(|| e.attr("data-src")).unwrap_or("").to_string();
            if images_ok && !src.is_empty() && !srcs.contains(&src) && srcs.len() < 200 {
                srcs.push(src);
            }
        }
        let jobs = Arc::new(std::sync::Mutex::new(srcs));
        let mut handles = vec![];
        for _ in 0..6 {
            let jobs = jobs.clone();
            let base = base.clone();
            let jar = jar.clone();
            let tx = tx.clone();
            let wake = wake.clone();
            let top = url.clone();
            handles.push(std::thread::spawn(move || loop {
                let Some(src) = jobs.lock().unwrap().pop() else { break };
                let Some(u) = base.resolve(&src) else { continue };
                if let Ok(r) = net::fetch(&u, "GET", None, crate::perms::jar_for(&top, &u, jar.as_ref()).as_ref()) {
                    if r.status < 400 {
                        if let Some(img) = decode_image(&r.body) {
                            let _ = tx.send(LoadMsg { page, load, kind: LoadKind::Image { src, img: Arc::new(img) } });
                            wake();
                        }
                    }
                }
            }));
        }
        if want_favicon && (url.scheme == "http" || url.scheme == "https") {
            // a real "icon" link first (not fluid-icon or mask-icon), then the touch icon
            let rank = |rel: &str, href: &str| -> Option<u8> {
                let rel = rel.to_ascii_lowercase();
                let toks: Vec<&str> = rel.split_whitespace().collect();
                if href.is_empty() || href.to_ascii_lowercase().split('?').next().unwrap_or("").ends_with(".svg") {
                    return None;
                }
                if toks.contains(&"icon") {
                    Some(0)
                } else if toks.iter().any(|t| t.starts_with("apple-touch-icon")) {
                    Some(1)
                } else {
                    None
                }
            };
            let icon_href = doc
                .find_all("link")
                .into_iter()
                .filter_map(|n| doc.element(n))
                .filter_map(|e| {
                    let href = e.attr("href").unwrap_or("");
                    rank(e.attr("rel").unwrap_or(""), href).map(|r| (r, href.to_string()))
                })
                .min_by_key(|(r, _)| *r)
                .map(|(_, h)| h)
                .unwrap_or_else(|| "/favicon.ico".into());
            if let Some(u) = base.resolve(&icon_href) {
                if let Ok(r) = net::fetch(&u, "GET", None, jar.as_ref()) {
                    if r.status < 400 {
                        if let Some(img) = decode_image(&r.body) {
                            send(LoadKind::Favicon(Arc::new(img)));
                        }
                    }
                }
            }
        }
        for h in handles {
            let _ = h.join();
        }
    });
}

fn looks_html(b: &[u8]) -> bool {
    let s = String::from_utf8_lossy(&b[..b.len().min(512)]).to_ascii_lowercase();
    s.contains("<html") || s.contains("<!doctype") || s.contains("<body") || s.contains("<div") || s.contains("<p")
}

fn file_name(u: &Url) -> String {
    let p = u.path.split('?').next().unwrap_or("");
    let n = p.rsplit('/').next().unwrap_or("");
    String::from_utf8_lossy(&net::percent_decode(n)).to_string()
}

/// Does an error response carry a real page worth showing (a site's own 404 with
/// navigation), rather than a bare "404 Not Found" stub?
pub(crate) fn substantial_html(t: &str) -> bool {
    let doc = html::parse(t);
    let body = doc.find_tag(0, "body").unwrap_or(0);
    let txt = doc.text_content(body);
    txt.split_whitespace().count() > 40
}

pub fn downloads_dir() -> std::path::PathBuf {
    crate::platform::downloads_dir()
}

/// Fetch a stylesheet's text, inlining @imports (they must precede other rules, so prepend them).
pub(crate) fn fetch_css(u: &Url, jar: Option<&Jar>, depth: u32) -> Option<String> {
    let r = net::fetch(u, "GET", None, jar).ok()?;
    if r.status >= 400 {
        return None;
    }
    let text = absolute_css_urls(&net::decode_text(&r.body, &r.content_type()), &r.url);
    if depth >= 2 || !text.contains("@import") {
        return Some(text);
    }
    let sheet = css::parse_stylesheet(&text, 1000.0);
    let mut out = String::new();
    for imp in sheet.imports.iter().take(8) {
        if let Some(iu) = r.url.resolve(imp) {
            if let Some(s) = fetch_css(&iu, jar, depth + 1) {
                out.push_str(&s);
                out.push('\n');
            }
        }
    }
    out.push_str(&text);
    Some(out)
}

/// Rewrites relative `url(...)`s in a stylesheet to absolute ones, since they're relative
/// to the stylesheet, not the page that ends up using them.
pub(crate) fn absolute_css_urls(css: &str, base: &Url) -> String {
    if !css.contains("url(") {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len() + 256);
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let t = rest.trim_start();
        let (q, body) = match t.chars().next() {
            Some(c @ ('"' | '\'')) => (Some(c), &t[1..]),
            _ => (None, t),
        };
        let end = match q {
            Some(c) => body.find(c),
            None => body.find(')'),
        };
        let Some(end) = end else { break };
        let u = body[..end].trim();
        let keep = u.is_empty() || u.starts_with("data:") || u.starts_with('#') || u.contains("://");
        let abs = if keep { u.to_string() } else { base.resolve(u).map(|x| x.to_string()).unwrap_or_else(|| u.to_string()) };
        match q {
            Some(c) => {
                out.push(c);
                out.push_str(&abs);
                out.push(c);
                rest = &body[end + 1..];
            }
            None => {
                out.push_str(&abs);
                rest = &body[end..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What a page needs to fetch things after it has loaded (CSS background images).
pub struct Fetcher {
    pub tx: Sender<LoadMsg>,
    pub wake: Waker,
    pub jar: Option<Jar>,
}

fn ua_sheet() -> Arc<Stylesheet> {
    static UA: std::sync::OnceLock<Arc<Stylesheet>> = std::sync::OnceLock::new();
    UA.get_or_init(|| Arc::new(css::parse_stylesheet(style::UA_CSS, 1000.0))).clone()
}

/// Inline `<svg>` drawings become images: each gets a `src` holding its own markup as a
/// data: URL, and layout treats `svg` like `img`. The parser builds an svg's insides as
/// elements (so scripts can reach them), and `script_svgs` serializes them back.
pub fn inline_svgs(doc: &mut crate::engine::dom::Document) {
    script_svgs(doc);
}

/// SVG's camelCase names, which DOM calls from scripts arrive lowercased.
const SVG_CASE: &[&str] = &[
    "viewBox", "preserveAspectRatio", "gradientUnits", "gradientTransform", "patternUnits", "patternContentUnits",
    "patternTransform", "clipPathUnits", "maskUnits", "maskContentUnits", "stdDeviation", "textLength", "lengthAdjust",
    "markerWidth", "markerHeight", "markerUnits", "refX", "refY", "pathLength", "spreadMethod", "startOffset",
    "baseFrequency", "numOctaves", "filterUnits", "primitiveUnits", "linearGradient", "radialGradient", "clipPath",
    "foreignObject", "textPath", "feGaussianBlur", "feColorMatrix", "feOffset", "feBlend", "feMerge", "feMergeNode",
    "feFlood", "feComposite", "feMorphology", "feDropShadow", "attributeName", "repeatCount", "keyTimes", "keySplines",
    "calcMode", "requiredFeatures", "systemLanguage", "xlink:href", "xml:space",
];

fn svg_case(markup: &str) -> String {
    let mut out = markup.to_string();
    for name in SVG_CASE {
        let low = name.to_ascii_lowercase();
        if low == *name {
            continue;
        }
        for (a, b) in [(format!(" {low}="), format!(" {name}=")), (format!("<{low}"), format!("<{name}")), (format!("</{low}>"), format!("</{name}>"))] {
            if out.contains(&a) {
                out = out.replace(&a, &b);
            }
        }
    }
    out
}

/// `<svg>`s become images (see `inline_svgs`), and again whenever scripts change them.
pub fn script_svgs(doc: &mut crate::engine::dom::Document) {
    use crate::engine::dom::NodeKind;
    for n in doc.find_all("svg") {
        if !doc.nodes[n].children.iter().any(|&c| matches!(doc.nodes[c].kind, NodeKind::Element(_))) {
            continue;
        }
        let Some(e) = doc.element(n) else { continue };
        let mut markup = String::from("<svg");
        let mut has_ns = false;
        for (k, v) in &e.attrs {
            if k == "src" || k == "data-drift-cc" {
                continue;
            }
            has_ns |= k == "xmlns";
            markup.push_str(&format!(" {}=\"{}\"", k, v.replace('&', "&amp;").replace('"', "&quot;")));
        }
        if !has_ns {
            markup.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
        }
        let inner = doc.serialize(n, false);
        if inner.contains("xlink:") && !e.attrs.iter().any(|(k, _)| k == "xmlns:xlink") {
            markup.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
        }
        markup.push('>');
        markup.push_str(&inner);
        markup.push_str("</svg>");
        let markup = svg_case(&markup);
        let uri = format!("data:image/svg+xml;base64,{}", crate::errpages::b64(markup.as_bytes()));
        if e.attr("src") != Some(uri.as_str()) {
            doc.set_attr(n, "src", &uri);
            if markup.to_ascii_lowercase().contains("currentcolor") {
                doc.set_attr(n, "data-drift-cc", "1");
            }
        }
    }
}

/// True when `bytes` look like an SVG document rather than a bitmap.
pub fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml") || t.starts_with("<svg") || t.starts_with("<!DOCTYPE svg") || t.starts_with("<!--")) && text.contains("<svg")
}

/// Renders an SVG at its natural size (from width/height or the viewBox).
pub fn decode_svg(bytes: &[u8]) -> Option<Pixmap> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).ok()?;
    let size = tree.size();
    let (mut w, mut h) = (size.width(), size.height());
    // keep it sane: huge drawings are scaled down, empty ones refused
    let k = (2400.0 / w.max(h)).min(1.0);
    w *= k;
    h *= k;
    let mut pm = Pixmap::new(w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pm.as_mut());
    Some(pm)
}

pub fn decode_image(bytes: &[u8]) -> Option<Pixmap> {
    if is_svg(bytes) {
        return decode_svg(bytes);
    }
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > 2400 || img.height() > 2400 { img.thumbnail(2400, 2400) } else { img };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let data = pm.data_mut();
    for (i, p) in rgba.pixels().enumerate() {
        let a = p[3] as u32;
        data[i * 4] = (p[0] as u32 * a / 255) as u8;
        data[i * 4 + 1] = (p[1] as u32 * a / 255) as u8;
        data[i * 4 + 2] = (p[2] as u32 * a / 255) as u8;
        data[i * 4 + 3] = a as u8;
    }
    Some(pm)
}

// ---------------- Page ----------------
pub struct Page {
    pub id: u64,
    pub load_id: u64,
    pub url: Url,
    pub title: String,
    pub doc: Option<Arc<Document>>,
    pub css: Vec<String>,
    pub styled_w: f32,
    pub styled_h: f32,
    pub styles: Vec<Arc<Style>>,
    /// The document layout reads: `doc` plus generated ::before / ::after boxes
    /// (None when there are none). `styles` covers its nodes.
    layout_doc: Option<(Arc<Document>, usize)>, // with the address of the doc it came from
    /// parsed stylesheets by a hash of their text and the viewport
    sheet_cache: HashMap<u64, Arc<Stylesheet>>,
    pub images: HashMap<String, Arc<Pixmap>>,
    pub image_dims: HashMap<String, (u32, u32)>,
    pub layout: Option<LayoutResult>,
    pub layout_w: f32,
    pub dirty: bool,
    pub scroll: f32,
    pub target_scroll: f32,
    /// when `animate` last ran, so smooth scrolling keeps time rather than counting frames
    last_anim: Option<std::time::Instant>,
    pub form: FormState,
    pub loading: bool,
    pub error: Option<String>,
    pub favicon: Option<Arc<Pixmap>>,
    pub find: Vec<R>,
    pub find_idx: usize,
    pub pending_fragment: Option<String>,
    pub boost: Boost,
    pub restore_scroll: Option<f32>,
    pub progress: f32,
    pub js: Option<crate::js::JsHandle>,
    pub js_actions: Vec<crate::js::JsAction>,
    pub console: Vec<(String, String)>,
    /// Permissions this page asked for or used (for the address-bar indicator).
    pub perm_used: Vec<String>,
    /// Pop-ups Drift blocked on this page.
    pub blocked_popups: Vec<String>,
    /// Shown by the system web engine (a native web view), not Drift's own.
    pub web: bool,
    /// The next navigation the web view reports is the one Drift asked for.
    pub web_expect: bool,
    pub fetcher: Option<Fetcher>,
    /// Background images already asked for in this load.
    bg_asked: HashSet<String>,
    /// The page's iframes that are showing, each a page of its own.
    pub frames: Vec<Frame>,
    /// a frame got a message since the frames were last laid out
    dirty_frames: bool,
    /// messages for this page's scripts that came before they started
    pending_js: Vec<crate::js::JsIn>,
}

/// Does a postMessage target origin ("*", "/" or an origin) let a window at `u` have it?
fn origin_ok(target: &str, u: &Url) -> bool {
    if target == "*" || target == "/" {
        return true;
    }
    // "https://host:443" is "https://host"
    let t = Url::parse(target).map(|t| crate::js::origin(&t)).unwrap_or_else(|| target.trim_end_matches('/').to_string());
    t == crate::js::origin(u)
}

/// An iframe: its own page, shown in the box layout gave the iframe element.
pub struct Frame {
    pub node: NodeId,
    pub src: String,
    pub page: Page,
    /// the frame's content box, in its parent's document coordinates
    pub r: R,
}

static NEXT_PAGE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Page {
    pub fn new(url: Url) -> Page {
        Page {
            id: NEXT_PAGE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            load_id: 0,
            url,
            title: String::new(),
            doc: None,
            css: vec![],
            styled_w: 0.0,
            styled_h: 0.0,
            styles: vec![],
            layout_doc: None,
            sheet_cache: HashMap::new(),
            images: HashMap::new(),
            image_dims: HashMap::new(),
            layout: None,
            layout_w: 0.0,
            dirty: true,
            scroll: 0.0,
            target_scroll: 0.0,
            last_anim: None,
            form: FormState { values: HashMap::new(), checked: HashMap::new(), focused: None },
            loading: false,
            error: None,
            favicon: None,
            find: vec![],
            find_idx: 0,
            pending_fragment: None,
            boost: Boost::default(),
            restore_scroll: None,
            progress: 0.0,
            js: None,
            js_actions: vec![],
            console: vec![],
            perm_used: vec![],
            blocked_popups: vec![],
            web: false,
            web_expect: false,
            fetcher: None,
            bg_asked: HashSet::new(),
            frames: vec![],
            dirty_frames: false,
            pending_js: vec![],
        }
    }

    /// Hands a loader message to this page or to the frame (at any depth) it's
    /// for. Gives it back when it's for neither.
    pub fn route(&mut self, page: u64, load: u64, kind: LoadKind, vw: f32) -> Option<LoadKind> {
        if self.id == page {
            if self.load_id == load {
                self.accept(kind, vw);
            }
            return None;
        }
        let mut kind = kind;
        for i in 0..self.frames.len() {
            let f = &mut self.frames[i];
            let w = f.r.w;
            match f.page.route(page, load, kind, w) {
                None => {
                    self.dirty_frames = true;
                    self.drain_frame(i);
                    return None;
                }
                Some(k) => kind = k,
            }
        }
        Some(kind)
    }

    /// Hands a message to this page's scripts, or keeps it until they start.
    fn send_js(&mut self, m: crate::js::JsIn) {
        match &self.js {
            Some(js) => {
                let _ = js.tx.send(m);
            }
            None if self.loading && self.pending_js.len() < 200 => self.pending_js.push(m),
            None => {}
        }
    }

    /// Does what frame `i`'s scripts asked that its parent (this page) must see to.
    fn drain_frame(&mut self, i: usize) {
        use crate::js::{JsAction, JsIn};
        let Some(f) = self.frames.get_mut(i) else { return };
        let acts = std::mem::take(&mut f.page.js_actions);
        let node = f.node;
        for a in acts {
            match a {
                JsAction::Nav(u) => {
                    if let Some(url) = self.url.resolve(&u) {
                        self.frames[i].page.frame_navigate(url, "GET", None);
                    }
                }
                JsAction::PostFrame { .. } => self.frames[i].page.frame_action(a),
                JsAction::PostParent { data, origin, ports } => {
                    if !origin_ok(&origin, &self.url) {
                        continue;
                    }
                    let from = crate::js::origin(&self.frames[i].page.url);
                    self.send_js(JsIn::Message { data, origin: from, source: node as i64, ports });
                }
                // up to the top page, which hands it to every frame
                JsAction::PostPort { .. } => self.js_actions.push(a),
                JsAction::Loaded => {
                    self.js_event(node as i64, "load", "{}", false);
                }
                _ => {}
            }
        }
    }

    /// The frame messages this page's own scripts sent (see JsAction::PostFrame, PostPort).
    pub fn frame_action(&mut self, a: crate::js::JsAction) {
        use crate::js::{JsAction, JsIn};
        match a {
            JsAction::PostFrame { node, data, origin, ports } => {
                let from = crate::js::origin(&self.url);
                if let Some(f) = self.frames.iter_mut().find(|f| f.node == node) {
                    if origin_ok(&origin, &f.page.url) {
                        f.page.send_js(JsIn::Message { data, origin: from, source: -1, ports });
                    }
                }
            }
            JsAction::PostPort { id, side, data, ports } => {
                let to = if side == "a" { "b" } else { "a" };
                self.port_deliver(&id, to, &data, &ports);
            }
            _ => {}
        }
    }

    /// Gives a port message to every page in this tree; the one holding that end takes it.
    fn port_deliver(&mut self, id: &str, side: &str, data: &str, ports: &str) {
        if self.js.is_some() || self.loading {
            self.send_js(crate::js::JsIn::Port { id: id.into(), side: side.into(), data: data.into(), ports: ports.into() });
        }
        for f in &mut self.frames {
            f.page.port_deliver(id, side, data, ports);
        }
    }

    /// Loads `url` in this page where it is: a link followed inside an iframe.
    pub fn frame_navigate(&mut self, url: Url, method: &str, body: Option<Vec<u8>>) {
        let Some(fx) = &self.fetcher else { return };
        let (tx, wake, jar) = (fx.tx.clone(), fx.wake.clone(), fx.jar.clone());
        self.load_id += 1;
        self.loading = true;
        self.url = url.clone();
        self.js = None;
        self.frames.clear();
        self.pending_js.clear();
        self.reset_fetches();
        let w = if self.layout_w > 0.0 { self.layout_w } else { 300.0 };
        spawn_load(self.id, self.load_id, Source::Net { url, method: method.into(), body }, w, jar, tx, wake, false, true);
    }

    /// The frame under (x, y) (viewport coordinates), deepest first: the path of
    /// frame indexes to it and the point in its own viewport.
    pub fn frame_at(&self, x: f32, y: f32) -> Option<(Vec<usize>, f32, f32)> {
        let (dx, dy) = self.to_doc(x, y);
        for (i, f) in self.frames.iter().enumerate().rev() {
            if f.r.contains(dx, dy) {
                let (fx, fy) = (dx - f.r.x, dy - f.r.y);
                if let Some((mut path, ix, iy)) = f.page.frame_at(fx, fy) {
                    path.insert(0, i);
                    return Some((path, ix, iy));
                }
                return Some((vec![i], fx, fy));
            }
        }
        None
    }

    /// The frame a path from `frame_at` leads to (this page for an empty path).
    pub fn frame_mut(&mut self, path: &[usize]) -> Option<&mut Page> {
        match path.split_first() {
            None => Some(self),
            Some((&i, rest)) => self.frames.get_mut(i)?.page.frame_mut(rest),
        }
    }

    /// Starts, keeps or drops frames to match the iframes layout placed, and lays
    /// out the ones that are showing.
    fn sync_frames(&mut self, fonts: &Fonts) {
        let Some(l) = &self.layout else { return };
        let Some(doc) = self.doc.clone() else { return };
        let mut want: Vec<(NodeId, String, R)> = vec![];
        for it in &l.out.items {
            let Item::Image { r, src, .. } = it else { continue };
            let Some(n) = src.strip_prefix(crate::engine::layout::FRAME_SRC).and_then(|n| n.parse::<NodeId>().ok()) else { continue };
            // a hidden or tiny frame (trackers, ads) isn't worth a page
            if r.w < 2.0 || r.h < 2.0 {
                continue;
            }
            let Some(e) = doc.element(n) else { continue };
            let src = match e.attr("srcdoc") {
                Some(_) => "about:srcdoc".to_string(),
                None => e.attr("src").and_then(|s| self.resolve(s)).map(|u| u.to_string()).unwrap_or_else(|| "about:blank".into()),
            };
            want.push((n, src, *r));
        }
        let mut old = std::mem::take(&mut self.frames);
        for (n, src, r) in want {
            if let Some(i) = old.iter().position(|f| f.node == n && f.src == src) {
                let mut f = old.swap_remove(i);
                if f.r != r {
                    f.page.dirty = true;
                }
                f.r = r;
                self.frames.push(f);
                continue;
            }
            let url = Url::parse(&src).unwrap_or_else(|| self.url.clone());
            let mut page = Page::new(url.clone());
            crate::js::mark_framed(page.id);
            page.load_id = 1;
            page.loading = true;
            let source = if src == "about:srcdoc" {
                let html = doc.element(n).and_then(|e| e.attr("srcdoc")).unwrap_or("").to_string();
                Some(Source::Html { url: self.url.clone(), html })
            } else if url.scheme == "http" || url.scheme == "https" {
                Some(Source::Net { url: url.clone(), method: "GET".into(), body: None })
            } else {
                None
            };
            if let (Some(source), Some(fx)) = (source, &self.fetcher) {
                page.fetcher = Some(Fetcher { tx: fx.tx.clone(), wake: fx.wake.clone(), jar: fx.jar.clone() });
                spawn_load(page.id, page.load_id, source, r.w, fx.jar.clone(), fx.tx.clone(), fx.wake.clone(), false, true);
            } else {
                page.loading = false;
            }
            self.frames.push(Frame { node: n, src, page, r });
        }
        self.layout_frames(fonts);
    }

    fn layout_frames(&mut self, fonts: &Fonts) {
        if self.frames.is_empty() {
            return;
        }
        // a frame's vh units are its own height: put the page's back after
        let vh = style::view_h();
        for f in &mut self.frames {
            f.page.ensure_layout(f.r.w, f.r.h, fonts);
        }
        style::set_view_h(vh);
        self.dirty_frames = false;
    }

    pub fn zoom(&self) -> f32 {
        if self.boost.zoom > 0.0 { self.boost.zoom } else { 1.0 }
    }

    /// Accept a loader message. Returns true if anything changed.
    pub fn accept(&mut self, msg: LoadKind, vw: f32) -> bool {
        match msg {
            LoadKind::Doc { url, doc, css, title } => {
                self.pending_fragment = url.fragment.clone();
                self.url = url;
                self.title = title.unwrap_or_else(|| if self.url.host.is_empty() { self.url.to_string() } else { self.url.host.clone() });
                self.css = css;
                self.doc = Some(doc);
                self.form = FormState { values: HashMap::new(), checked: HashMap::new(), focused: None };
                self.restyle(vw);
                self.error = None;
                self.scroll = self.restore_scroll.unwrap_or(0.0);
                self.target_scroll = self.scroll;
                self.restore_scroll = None;
                self.progress = 0.7;
                self.loading = false;
                true
            }
            LoadKind::Image { src, img } => {
                self.image_dims.insert(src.clone(), (img.width(), img.height()));
                self.images.insert(src, img);
                self.dirty = true;
                true
            }
            LoadKind::Favicon(img) => {
                self.favicon = Some(img);
                true
            }
            LoadKind::Download { .. } => {
                self.loading = false;
                true
            }
            LoadKind::JsReady(h) => {
                for m in self.pending_js.drain(..) {
                    let _ = h.tx.send(m);
                }
                self.js = Some(h);
                // scripts run here, so <noscript> fallbacks go away
                self.restyle(vw);
                true
            }
            LoadKind::Dom { doc, css, title, form } => {
                if let Some(c) = css {
                    self.css = c;
                }
                if let Some(t) = title {
                    self.title = t;
                }
                if let Some((v, c)) = form {
                    self.form.values.extend(v);
                    self.form.checked.extend(c);
                }
                self.doc = Some(doc);
                self.restyle(vw);
                true
            }
            LoadKind::Js(a) => {
                if let crate::js::JsAction::Log(l, m) = &a {
                    self.console.push((l.clone(), m.clone()));
                    if self.console.len() > 500 {
                        self.console.remove(0);
                    }
                    if l != "alert" {
                        return false;
                    }
                }
                self.js_actions.push(a);
                true
            }
            LoadKind::Error { url, msg } => {
                self.loading = false;
                self.error = Some(msg.clone());
                self.url = url.clone();
                self.title = "No connection".into();
                let cert = crate::net::cert_error_code(&msg);
                if cert.is_some() {
                    self.title = "Privacy error".into();
                }
                let prob = if let Some(c) = cert { crate::errpages::Problem::Cert(c) } else if msg.contains("decode") || msg.contains("Download failed") { crate::errpages::Problem::Other(&msg) } else { crate::errpages::Problem::NoConnection(&msg) };
                let html = crate::errpages::page(prob, &url.to_string());
                let doc = html::parse(&html);
                self.css = doc.find_all("style").into_iter().map(|n| doc.text_content(n)).collect();
                self.doc = Some(Arc::new(doc));
                self.restyle(vw);
                true
            }
        }
    }

    pub fn restyle(&mut self, vw: f32) {
        let t0 = std::time::Instant::now();
        self.restyle_inner(vw);
        timing("style", t0, self.styles.len());
    }

    fn restyle_inner(&mut self, vw: f32) {
        if let Some(doc) = &self.doc {
            let mut sheets: Vec<(Arc<Stylesheet>, u8)> = vec![(ua_sheet(), 0)];
            if self.js.is_some() {
                sheets.push((Arc::new(css::parse_stylesheet("noscript { display: none }", vw)), 0));
            }
            if !self.boost.reader {
                // parsed once for each text and viewport: a page restyles again and
                // again as scripts run, and its stylesheets rarely change between
                let vh = style::view_h();
                let mut used = std::collections::HashSet::new();
                for c in &self.css {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    c.hash(&mut h);
                    vw.to_bits().hash(&mut h);
                    vh.to_bits().hash(&mut h);
                    let key = h.finish();
                    used.insert(key);
                    let sheet = self.sheet_cache.entry(key).or_insert_with(|| Arc::new(css::parse_stylesheet(c, vw))).clone();
                    sheets.push((sheet, 1));
                }
                self.sheet_cache.retain(|k, _| used.contains(k));
            }
            self.styled_w = vw;
            self.styled_h = style::view_h();
            if self.boost.reader {
                sheets.push((Arc::new(css::parse_stylesheet(crate::internal::READER_CSS, vw)), 2));
            }
            if let Some(b) = self.boost.stylesheet(vw) {
                sheets.push((Arc::new(b), 3));
            }
            let (ldoc, styles) = style::compute_full(doc, &sheets, vw);
            self.styles = styles;
            self.layout_doc = ldoc.map(|l| (Arc::new(l), Arc::as_ptr(doc) as usize));
            self.dirty = true;
        }
        self.fetch_backgrounds();
    }

    /// Renders the coloured copies of inline `currentColor` SVGs that layout asked for
    /// (`data:...#cc=rrggbb`), from the plain copy's markup.
    fn colour_svgs(&mut self, res: &LayoutResult) {
        for it in &res.out.items {
            let Item::Image { src, .. } = it else { continue };
            let Some((base, hex)) = src.rsplit_once("#cc=") else { continue };
            if self.images.contains_key(src) || hex.len() != 6 {
                continue;
            }
            let Some(b64) = base.strip_prefix("data:image/svg+xml;base64,") else { continue };
            let markup = String::from_utf8_lossy(&crate::js::b64_decode(b64)).to_string();
            let col = format!("#{hex}");
            let markup = markup.replace("currentColor", &col).replace("currentcolor", &col);
            if let Some(img) = decode_image(markup.as_bytes()) {
                self.images.insert(src.clone(), Arc::new(img));
            }
        }
    }

    /// A new load starts: background images are asked for again.
    pub fn reset_fetches(&mut self) {
        self.bg_asked.clear();
    }

    /// Fetches the CSS background images that styled elements use and aren't loaded yet.
    fn fetch_backgrounds(&mut self) {
        let Some(f) = &self.fetcher else { return };
        let ok = self.url.scheme == "drift" || self.url.scheme == "data" || crate::perms::allowed(&self.url, "images");
        if !ok {
            return;
        }
        let mut want = vec![];
        for st in &self.styles {
            if st.display == style::Display::None {
                continue;
            }
            for u in st.mask_image.iter().chain(st.bg_image.iter()) {
                if self.bg_asked.len() < 160 && !self.images.contains_key(u) && self.bg_asked.insert(u.clone()) {
                    want.push(u.clone());
                }
            }
        }
        if want.is_empty() {
            return;
        }
        let jobs = Arc::new(std::sync::Mutex::new(want));
        for _ in 0..4 {
            let (jobs, tx, wake, jar, top) = (jobs.clone(), f.tx.clone(), f.wake.clone(), f.jar.clone(), self.url.clone());
            let (page, load) = (self.id, self.load_id);
            std::thread::spawn(move || loop {
                let Some(src) = jobs.lock().unwrap().pop() else { break };
                let Some(u) = top.resolve(&src) else { continue };
                if let Ok(r) = net::fetch(&u, "GET", None, crate::perms::jar_for(&top, &u, jar.as_ref()).as_ref()) {
                    if r.status < 400 {
                        if let Some(img) = decode_image(&r.body) {
                            let _ = tx.send(LoadMsg { page, load, kind: LoadKind::Image { src, img: Arc::new(img) } });
                            wake();
                        }
                    }
                }
            });
        }
    }

    pub fn ensure_layout(&mut self, w: f32, h: f32, fonts: &Fonts) {
        let lw = (w / self.zoom()).floor();
        let lh = (h / self.zoom()).floor();
        style::set_view_h(lh);
        if (self.styled_h - lh).abs() > 1.0 && self.css.iter().any(|c| c.contains("vh") || c.contains("vmin") || c.contains("vmax")) && !self.boost.reader {
            self.restyle(lw);
        }
        if !self.dirty && (self.layout_w - lw).abs() < 0.5 && self.layout.is_some() {
            self.layout_frames(fonts);
            return;
        }
        if (self.styled_w - lw).abs() > 1.0 && self.css.iter().any(|c| c.contains("@media")) && !self.boost.reader {
            self.restyle(lw);
        }
        let Some(doc) = &self.doc else { return };
        let real = doc.nodes.len();
        let ldoc = match &self.layout_doc {
            Some((l, src)) if *src == Arc::as_ptr(doc) as usize && l.nodes.len() > real => l,
            _ => doc,
        };
        if self.styles.len() != ldoc.nodes.len() {
            return;
        }
        let t0 = std::time::Instant::now();
        let mut res = Layout::new(ldoc, &self.styles, fonts, &self.image_dims, &self.form).run(lw);
        if ldoc.nodes.len() > real {
            // generated boxes report as the element they belong to
            let owner = |n: usize| if n < real { n } else { ldoc.ancestors(n).find(|&a| a < real).unwrap_or(0) };
            for it in res.out.items.iter_mut() {
                if let Item::Text { node, .. } | Item::Caret { node, .. } = it {
                    *node = owner(*node);
                }
            }
            for (_, n, _) in res.out.inputs.iter_mut() {
                *n = owner(*n);
            }
            for (_, n) in res.out.boxes.iter_mut() {
                *n = owner(*n);
            }
        }
        timing("layout", t0, ldoc.nodes.len());
        if let Some(js) = &self.js {
            if let Ok(mut sh) = js.shared.lock() {
                sh.rects.clear();
                for (r, n) in &res.out.boxes {
                    sh.rects.entry(*n).or_insert((r.x, r.y, r.w, r.h));
                }
                sh.vw = lw;
                sh.styles = self.styles.clone();
            }
        }
        self.colour_svgs(&res);
        self.layout = Some(res);
        self.layout_w = lw;
        self.dirty = false;
        self.sync_frames(fonts);
        if let Some(f) = self.pending_fragment.take() {
            self.scroll_to_fragment(&f);
        }
    }

    pub fn scroll_to_fragment(&mut self, f: &str) {
        let Some(doc) = &self.doc else { return };
        let decoded = String::from_utf8_lossy(&net::percent_decode(f)).to_string();
        if let Some(node) = doc.find_id(&decoded) {
            if let Some(l) = &self.layout {
                // nearest box for node or its descendants
                let y = l.out.boxes.iter().find(|(_, n)| *n == node || doc.ancestors(*n).any(|a| a == node)).map(|(r, _)| r.y).or_else(|| {
                    l.out.items.iter().find_map(|it| if let Item::Text { node: tn, y, size, .. } = it { if *tn == node || doc.ancestors(*tn).any(|a| a == node) { Some(y - size) } else { None } } else { None })
                });
                if let Some(y) = y {
                    self.target_scroll = (y - 8.0).max(0.0);
                    self.scroll = self.target_scroll;
                }
            }
        }
    }

    pub fn content_height(&self) -> f32 {
        self.layout.as_ref().map(|l| l.height).unwrap_or(0.0) * self.zoom()
    }

    pub fn clamp_scroll(&mut self, view_h: f32) {
        let max = (self.content_height() - view_h).max(0.0);
        self.target_scroll = self.target_scroll.clamp(0.0, max);
        self.scroll = self.scroll.clamp(0.0, max.max(self.scroll.min(max)));
    }

    /// Returns true while animating.
    pub fn animate(&mut self) -> bool {
        let now = std::time::Instant::now();
        let dt = self.last_anim.map(|t| now.duration_since(t).as_secs_f32()).filter(|&e| e <= 0.12).unwrap_or(1.0 / 60.0);
        self.last_anim = Some(now);
        let d = self.target_scroll - self.scroll;
        if d.abs() < 0.5 {
            self.scroll = self.target_scroll;
            false
        } else {
            // 35% of the way per 60 Hz frame, whatever the real frame rate
            self.scroll += d * (1.0 - 0.65f32.powf(dt * 60.0));
            true
        }
    }

    pub fn bg(&self) -> Color {
        let c = self.layout.as_ref().map(|l| l.bg).unwrap_or(Color::WHITE);
        self.boost.color(c)
    }

    pub fn paint(&self, cv: &mut Canvas, view_h: f32, hover_link: Option<&str>) {
        let t0 = std::time::Instant::now();
        self.paint_inner(cv, view_h, hover_link);
        timing("paint", t0, self.layout.as_ref().map(|l| l.out.items.len()).unwrap_or(0));
    }

    fn paint_inner(&self, cv: &mut Canvas, view_h: f32, hover_link: Option<&str>) {
        let Some(l) = &self.layout else { return };
        let zoom = self.zoom();
        let base_scale = cv.scale;
        cv.scale = base_scale * zoom;
        let scroll = self.scroll / zoom;
        let vh = view_h / zoom;
        let base_dy = cv.dy;
        cv.dy = base_dy - scroll;
        let boost = self.boost.clone();
        let col = |c: Color| boost.color(c);
        let base_clip = cv.clip;
        let mut clips: Vec<Option<(f32, f32, f32, f32)>> = vec![];
        for it in &l.out.items {
            match it {
                Item::Clip { r } => {
                    clips.push(cv.clip);
                    // in page coordinates, like the items (the canvas offsets by dy)
                    let mut c = (r.x, r.y, r.w.max(0.0), r.h.max(0.0));
                    if let Some((px, py, pw, ph)) = cv.clip {
                        let x0 = c.0.max(px);
                        let y0 = c.1.max(py);
                        let x1 = (c.0 + c.2).min(px + pw);
                        let y1 = (c.1 + c.3).min(py + ph);
                        c = (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
                    }
                    cv.clip = Some(c);
                    continue;
                }
                Item::Unclip => {
                    cv.clip = clips.pop().unwrap_or(base_clip);
                    continue;
                }
                _ => {}
            }
            let (top, bot) = it.bounds();
            if bot < scroll - 50.0 || top > scroll + vh + 50.0 {
                continue;
            }
            if let Some((_, _, cw, ch)) = cv.clip {
                if cw <= 0.0 || ch <= 0.0 {
                    continue;
                }
            }
            match it {
                Item::Rect { r, color, radius } => cv.fill_rrect(r.x, r.y, r.w, r.h, *radius, col(*color)),
                Item::Border { r, w, c, radius } => {
                    if *radius > 0.0 && w.iter().all(|&x| x == w[0]) && c.iter().all(|&x| x == c[0]) {
                        cv.stroke_rrect(r.x, r.y, r.w, r.h, *radius, w[0], col(c[0]));
                    } else {
                        cv.fill_rect(r.x, r.y, r.w, w[0], col(c[0]));
                        cv.fill_rect(r.x + r.w - w[1], r.y, w[1], r.h, col(c[1]));
                        cv.fill_rect(r.x, r.y + r.h - w[2], r.w, w[2], col(c[2]));
                        cv.fill_rect(r.x, r.y, w[3], r.h, col(c[3]));
                    }
                }
                Item::Text { x, y, text, font, size, color, underline, strike, .. } => {
                    let c = col(*color);
                    let w = cv.text(*x, *y, text, *font, *size, c);
                    if *underline {
                        cv.fill_rect(*x, y + size * 0.12, w, (size / 14.0).max(1.0), c);
                    }
                    if *strike {
                        cv.fill_rect(*x, y - size * 0.3, w, (size / 14.0).max(1.0), c);
                    }
                }
                Item::Image { src, .. } if src.starts_with(crate::engine::layout::FRAME_SRC) => {
                    let n = src[crate::engine::layout::FRAME_SRC.len()..].parse::<NodeId>().ok();
                    if let Some(f) = self.frames.iter().find(|f| Some(f.node) == n) {
                        self.paint_frame(cv, f);
                    }
                }
                Item::Image { r, src, fit, .. } => {
                    if let Some(img) = self.images.get(src) {
                        let (nw, nh) = (img.width() as f32, img.height() as f32);
                        if *fit == 0 || nw <= 0.0 || nh <= 0.0 {
                            cv.image(img, r.x, r.y, r.w, r.h);
                        } else {
                            // contain / cover / none / scale-down: the image keeps its shape, centred
                            let (kc, kv) = ((r.w / nw).min(r.h / nh), (r.w / nw).max(r.h / nh));
                            let k = match fit { 1 => kc, 2 => kv, 3 => 1.0, _ => kc.min(1.0) };
                            let (iw, ih) = (nw * k, nh * k);
                            let (ix, iy) = (r.x + (r.w - iw) / 2.0, r.y + (r.h - ih) / 2.0);
                            if iw > r.w + 0.5 || ih > r.h + 0.5 {
                                let saved = cv.clip;
                                let mut c = (r.x, r.y, r.w, r.h);
                                if let Some((px, py, pw, ph)) = saved {
                                    let (x0, y0) = (c.0.max(px), c.1.max(py));
                                    c = (x0, y0, ((c.0 + c.2).min(px + pw) - x0).max(0.0), ((c.1 + c.3).min(py + ph) - y0).max(0.0));
                                }
                                cv.clip = Some(c);
                                cv.image(img, ix, iy, iw, ih);
                                cv.clip = saved;
                            } else {
                                cv.image(img, ix, iy, iw, ih);
                            }
                        }
                    } else {
                        cv.fill_rect(r.x, r.y, r.w, r.h, col(Color::rgba(0, 0, 0, 14)));
                    }
                }
                Item::BgImage { r, src, size, pos, repeat, radius, mask } => {
                    if let Some(img) = self.images.get(src) {
                        let (nw, nh) = (img.width() as f32, img.height() as f32);
                        let (iw, ih) = match *size {
                            BgSize::Cover => {
                                let k = (r.w / nw).max(r.h / nh);
                                (nw * k, nh * k)
                            }
                            BgSize::Contain => {
                                let k = (r.w / nw).min(r.h / nh);
                                (nw * k, nh * k)
                            }
                            BgSize::Auto => (nw, nh),
                            BgSize::Len(lw, lh) => match (lw, lh) {
                                (Len::Auto, Len::Auto) => (nw, nh),
                                (Len::Auto, h) => {
                                    let h = h.resolve(r.h);
                                    (nw * h / nh, h)
                                }
                                (w, Len::Auto) => {
                                    let w = w.resolve(r.w);
                                    (w, nh * w / nw)
                                }
                                (w, h) => (w.resolve(r.w), h.resolve(r.h)),
                            },
                        };
                        // a percentage lines up that point of the image with that point of the box
                        let at = |l: Len, room: f32| match l {
                            Len::Percent(p) => room * p / 100.0,
                            other => other.resolve(0.0),
                        };
                        let ix = r.x + at(pos.0, r.w - iw);
                        let iy = r.y + at(pos.1, r.h - ih);
                        match mask {
                            None => cv.image_fill(img, ix, iy, iw, ih, *repeat, r.x, r.y, r.w, r.h, *radius),
                            Some(c) => {
                                // paint the mask offscreen, then keep only its alpha, in the box's colour
                                let c = col(*c);
                                let sc = cv.scale;
                                if c.a > 0 && r.w * r.h * sc * sc < 4.0e6 {
                                    if let Some(mut off) = Pixmap::new((r.w * sc).ceil().max(1.0) as u32, (r.h * sc).ceil().max(1.0) as u32) {
                                        {
                                            let mut ocv = Canvas::new(&mut off, cv.fonts, sc);
                                            ocv.dx = -r.x;
                                            ocv.dy = -r.y;
                                            ocv.image_fill(img, ix, iy, iw, ih, *repeat, r.x, r.y, r.w, r.h, *radius);
                                        }
                                        for px in off.data_mut().chunks_exact_mut(4) {
                                            let a = px[3] as u32 * c.a as u32 / 255;
                                            px[0] = (c.r as u32 * a / 255) as u8;
                                            px[1] = (c.g as u32 * a / 255) as u8;
                                            px[2] = (c.b as u32 * a / 255) as u8;
                                            px[3] = a as u8;
                                        }
                                        cv.blit(&off, r.x, r.y, 1.0);
                                    }
                                }
                            }
                        }
                    }
                }
                Item::Bullet { cx, cy, r, color, kind } => match kind {
                    0 => cv.circle(*cx, *cy, *r, col(*color)),
                    1 => cv.stroke_circle(*cx, *cy, *r - 0.5, 1.0, col(*color)),
                    _ => cv.fill_rect(cx - r, cy - r, r * 2.0, r * 2.0, col(*color)),
                },
                Item::Check { r, checked, radio } => {
                    let rad = if *radio { r.w / 2.0 } else { 3.0 };
                    if *checked {
                        cv.fill_rrect(r.x, r.y, r.w, r.h, rad, Color::rgb(40, 110, 240));
                        if *radio {
                            cv.circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w * 0.2, Color::WHITE);
                        } else {
                            cv.polyline(&[(r.x + 3.0, r.y + 7.0), (r.x + 6.0, r.y + 10.0), (r.x + 11.0, r.y + 4.0)], 2.0, Color::WHITE);
                        }
                    } else {
                        cv.fill_rrect(r.x, r.y, r.w, r.h, rad, col(Color::WHITE));
                        cv.stroke_rrect(r.x, r.y, r.w, r.h, rad, 1.0, Color::rgb(140, 140, 150));
                    }
                }
                Item::Caret { x, y, h, .. } => cv.fill_rect(*x, *y, 1.5, *h, Color::rgb(30, 90, 250)),
                Item::Clip { .. } | Item::Unclip => {}
                Item::Shadow { r, radius, s } => {
                    cv.box_shadow(r.x, r.y, r.w, r.h, *radius, s.dx, s.dy, s.blur, s.spread, col(s.color));
                }
                Item::Gradient { r, radius, g, tile } => {
                    let t = tile.unwrap_or(*r);
                    let (x0, y0, x1, y1) = (t.x.max(r.x), t.y.max(r.y), (t.x + t.w).min(r.x + r.w), (t.y + t.h).min(r.y + r.h));
                    if x1 > x0 && y1 > y0 {
                        let rad = if tile.is_some() { 0.0 } else { *radius };
                        let (shape, len) = gradient_shape(g, t);
                        let stops = gradient_stops(g, len, &col);
                        cv.css_gradient(x0, y0, x1 - x0, y1 - y0, rad, shape, &stops, g.repeating);
                    }
                }
            }
        }
        cv.clip = base_clip;
        // find highlights
        for (i, r) in self.find.iter().enumerate() {
            let c = if i == self.find_idx { Color::rgba(255, 150, 0, 150) } else { Color::rgba(255, 230, 0, 120) };
            cv.fill_rrect(r.x - 1.0, r.y, r.w + 2.0, r.h, 2.0, c);
        }
        // hovered link underline hint
        if let Some(h) = hover_link {
            for (r, l) in &l.out.links {
                if &**l == h {
                    cv.fill_rect(r.x, r.y + r.h - 2.0, r.w, 1.0, Color::rgba(11, 87, 208, 120));
                }
            }
        }
        cv.dy = base_dy;
        cv.scale = base_scale;
    }

    /// Draws a frame's page into its box (r, in this page's coordinates).
    fn paint_frame(&self, cv: &mut Canvas, f: &Frame) {
        let saved = (cv.dx, cv.dy, cv.clip);
        let r = f.r;
        let col = self.boost.color(f.page.bg());
        cv.fill_rect(r.x, r.y, r.w, r.h, col);
        cv.dx = saved.0 + r.x;
        cv.dy = saved.1 + r.y;
        // the frame's own coordinates from here: its box, scrolled
        cv.clip = Some((0.0, f.page.scroll, r.w, r.h));
        f.page.paint_inner(cv, r.h, None);
        cv.dx = saved.0;
        cv.dy = saved.1;
        cv.clip = saved.2;
    }

    fn to_doc(&self, x: f32, y: f32) -> (f32, f32) {
        let z = self.zoom();
        (x / z, (y + self.scroll) / z)
    }

    pub fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let l = self.layout.as_ref()?;
        let (dx, dy) = self.to_doc(x, y);
        l.out.links.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|(_, h)| h.to_string())
    }

    pub fn input_at(&self, x: f32, y: f32) -> Option<(NodeId, InputKind)> {
        let l = self.layout.as_ref()?;
        let (dx, dy) = self.to_doc(x, y);
        l.out.inputs.iter().rev().find(|(r, _, _)| r.contains(dx, dy)).map(|(_, n, k)| (*n, *k))
    }

    pub fn box_at(&self, x: f32, y: f32) -> Option<(NodeId, R)> {
        let l = self.layout.as_ref()?;
        let (dx, dy) = self.to_doc(x, y);
        // smallest box containing point
        l.out.boxes.iter().filter(|(r, _)| r.contains(dx, dy) && r.w * r.h > 4.0).min_by(|a, b| (a.0.w * a.0.h).partial_cmp(&(b.0.w * b.0.h)).unwrap()).map(|(r, n)| {
            let z = self.zoom();
            (*n, R::new(r.x * z, r.y * z - self.scroll, r.w * z, r.h * z))
        })
    }

    pub fn resolve(&self, href: &str) -> Option<Url> {
        let mut base = self.url.clone();
        if let Some(doc) = &self.doc {
            if let Some(b) = doc.find_tag(0, "base") {
                if let Some(h) = doc.element(b).and_then(|e| e.attr("href")) {
                    if let Some(u) = self.url.resolve(h) {
                        base = u;
                    }
                }
            }
        }
        base.resolve(href)
    }

    pub fn update_find(&mut self, q: &str) {
        self.find.clear();
        self.find_idx = 0;
        let q = q.to_lowercase();
        if q.is_empty() {
            return;
        }
        let Some(l) = &self.layout else { return };
        let z = self.zoom();
        // Build a flat string of text items joined by spaces.
        let mut flat = String::new();
        let mut spans: Vec<(usize, usize, usize)> = vec![]; // (start byte, end byte, item idx)
        for (i, it) in l.out.items.iter().enumerate() {
            if let Item::Text { text, .. } = it {
                let s = flat.len();
                flat.push_str(&text.to_lowercase());
                spans.push((s, flat.len(), i));
                flat.push(' ');
            }
        }
        let mut start = 0;
        let fonts_hint = 0.55;
        while let Some(p) = flat[start..].find(&q) {
            let a = start + p;
            let b = a + q.len();
            for &(s, e, i) in &spans {
                if e <= a || s >= b {
                    continue;
                }
                if let Item::Text { x, y, text, size, .. } = &l.out.items[i] {
                    let n = text.chars().count().max(1) as f32;
                    let cw = text.len() as f32;
                    let _ = fonts_hint;
                    let approx_w = |bytes: usize| bytes as f32 / cw * n;
                    let from = a.saturating_sub(s).min(e - s);
                    let to = (b - s).min(e - s);
                    // estimate x by proportion of characters (refined on paint via measure)
                    let total_w = size * 0.55 * n;
                    let x0 = x + total_w * approx_w(from) / n;
                    let x1 = x + total_w * approx_w(to) / n;
                    self.find.push(R::new(x0 * z, (y - size) * z, (x1 - x0) * z, size * 1.3 * z));
                }
            }
            start = b;
        }
        let _ = z;
    }

    pub fn refine_find(&mut self, fonts: &Fonts, q: &str) {
        // precise x positions using real font metrics
        let Some(l) = &self.layout else { return };
        let ql = q.to_lowercase();
        let z = self.zoom();
        let mut out = vec![];
        let mut flat = String::new();
        let mut spans = vec![];
        for (i, it) in l.out.items.iter().enumerate() {
            if let Item::Text { text, .. } = it {
                let s = flat.len();
                flat.push_str(&text.to_lowercase());
                spans.push((s, flat.len(), i));
                flat.push(' ');
            }
        }
        let mut start = 0;
        while !ql.is_empty() {
            let Some(p) = flat[start..].find(&ql) else { break };
            let a = start + p;
            let b = a + ql.len();
            for &(s, e, i) in &spans {
                if e <= a || s >= b {
                    continue;
                }
                if let Item::Text { x, y, text, font, size, .. } = &l.out.items[i] {
                    let lower = text.to_lowercase();
                    let from = a.saturating_sub(s).min(lower.len());
                    let to = (b - s).min(lower.len());
                    let pre: String = lower.get(..from).map(|s| s.to_string()).unwrap_or_default();
                    let mid: String = lower.get(from..to).map(|s| s.to_string()).unwrap_or_default();
                    let x0 = x + fonts.measure(*font, *size, &pre);
                    let w = fonts.measure(*font, *size, &mid);
                    out.push(R::new(x0 * z, (y - size * 0.95) * z, w * z, size * 1.25 * z));
                }
            }
            start = b;
        }
        self.find = out;
        self.find_idx = 0;
    }

    pub fn scroll_to_find(&mut self, view_h: f32) {
        if let Some(r) = self.find.get(self.find_idx) {
            if r.y < self.target_scroll || r.y > self.target_scroll + view_h - 40.0 {
                self.target_scroll = (r.y - view_h / 3.0).max(0.0);
            }
        }
    }

    /// Build form submission: returns (url, method, body)
    pub fn submit_form(&self, from: NodeId) -> Option<(Url, String, Option<Vec<u8>>)> {
        let doc = self.doc.as_ref()?;
        let form = std::iter::once(from).chain(doc.ancestors(from)).find(|&n| doc.tag(n) == "form")?;
        let fe = doc.element(form)?;
        let action = fe.attr("action").unwrap_or("");
        let method = fe.attr("method").unwrap_or("get").to_ascii_uppercase();
        let mut pairs: Vec<(String, String)> = vec![];
        let mut stack = vec![form];
        while let Some(n) = stack.pop() {
            for &c in doc.nodes[n].children.iter().rev() {
                stack.push(c);
            }
            let Some(e) = doc.element(n) else { continue };
            let Some(name) = e.attr("name") else { continue };
            if name.is_empty() {
                continue;
            }
            match e.tag.as_str() {
                "input" => {
                    let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                    match ty.as_str() {
                        "checkbox" | "radio" => {
                            if self.form.checked.get(&n).copied().unwrap_or(e.attr("checked").is_some()) {
                                pairs.push((name.into(), e.attr("value").unwrap_or("on").into()));
                            }
                        }
                        "submit" | "button" | "image" | "reset" => {
                            if n == from {
                                pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                            }
                        }
                        _ => {
                            let v = self.form.values.get(&n).cloned().unwrap_or_else(|| e.attr("value").unwrap_or("").to_string());
                            pairs.push((name.into(), v));
                        }
                    }
                }
                "textarea" => {
                    let v = self.form.values.get(&n).cloned().unwrap_or_else(|| doc.text_content(n));
                    pairs.push((name.into(), v));
                }
                "select" => {
                    let opts: Vec<NodeId> = doc.find_all("option").into_iter().filter(|&o| doc.ancestors(o).any(|a| a == n)).collect();
                    let chosen = self.form.values.get(&n).cloned();
                    let pick = opts.iter().find(|&&o| chosen.as_deref().map(|c| doc.text_content(o).trim() == c).unwrap_or(doc.element(o).unwrap().attr("selected").is_some())).or(opts.first());
                    if let Some(&o) = pick {
                        let oe = doc.element(o).unwrap();
                        pairs.push((name.into(), oe.attr("value").map(|s| s.to_string()).unwrap_or_else(|| doc.text_content(o).trim().to_string())));
                    }
                }
                "button" => {
                    if n == from {
                        pairs.push((name.into(), e.attr("value").unwrap_or("").into()));
                    }
                }
                _ => {}
            }
        }
        let q = pairs.iter().map(|(k, v)| format!("{}={}", net::url_encode(k), net::url_encode(v))).collect::<Vec<_>>().join("&");
        let target = self.resolve(action)?;
        if method == "POST" {
            Some((target, "POST".into(), Some(q.into_bytes())))
        } else {
            let mut t = target;
            let base = t.path.split('?').next().unwrap_or("/").to_string();
            t.path = format!("{}?{}", base, q);
            t.fragment = None;
            Some((t, "GET".into(), None))
        }
    }

    pub fn select_options(&self, n: NodeId) -> Vec<String> {
        let Some(doc) = &self.doc else { return vec![] };
        doc.find_all("option").into_iter().filter(|&o| doc.ancestors(o).any(|a| a == n)).map(|o| doc.text_content(o).trim().to_string()).collect()
    }

    /// A CSS selector that identifies an element reasonably uniquely (for Zap).
    pub fn selector_for(&self, n: NodeId) -> String {
        let Some(doc) = &self.doc else { return String::new() };
        let mut parts = vec![];
        let mut cur = Some(n);
        let mut depth = 0;
        while let Some(c) = cur {
            let Some(e) = doc.element(c) else { break };
            if matches!(e.tag.as_str(), "html" | "body") {
                break;
            }
            if let Some(id) = &e.id {
                if id.chars().all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_') && !id.chars().next().unwrap_or('0').is_ascii_digit() {
                    parts.push(format!("#{}", id));
                    break;
                }
            }
            let mut s = e.tag.clone();
            for cl in e.classes.iter().take(3) {
                if cl.chars().all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_') {
                    s.push('.');
                    s.push_str(cl);
                }
            }
            if e.classes.is_empty() {
                let (idx, _) = doc.element_index(c);
                s.push_str(&format!(":nth-child({})", idx + 1));
            }
            parts.push(s);
            depth += 1;
            if depth >= 4 {
                break;
            }
            cur = doc.nodes[c].parent;
        }
        parts.reverse();
        let sel = parts.join(" > ");
        if parts.len() > 0 && !sel.starts_with('#') && depth >= 4 {
            sel
        } else {
            sel
        }
    }

    pub fn text_of(&self, n: NodeId) -> String {
        self.doc.as_ref().map(|d| d.text_content(n)).unwrap_or_default()
    }

    pub fn is_text_node(&self, n: NodeId) -> bool {
        self.doc.as_ref().map(|d| matches!(d.nodes[n].kind, NodeKind::Text(_))).unwrap_or(false)
    }
}

/// Night boost: invert lightness while roughly keeping hue.
pub fn night(c: Color) -> Color {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    let nl = 1.0 - l;
    let nl = 0.08 + nl * 0.84;
    let d = nl - l;
    let f = |v: f32| ((v + d).clamp(0.0, 1.0) * 255.0) as u8;
    Color { r: f(r), g: f(g), b: f(b), a: c.a }
}

/// Colour boost: move every colour onto the chosen hue while keeping its lightness, so
/// whites become a soft tint, darks a deep tone and accents shift to the new hue.
pub fn tint(c: Color, hue: f32, amt: f32) -> Color {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    let s = if d < 1e-5 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5) };
    let a = amt.clamp(0.0, 1.0);
    // neutrals pick up saturation, more so in the mid-tones than at pure white/black
    let edge = 1.0 - (2.0 * l - 1.0).abs().powf(2.2);
    let ns = (s.max(0.18 + 0.55 * a) * (0.35 + 0.65 * edge)).min(1.0);
    let nl = if l > 0.9 { l - 0.05 * a } else { l };
    let t = Color::from_hsl(hue, ns, nl);
    let m = 0.35 + 0.65 * a;
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * m).round().clamp(0.0, 255.0) as u8;
    Color { r: f(c.r, t.r), g: f(c.g, t.g), b: f(c.b, t.b), a: c.a }
}

/// With DRIFT_TIMING set, prints how long each engine stage took (for finding lag).
pub fn timing(stage: &str, t0: std::time::Instant, n: usize) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("DRIFT_TIMING").is_some()) {
        eprintln!("[timing] {stage:6} {:7.1} ms  ({n})", t0.elapsed().as_secs_f64() * 1000.0);
    }
}


/// The line a CSS gradient runs along in the box t, and that line's length.
fn gradient_shape(g: &crate::engine::style::Gradient, t: crate::engine::layout::R) -> (GradShape, f32) {
    if g.radial {
        let cx = t.x + g.center.0.resolve(t.w);
        let cy = t.y + g.center.1.resolve(t.h);
        // farthest-corner, the default size
        let dx = (cx - t.x).abs().max((t.x + t.w - cx).abs());
        let dy = (cy - t.y).abs().max((t.y + t.h - cy).abs());
        if g.circle {
            let rr = (dx * dx + dy * dy).sqrt();
            (GradShape::Radial((cx, cy), rr, rr), rr)
        } else {
            let k = std::f32::consts::SQRT_2;
            (GradShape::Radial((cx, cy), dx * k, dy * k), dx * k)
        }
    } else {
        let a = g.angle.to_radians();
        let (sx, sy) = (a.sin(), -a.cos());
        // the line is long enough that the corners get the end colours
        let len = (t.w * sx).abs() + (t.h * sy).abs();
        let (cx, cy) = (t.x + t.w / 2.0, t.y + t.h / 2.0);
        let (hx, hy) = (sx * len / 2.0, sy * len / 2.0);
        (GradShape::Linear((cx - hx, cy - hy), (cx + hx, cy + hy)), len)
    }
}

/// The stops of g as (fraction of the line, colour): missing positions spread
/// evenly between their neighbours, and none goes back before an earlier one.
fn gradient_stops(g: &crate::engine::style::Gradient, len: f32, col: &dyn Fn(Color) -> Color) -> Vec<(f32, Color)> {
    let n = g.stops.len();
    let mut pos: Vec<Option<f32>> = g.stops.iter().map(|(_, p)| p.map(|l| if len > 0.0 { l.resolve(len) / len } else { 0.0 })).collect();
    if pos[0].is_none() {
        pos[0] = Some(0.0);
    }
    if pos[n - 1].is_none() {
        pos[n - 1] = Some(if n == 1 { 0.0 } else { 1.0 });
    }
    let mut last = pos[0].unwrap();
    for p in pos.iter_mut() {
        if let Some(v) = p {
            if *v < last {
                *v = last;
            }
            last = *v;
        }
    }
    let mut i = 0;
    while i < n {
        if pos[i].is_none() {
            let a = i - 1;
            let mut b = i;
            while pos[b].is_none() {
                b += 1;
            }
            let (pa, pb) = (pos[a].unwrap(), pos[b].unwrap());
            for k in a + 1..b {
                pos[k] = Some(pa + (pb - pa) * (k - a) as f32 / (b - a) as f32);
            }
            i = b;
        }
        i += 1;
    }
    g.stops.iter().zip(pos).map(|((c, _), p)| (p.unwrap(), col(*c))).collect()
}

#[cfg(test)]
mod bench {
    use super::*;

    /// Times style and layout of a saved page: DRIFT_BENCH_HTML and DRIFT_BENCH_CSS
    /// name its HTML and its stylesheets. `cargo test --release bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn style_and_layout() {
        let (Ok(h), Ok(c)) = (std::env::var("DRIFT_BENCH_HTML"), std::env::var("DRIFT_BENCH_CSS")) else { return };
        let html = std::fs::read_to_string(h).unwrap();
        let css = std::fs::read_to_string(c).unwrap();
        let runs: usize = std::env::var("DRIFT_BENCH_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(5);
        let vw = 1150.0;
        let t = std::time::Instant::now();
        let doc = crate::engine::html::parse(&html);
        eprintln!("parse html  {:7.1} ms  ({} nodes)", t.elapsed().as_secs_f64() * 1e3, doc.nodes.len());
        let t = std::time::Instant::now();
        let fonts = Fonts::load();
        eprintln!("fonts       {:7.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let images = HashMap::new();
        let form = FormState { values: HashMap::new(), checked: HashMap::new(), focused: None };
        for _ in 0..runs {
            let t = std::time::Instant::now();
            let sheets = vec![(ua_sheet(), 0u8), (Arc::new(css::parse_stylesheet(&css, vw)), 1)];
            let t1 = t.elapsed();
            let (ldoc, styles) = style::compute_full(&doc, &sheets, vw);
            let t2 = t.elapsed();
            let d = ldoc.as_ref().unwrap_or(&doc);
            let res = Layout::new(d, &styles, &fonts, &images, &form).run(vw);
            let t3 = t.elapsed();
            eprintln!(
                "css {:6.1}  style {:6.1}  layout {:6.1} ms  ({} items)",
                t1.as_secs_f64() * 1e3,
                (t2 - t1).as_secs_f64() * 1e3,
                (t3 - t2).as_secs_f64() * 1e3,
                res.out.items.len()
            );
        }
    }
}
