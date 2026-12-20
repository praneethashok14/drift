//! "New Boost" editor (Arc-style): pick a site, recolour it, choose a font, and write
//! custom CSS with quick-add snippets. Saved to `boosts/<host>.css` in the profile.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{self, Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::icons::{self, Icon};
use crate::net::Url;
use crate::state::data_dir;

/// Hues offered for the colour boost.
pub const BOOST_HUES: [f32; 9] = [0.0, 28.0, 52.0, 100.0, 155.0, 192.0, 222.0, 265.0, 312.0];

pub fn hue_swatch(h: f32) -> Color {
    Color::from_hsl(h, 0.62, 0.62)
}

pub const SNIPPETS: [(&str, &str); 6] = [
    ("Readable width", "body {\n  max-width: 760px !important;\n  margin: 0 auto !important;\n  line-height: 1.6;\n}\n"),
    ("Bigger text", "html { font-size: 118%; }\n"),
    ("Hide images", "img { display: none !important; }\n"),
    ("Rounded", "img, pre, input, button { border-radius: 10px !important; }\n"),
    ("Underline links", "a { text-decoration: underline !important; }\n"),
    ("Hide header", "header, nav { display: none !important; }\n"),
];

pub struct BoostEditor {
    pub site: LineEdit,
    pub css: String,
    /// Cursor in `css`, as a char index.
    pub cur: usize,
    pub focus_code: bool,
    pub tint: Option<f32>,
    pub tint_amt: f32,
    pub font: u8,
    pub existed: bool,
    pub scroll: usize,
}

fn norm_host(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    let with = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    Url::parse(&with).map(|u| u.host).unwrap_or_default().to_lowercase()
}

impl Browser {
    pub fn open_boost_editor(&mut self) {
        let host = self.current_host();
        let existing = self.boosts.get(&host).cloned().unwrap_or_default();
        let css = if host.is_empty() { String::new() } else { std::fs::read_to_string(data_dir().join("boosts").join(format!("{host}.css"))).unwrap_or_default() };
        let existed = !host.is_empty() && (self.boosts.contains_key(&host) || !css.is_empty());
        let n = css.chars().count();
        self.boost_editor = Some(BoostEditor {
            site: LineEdit { text: host.clone(), cursor: host.chars().count(), select_all: false },
            css,
            cur: n,
            focus_code: !host.is_empty(),
            tint: existing.tint,
            tint_amt: if existing.tint_amt > 0.0 { existing.tint_amt } else { 0.6 },
            font: existing.font,
            existed,
            scroll: 0,
        });
        self.boost_panel = false;
        self.cmd = None;
        self.menu = None;
    }

    fn boost_ed_geom(&self) -> (R, R) {
        let w = 640.0f32.min(self.w - 40.0);
        let h = 560.0f32.min(self.h - 40.0);
        let p = R::new((self.w - w) / 2.0, (self.h - h) / 2.0, w, h);
        let code = R::new(p.x + 20.0, p.y + 268.0, p.w - 40.0, p.h - 268.0 - 66.0);
        (p, code)
    }

