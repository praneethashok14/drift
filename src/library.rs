//! The Library, laid out like Zen's: the sidebar widens into a rail of sections on
//! the left (Media, Downloads, Boosts, Spaces, History, Notes) and the open section's
//! contents beside it, with a search field and a filter on top. The page stays in view.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::icons::{self, Icon};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// The width of the rail of sections.
const RAIL_W: f32 = 150.0;
/// How wide the sidebar grows while the Library is open.
const LIB_W: f32 = 570.0;

/// Filters each section's Filter button cycles through.
fn filters(section: &str) -> &'static [&'static str] {
    match section {
        "Media" => &["All", "Images", "Captures"],
        "Downloads" => &["All", "Images", "Documents", "Archives", "Apps"],
        "History" => &["All", "Today", "Archived tabs"],
        _ => &[],
    }
}

fn ext(path: &str) -> String {
    path.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn kind_of(path: &str) -> &'static str {
    match ext(path).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "ico" => "Images",
        "pdf" | "txt" | "md" | "doc" | "docx" | "odt" | "rtf" | "csv" | "xls" | "xlsx" | "ppt" | "pptx" | "html" | "json" => "Documents",
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" | "tgz" => "Archives",
        "apk" | "exe" | "msi" | "dmg" | "deb" | "rpm" | "appimage" | "flatpak" | "pkg" | "jar" => "Apps",
        _ => "Other",
    }
}

/// A colour for a file without a picture of its own.
fn kind_color(path: &str) -> Color {
    match kind_of(path) {
        "Archives" => Color::rgb(250, 204, 72),
        "Apps" => Color::rgb(160, 214, 80),
        "Documents" => Color::rgb(120, 160, 240),
        "Images" => Color::rgb(240, 130, 150),
        _ => Color::rgb(190, 190, 200),
    }
}

fn human_size(n: usize) -> String {
    let f = n as f64;
    if n < 1024 {
        format!("{n} bytes")
    } else if f < 1024.0 * 1024.0 {
        format!("{:.1} KB", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", f / 1024.0 / 1024.0)
    } else {
        format!("{:.1} GB", f / 1024.0 / 1024.0 / 1024.0)
    }
}

/// Seconds east of UTC for the local time zone.
fn utc_offset(t: u64) -> i64 {
    #[cfg(unix)]
    unsafe {
        let tt = t as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&tt, &mut tm).is_null() {
            return tm.tm_gmtoff as i64;
        }
    }
    let _ = t;
    0
}

