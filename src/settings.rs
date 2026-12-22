//! drift://settings: every Drift setting in one place.
//!
//! Internal pages don't run scripts, so each control is a link whose query string names
//! the change (`drift://settings/<section>?do=...`). `Browser::settings_action` applies
//! it before the page is drawn; the page then shows the new state.

use crate::browser::{Browser, SEARCH_ENGINES};
use crate::internal::{enc, esc, q_param, BASE_CSS};
use crate::net::Url;
use crate::state::data_dir;

const SECTIONS: &[(&str, &str)] = &[
    ("general", "General"),
    ("appearance", "Appearance"),
    ("tabs", "Tabs & Archive"),
    ("spaces", "Spaces"),
    ("boosts", "Boosts"),
    ("permissions", "Site permissions"),
    ("privacy", "Privacy & data"),
    ("about", "About Drift"),
];

const CSS: &str = r#"
.wrap { max-width: 1040px }
.cols { display: flex; gap: 34px; align-items: flex-start }
.nav { width: 200px; flex-shrink: 0 }
.nav a { display: block; padding: 8px 12px; border-radius: 9px; color: #3a3945; font-size: 14px; margin-bottom: 2px }
.nav a.on { background: #24232b; color: #fff; font-weight: 600 }
.main { flex: 1; min-width: 0 }
.main h1 { font-size: 28px; margin: 0 0 6px }
.row { display: flex; align-items: center; padding: 12px 18px; border-bottom: 1px solid #f0eee9 }
.row .l { flex: 1 }
.row .t { font-weight: 600; font-size: 14px }
.row .d { color: #8b8a95; font-size: 12.5px }
.seg a { display: inline-block; padding: 4px 11px; border-radius: 7px; font-size: 12.5px; color: #6b6a75; margin-left: 2px }
.seg a.on { background: #24232b; color: #fff }
.seg a.block.on { background: #c8322a }
.btn { display: inline-block; padding: 5px 12px; border-radius: 8px; background: #efede8; color: #24232b; font-size: 12.5px; font-weight: 600; margin-left: 6px }
.danger { color: #c8322a }
.btn.danger { background: #fbe9e7 }
.note { background: #ece9ff; color: #3d2a9e; border-radius: 10px; padding: 9px 14px; margin: 0 0 18px; font-size: 13.5px }
.tag { display: inline-block; font-size: 11px; border-radius: 5px; padding: 1px 7px; background: #f0eee9; color: #55545f; margin-left: 6px }
.sw { display: inline-block; width: 46px; height: 28px; border-radius: 8px; margin-right: 14px; vertical-align: middle }
code { background: #efede8; border-radius: 5px; padding: 1px 6px; font-size: 12.5px }
"#;

fn section_of(url: &Url) -> String {
    let raw = url.raw.clone().unwrap_or_default();
    let rest = raw.trim_start_matches("drift://");
    let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let tail = tail.split(['?', '#']).next().unwrap_or("");
    if name.starts_with("permissions") {
        return "permissions".into();
    }
    if SECTIONS.iter().any(|s| s.0 == tail) {
        tail.to_string()
    } else {
        "general".into()
    }
}

fn seg(items: &[(String, String, bool)]) -> String {
    let mut s = String::from("<div class=\"seg\">");
    for (href, label, on) in items {
        s.push_str(&format!("<a class=\"{}\" href=\"{}\">{}</a>", if *on { "on" } else { "" }, esc(href), esc(label)));
    }
    s.push_str("</div>");
    s
}

fn row(title: &str, desc: &str, control: &str) -> String {
    format!("<div class=\"row\"><div class=\"l\"><div class=\"t\">{}</div><div class=\"d\">{}</div></div>{}</div>", title, desc, control)
}

fn hsl_hex(h: f32, s: f32, l: f32) -> String {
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
    format!("#{:02x}{:02x}{:02x}", ((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

pub fn page(b: &Browser, url: &Url) -> String {
    let sec = section_of(url);
    let note = b.settings_note.clone();
    let mut nav = String::new();
    for (k, label) in SECTIONS {
        nav.push_str(&format!("<a class=\"{}\" href=\"drift://settings/{}\">{}</a>", if *k == sec { "on" } else { "" }, k, label));
    }
    let mut h = String::new();
    if !note.is_empty() {
        h.push_str(&format!("<div class=\"note\">{}</div>", esc(&note)));
    }
    let base = format!("drift://settings/{sec}");
    match sec.as_str() {
        "general" => {
            h.push_str("<h1>General</h1><p class=\"lead\">How Drift searches, draws web pages and starts up.</p><h2>Search engine</h2><div class=\"list\">");
            for (i, (k, name, prefix)) in SEARCH_ENGINES.iter().enumerate() {
                let on = b.search == *k;
                let logo = format!("<img src=\"data:image/png;base64,{}\" style=\"width:16px;height:16px;margin-right:8px;vertical-align:middle\" alt=\"\">", crate::errpages::b64(crate::browser::ENGINE_ICONS[i]));
                let ctl = if on { "<span class=\"btn\">Default</span>".to_string() } else { format!("<a class=\"btn\" href=\"{base}?do=search&v={k}\">Use</a>") };
                h.push_str(&row(&format!("{logo}{}{}", esc(name), if on { " <span class=\"tag\">in use</span>" } else { "" }), &esc(prefix.split('?').next().unwrap_or("")), &ctl));
            }
            h.push_str("</div><p class=\"muted\">Typing anything that isn't an address in the Command Bar searches with this engine.</p>");
            h.push_str("<h2>Links from other apps</h2><div class=\"list\">");
            h.push_str(&row(
                "Open links from other apps in",
                "Sign-in pages, \u{201c}open in browser\u{201d} links and anything else another app hands to Drift. Little Drift is a small window that closes when you're done; promote it to a tab if you want to keep it.",
                &seg(&[(format!("{base}?do=external&v=little"), "Little Drift".into(), b.external_little), (format!("{base}?do=external&v=tab"), "A new tab".into(), !b.external_little)]),
            ));
            h.push_str("</div>");
            h.push_str("<h2>Web pages</h2><div class=\"list\">");
            let want_drift = b.engine_pref == "drift";
            let running = if b.web_engine { "Servo" } else { "Drift" };
            let pending = want_drift == b.web_engine;
            h.push_str(&row(
                &format!("Rendering engine <span class=\"tag\">{running} running</span>"),
                &format!(
                    "Servo draws websites today. Drift's own engine is lighter and still growing: GitHub, Wikipedia and most simple sites work; video sites like YouTube don't yet.{}",
                    if pending { " <b>Restart Drift to switch.</b>" } else { "" }
                ),
                &seg(&[(format!("{base}?do=engine&v=servo"), "Servo".into(), !want_drift), (format!("{base}?do=engine&v=drift"), "Drift".into(), want_drift)]),
            ));
            if std::env::var_os("DRIFT_ENGINE").is_some() {
                h.push_str("<p class=\"muted\">The DRIFT_ENGINE environment variable is set, so it decides the engine and overrides this setting.</p>");
            }
            h.push_str("</div>");
            h.push_str("<h2>Startup</h2><div class=\"list\">");
            h.push_str(&row("Restore your Spaces and tabs", "Drift always reopens where you left off; tabs load when you open them.", "<span class=\"tag\">always on</span>"));
            h.push_str(&row("Setup walkthrough", "Default browser, bookmarks, search engine, favourites and colours, one step at a time.", &format!("<a class=\"btn\" href=\"{base}?do=setup\">Run again</a>")));
            h.push_str(&row("Welcome page", "Drift's feature tour.", "<a class=\"btn\" href=\"drift://welcome\">Open</a>"));
            h.push_str(&row("Keyboard shortcuts", "Every shortcut Drift knows.", "<a class=\"btn\" href=\"drift://shortcuts\">Open</a>"));
            h.push_str("</div>");
        }
        "appearance" => {
            h.push_str("<h1>Appearance</h1><p class=\"lead\">Each Space has its own colours. The sidebar is shared.</p><h2>Sidebar</h2><div class=\"list\">");
            h.push_str(&row(
                "Show sidebar",
                "When hidden, it slides in when you move the pointer to the left edge. <kbd>Ctrl</kbd>+<kbd>S</kbd> toggles it.",
                &seg(&[(format!("{base}?do=sidebar&v=show"), "Show".into(), b.sidebar_visible), (format!("{base}?do=sidebar&v=hide"), "Hide".into(), !b.sidebar_visible)]),
            ));
            let w = b.sidebar_w;
            h.push_str(&row(
                "Sidebar width",
                &format!("Currently {w:.0} px. You can also drag its edge."),
                &seg(&[
                    (format!("{base}?do=sidebarw&v=210"), "Narrow".into(), (w - 210.0).abs() < 1.0),
                    (format!("{base}?do=sidebarw&v=248"), "Default".into(), (w - 248.0).abs() < 1.0),
                    (format!("{base}?do=sidebarw&v=300"), "Wide".into(), (w - 300.0).abs() < 1.0),
                ]),
            ));
            h.push_str("</div><h2>Space themes</h2><div class=\"list\">");
            for sp in &b.spaces {
                let (h0, s0) = sp.colors.first().copied().unwrap_or((sp.hue, 0.6));
                let (h1, s1) = sp.colors.get(1).copied().unwrap_or((h0 + 28.0, s0));
                let sw = format!("<span class=\"sw\" style=\"background:{};background:linear-gradient(135deg,{},{})\"></span>", hsl_hex(h0, s0, if sp.dark { 0.3 } else { 0.72 }), hsl_hex(h0, s0, if sp.dark { 0.3 } else { 0.72 }), hsl_hex(h1, s1, if sp.dark { 0.24 } else { 0.8 }));
                let ctl = format!(
                    "{}<a class=\"btn\" href=\"{base}?do=theme&id={}\">Edit colours…</a>",
                    seg(&[(format!("{base}?do=dark&id={}&v=0", sp.id), "Light".into(), !sp.dark), (format!("{base}?do=dark&id={}&v=1", sp.id), "Dark".into(), sp.dark)]),
                    sp.id
                );
                h.push_str(&format!(
                    "<div class=\"row\">{sw}<div class=\"l\"><div class=\"t\">{}</div><div class=\"d\">{} colour{} · grain {:.0}%</div></div>{ctl}</div>",
                    esc(&sp.name),
                    sp.colors.len().max(1),
                    if sp.colors.len() <= 1 { "" } else { "s" },
                    sp.grain * 100.0
                ));
            }
            h.push_str("</div>");
        }
        "tabs" => {
            h.push_str("<h1>Tabs &amp; Archive</h1><p class=\"lead\">Today tabs tidy themselves away. Pinned tabs and Favorites are never archived.</p><h2>Auto-archive</h2><div class=\"list\">");
            let opts: [(u64, &str); 5] = [(12, "12 hours"), (24, "24 hours"), (168, "7 days"), (720, "30 days"), (0, "Never")];
            h.push_str(&row(
                "Archive Today tabs after",
                "Measured from when you last looked at the tab. Archived tabs are in the Library.",
                &seg(&opts.iter().map(|(v, l)| (format!("{base}?do=archive&v={v}"), l.to_string(), b.archive_hours == *v)).collect::<Vec<_>>()),
            ));
            h.push_str(&row("Archived tabs", &format!("{} tab(s) in the archive.", b.archive.len()), "<a class=\"btn\" href=\"drift://library\">Open Library</a>"));
            h.push_str("</div><h2>Air Traffic Control</h2><p class=\"muted\">Sites that always open in a particular Space. Add one from the Command Bar (\u{201c}Route this site\u{201d}).</p><div class=\"list\">");
            if b.routes.is_empty() {
                h.push_str("<div class=\"empty\">No routes yet.</div>");
            }
            for (host, sid) in &b.routes {
                let sname = b.spaces.iter().find(|s| s.id == *sid).map(|s| s.name.clone()).unwrap_or_else(|| "a deleted Space".into());
                h.push_str(&row(&esc(host), &format!("Opens in {}", esc(&sname)), &format!("<a class=\"btn danger\" href=\"{base}?do=unroute&host={}\">Remove</a>", enc(host))));
            }
            h.push_str("</div>");
        }
        "spaces" => {
            h.push_str("<h1>Spaces</h1><p class=\"lead\">Every Space keeps its own tabs, theme and cookies, so you can be signed in to different accounts in each.</p><div class=\"list\">");
            for (i, sp) in b.spaces.iter().enumerate() {
                let tabs = sp.today.len() + sp.pinned.len();
                let cookies = sp.jar.lock().map(|j| j.cookies.values().map(|v| v.len()).sum::<usize>()).unwrap_or(0);
                let ctl = format!(
                    "{}<a class=\"btn danger\" href=\"{base}?do=cookies&id={}\">Clear cookies</a>",
                    if i == b.active_space { "<span class=\"tag\">current</span>".to_string() } else { format!("<a class=\"btn\" href=\"{base}?do=space&id={}\">Switch to</a>", sp.id) },
                    sp.id
                );
                h.push_str(&row(&esc(&sp.name), &format!("{tabs} tab(s) and pinned item(s) · {cookies} cookie(s)"), &ctl));
            }
            h.push_str("</div><p class=\"muted\">Rename a Space by double-clicking its name in the sidebar; add one from the button at the bottom of the sidebar.</p>");
        }
        "boosts" => {
            h.push_str("<h1>Boosts</h1><p class=\"lead\">Your restyled sites. Open a site and use the Boost button in its address bar to change one.</p><div class=\"list\">");
            let mut hosts: Vec<String> = b
                .boosts
                .iter()
                .filter(|(_, v)| v.night || v.reader || v.font != 0 || !v.zaps.is_empty() || (v.zoom > 0.0 && v.zoom != 1.0) || v.tint.is_some())
                .map(|(k, _)| k.clone())
                .collect();
            if let Ok(rd) = std::fs::read_dir(data_dir().join("boosts")) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if let Some(host) = n.strip_suffix(".css") {
                        if !hosts.iter().any(|x| x == host) {
                            hosts.push(host.to_string());
                        }
                    }
                }
            }
            hosts.sort();
            if hosts.is_empty() {
                h.push_str("<div class=\"empty\">No Boosts yet.</div>");
            }
            for host in &hosts {
                let mut parts = vec![];
                if let Some(v) = b.boosts.get(host) {
                    if v.night {
                        parts.push("Night".to_string());
                    }
                    if v.reader {
                        parts.push("Reader".into());
                    }
                    if v.font != 0 {
                        parts.push("Font".into());
                    }
                    if v.tint.is_some() {
                        parts.push("Colour".into());
                    }
                    if !v.zaps.is_empty() {
                        parts.push(format!("{} zapped", v.zaps.len()));
                    }
                    if v.zoom > 0.0 && v.zoom != 1.0 {
                        parts.push(format!("Zoom {:.0}%", v.zoom * 100.0));
                    }
                }
                if data_dir().join("boosts").join(format!("{host}.css")).exists() {
                    parts.push("Custom CSS".into());
                }
                h.push_str(&row(
                    &esc(host),
                    &esc(&parts.join(" · ")),
                    &format!("<a class=\"btn\" href=\"https://{}/\">Visit</a><a class=\"btn danger\" href=\"{base}?do=unboost&host={}\">Remove</a>", esc(host), enc(host)),
                ));
            }
            h.push_str("</div>");
        }
        "permissions" => h.push_str(&crate::internal::permissions_body(url)),
        "privacy" => {
            h.push_str("<h1>Privacy &amp; data</h1><p class=\"lead\">Everything Drift keeps stays in your profile folder on this computer.</p><div class=\"list\">");
            let ask = q_param(url, "ask").unwrap_or_default();
            for (k, title, desc) in [
                ("history", "Browsing history", format!("{} page(s)", b.history.len())),
                ("archive", "Archived tabs", format!("{} tab(s)", b.archive.len())),
                ("downloads", "Downloads list", format!("{} item(s) — the files themselves stay where they are", b.downloads.len())),
                ("cookies", "Cookies in every Space", "Signs you out of sites everywhere".to_string()),
            ] {
                let ctl = if ask == k {
                    format!("<a class=\"btn danger\" href=\"{base}?do=clear&v={k}\">Clear now</a><a class=\"btn\" href=\"{base}\">Cancel</a>")
                } else {
                    format!("<a class=\"btn\" href=\"{base}?ask={k}\">Clear…</a>")
                };
                h.push_str(&row(title, &esc(&desc), &ctl));
            }
            h.push_str("</div><h2>Where your data lives</h2><div class=\"list\">");
            h.push_str(&row("Profile folder", &format!("<code>{}</code>", esc(&data_dir().to_string_lossy())), ""));
            h.push_str(&row("Downloads", &format!("<code>{}</code>", esc(&crate::page::downloads_dir().to_string_lossy())), ""));
            h.push_str("</div><p class=\"muted\">Site permissions have their own section: <a href=\"drift://settings/permissions\">Site permissions</a>.</p>");
        }
        _ => {
            h.push_str(&format!(
                "<h1>About Drift</h1><p class=\"lead\">Drift {} — an Arc successor, with web pages by Servo.</p><div class=\"list\">",
                env!("CARGO_PKG_VERSION")
            ));
            h.push_str(&row("Web pages", &format!("{}, an independent engine written in Rust.", crate::platform::web_engine_name()), "<a class=\"btn\" href=\"drift://about\">Details</a>"));
            h.push_str(&row("Drift's own pages", "drift:// pages, error pages and Drift Fishing use Drift's own small HTML/CSS engine.", ""));
            h.push_str(&row("Platform", &format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH), ""));
            h.push_str("</div>");
        }
    }
    format!(
        "<!doctype html><html><head><title>Settings</title><style>{}{}</style></head><body><div class=\"wrap\"><div class=\"cols\"><div class=\"nav\"><div style=\"font-size:13px;color:#8b8a95;padding:0 12px 10px;font-weight:600\">SETTINGS</div>{}</div><div class=\"main\">{}</div></div></div></body></html>",
        BASE_CSS, CSS, nav, h
    )
}

impl Browser {
    /// Apply a `?do=` change from a settings link. Leaves a confirmation in `settings_note`.
    pub fn settings_action(&mut self, url: &Url) {
        self.settings_note.clear();
        let Some(what) = q_param(url, "do") else { return };
        let v = q_param(url, "v").unwrap_or_default();
        let id: u64 = q_param(url, "id").and_then(|x| x.parse().ok()).unwrap_or(0);
        let note = match what.as_str() {
            "search" => match SEARCH_ENGINES.iter().find(|e| e.0 == v) {
                Some(e) => {
                    self.search = e.0.to_string();
                    format!("{} is now your search engine.", e.1)
                }
                None => String::new(),
            },
            "engine" => {
                self.engine_pref = if v == "drift" { "drift".into() } else { "servo".into() };
                let name = if v == "drift" { "Drift's own engine" } else { "Servo" };
                if (v == "drift") == self.web_engine {
                    format!("Web pages will use {name} after you restart Drift.")
                } else {
                    format!("Web pages use {name}.")
                }
            }
            "external" => {
                self.external_little = v != "tab";
                format!("Links from other apps now open in {}.", if self.external_little { "Little Drift" } else { "a new tab" })
            }
            "sidebar" => {
                self.sidebar_visible = v == "show";
                format!("Sidebar {}.", if self.sidebar_visible { "shown" } else { "hidden" })
            }
            "sidebarw" => {
                if let Ok(w) = v.parse::<f32>() {
                    self.sidebar_w = w.clamp(180.0, 420.0);
                }
                "Sidebar width updated.".into()
            }
            "dark" => {
                if let Some(sp) = self.spaces.iter_mut().find(|s| s.id == id) {
                    sp.dark = v == "1";
                    format!("{} is now {}.", sp.name, if sp.dark { "dark" } else { "light" })
                } else {
                    String::new()
                }
            }
            "theme" => {
                if let Some(i) = self.spaces.iter().position(|s| s.id == id) {
                    if i != self.active_space {
                        self.switch_space(i);
                    }
                    self.theme_picker = true;
                }
                String::new()
            }
            "archive" => {
                if let Ok(h) = v.parse::<u64>() {
                    if [0, 12, 24, 168, 720].contains(&h) {
                        self.archive_hours = h;
                    }
                }
                if self.archive_hours == 0 { "Today tabs will no longer be archived.".into() } else { "Auto-archive updated.".into() }
            }
            "unroute" => {
                let host = q_param(url, "host").unwrap_or_default();
                self.routes.retain(|(h, _)| *h != host);
                format!("{host} no longer has a route.")
            }
            "space" => {
                if let Some(i) = self.spaces.iter().position(|s| s.id == id) {
                    self.switch_space(i);
                }
                String::new()
            }
            "cookies" => {
                if let Some(sp) = self.spaces.iter().find(|s| s.id == id) {
                    if let Ok(mut j) = sp.jar.lock() {
                        j.cookies.clear();
                    }
                    format!("Cookies cleared in {}.", sp.name)
                } else {
                    String::new()
                }
            }
            "setup" => {
                self.start_setup();
                String::new()
            }
            "unboost" => {
                let host = q_param(url, "host").unwrap_or_default();
                self.boosts.remove(&host);
                let _ = std::fs::remove_file(data_dir().join("boosts").join(format!("{host}.css")));
                format!("Boost removed from {host}.")
            }
            "clear" => match v.as_str() {
                "history" => {
                    self.history.clear();
                    "History cleared.".into()
                }
                "archive" => {
                    self.archive.clear();
                    "Archive cleared.".into()
                }
                "downloads" => {
                    self.downloads.clear();
                    "Downloads list cleared.".into()
                }
                "cookies" => {
                    for sp in &self.spaces {
                        if let Ok(mut j) = sp.jar.lock() {
                            j.cookies.clear();
                        }
                    }
                    "Cookies cleared in every Space.".into()
                }
                _ => String::new(),
            },
            _ => String::new(),
        };
        self.settings_note = note;
        self.dirty_state = true;
    }
}