    pub fn paint_boost_editor(&mut self, cv: &mut Canvas, th: &Theme) {
        let Some(ed) = &self.boost_editor else { return };
        let fonts = self.fonts.clone();
        let (p, code) = self.boost_ed_geom();
        let (mx, my) = self.mouse;
        let ink = Color::rgb(24, 24, 34);
        let soft = Color::rgb(120, 120, 132);
        cv.fill_rect(0.0, 0.0, self.w, self.h, Color::rgba(10, 10, 20, 90));
        self.hits.push((R::new(0.0, 0.0, self.w, self.h), Hit::Overlay));
        cv.shadow(p.x, p.y, p.w, p.h, 18.0, 30.0, Color::rgba(0, 0, 0, 90));
        cv.fill_rrect(p.x, p.y, p.w, p.h, 18.0, Color::rgb(250, 250, 252));
        self.hits.push((p, Hit::Page));

        // header with a live gradient chip in the boost colour
        let chip = match ed.tint { Some(h) => (hue_swatch(h), Color::from_hsl(h + 40.0, 0.6, 0.55)), None => (th.accent, th.stops[1]) };
        cv.gradient_rect(p.x + 20.0, p.y + 18.0, 36.0, 36.0, 10.0, chip.0, chip.1, true);
        icons::draw(cv, Icon::Boost, p.x + 38.0, p.y + 36.0, 18.0, Color::WHITE);
        cv.text_mid(p.x + 68.0, p.y + 16.0, 22.0, if ed.existed { "Edit Boost" } else { "New Boost" }, UI_SEMIBOLD, 16.0, ink);
        cv.text_mid(p.x + 68.0, p.y + 36.0, 18.0, "Restyle a site your way. Applied on every visit.", gfx::SANS, 12.0, soft);
        let cr = R::new(p.x + p.w - 42.0, p.y + 18.0, 26.0, 26.0);
        if cr.contains(mx, my) {
            cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 7.0, Color::rgba(0, 0, 0, 14));
        }
        icons::draw(cv, Icon::Close, cr.x + 13.0, cr.y + 13.0, 10.0, Color::rgb(80, 80, 90));
        self.hits.push((cr, Hit::NewBoostCancel));

        let lx = p.x + 20.0;
        let fx = p.x + 92.0;
        // site
        let sy = p.y + 72.0;
        cv.text_mid(lx, sy, 32.0, "Site", UI_MEDIUM, 13.0, ink);
        let sr = R::new(fx, sy, p.x + p.w - 20.0 - fx, 32.0);
        let sf = !ed.focus_code;
        cv.fill_rrect(sr.x, sr.y, sr.w, sr.h, 9.0, Color::WHITE);
        cv.stroke_rrect(sr.x, sr.y, sr.w, sr.h, 9.0, if sf { 2.0 } else { 1.0 }, if sf { th.accent } else { Color::rgba(0, 0, 0, 40) });
        icons::draw(cv, Icon::Globe, sr.x + 16.0, sr.y + 16.0, 13.0, soft);
        if ed.site.text.is_empty() {
            cv.text_mid(sr.x + 30.0, sr.y, sr.h, "example.com", gfx::SANS, 13.0, Color::rgb(170, 170, 180));
        } else {
            cv.text_mid(sr.x + 30.0, sr.y, sr.h, &ed.site.text, gfx::SANS, 13.0, ink);
        }
        if sf && self.blink_on() {
            let pre: String = ed.site.text.chars().take(ed.site.cursor).collect();
            cv.fill_rect(sr.x + 30.0 + fonts.measure(gfx::SANS, 13.0, &pre), sr.y + 8.0, 1.4, 16.0, th.accent);
        }
        self.hits.push((sr, Hit::NewBoostSite));