/// "1:37 PM" today, the weekday within a week, else the date.
fn when(t: u64) -> String {
    let now = crate::state::now();
    let off = utc_offset(t);
    let local = t as i64 + off;
    let day = local.div_euclid(86400);
    let today = (now as i64 + off).div_euclid(86400);
    let secs = local.rem_euclid(86400);
    if day == today {
        let (h, m) = (secs / 3600, secs % 3600 / 60);
        let (h12, ap) = (if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" });
        return format!("{h12}:{m:02} {ap}");
    }
    if today - day < 7 {
        // 1970-01-01 was a Thursday
        return ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"][day.rem_euclid(7) as usize].to_string();
    }
    // civil date from days since the epoch
    let z = day + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if mo <= 2 { 1 } else { 0 };
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {d}, {y}", names[(mo - 1) as usize])
}

fn host_of(url: &str) -> String {
    crate::net::Url::parse(url).map(|u| u.host.trim_start_matches("www.").to_string()).unwrap_or_default()
}

fn short_url(url: &str) -> String {
    url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").to_string()
}

impl Browser {
    pub fn lib_label(&self) -> &'static str {
        LIB_SECTIONS[self.library.unwrap_or(0).min(LIB_SECTIONS.len() - 1)].1
    }

    /// Opens the Library: the sidebar widens to hold it.
    pub fn open_library(&mut self, i: usize) {
        if self.library.is_none() {
            self.lib_saved_w = Some(self.sidebar_w);
            self.sidebar_w = LIB_W.min(self.w * 0.5).max(self.sidebar_w);
        }
        if self.library != Some(i) {
            self.lib_search = LineEdit::new("");
            self.lib_scroll = 0.0;
            self.lib_filter = 0;
        }
        self.library = Some(i);
        self.lib_search_on = false;
    }

    pub fn shut_library(&mut self) {
        if let Some(w) = self.lib_saved_w.take() {
            self.sidebar_w = w;
        }
        self.library = None;
        self.lib_search_on = false;
    }

    /// A small square picture of an image file, made once.
    fn lib_thumb(&mut self, path: &str, size: u32) -> Option<Arc<Pixmap>> {
        if let Some(t) = self.lib_thumbs.get(path) {
            return t.clone();
        }
        let thumb = (|| {
            if kind_of(path) != "Images" {
                return None;
            }
            let meta = std::fs::metadata(path).ok()?;
            if meta.len() > 20 << 20 {
                return None;
            }
            let img = crate::page::decode_image(&std::fs::read(path).ok()?)?;
            let (w, h) = (img.width() as f32, img.height() as f32);
            let s = (size as f32 / w.max(h)).min(1.0);
            let (tw, th) = ((w * s).round().max(1.0), (h * s).round().max(1.0));
            let mut pm = Pixmap::new(tw as u32, th as u32)?;
            let fonts = self.fonts.clone();
            let mut cv = Canvas::new(&mut pm, &fonts, 1.0);
            cv.image(&img, 0.0, 0.0, tw, th);
            Some(Arc::new(pm))
        })();
        self.lib_thumbs.insert(path.to_string(), thumb.clone());
        thumb
    }

    /// Draws `img` contained (centred, aspect kept) in `r`.
    fn draw_contained(cv: &mut Canvas, img: &Pixmap, r: R) {
        let (w, h) = (img.width() as f32, img.height() as f32);
        let s = (r.w / w).min(r.h / h);
        let (dw, dh) = (w * s, h * s);
        cv.image(img, r.x + (r.w - dw) / 2.0, r.y + (r.h - dh) / 2.0, dw, dh);
    }

    fn fav_for(&self, url: &str) -> Option<Arc<Pixmap>> {
        let host = host_of(url);
        if host.is_empty() {
            return None;
        }
        for sp in &self.spaces {
            for t in sp.today.iter().chain(sp.pinned.iter().filter_map(|e| if let Entry::Tab(t) = e { Some(t) } else { None })) {
                if t.favicon.is_some() && host_of(&t.url) == host {
                    return t.favicon.clone();
                }
            }
        }
        None
    }

    pub fn paint_library(&mut self, cv: &mut Canvas, th: &Theme, x0: f32, top: f32, h: f32, sw: f32) {
        let (mx, my) = self.mouse;
        let sel = self.library.unwrap_or(0).min(LIB_SECTIONS.len() - 1);
        let ic = if th.dark { th.accent.mix(Color::WHITE, 0.35) } else { th.accent.mix(Color::rgb(0, 0, 0), 0.4) };
        let fill = if th.dark { Color::rgba(255, 255, 255, 18) } else { Color::rgba(255, 255, 255, 70) };
        let fill_hi = if th.dark { Color::rgba(255, 255, 255, 30) } else { Color::rgba(255, 255, 255, 110) };

        // the rail: big tiles, the open one lit
        let rail = R::new(x0, top, RAIL_W, h);
        cv.fill_rect(rail.x + rail.w - 1.0, rail.y + 50.0, 1.0, rail.h - 110.0, th.text.with_alpha(0.06));
        let n = LIB_SECTIONS.len();
        let tile_h = 110.0f32.min((h - 170.0) / n as f32 - 32.0).max(64.0);
        let gap = 32.0f32.min(((h - 170.0) - tile_h * n as f32) / (n as f32 - 1.0).max(1.0)).max(6.0);
        let total = tile_h * n as f32 + gap * (n as f32 - 1.0);
        let mut ty = top + 50.0 + ((h - 120.0 - total) / 2.0).max(0.0);
        for (i, (icon, label, _)) in LIB_SECTIONS.iter().enumerate() {
            let r = R::new(x0 + 11.0, ty, RAIL_W - 22.0, tile_h);
            if i == sel {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 14.0, fill_hi);
            } else if r.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 14.0, fill);
            }
            let cy = r.y + r.h / 2.0;
            icons::draw(cv, *icon, r.x + r.w / 2.0, cy - 14.0, 30.0, ic);
            let tw = self.fonts.measure(UI_SEMIBOLD, 16.0, label);
            cv.text_mid(r.x + (r.w - tw) / 2.0, cy + 8.0, 26.0, label, UI_SEMIBOLD, 16.0, th.text.with_alpha(if i == sel { 1.0 } else { 0.85 }));
            self.hits.push((r, Hit::LibItem(i)));
            ty += tile_h + gap;
        }
        // rail bottom: back to the tabs, and the space's look
        let by = top + h - 30.0;
        self.icon_button(cv, Icon::Back, x0 + 31.0, by, Hit::LibBack, th, true);
        self.icon_button(cv, Icon::Palette, x0 + 75.0, by, Hit::LibTheme, th, true);

        // the section's contents
        let px = x0 + RAIL_W + 18.0;
        let pw = sw - RAIL_W - 36.0;
        let label = LIB_SECTIONS[sel].1;
        let flt = filters(label);
        let has_new = label == "Notes";
        // search field (and Filter, or New for notes); Spaces has none, as in Zen
        let searchable = label != "Spaces";
        let side_w = if !flt.is_empty() || has_new { 110.0 } else { 0.0 };
        let sr = R::new(px, top + 16.0, pw - if side_w > 0.0 { side_w + 12.0 } else { 0.0 }, 48.0);
        if searchable {
        cv.fill_rrect(sr.x, sr.y, sr.w, sr.h, 12.0, if self.lib_search_on { fill_hi } else { fill });
        icons::draw(cv, Icon::Search, sr.x + 26.0, sr.y + sr.h / 2.0, 17.0, th.text.with_alpha(0.6));
        let ph = format!("Search {label}…");
        if self.lib_search.text.is_empty() {
            cv.text_mid(sr.x + 48.0, sr.y, sr.h, &ph, UI_MEDIUM, 16.0, th.text.with_alpha(0.45));
        } else {
            let t = self.fonts.ellipsize(UI_MEDIUM, 16.0, &self.lib_search.text, sr.w - 60.0);
            cv.text_mid(sr.x + 48.0, sr.y, sr.h, &t, UI_MEDIUM, 16.0, th.text);
        }
        if self.lib_search_on && (self.started.elapsed().as_millis() / 530) % 2 == 0 {
            let before: String = self.lib_search.text.chars().take(self.lib_search.cursor).collect();
            let cx = sr.x + 48.0 + self.fonts.measure(UI_MEDIUM, 16.0, &before).min(sr.w - 60.0);
            cv.fill_rect(cx, sr.y + 13.0, 1.5, sr.h - 26.0, th.text);
        }
        self.hits.push((sr, Hit::LibSearch));
        }
        if side_w > 0.0 {
            let fr = R::new(px + pw - side_w, sr.y, side_w, sr.h);
            cv.fill_rrect(fr.x, fr.y, fr.w, fr.h, 12.0, if fr.contains(mx, my) { fill_hi } else { fill });
            let (fi, ft) = if has_new { (Icon::Plus, "New".to_string()) } else { (Icon::Sliders, if self.lib_filter == 0 { "Filter".to_string() } else { flt[self.lib_filter % flt.len()].to_string() }) };
            let ft = self.fonts.ellipsize(UI_SEMIBOLD, 16.0, &ft, fr.w - 50.0);
            let tw = self.fonts.measure(UI_SEMIBOLD, 16.0, &ft) + 28.0;
            let lx = fr.x + (fr.w - tw) / 2.0;
            icons::draw(cv, fi, lx + 9.0, fr.y + fr.h / 2.0, 17.0, th.text.with_alpha(0.8));
            cv.text_mid(lx + 28.0, fr.y, fr.h, &ft, UI_SEMIBOLD, 16.0, th.text.with_alpha(0.85));
            self.hits.push((fr, if has_new { Hit::LibNewNote } else { Hit::LibFilter }));
        }

        let btop = if searchable { 76.0 } else { 16.0 };
        let body = R::new(px - 6.0, top + btop, pw + 12.0, h - btop);
        let q = self.lib_search.text.to_lowercase();
        let filter = flt.get(self.lib_filter).copied().unwrap_or("All");
        let y0 = body.y + 10.0 - self.lib_scroll;
        // drawn offscreen and copied in, so nothing spills out of the sidebar
        let fonts = self.fonts.clone();
        let sc = cv.scale;
        let Some(mut off) = Pixmap::new((body.w * sc).ceil().max(1.0) as u32, (body.h * sc).ceil().max(1.0) as u32) else { return };
        let n_hits = self.hits.len();
        let content_h = {
            let mut ocv = Canvas::new(&mut off, &fonts, sc);
            ocv.dx = -body.x;
            ocv.dy = -body.y;
            ocv.clip = Some((body.x, body.y, body.w, body.h));
            let ocv = &mut ocv;
            match label {
                "Media" => self.lib_media(ocv, th, px, y0, pw, &q, filter, body),
                "Downloads" => self.lib_downloads(ocv, th, px, y0, pw, &q, filter, body),
                "Boosts" => self.lib_boosts(ocv, th, px, y0, pw, &q, body),
                "Spaces" => self.lib_spaces(ocv, th, px, y0, pw, body),
                "History" => self.lib_history(ocv, th, px, y0, pw, &q, filter, body),
                _ => self.lib_notes(ocv, th, px, y0, pw, &q, body),
            }
        };
        cv.blit(&off, body.x, body.y, 1.0);
        // hit boxes outside the visible part don't count
        let mut i = n_hits;
        while i < self.hits.len() {
            let r = self.hits[i].0;
            if r.x + r.w / 2.0 < body.x || r.x + r.w / 2.0 > body.x + body.w || r.y + r.h / 2.0 < body.y || r.y + r.h / 2.0 > body.y + body.h {
                self.hits.remove(i);
            } else {
                i += 1;
            }
        }
        self.lib_max_scroll = (content_h - body.h + 20.0).max(0.0);
        self.lib_scroll = self.lib_scroll.min(self.lib_max_scroll);
    }

    fn lib_empty(cv: &mut Canvas, th: &Theme, fonts: &crate::gfx::Fonts, px: f32, y: f32, pw: f32, msg: &str) -> f32 {
        let tw = fonts.measure(UI_MEDIUM, 16.0, msg);
        cv.text_mid(px + (pw - tw) / 2.0, y + 20.0, 30.0, msg, UI_MEDIUM, 16.0, th.text.with_alpha(0.5));
        80.0
    }

    #[allow(clippy::too_many_arguments)]
    fn lib_media(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, q: &str, filter: &str, body: R) -> f32 {
        let (mx, my) = self.mouse;
        let items: Vec<_> = self
            .downloads
            .iter()
            .filter(|d| kind_of(&d.path) == "Images")
            .filter(|d| match filter {
                "Captures" => d.url.is_empty() || d.url.starts_with("drift://") || d.path.contains("Capture"),
                "Images" => !(d.url.is_empty() || d.url.starts_with("drift://")),
                _ => true,
            })
            .filter(|d| q.is_empty() || d.path.to_lowercase().contains(q) || d.url.to_lowercase().contains(q))
            .map(|d| (d.path.clone(), d.url.clone()))
            .collect();
        if items.is_empty() {
            let fonts = self.fonts.clone();
            return Self::lib_empty(cv, th, &fonts, px, y0, pw, if q.is_empty() { "No media yet" } else { "Nothing found" });
        }
        let gap = 16.0;
        let tile = (pw - gap) / 2.0;
        for (i, (path, _)) in items.iter().enumerate() {
            let (col, row) = (i % 2, i / 2);
            let r = R::new(px + col as f32 * (tile + gap), y0 + row as f32 * (tile + gap), tile, tile);
            if r.y > body.y + body.h || r.y + r.h < body.y {
                continue;
            }
            let hov = r.contains(mx, my) && body.contains(mx, my);
            cv.fill_rrect(r.x, r.y, r.w, r.h, 16.0, if th.dark { Color::rgba(255, 255, 255, if hov { 28 } else { 16 }) } else { Color::rgba(255, 255, 255, if hov { 95 } else { 60 }) });
            let inner = R::new(r.x + 18.0, r.y + 18.0, r.w - 36.0, r.h - 36.0);
            if std::path::Path::new(path).exists() {
                if let Some(t) = self.lib_thumb(path, 240) {
                    Self::draw_contained(cv, &t, inner);
                }
            } else {
                icons::draw(cv, Icon::Image, r.x + r.w / 2.0, r.y + r.h / 2.0, 34.0, th.text.with_alpha(0.3));
            }
            if body.contains(mx, my) {
                self.hits.push((r, Hit::LibFile(path.clone())));
            }
        }
        ((items.len() + 1) / 2) as f32 * (tile + gap)
    }

    #[allow(clippy::too_many_arguments)]
    fn lib_downloads(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, q: &str, filter: &str, body: R) -> f32 {
        let (mx, my) = self.mouse;
        let items: Vec<_> = self
            .downloads
            .iter()
            .filter(|d| filter == "All" || kind_of(&d.path) == filter)
            .filter(|d| q.is_empty() || d.path.to_lowercase().contains(q) || d.url.to_lowercase().contains(q))
            .cloned()
            .collect();
        if items.is_empty() {
            let fonts = self.fonts.clone();
            return Self::lib_empty(cv, th, &fonts, px, y0, pw, if q.is_empty() { "No downloads yet" } else { "Nothing found" });
        }
        let row_h = 74.0;
        for (i, d) in items.iter().enumerate() {
            let r = R::new(px - 4.0, y0 + i as f32 * row_h, pw + 8.0, row_h - 6.0);
            if r.y > body.y + body.h || r.y + r.h < body.y {
                continue;
            }
            let exists = std::path::Path::new(&d.path).exists();
            if r.contains(mx, my) && body.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 12.0, th.hover);
            }
            let ir = R::new(r.x + 8.0, r.y + (r.h - 46.0) / 2.0, 46.0, 46.0);
            let thumb = if exists { self.lib_thumb(&d.path, 96) } else { None };
            match thumb {
                Some(t) => Self::draw_contained(cv, &t, ir),
                None if exists => {
                    let c = kind_color(&d.path);
                    cv.fill_rrect(ir.x + 11.0, ir.y + 11.0, 24.0, 24.0, 4.0, c);
                }
                None => cv.fill_rrect(ir.x + 9.0, ir.y + 9.0, 28.0, 28.0, 6.0, th.text.with_alpha(0.06)),
            }
            let name = std::path::Path::new(&d.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(d.path.clone());
            let tx = ir.x + ir.w + 14.0;
            let tw = r.x + r.w - tx - 8.0;
            let name = self.fonts.ellipsize(UI_SEMIBOLD, 17.0, &name, tw);
            let ink = if exists { th.text } else { th.text.with_alpha(0.5) };
            cv.text_mid(tx, r.y + 8.0, 28.0, &name, UI_SEMIBOLD, 17.0, ink);
            let sub = if exists { format!("{} — {} — {}", human_size(d.bytes), host_of(&d.url), when(d.time)) } else { "File moved or missing".to_string() };
            let sub = self.fonts.ellipsize(UI_MEDIUM, 14.5, &sub, tw);
            cv.text_mid(tx, r.y + 34.0, 24.0, &sub, UI_MEDIUM, 14.5, th.text.with_alpha(if exists { 0.6 } else { 0.4 }));
            if body.contains(mx, my) && exists {
                self.hits.push((r, Hit::LibFile(d.path.clone())));
            }
        }
        items.len() as f32 * row_h
    }

    fn lib_boosts(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, q: &str, body: R) -> f32 {
        let (mx, my) = self.mouse;
        let mut items: Vec<(String, String)> = self
            .boosts
            .iter()
            .filter(|(_, v)| v.night || v.reader || v.font != 0 || !v.zaps.is_empty() || v.tint.is_some() || (v.zoom > 0.0 && v.zoom != 1.0))
            .filter(|(h, _)| q.is_empty() || h.to_lowercase().contains(q))
            .map(|(h, v)| {
                let mut parts = vec![];
                if v.night {
                    parts.push("Night".to_string());
                }
                if v.reader {
                    parts.push("Reader".to_string());
                }
                if v.tint.is_some() {
                    parts.push("Colour".to_string());
                }
                if v.font != 0 {
                    parts.push(["", "Sans", "Serif", "Mono"][v.font as usize % 4].to_string());
                }
                if !v.zaps.is_empty() {
                    parts.push(format!("{} zapped", v.zaps.len()));
                }
                if v.zoom > 0.0 && v.zoom != 1.0 {
                    parts.push(format!("{:.0}% zoom", v.zoom * 100.0));
                }
                (h.clone(), parts.join(" · "))
            })
            .collect();
        items.sort();
        if items.is_empty() {
            let fonts = self.fonts.clone();
            return Self::lib_empty(cv, th, &fonts, px, y0, pw, if q.is_empty() { "No boosts yet" } else { "Nothing found" });
        }
        let row_h = 70.0;
        for (i, (host, what)) in items.iter().enumerate() {
            let r = R::new(px - 4.0, y0 + i as f32 * row_h, pw + 8.0, row_h - 6.0);
            if r.contains(mx, my) && body.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 12.0, th.hover);
            }
            let url = format!("https://{host}/");
            let ix = r.x + 26.0;
            match self.fav_for(&url) {
                Some(f) => cv.image(&f, ix - 9.0, r.y + r.h / 2.0 - 9.0, 18.0, 18.0),
                None => icons::draw(cv, Icon::Boost, ix, r.y + r.h / 2.0, 18.0, th.accent),
            }
            cv.text_mid(r.x + 50.0, r.y + 8.0, 26.0, host, UI_SEMIBOLD, 17.0, th.text);
            let w = self.fonts.ellipsize(UI_MEDIUM, 14.5, what, r.w - 60.0);
            cv.text_mid(r.x + 50.0, r.y + 33.0, 22.0, &w, UI_MEDIUM, 14.5, th.text.with_alpha(0.6));
            if body.contains(mx, my) {
                self.hits.push((r, Hit::LibOpen(url)));
            }
        }
        items.len() as f32 * row_h
    }

    fn lib_spaces(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, body: R) -> f32 {
        let (mx, my) = self.mouse;
        // one card per space, side by side; the add button after the last
        let card_w = 330.0f32.min(pw - 64.0);
        let card_h = (body.h - 40.0).max(200.0);
        let n = self.spaces.len();
        let mut x = px - self.lib_hscroll;
        let cy = y0 + 4.0;
        for si in 0..n {
            let r = R::new(x, cy, card_w, card_h);
            let sc = self.spaces[si].colors();
            cv.shadow(r.x, r.y, r.w, r.h, 16.0, 10.0, Color::rgba(0, 0, 0, 14));
            cv.fill_rrect(r.x, r.y, r.w, r.h, 16.0, if th.dark { Color::rgba(255, 255, 255, 20) } else { Color::rgba(255, 255, 255, 80) });
            let name = self.fonts.ellipsize(UI_SEMIBOLD, 16.0, &self.spaces[si].name, r.w - 80.0);
            cv.circle(r.x + 24.0, r.y + 44.0, 5.0, sc.accent);
            cv.text_mid(r.x + 38.0, r.y + 30.0, 28.0, &name, UI_SEMIBOLD, 16.0, th.text.with_alpha(0.85));
            let er = R::new(r.x + r.w - 50.0, r.y + 28.0, 32.0, 32.0);
            if er.contains(mx, my) {
                cv.fill_rrect(er.x, er.y, er.w, er.h, 8.0, th.hover);
            }
            icons::draw(cv, Icon::Palette, er.x + 16.0, er.y + 16.0, 17.0, th.text.with_alpha(0.7));
            self.hits.push((er, Hit::LibSpaceTheme(si)));
            cv.fill_rect(r.x + 12.0, r.y + 86.0, r.w - 24.0, 1.0, th.text.with_alpha(0.08));
            // its tabs
            let tabs: Vec<(TabId, String, Option<Arc<Pixmap>>)> = {
                let sp = &self.spaces[si];
                let mut v: Vec<(TabId, String, Option<Arc<Pixmap>>)> = vec![];
                for e in &sp.pinned {
                    match e {
                        Entry::Tab(t) => v.push((t.id, t.display_title(), t.favicon.clone())),
                        Entry::Folder(f) => v.extend(f.tabs.iter().map(|t| (t.id, t.display_title(), t.favicon.clone()))),
                    }
                }
                v.extend(sp.today.iter().map(|t| (t.id, t.display_title(), t.favicon.clone())));
                v
            };
            let mut ty = r.y + 100.0;
            if tabs.is_empty() {
                cv.text_mid(r.x + 22.0, ty, 40.0, "No tabs", UI_MEDIUM, 15.0, th.text.with_alpha(0.45));
            }
            for (id, title, fav) in tabs {
                if ty + 46.0 > r.y + r.h - 60.0 {
                    break;
                }
                let tr = R::new(r.x + 10.0, ty, r.w - 20.0, 46.0);
                if tr.contains(mx, my) {
                    cv.fill_rrect(tr.x, tr.y, tr.w, tr.h, 10.0, th.hover);
                }
                match fav {
                    Some(f) => cv.image(&f, tr.x + 12.0, tr.y + 14.0, 18.0, 18.0),
                    None => icons::draw(cv, Icon::Globe, tr.x + 21.0, tr.y + 23.0, 17.0, th.text.with_alpha(0.6)),
                }
                let t = self.fonts.ellipsize(UI_MEDIUM, 16.0, &title, tr.w - 52.0);
                cv.text_mid(tr.x + 42.0, tr.y, tr.h, &t, UI_MEDIUM, 16.0, th.text.with_alpha(0.85));
                self.hits.push((tr, Hit::LibSpaceTab(si, id)));
                ty += 54.0;
            }
            // switch to this space
            let gr = R::new(r.x + 12.0, r.y + r.h - 50.0, r.w - 24.0, 38.0);
            let cur = si == self.active_space;
            if gr.contains(mx, my) && !cur {
                cv.fill_rrect(gr.x, gr.y, gr.w, gr.h, 10.0, th.hover);
            }
            let lbl = if cur { "Current space" } else { "Go to space" };
            let lw = self.fonts.measure(UI_SEMIBOLD, 14.0, lbl);
            cv.text_mid(gr.x + (gr.w - lw) / 2.0, gr.y, gr.h, lbl, UI_SEMIBOLD, 14.0, th.text.with_alpha(if cur { 0.4 } else { 0.75 }));
            if !cur {
                self.hits.push((gr, Hit::LibSpace(si)));
            }
            x += card_w + 24.0;
        }
        // add a space
        let ar = R::new(x + 10.0, cy + card_h / 2.0 - 21.0, 42.0, 42.0);
        cv.circle(ar.x + 21.0, ar.y + 21.0, 21.0, if ar.contains(mx, my) { th.accent.mix(Color::WHITE, 0.15) } else { th.accent });
        icons::draw(cv, Icon::Plus, ar.x + 21.0, ar.y + 21.0, 18.0, Color::WHITE);
        self.hits.push((ar, Hit::AddSpace));
        self.lib_hmax = ((n as f32) * (card_w + 24.0) + 70.0 - pw).max(0.0);
        card_h + 10.0
    }

    #[allow(clippy::too_many_arguments)]
    fn lib_history(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, q: &str, filter: &str, body: R) -> f32 {
        let (mx, my) = self.mouse;
        let items: Vec<(String, String, u64)> = if filter == "Archived tabs" {
            self.archive.iter().map(|a| (a.url.clone(), a.title.clone(), a.time)).collect()
        } else {
            let today = crate::state::now() / 86400;
            self.history.iter().filter(|e| filter != "Today" || e.time / 86400 == today).map(|e| (e.url.clone(), e.title.clone(), e.time)).collect()
        };
        let items: Vec<_> = items.into_iter().filter(|(u, t, _)| q.is_empty() || u.to_lowercase().contains(q) || t.to_lowercase().contains(q)).take(400).collect();
        if items.is_empty() {
            let fonts = self.fonts.clone();
            let msg = if !q.is_empty() { "Nothing found" } else if filter == "Archived tabs" { "Nothing archived yet" } else { "No history yet" };
            return Self::lib_empty(cv, th, &fonts, px, y0, pw, msg);
        }
        let row_h = 74.0;
        let mut y = y0;
        let mut day = String::new();
        for (url, title, t) in items {
            let dl = crate::internal::day_label(t);
            if dl != day {
                cv.text_mid(px + 4.0, y, 30.0, &dl, UI_SEMIBOLD, 15.0, th.text.with_alpha(0.6));
                y += 36.0;
                day = dl;
            }
            let r = R::new(px - 4.0, y, pw + 8.0, row_h - 6.0);
            if r.y < body.y + body.h && r.y + r.h > body.y {
                if r.contains(mx, my) && body.contains(mx, my) {
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 12.0, th.hover);
                }
                match self.fav_for(&url) {
                    Some(f) => cv.image(&f, r.x + 15.0, r.y + r.h / 2.0 - 10.0, 20.0, 20.0),
                    None => icons::draw(cv, Icon::Globe, r.x + 25.0, r.y + r.h / 2.0, 19.0, th.text.with_alpha(0.65)),
                }
                let tw = r.w - 64.0;
                let t = self.fonts.ellipsize(UI_SEMIBOLD, 17.0, if title.is_empty() { &url } else { &title }, tw);
                cv.text_mid(r.x + 54.0, r.y + 8.0, 28.0, &t, UI_SEMIBOLD, 17.0, th.text);
                let u = self.fonts.ellipsize(UI_MEDIUM, 14.5, &short_url(&url), tw);
                cv.text_mid(r.x + 54.0, r.y + 34.0, 24.0, &u, UI_MEDIUM, 14.5, th.text.with_alpha(0.6));
                if body.contains(mx, my) {
                    self.hits.push((r, Hit::LibOpen(url.clone())));
                }
            }
            y += row_h;
        }
        y - y0
    }

    fn lib_notes(&mut self, cv: &mut Canvas, th: &Theme, px: f32, y0: f32, pw: f32, q: &str, body: R) -> f32 {
        let (mx, my) = self.mouse;
        let items: Vec<_> = self
            .user_notes
            .iter()
            .filter(|n| q.is_empty() || n.title.to_lowercase().contains(q) || n.body.to_lowercase().contains(q))
            .map(|n| (n.id, n.display_title(), n.body.split_whitespace().collect::<Vec<_>>().join(" "), n.updated))
            .collect();
        if items.is_empty() {
            let fonts = self.fonts.clone();
            return Self::lib_empty(cv, th, &fonts, px, y0, pw, if q.is_empty() { "No notes yet" } else { "Nothing found" });
        }
        let row_h = 74.0;
        for (i, (id, title, preview, t)) in items.iter().enumerate() {
            let r = R::new(px - 4.0, y0 + i as f32 * row_h, pw + 8.0, row_h - 6.0);
            let open = self.note_editor.as_ref().map(|e| e.id) == Some(*id);
            if open {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 12.0, if th.dark { Color::rgba(255, 255, 255, 30) } else { Color::rgba(255, 255, 255, 110) });
            } else if r.contains(mx, my) && body.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 12.0, th.hover);
            }
            icons::draw(cv, Icon::Edit, r.x + 25.0, r.y + r.h / 2.0, 18.0, th.accent);
            let tw = r.w - 64.0;
            let tt = self.fonts.ellipsize(UI_SEMIBOLD, 17.0, title, tw);
            cv.text_mid(r.x + 54.0, r.y + 8.0, 28.0, &tt, UI_SEMIBOLD, 17.0, th.text);
            let sub = format!("{} — {}", when(*t), if preview.is_empty() { "Empty" } else { preview });
            let sub = self.fonts.ellipsize(UI_MEDIUM, 14.5, &sub, tw);
            cv.text_mid(r.x + 54.0, r.y + 34.0, 24.0, &sub, UI_MEDIUM, 14.5, th.text.with_alpha(0.6));
            if body.contains(mx, my) {
                self.hits.push((r, Hit::LibNote(*id)));
            }
        }
        items.len() as f32 * row_h
    }

    /// A click on one of the Library's own hit boxes.
    pub fn lib_click(&mut self, hit: &Hit) -> bool {
        self.lib_search_on = matches!(hit, Hit::LibSearch);
        match hit {
            Hit::LibSearch => {}
            Hit::LibFilter => {
                let n = filters(self.lib_label()).len().max(1);
                self.lib_filter = (self.lib_filter + 1) % n;
                self.lib_scroll = 0.0;
            }
            Hit::LibNewNote => self.new_note(),
            Hit::LibNote(id) => self.open_note(*id),
            Hit::LibOpen(u) => {
                self.close_note();
                let u = u.clone();
                self.new_tab(&u);
            }
            Hit::LibFile(p) => {
                self.close_note();
                let u = format!("file://{}", p);
                self.new_tab(&u);
            }
            Hit::LibTheme => self.theme_picker = true,
            Hit::LibSpaceTheme(i) => {
                if *i != self.active_space {
                    self.switch_space(*i);
                }
                self.theme_picker = true;
            }
            Hit::LibSpaceTab(si, id) => {
                let (si, id) = (*si, *id);
                self.shut_library();
                if si != self.active_space {
                    self.switch_space(si);
                }
                self.activate(id);
            }
            _ => return false,
        }
        true
    }

    /// Scrolls the Library's contents; true when the wheel was over them.
    pub fn lib_wheel(&mut self, dx: f32, dy: f32) -> bool {
        if self.library.is_none() || !self.sidebar_visible && self.sidebar_reveal < 0.5 {
            return false;
        }
        let (x, _) = self.mouse;
        let x0 = if self.sidebar_visible { 0.0 } else { 6.0 };
        if x < x0 + RAIL_W || x > x0 + self.sidebar_w {
            return x < x0 + self.sidebar_w;
        }
        if self.lib_label() == "Spaces" {
            let d = if dx.abs() > dy.abs() { dx } else { dy };
            self.lib_hscroll = (self.lib_hscroll - d).clamp(0.0, self.lib_hmax);
        } else {
            self.lib_scroll = (self.lib_scroll - dy).clamp(0.0, self.lib_max_scroll);
        }
        true
    }

    /// Keys for the search field; true when used.
    pub fn lib_key(&mut self, k: &K, m: Mods, clip: &mut Option<arboard::Clipboard>) -> bool {
        if self.library.is_none() || !self.lib_search_on {
            return false;
        }
        match k {
            K::Esc => {
                if self.lib_search.text.is_empty() {
                    self.lib_search_on = false;
                } else {
                    self.lib_search = LineEdit::new("");
                }
            }
            K::Enter => self.lib_search_on = false,
            _ => {
                self.lib_search.key(k, m, clip);
            }
        }
        self.lib_scroll = 0.0;
        true
    }

    pub fn lib_text(&mut self, t: &str) -> bool {
        if self.library.is_none() || !self.lib_search_on {
            return false;
        }
        self.lib_search.insert(t);
        self.lib_scroll = 0.0;
        true
    }
}
