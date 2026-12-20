//! Built-in drift:// pages, rendered by Drift's own engine.

use crate::browser::Browser;
use crate::net::Url;

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub const READER_CSS: &str = r#"
body { background: #fbf8f1 !important; color: #222 !important; font-family: serif !important; font-size: 19px !important; line-height: 1.65 !important; max-width: 700px !important; margin: 0 auto !important; padding: 40px 28px !important }
nav, header nav, aside, footer, form, button, input, select, iframe, .sidebar, .nav, .menu, .ad, .ads, [role=navigation], [role=banner], [role=complementary], [role=search] { display: none !important }
h1, h2, h3, h4 { font-family: sans-serif !important; line-height: 1.25 !important; color: #111 !important }
a { color: #8a3b12 !important }
img { max-width: 100% !important }
pre, code { font-size: 15px !important; background: #f0ebe0 !important }
table { font-size: 16px !important }
"#;

pub(crate) const BASE_CSS: &str = r#"
body { margin: 0; background: #f7f6f3; color: #24232b; font-family: Inter, sans-serif; line-height: 1.5 }
.wrap { max-width: 860px; margin: 0 auto; padding: 48px 32px 64px }
h1 { font-size: 34px; margin: 0 0 6px; letter-spacing: -0.5px }
h2 { font-size: 19px; margin: 36px 0 12px }
.lead { color: #6b6a75; font-size: 16px; margin: 0 0 24px }
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 14px }
.card { box-sizing: border-box; background: #ffffff; border: 1px solid #e8e6e0; border-radius: 14px; padding: 16px 18px }
.card h3 { margin: 0 0 6px; font-size: 15px }
.card p { margin: 0; color: #6b6a75; font-size: 13.5px }
kbd { background: #ffffff; border: 1px solid #d9d7d0; border-bottom-width: 2px; border-radius: 6px; padding: 1px 7px; font-family: monospace; font-size: 12px; color: #3a3945 }
.pill { display: inline-block; background: #ece9ff; color: #5b3fd6; border-radius: 999px; padding: 3px 11px; font-size: 12px; font-weight: 600 }
table { border-collapse: collapse; width: 100% }
td { padding: 9px 10px; border-bottom: 1px solid #ebe9e3; font-size: 14px; vertical-align: top }
td.k { width: 230px; color: #55545f }
a { color: #5b3fd6; text-decoration: none }
.muted { color: #8b8a95; font-size: 13px }
.list { background: #fff; border: 1px solid #e8e6e0; border-radius: 14px; padding: 6px 0 }
.item { padding: 9px 18px; border-bottom: 1px solid #f0eee9 }
.item .t { font-weight: 500 }
.item .u { color: #8b8a95; font-size: 12.5px }
.empty { color: #9a99a3; padding: 14px 18px; font-style: italic }
"#;

fn shell(title: &str, body: &str) -> String {
    format!("<!doctype html><html><head><title>{}</title><style>{}</style></head><body><div class=\"wrap\">{}</div></body></html>", esc(title), BASE_CSS, body)
}

/// The page name of a drift:// URL: `drift://settings/tabs` gives "settings".
pub(crate) fn name(url: &Url) -> String {
    let raw = url.raw.clone().unwrap_or_default();
    raw.trim_start_matches("drift://").split(['/', '?', '#']).next().unwrap_or("").to_string()
}

pub fn page(b: &Browser, url: &Url) -> String {
    let raw = url.raw.clone().unwrap_or_default();
    let name = name(url);
    match name.as_str() {
        "welcome" | "" | "newtab" => crate::platform::keys(&welcome()),
        "library" | "history" | "archive" | "downloads" => library(b),
        "shortcuts" => crate::platform::keys(&shortcuts()),
        "about" => about(),
        "little" => crate::platform::keys(&little()),
        "permissions" | "settings" => crate::settings::page(b, url),
        "status" => {
            // drift://status/404 previews a status page
            let code = raw.rsplit('/').next().and_then(|c| c.parse().ok()).unwrap_or(404);
            crate::errpages::page(crate::errpages::Problem::Status(code), &raw)
        }
        "cert" => crate::errpages::cert_details(&q_param(url, "u").unwrap_or_default(), &q_param(url, "e").unwrap_or_else(|| "ERR_CERT_INVALID".into())),
        "offline" => {
            // drift://offline?u=URL&e=ERROR shows the no-connection page for URL
            let e = q_param(url, "e").unwrap_or_default();
            crate::errpages::page(crate::errpages::Problem::NoConnection(&e), &q_param(url, "u").unwrap_or(raw))
        }
        // drawn natively by the browser (see ui.rs); this is the page underneath
        "fishing" => "<!doctype html><html><head><title>Drift Fishing</title></head><body style=\"margin:0;background:#0c1228\"></body></html>".into(),
        _ => crate::errpages::page(crate::errpages::Problem::Status(404), &raw),
    }
}

fn welcome() -> String {
    let cards = [
        ("Sidebar & Spaces", "Tabs live in a vertical sidebar. Spaces split work from play — each with its own color, tabs and profile (cookies). Switch with <kbd>Ctrl</kbd>+<kbd>1</kbd>…<kbd>9</kbd>."),
        ("Command Bar", "<kbd>Ctrl</kbd>+<kbd>T</kbd> opens one bar for everything: URLs, search, open tabs, history and every command."),
        ("Favorites & Pinned", "Drag tabs into the top grid to favorite them in every Space, or above the divider to pin. Pinned tabs never get archived."),
        ("Auto-Archive", "Today's tabs quietly archive after 12 hours of inactivity. Nothing is lost — it's all in the Library."),
        ("Split View", "<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>=</kbd> puts two tabs side by side. Drag the divider to resize."),
        ("Peek", "Shift-click a link, or click an outside link from a pinned tab, to preview it in a floating card."),
        ("Little Drift", "<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd> opens a tiny window for a quick lookup, then promote it into your sidebar."),
        ("Boosts", "Restyle any site: Night palette, Reader, fonts, zoom — or Zap away annoying elements by clicking them."),
        ("Folders", "Group pinned tabs into folders. Right-click the Space name to make one, then drag tabs in."),
        ("Capture", "<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>2</kbd> saves a crisp screenshot of the page to Pictures."),
        ("Library", "Archived tabs, history, downloads and captures in one place. <kbd>Ctrl</kbd>+<kbd>Y</kbd>."),
        ("Air Traffic Control", "Tell a site to always open in a specific Space from the Command Bar."),
    ];
    let mut html = String::from("<span class=\"pill\">Drift 0.1 · own engine</span><h1 style=\"margin-top:14px\">Welcome to Drift</h1><p class=\"lead\">A calmer browser, inspired by Arc — built on its own from-scratch HTML/CSS engine and network stack. No Chromium, no Gecko, no WebKit.</p><div class=\"grid\">");
    for (t, d) in cards {
        html.push_str(&format!("<div class=\"card\"><h3>{t}</h3><p>{d}</p></div>"));
    }
    html.push_str("</div><h2>Try it</h2><p>Press <kbd>Ctrl</kbd>+<kbd>T</kbd> and type a search, or open <a href=\"drift://shortcuts\">all keyboard shortcuts</a> · <a href=\"drift://about\">about the engine</a> · <a href=\"drift://library\">your Library</a>.</p>");
    shell("Welcome to Drift", &html)
}

fn ago(t: u64) -> String {
    let d = crate::state::now().saturating_sub(t);
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86400 {
        format!("{} h ago", d / 3600)
    } else {
        format!("{} days ago", d / 86400)
    }
}

fn library(b: &Browser) -> String {
    let mut h = String::from("<h1>Library</h1><p class=\"lead\">Everything Drift tidied away for you.</p>");
    h.push_str(&format!("<h2>Archived tabs <span class=\"muted\">· auto-archive after {}</span></h2><div class=\"list\">", match b.archive_hours { 12 => "12 hours".to_string(), 24 => "24 hours".into(), 168 => "7 days".into(), x => format!("{} days", x / 24) }));
    if b.archive.is_empty() {
        h.push_str("<div class=\"empty\">Nothing archived yet.</div>");
    }
    for a in b.archive.iter().take(60) {
        h.push_str(&format!("<div class=\"item\"><div class=\"t\"><a href=\"{}\">{}</a></div><div class=\"u\">{} · {} · {}</div></div>", esc(&a.url), esc(if a.title.is_empty() { &a.url } else { &a.title }), esc(&a.space), ago(a.time), esc(&a.url)));
    }
    h.push_str("</div><h2>History</h2><div class=\"list\">");
    if b.history.is_empty() {
        h.push_str("<div class=\"empty\">No history yet.</div>");
    }
    for e in b.history.iter().take(80) {
        h.push_str(&format!("<div class=\"item\"><div class=\"t\"><a href=\"{}\">{}</a></div><div class=\"u\">{} · visited {}×</div></div>", esc(&e.url), esc(if e.title.is_empty() { &e.url } else { &e.title }), ago(e.time), e.visits.max(1)));
    }
    h.push_str("</div><h2>Downloads &amp; Captures</h2><div class=\"list\">");
    if b.downloads.is_empty() {
        h.push_str("<div class=\"empty\">No downloads or captures yet.</div>");
    }
    for d in b.downloads.iter().take(40) {
        let name = std::path::Path::new(&d.path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        h.push_str(&format!("<div class=\"item\"><div class=\"t\"><a href=\"file://{}\">{}</a></div><div class=\"u\">{} · {}</div></div>", esc(&d.path), esc(&name), ago(d.time), esc(&d.path)));
    }
    h.push_str("</div><h2>Boosts</h2><div class=\"list\">");
    let boosted: Vec<_> = b.boosts.iter().filter(|(_, v)| v.night || v.reader || v.font != 0 || !v.zaps.is_empty() || (v.zoom > 0.0 && v.zoom != 1.0)).collect();
    if boosted.is_empty() {
        h.push_str("<div class=\"empty\">No Boosts yet — open the Boost panel from the URL bar.</div>");
    }
    for (host, v) in boosted {
        let mut parts = vec![];
        if v.night { parts.push("Night".to_string()) }
        if v.reader { parts.push("Reader".to_string()) }
        if v.font != 0 { parts.push(["", "Sans", "Serif", "Mono"][v.font as usize % 4].to_string()) }
        if !v.zaps.is_empty() { parts.push(format!("{} zapped", v.zaps.len())) }
        if v.zoom > 0.0 && v.zoom != 1.0 { parts.push(format!("{:.0}% zoom", v.zoom * 100.0)) }
        h.push_str(&format!("<div class=\"item\"><div class=\"t\">{}</div><div class=\"u\">{}</div></div>", esc(host), parts.join(" · ")));
    }
    h.push_str("</div><h2>Air Traffic Control</h2><div class=\"list\">");
    if b.routes.is_empty() {
        h.push_str("<div class=\"empty\">No routes. Use “Always Open This Site in This Space” in the Command Bar.</div>");
    }
    for (d, sid) in &b.routes {
        let sname = b.spaces.iter().find(|s| s.id == *sid).map(|s| s.name.clone()).unwrap_or("(deleted Space)".into());
        h.push_str(&format!("<div class=\"item\"><div class=\"t\">{}</div><div class=\"u\">→ {}</div></div>", esc(d), esc(&sname)));
    }
    h.push_str("</div>");
    shell("Library", &h)
}

fn shortcuts() -> String {
    let rows = [
        ("Command Bar / New Tab", "Ctrl T"),
        ("Edit current URL", "Ctrl L"),
        ("Close tab (or Peek)", "Ctrl W"),
        ("Reopen last archived tab", "Ctrl Shift T"),
        ("Next / previous tab", "Ctrl Tab · Ctrl Shift Tab"),
        ("Switch Space", "Ctrl 1…9 · Ctrl Alt ← →"),
        ("Toggle sidebar", "Ctrl S"),
        ("Pin / unpin tab", "Ctrl D"),
        ("Clear Today's tabs", "Ctrl Shift K"),
        ("Split View", "Ctrl Shift ="),
        ("Close Split View", "Ctrl Shift -"),
        ("Little Drift window", "Ctrl Alt N"),
        ("Peek a link", "Shift Click"),
        ("Open link in background", "Ctrl Click · Middle Click"),
        ("Boost panel", "Ctrl Shift B"),
        ("Reader mode", "Ctrl Shift R"),
        ("Find in page", "Ctrl F · Enter / Shift Enter"),
        ("Zoom in / out / reset", "Ctrl = · Ctrl - · Ctrl 0"),
        ("Capture page", "Ctrl Shift 2"),
        ("Copy URL", "Ctrl Shift C"),
        ("Back / Forward", "Alt ← → · Ctrl [ ]"),
        ("Reload", "Ctrl R · F5"),
        ("Library", "Ctrl Y"),
        ("Rename a tab", "Double-click it"),
    ];
    let mut h = String::from("<h1>Keyboard Shortcuts</h1><p class=\"lead\">Everything you can do from the keyboard.</p><table>");
    for (a, k) in rows {
        let keys: Vec<String> = k.split(" · ").map(|grp| grp.split(' ').map(|x| format!("<kbd>{}</kbd>", esc(x))).collect::<Vec<_>>().join(" ")).collect();
        h.push_str(&format!("<tr><td class=\"k\">{}</td><td>{}</td></tr>", a, keys.join(" &nbsp;or&nbsp; ")));
    }
    h.push_str("</table>");
    shell("Shortcuts", &h)
}

fn about() -> String {
    let h = r#"<span class="pill">Engine: Current</span><h1 style="margin-top:14px">About Drift</h1>
<p class="lead">Drift is an Arc-inspired browser whose engine was written from scratch in Rust.</p>
<div class="grid">
<div class="card"><h3>HTML</h3><p>Tokenizer with entity decoding and a forgiving tree builder (implied tags, auto-closing, tables).</p></div>
<div class="card"><h3>CSS</h3><p>Selectors (combinators, attributes, :not/:is/:nth-child), specificity, @media, @import, custom properties with var(), calc().</p></div>
<div class="card"><h3>Layout</h3><p>Block &amp; inline formatting, margin collapsing, floats, flexbox (row, wrap, grow, justify, align), tables, lists, inline-block.</p></div>
<div class="card"><h3>Paint</h3><p>Anti-aliased software rasterizer with its own glyph cache. Rounded corners, borders and images (PNG, JPEG, GIF, WebP).</p></div>
<div class="card"><h3>Network</h3><p>Its own HTTP/1.1 client: TLS, chunked transfer, gzip, redirects, cookies per Space, proxies, file: and data: URLs.</p></div>
<div class="card"><h3>Forms</h3><p>Text fields, checkboxes, radios, selects and buttons, submitted as GET or POST.</p></div>
</div>
<h2>Honest limitations</h2>
<p>JavaScript runs on Boa, so many scripts work, but large web apps that lean on modern browser APIs may not. No video or audio, no SVG yet, no CSS grid placement or positioned layering. Documents, blogs, wikis, forums, docs and search results work well.</p>"#;
    shell("About Drift", h)
}

pub fn error_page(url: &str, msg: &str) -> String {
    format!(r#"<html><head><title>Can't open this page</title><style>
body {{ margin: 0; background: #f6f5f2; font-family: sans-serif; color: #2a2a2e }}
.wrap {{ max-width: 560px; margin: 0 auto; padding: 96px 24px }}
.badge {{ display: inline-block; background: #ffe1dc; color: #b3261e; border-radius: 999px; padding: 4px 12px; font-size: 13px; font-weight: 600 }}
h1 {{ font-size: 30px; margin: 18px 0 10px }}
p {{ color: #5b5b66; line-height: 1.6 }}
code {{ background: #ecebe7; padding: 2px 6px; border-radius: 6px; font-size: 13px }}
</style></head><body><div class="wrap"><span class="badge">Connection problem</span>
<h1>Drift couldn't reach this page</h1><p><code>{}</code></p><p>{}</p>
<p>Check the address, your network, or try again with <b>Ctrl+R</b>.</p></div></body></html>"#, esc(url), esc(msg))
}

fn little() -> String {
    format!(
        "<!doctype html><html><head><title>Little Drift</title><style>{BASE_CSS}
        body {{ background: #fbfbfd; }}
        .wrap {{ padding: 64px 36px; text-align: center; }}
        h1 {{ font-size: 22px; margin: 0 0 8px; color: #1c1a28; }}
        p {{ color: #77778a; margin: 4px 0; }}
        .keys {{ margin-top: 28px; color: #77778a; font-size: 13px; line-height: 2; }}
        </style></head><body><div class=wrap>
        <h1>Little Drift</h1>
        <p>A tiny window for a quick lookup.</p>
        <p>Type a URL or search above, then press <kbd>Enter</kbd>.</p>
        <div class=keys>
        <kbd>Ctrl</kbd>+<kbd>O</kbd> move to your main window &nbsp;·&nbsp;
        <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> copy link<br>
        <kbd>Ctrl</kbd>+<kbd>L</kbd> edit address &nbsp;·&nbsp; <kbd>Esc</kbd> close
        </div></div></body></html>"
    )
}

// ---------------- drift://permissions ----------------

pub(crate) fn q_param(url: &Url, k: &str) -> Option<String> {
    let raw = url.raw.clone().unwrap_or_else(|| url.path.clone());
    let q = raw.split_once('?').map(|x| x.1.split('#').next().unwrap_or("").to_string())?;
    q.split('&').find_map(|kv| {
        let (a, b) = kv.split_once('=')?;
        (a == k).then(|| String::from_utf8_lossy(&crate::net::percent_decode(b)).to_string())
    })
}

pub(crate) fn enc(s: &str) -> String {
    crate::net::url_encode(s)
}

/// The permission manager. Its links carry the change in the query string; the change
/// is applied to the permission store before the page is drawn.
pub(crate) fn permissions_body(url: &Url) -> String {
    use crate::perms::{self, Kind, Setting};
    let mut note = String::new();
    // ---- actions ----
    if let (Some(k), Some(v)) = (q_param(url, "default"), q_param(url, "v").and_then(|v| Setting::parse(&v))) {
        if perms::cap(&k).map(|c| c.choices.contains(&v)).unwrap_or(false) {
            perms::set_default(&k, v);
            note = format!("Default for {} is now {}.", perms::cap(&k).unwrap().label, v.label());
        }
    }
    if let (Some(o), Some(k)) = (q_param(url, "site"), q_param(url, "key")) {
        match q_param(url, "v").and_then(|v| Setting::parse(&v)) {
            Some(v) => perms::set_site(&o, &k, Some(v)),
            None => perms::set_site(&o, &k, None),
        }
        note = format!("Updated {} for {}.", perms::cap(&k).map(|c| c.label).unwrap_or(&k), o);
    } else if let Some(o) = q_param(url, "clear") {
        perms::clear_site(&o);
        note = format!("Cleared every permission for {o}.");
    }
    let reset = q_param(url, "reset");
    if reset.as_deref() == Some("confirm") {
        perms::reset_all();
        note = "All permission preferences are back to Drift's defaults.".into();
    }
    // ---- page ----
    let mut h = String::from(r#"<style>
.seg a { display:inline-block; padding:3px 11px; border-radius:7px; font-size:12.5px; color:#6b6a75; margin-left:2px }
.seg a.on { background:#24232b; color:#fff }
.seg a.block.on { background:#c8322a }
.row { display:flex; align-items:center; padding:11px 18px; border-bottom:1px solid #f0eee9 }
.row .l { flex:1 }
.row .t { font-weight:600; font-size:14px }
.row .d { color:#8b8a95; font-size:12.5px }
.note { background:#ece9ff; color:#3d2a9e; border-radius:10px; padding:9px 14px; margin:0 0 18px; font-size:13.5px }
.tag { display:inline-block; font-size:11px; border-radius:5px; padding:1px 7px; background:#f0eee9; color:#55545f; margin-left:6px }
.danger { color:#c8322a }
</style><h1>Site permissions</h1>
<p class="lead">What websites may do in Drift. Sites ask before using anything set to Ask; nothing sensitive is ever granted silently. Permissions that only work on secure (https) pages are refused elsewhere.</p>"#);
    if !note.is_empty() {
        h.push_str(&format!("<div class=\"note\">{}</div>", esc(&note)));
    }
    h.push_str("<h2>Defaults</h2><div class=\"list\">");
    for c in perms::controllable() {
        let cur = perms::default_setting(c.key);
        let mut seg = String::new();
        for ch in c.choices {
            seg.push_str(&format!("<a class=\"{}{}\" href=\"drift://settings/permissions?default={}&v={}\">{}</a>", if *ch == cur { "on" } else { "" }, if *ch == Setting::Block { " block" } else { "" }, c.key, ch.label().to_ascii_lowercase(), ch.label()));
        }
        let tags = format!("{}{}", if c.kind == Kind::SiteSetting { "<span class=\"tag\">site setting</span>" } else { "<span class=\"tag\">permission</span>" }, if c.secure { "<span class=\"tag\">https only</span>" } else { "" });
        h.push_str(&format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}{}</div><div class=\"d\">{}</div></div><div class=\"seg\">{}</div></div>", esc(c.label), tags, esc(c.about), seg));
    }
    h.push_str("</div><h2>Websites</h2>");
    let sites = perms::sites();
    if sites.is_empty() {
        h.push_str("<div class=\"list\"><div class=\"empty\">No website has its own permissions yet. Choices you make in a prompt or in Site Settings appear here.</div></div>");
    }
    for (o, list) in &sites {
        let shown = if o == "file:" { "Files on this computer".to_string() } else { o.clone() };
        h.push_str(&format!("<h3 style=\"margin:20px 0 8px;font-size:15px\">{} <a class=\"danger\" style=\"font-size:12.5px;font-weight:400;margin-left:8px\" href=\"drift://settings/permissions?clear={}\">Clear all for this site</a></h3><div class=\"list\">", esc(&shown), enc(o)));
        for (k, v, once) in list {
            let label = perms::cap(k).map(|c| c.label).unwrap_or(k);
            if *once {
                h.push_str(&format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}</div><div class=\"d\">Allowed this time — forgotten when Drift quits</div></div><div class=\"seg\"><a href=\"drift://settings/permissions?clear={}\">Revoke</a></div></div>", esc(label), enc(o)));
                continue;
            }
            let mut seg = String::new();
            for ch in perms::cap(k).map(|c| c.choices).unwrap_or(&[]) {
                seg.push_str(&format!("<a class=\"{}{}\" href=\"drift://settings/permissions?site={}&key={}&v={}\">{}</a>", if ch == v { "on" } else { "" }, if *ch == Setting::Block { " block" } else { "" }, enc(o), k, ch.label().to_ascii_lowercase(), ch.label()));
            }
            seg.push_str(&format!("<a href=\"drift://settings/permissions?site={}&key={}\">Use default</a>", enc(o), k));
            h.push_str(&format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}</div></div><div class=\"seg\">{}</div></div>", esc(label), seg));
        }
        h.push_str("</div>");
    }
    h.push_str("<h2>Controlled by each site</h2><p class=\"muted\">Permissions Policy features. A site turns these off for itself with the <code>Permissions-Policy</code> header; they aren't yours to grant.</p><div class=\"list\">");
    for c in perms::CAPS.iter().filter(|c| c.kind == Kind::Policy) {
        h.push_str(&format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}</div><div class=\"d\">{}</div></div></div>", esc(c.label), esc(c.about)));
    }
    h.push_str("</div><h2>Not available in Drift</h2><p class=\"muted\">These APIs don't exist in Drift, so there's nothing to allow: sites see them as unsupported, and <code>navigator.permissions.query()</code> rejects them.</p><div class=\"list\">");
    for c in perms::CAPS.iter().filter(|c| c.kind == Kind::Unsupported) {
        h.push_str(&format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}</div><div class=\"d\">{}</div></div></div>", esc(c.label), esc(c.about)));
    }
    h.push_str("</div><h2>Reset</h2>");
    if reset.as_deref() == Some("ask") {
        h.push_str("<p>Forget every website's permissions and restore all defaults? <a class=\"danger\" href=\"drift://settings/permissions?reset=confirm\"><b>Reset everything</b></a> · <a href=\"drift://settings/permissions\">Cancel</a></p>");
    } else {
        h.push_str("<p><a class=\"danger\" href=\"drift://settings/permissions?reset=ask\">Reset all permission preferences…</a></p>");
    }
    h
}