        // colour: the Space-theme wheel, to the right of the Color/Font/Quick add rows
        let cy = p.y + 120.0;
        let wr = 64.0;
        let (wcx, wcy) = (p.x + p.w - 20.0 - wr, p.y + 120.0 + wr + 6.0);
        cv.text_mid(lx, cy, 30.0, "Color", UI_MEDIUM, 13.0, ink);
        let off = R::new(fx, cy + 1.0, 64.0, 28.0);
        let on = R::new(fx + 70.0, cy + 1.0, 110.0, 28.0);
        let tinted = ed.tint.is_some();
        for (r, lbl, sel, hh) in [(off, "Off", !tinted, -1i16), (on, "Tint", tinted, 6)] {
            cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, if sel { ink } else if r.contains(mx, my) { Color::rgba(0, 0, 0, 20) } else { Color::rgba(0, 0, 0, 9) });
            let mut tx = r.x + 12.0;
            if hh >= 0 {
                let c = ed.tint.map(hue_swatch).unwrap_or(Color::rgb(170, 170, 180));
                cv.circle(r.x + 18.0, r.y + 14.0, 7.0, c);
                tx = r.x + 32.0;
            }
            let label = if hh >= 0 && tinted { format!("Tint {:.0}%", ed.tint_amt * 100.0) } else { lbl.to_string() };
            cv.text_mid(tx, r.y, r.h, &label, UI_MEDIUM, 12.5, if sel { Color::WHITE } else { ink });
            self.hits.push((r, Hit::NewBoostHue(hh)));
        }
        let tint = ed.tint.map(|h| (h, ed.tint_amt));
        self.paint_tint_wheel(cv, wcx, wcy, wr, tint);
        self.boost_ed_wheel = (wcx, wcy, wr);
        self.hits.push((R::new(wcx - wr - 6.0, wcy - wr - 6.0, wr * 2.0 + 12.0, wr * 2.0 + 12.0), Hit::BoostWheel(true)));
        let ed = self.boost_editor.as_ref().unwrap();
        let right_edge = wcx - wr - 16.0;

        // font
        let fy = p.y + 164.0;
        cv.text_mid(lx, fy, 30.0, "Font", UI_MEDIUM, 13.0, ink);
        let names = ["Site default", "Sans", "Serif", "Mono"];
        let mut bx = fx;
        for (i, n) in names.iter().enumerate() {
            let fid = [UI_MEDIUM, gfx::SANS, gfx::SERIF, gfx::MONO][i];
            let bw = fonts.measure(fid, 12.5, n) + 24.0;
            let r = R::new(bx, fy + 1.0, bw, 28.0);
            let sel = ed.font == i as u8;
            cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, if sel { ink } else if r.contains(mx, my) { Color::rgba(0, 0, 0, 20) } else { Color::rgba(0, 0, 0, 9) });
            cv.text_mid(r.x + 12.0, r.y, r.h, n, fid, 12.5, if sel { Color::WHITE } else { ink });
            self.hits.push((r, Hit::NewBoostFont(i as u8)));
            bx += bw + 6.0;
        }

        // snippets
        let qy = p.y + 208.0;
        cv.text_mid(lx, qy, 30.0, "Quick add", UI_MEDIUM, 13.0, ink);
        let mut bx = fx;
        let mut by = qy + 1.0;
        for (i, (n, _)) in SNIPPETS.iter().enumerate() {
            let bw = fonts.measure(gfx::SANS, 12.0, n) + 30.0;
            if bx + bw > right_edge {
                bx = fx;
                by += 32.0;
            }
            if by > qy + 40.0 {
                break;
            }
            let r = R::new(bx, by, bw, 26.0);
            cv.fill_rrect(r.x, r.y, r.w, r.h, 13.0, if r.contains(mx, my) { th.accent.with_alpha(0.22) } else { th.accent.with_alpha(0.1) });
            cv.text_mid(r.x + 10.0, r.y, r.h, "+", UI_SEMIBOLD, 13.0, th.accent);
            cv.text_mid(r.x + 22.0, r.y, r.h, n, gfx::SANS, 12.0, ink);
            self.hits.push((r, Hit::NewBoostSnippet(i)));
            bx += bw + 6.0;
        }

        // code editor
        let ed = self.boost_editor.as_ref().unwrap();
        cv.fill_rrect(code.x, code.y, code.w, code.h, 12.0, Color::rgb(28, 28, 36));
        if ed.focus_code {
            cv.stroke_rrect(code.x, code.y, code.w, code.h, 12.0, 2.0, th.accent);
        }
        self.hits.push((code, Hit::NewBoostCode));
        let lh = 18.0;
        let fs = 12.5;
        let cw = fonts.measure(gfx::MONO, fs, "M");
        let gutter = 36.0;
        let rows = ((code.h - 20.0) / lh).floor().max(1.0) as usize;
        let lines: Vec<&str> = ed.css.split('\n').collect();
        let pre: String = ed.css.chars().take(ed.cur).collect();
        let cl = pre.matches('\n').count();
        let cc = pre.rsplit('\n').next().map(|s| s.chars().count()).unwrap_or(0);
        let mut scroll = ed.scroll;
        if cl < scroll {
            scroll = cl;
        }
        if cl >= scroll + rows {
            scroll = cl + 1 - rows;
        }
        if ed.css.is_empty() {
            cv.text_mid(code.x + gutter + 10.0, code.y + 10.0, lh, "/* Custom CSS for this site, e.g.  body { background: #fef6e4; } */", gfx::MONO, fs, Color::rgb(110, 110, 130));
        }
        for (row, li) in (scroll..lines.len().min(scroll + rows)).enumerate() {
            let y = code.y + 10.0 + row as f32 * lh;
            let n = format!("{}", li + 1);
            let nw = fonts.measure(gfx::MONO, 11.0, &n);
            cv.text_mid(code.x + gutter - 8.0 - nw, y, lh, &n, gfx::MONO, 11.0, Color::rgb(90, 90, 110));
            if !lines[li].is_empty() || !ed.css.is_empty() {
                paint_css_line(cv, code.x + gutter + 10.0, y, lh, lines[li], fs, code.w - gutter - 20.0);
            }
        }
        if ed.focus_code && self.blink_on() && cl >= scroll && cl < scroll + rows {
            cv.fill_rect(code.x + gutter + 10.0 + cc as f32 * cw, code.y + 11.0 + (cl - scroll) as f32 * lh, 1.6, lh - 2.0, Color::rgb(240, 240, 255));
        }
        if let Some(e) = &mut self.boost_editor {
            e.scroll = scroll;
        }

        // footer
        let fy = p.y + p.h - 50.0;
        let ed = self.boost_editor.as_ref().unwrap();
        let file = format!("boosts/{}.css", if ed.site.text.is_empty() { "<site>".to_string() } else { norm_host(&ed.site.text) });
        cv.text_mid(lx, fy, 34.0, &fonts.ellipsize(gfx::SANS, 11.5, &format!("Saved as {file} · Ctrl+Enter to save"), p.w - 300.0), gfx::SANS, 11.5, soft);
        let save = R::new(p.x + p.w - 20.0 - 130.0, fy, 130.0, 34.0);
        let cancel = R::new(save.x - 96.0, fy, 88.0, 34.0);
        let can_save = !norm_host(&ed.site.text).is_empty();
        cv.fill_rrect(cancel.x, cancel.y, cancel.w, cancel.h, 10.0, if cancel.contains(mx, my) { Color::rgba(0, 0, 0, 22) } else { Color::rgba(0, 0, 0, 10) });
        let tw = fonts.measure(UI_SEMIBOLD, 13.0, "Cancel");
        cv.text_mid(cancel.x + (cancel.w - tw) / 2.0, cancel.y, cancel.h, "Cancel", UI_SEMIBOLD, 13.0, ink);
        self.hits.push((cancel, Hit::NewBoostCancel));
        let lbl = if ed.existed { "Save Boost" } else { "Create Boost" };
        cv.fill_rrect(save.x, save.y, save.w, save.h, 10.0, if !can_save { Color::rgb(200, 200, 208) } else if save.contains(mx, my) { th.accent.mix(Color::BLACK, 0.12) } else { th.accent });
        let tw = fonts.measure(UI_SEMIBOLD, 13.0, lbl);
        cv.text_mid(save.x + (save.w - tw) / 2.0, save.y, save.h, lbl, UI_SEMIBOLD, 13.0, Color::WHITE);
        if can_save {
            self.hits.push((save, Hit::NewBoostSave));
        }
    }

    fn blink_on(&self) -> bool {
        (self.started.elapsed().as_secs_f32() * 2.0) as i32 % 2 == 0
    }

    /// Mouse down while the editor is open. Always consumes the click.
    pub fn boost_ed_down(&mut self, hit: Option<Hit>, x: f32, y: f32) {
        let (_, code) = self.boost_ed_geom();
        let cw = self.fonts.measure(gfx::MONO, 12.5, "M");
        let Some(ed) = &mut self.boost_editor else { return };
        match hit {
            Some(Hit::NewBoostSite) => {
                ed.focus_code = false;
                ed.site.select_all = false;
            }
            Some(Hit::NewBoostCode) => {
                ed.focus_code = true;
                let row = ((y - code.y - 10.0) / 18.0).floor().max(0.0) as usize + ed.scroll;
                let col = ((x - code.x - 46.0) / cw).round().max(0.0) as usize;
                let lines: Vec<&str> = ed.css.split('\n').collect();
                let row = row.min(lines.len().saturating_sub(1));
                let mut idx = 0;
                for l in &lines[..row] {
                    idx += l.chars().count() + 1;
                }
                idx += col.min(lines.get(row).map(|l| l.chars().count()).unwrap_or(0));
                ed.cur = idx;
            }
            Some(Hit::NewBoostHue(i)) => {
                ed.tint = if i < 0 { None } else { Some(ed.tint.unwrap_or(BOOST_HUES[i as usize])) };
                self.boost_ed_preview();
            }
            Some(Hit::BoostWheel(true)) => {
                self.theme_drag = Some(ThemeDrag::TintWheel(true));
                let (cx, cy, r) = self.boost_ed_wheel;
                let (dx, dy) = (x - cx, y - cy);
                self.boost_ed_set_tint(dy.atan2(dx).to_degrees().rem_euclid(360.0), ((dx * dx + dy * dy).sqrt() / r).clamp(0.08, 1.0));
            }
            Some(Hit::NewBoostAmt) => {
                if ed.tint.is_none() {
                    ed.tint = Some(BOOST_HUES[6]);
                }
                self.theme_drag = Some(ThemeDrag::BoostAmt);
                self.boost_ed_drag(x);
            }
            Some(Hit::NewBoostFont(f)) => {
                ed.font = f;
                self.boost_ed_preview();
            }
            Some(Hit::NewBoostSnippet(i)) => {
                let snip = SNIPPETS[i].1;
                let mut cs: Vec<char> = ed.css.chars().collect();
                let mut at = ed.cur.min(cs.len());
                // snippets go on their own line
                let mut ins: String = snip.to_string();
                if at > 0 && cs[at - 1] != '\n' {
                    ins.insert(0, '\n');
                }
                if at < cs.len() && cs[at] != '\n' {
                    while at < cs.len() && cs[at] != '\n' {
                        at += 1;
                    }
                    ins.insert(0, '\n');
                }
                let n = ins.chars().count();
                cs.splice(at..at, ins.chars());
                ed.css = cs.into_iter().collect();
                ed.cur = at + n;
                ed.focus_code = true;
                self.boost_ed_preview();
            }
            Some(Hit::NewBoostSave) => self.boost_ed_save(),
            Some(Hit::NewBoostCancel) | Some(Hit::Overlay) => self.boost_ed_cancel(),
            _ => {}
        }
    }

    pub fn boost_ed_set_tint(&mut self, hue: f32, amt: f32) {
        if let Some(ed) = &mut self.boost_editor {
            ed.tint = Some(hue);
            ed.tint_amt = amt;
        }
        self.boost_ed_preview();
    }

    pub fn boost_ed_drag(&mut self, x: f32) {
        let (p, _) = self.boost_ed_geom();
        let fx = p.x + 92.0;
        let sx = fx + 36.0 + 9.0 * 34.0 + 10.0;
        let sw = (p.x + p.w - 20.0) - sx;
        if let Some(ed) = &mut self.boost_editor {
            ed.tint_amt = ((x - sx) / sw).clamp(0.05, 1.0);
        }
        self.boost_ed_preview();
    }

    /// Show colour/font changes live on open tabs of the site (not saved until Create).
    fn boost_ed_preview(&mut self) {
        let Some(ed) = &self.boost_editor else { return };
        let host = norm_host(&ed.site.text);
        if host.is_empty() {
            return;
        }
        let (tint, amt, font, css) = (ed.tint, ed.tint_amt, ed.font, ed.css.clone());
        let (vw, _) = self.view_size();
        for id in self.all_tab_ids() {
            if let Some(p) = self.tab_mut(id).and_then(|t| t.page.as_mut()) {
                if p.url.host == host {
                    p.boost.tint = tint.map(|h| (h, amt));
                    p.boost.font = font;
                    p.boost.custom_css = css.clone();
                    p.restyle(vw / p.zoom());
                }
            }
        }
    }

    fn boost_ed_cancel(&mut self) {
        let host = self.boost_editor.as_ref().map(|e| norm_host(&e.site.text)).unwrap_or_default();
        self.boost_editor = None;
        // undo any live preview
        if !host.is_empty() {
            self.apply_boost_host(&host);
        }
    }

    fn boost_ed_save(&mut self) {
        let Some(ed) = self.boost_editor.take() else { return };
        let host = norm_host(&ed.site.text);
        if host.is_empty() {
            self.boost_editor = Some(ed);
            return;
        }
        let dir = data_dir().join("boosts");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{host}.css"));
        if ed.css.trim().is_empty() {
            let _ = std::fs::remove_file(&path);
        } else {
            let _ = std::fs::write(&path, &ed.css);
        }
        let b = self.boosts.entry(host.clone()).or_default();
        b.tint = ed.tint;
        b.tint_amt = ed.tint_amt;
        b.font = ed.font;
        self.apply_boost_host(&host);
        let open = self.all_tab_ids().into_iter().any(|id| self.tab(id).and_then(|t| Url::parse(&t.url)).map(|u| u.host == host).unwrap_or(false));
        if !open {
            self.new_tab(&format!("https://{host}/"));
        }
        self.toast(&format!("Boost {} for {host}", if ed.existed { "saved" } else { "created" }));
        self.dirty_state = true;
    }

    /// Keyboard input while the editor is open. Returns true (always consumes).
    pub fn boost_ed_key(&mut self, k: &K, m: Mods, clip: &mut Option<arboard::Clipboard>) -> bool {
        let Some(ed) = &mut self.boost_editor else { return false };
        match k {
            K::Esc => {
                self.boost_ed_cancel();
                return true;
            }
            K::Enter if m.primary() => {
                self.boost_ed_save();
                return true;
            }
            K::Char('s') if m.primary() => {
                self.boost_ed_save();
                return true;
            }
            _ => {}
        }
        if !ed.focus_code {
            match k {
                K::Enter | K::Tab => ed.focus_code = true,
                _ => {
                    ed.site.key(k, m, clip);
                }
            }
            return true;
        }
        let mut cs: Vec<char> = ed.css.chars().collect();
        let mut cur = ed.cur.min(cs.len());
        let line_start = |cs: &[char], i: usize| cs[..i].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        let line_end = |cs: &[char], i: usize| cs[i..].iter().position(|&c| c == '\n').map(|p| p + i).unwrap_or(cs.len());
        match k {
            K::Left => cur = cur.saturating_sub(1),
            K::Right => cur = (cur + 1).min(cs.len()),
            K::Home => cur = line_start(&cs, cur),
            K::End => cur = line_end(&cs, cur),
            K::Up | K::Down => {
                let ls = line_start(&cs, cur);
                let col = cur - ls;
                if *k == K::Up {
                    if ls > 0 {
                        let pls = line_start(&cs, ls - 1);
                        cur = (pls + col).min(ls - 1);
                    } else {
                        cur = 0;
                    }
                } else {
                    let le = line_end(&cs, cur);
                    if le < cs.len() {
                        let nle = line_end(&cs, le + 1);
                        cur = (le + 1 + col).min(nle);
                    } else {
                        cur = cs.len();
                    }
                }
            }
            K::Back => {
                if cur > 0 {
                    cs.remove(cur - 1);
                    cur -= 1;
                }
            }
            K::Del => {
                if cur < cs.len() {
                    cs.remove(cur);
                }
            }
            K::Tab => {
                cs.splice(cur..cur, "  ".chars());
                cur += 2;
            }
            K::Enter => {
                // keep indentation, indent after '{'
                let ls = line_start(&cs, cur);
                let indent: String = cs[ls..cur].iter().take_while(|c| **c == ' ').collect();
                let extra = if cur > 0 && cs[cur - 1] == '{' { "  " } else { "" };
                let ins = format!("\n{indent}{extra}");
                let n = ins.chars().count();
                cs.splice(cur..cur, ins.chars());
                cur += n;
            }
            K::Char('v') if m.primary() => {
                if let Some(t) = clip.as_mut().and_then(|c| c.get_text().ok()) {
                    let t = t.replace('\r', "");
                    let n = t.chars().count();
                    cs.splice(cur..cur, t.chars());
                    cur += n;
                }
            }
            K::Char('c') if m.primary() => {
                if let Some(c) = clip {
                    let _ = c.set_text(ed.css.clone());
                }
            }
            _ => {}
        }
        ed.css = cs.into_iter().collect();
        ed.cur = cur;
        self.boost_ed_preview();
        true
    }

    pub fn boost_ed_text(&mut self, t: &str) {
        let Some(ed) = &mut self.boost_editor else { return };
        if !ed.focus_code {
            ed.site.insert(t);
            return;
        }
        let mut cs: Vec<char> = ed.css.chars().collect();
        let mut cur = ed.cur.min(cs.len());
        // closing brace on an indented blank line: un-indent it
        if t == "}" {
            let ls = cs[..cur].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
            if cur - ls >= 2 && cs[ls..cur].iter().all(|c| *c == ' ') {
                cs.drain(cur - 2..cur);
                cur -= 2;
            }
        }
        let ins: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
        let n = ins.len();
        cs.splice(cur..cur, ins);
        ed.css = cs.into_iter().collect();
        ed.cur = cur + n;
        self.boost_ed_preview();
    }
}

/// Minimal CSS syntax colouring for one editor line.
fn paint_css_line(cv: &mut Canvas, x: f32, y: f32, lh: f32, line: &str, fs: f32, maxw: f32) {
    let sel = Color::rgb(255, 190, 120);
    let prop = Color::rgb(140, 200, 255);
    let val = Color::rgb(200, 235, 170);
    let punct = Color::rgb(170, 170, 190);
    let comment = Color::rgb(110, 110, 130);
    let cw = cv.fonts.measure(gfx::MONO, fs, "M");
    let t = line.trim_start();
    if t.starts_with("/*") || t.starts_with('*') {
        cv.text_mid(x, y, lh, line, gfx::MONO, fs, comment);
        return;
    }
    // decide colouring by position relative to ':' and braces
    let mut seg = String::new();
    let mut cx = x;
    let mut state = if line.contains(':') && !line.contains('{') { 1 } else { 0 }; // 0 selector, 1 property, 2 value
    let mut flush = |cv: &mut Canvas, seg: &mut String, cx: &mut f32, c: Color| {
        if !seg.is_empty() && *cx < x + maxw {
            cv.text_mid(*cx, y, lh, seg, gfx::MONO, fs, c);
        }
        *cx += seg.chars().count() as f32 * cw;
        seg.clear();
    };
    for ch in line.chars() {
        match ch {
            '{' | '}' | ';' | ':' => {
                let c = [sel, prop, val][state];
                flush(cv, &mut seg, &mut cx, c);
                seg.push(ch);
                flush(cv, &mut seg, &mut cx, punct);
                state = match ch {
                    '{' | ';' => 1,
                    ':' if state == 1 => 2,
                    '}' => 0,
                    _ => state,
                };
            }
            _ => seg.push(ch),
        }
    }
    let c = [sel, prop, val][state];
    flush(cv, &mut seg, &mut cx, c);
}
