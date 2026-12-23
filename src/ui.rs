//! Browser chrome: painting + input handling (immediate-mode with hit regions).

use crate::browser::*;
use crate::engine::layout::{InputKind, R};
use crate::engine::style::Color;
use crate::gfx::{self, Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::icons::{self, Icon};
use crate::net::Url;
use crate::page::Page;
use crate::platform::WinBtn;
use crate::state::{now, ArchS};
use std::time::Instant;
use tiny_skia::Pixmap;

const ROW_H: f32 = 34.0;

fn white(a: u8) -> Color {
    Color::rgba(255, 255, 255, a)
}
fn black(a: u8) -> Color {
    Color::rgba(0, 0, 0, a)
}

impl Browser {
    // ======================= PAINT =======================
    pub fn paint(&mut self, pm: &mut Pixmap) {
        let t0 = std::time::Instant::now();
        self.paint_frame(pm);
        crate::page::timing("frame", t0, (pm.width() * pm.height()) as usize);
    }

    fn paint_frame(&mut self, pm: &mut Pixmap) {
        let fonts = self.fonts.clone();
        self.hits.clear();
        self.rows.clear();
        let th = self.theme();
        // time since the last frame; after an idle spell, count it as one frame
        let now = Instant::now();
        let e = self.last_paint.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(1.0);
        self.dt = if e > 0.12 { 1.0 / 60.0 } else { e };
        self.last_paint = Some(now);
        let mut cv = Canvas::new(pm, &fonts, self.scale);
        if self.grain_tile.is_none() {
            self.grain_tile = Some(gfx::noise_tile());
        }
        if self.setup.is_some() && !self.setup_fading() {
            self.paint_setup(&mut cv, &th);
            if self.setup.is_some() && !self.setup_fading() {
                return;
            }
            self.hits.clear();
        }
        let grain = self.space().grain;
        let tile = self.grain_tile.clone().unwrap();
        // the window background (gradient + grain) only changes with size or theme
        let key = (cv.pm.width(), cv.pm.height(), th.stops, th.nstops, grain.to_bits());
        if self.bg_cache.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            self.bg_cache = Pixmap::new(cv.pm.width(), cv.pm.height()).map(|mut bpm| {
                let mut bcv = Canvas::new(&mut bpm, &fonts, self.scale);
                bcv.stops_rect(0.0, 0.0, self.w, self.h, 0.0, &th.stops[..th.nstops as usize]);
                bcv.grain(&tile, 0.0, 0.0, self.w, self.h, 0.0, grain);
                (key, bpm)
            });
        }
        if let Some((_, bpm)) = &self.bg_cache {
            cv.pm.data_mut().copy_from_slice(bpm.data());
        }
        self.paint_panes(&mut cv, &th);
        if self.sidebar_visible {
            self.paint_sidebar(&mut cv, &th, 0.0, false);
        } else {
            // (-1, -1) means the mouse left the window (or went onto a web page)
            let inside = self.mouse.0 >= 0.0;
            let target = if inside && (self.mouse.0 < 10.0 || (self.sidebar_reveal > 0.5 && self.mouse.0 < self.sidebar_w + 10.0)) || self.drag.is_some() { 1.0 } else { 0.0 };
            self.sidebar_reveal += (target - self.sidebar_reveal) * self.ease(0.35);
            if (self.sidebar_reveal - target).abs() < 0.005 {
                self.sidebar_reveal = target;
            }
            if self.sidebar_reveal > 0.02 {
                let off = -(1.0 - self.sidebar_reveal) * (self.sidebar_w + 20.0);
                // shadow, gradient and grain only change with size and theme: draw them once
                let pad = 30.0;
                let key = ((self.sidebar_w * self.scale) as u32, (self.h * self.scale) as u32, th.stops, th.nstops, grain.to_bits(), self.scale.to_bits());
                if self.side_cache.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
                    let (pw, ph) = (((self.sidebar_w + pad * 2.0) * self.scale).ceil() as u32, ((self.h - 12.0 + pad * 2.0) * self.scale).ceil() as u32);
                    self.side_cache = Pixmap::new(pw, ph).map(|mut spm| {
                        let mut scv = Canvas::new(&mut spm, &fonts, self.scale);
                        scv.shadow(pad, pad, self.sidebar_w, self.h - 12.0, 12.0, 18.0, black(60));
                        scv.stops_rect(pad, pad, self.sidebar_w, self.h - 12.0, 12.0, &th.stops[..th.nstops as usize]);
                        scv.grain(&tile, pad, pad, self.sidebar_w, self.h - 12.0, 12.0, grain);
                        (key, spm)
                    });
                }
                if let Some((_, spm)) = &self.side_cache {
                    cv.blit(spm, off + 6.0 - pad, 6.0 - pad, 1.0);
                }
                self.paint_sidebar(&mut cv, &th, off + 6.0, true);
            }
        }
        self.paint_right_btns(&mut cv, &th);
        if self.boost_panel {
            self.paint_boost_panel(&mut cv, &th);
        }
        if self.theme_picker {
            self.paint_theme_picker(&mut cv, &th);
        }
        if self.peek.is_some() {
            self.paint_peek(&mut cv, &th);
        }
        if self.cmd.is_some() {
            self.paint_cmd(&mut cv, &th);
        }
        self.paint_perm_layers(&mut cv, &th);
        if self.note_editor.is_some() {
            self.paint_note_editor(&mut cv, &th);
        }
        if self.boost_editor.is_some() {
            self.paint_boost_editor(&mut cv, &th);
        }
        if self.menu.is_some() {
            self.paint_menu(&mut cv);
        }
        if let Some(d) = &self.drag {
            if let (true, Some(DropTarget::SplitSide(left))) = (d.active, d.drop) {
                // show where the tab will open
                let (cx, cy, cw, ch) = self.content_rect();
                let hw = (cw - 8.0) / 2.0;
                let x = if left { cx } else { cx + cw - hw };
                let a = th.accent;
                cv.fill_rrect(x + 6.0, cy + 6.0, hw - 12.0, ch - 12.0, 10.0, Color::rgba(a.r, a.g, a.b, 46));
                cv.stroke_rrect(x + 6.0, cy + 6.0, hw - 12.0, ch - 12.0, 10.0, 2.0, Color::rgba(a.r, a.g, a.b, 200));
                let msg = if left { "Split left" } else { "Split right" };
                let tw = fonts.measure(UI_MEDIUM, 14.0, msg) + 28.0;
                let (lx, ly) = (x + (hw - tw) / 2.0, cy + ch / 2.0 - 17.0);
                cv.fill_rrect(lx, ly, tw, 34.0, 17.0, Color::rgba(a.r, a.g, a.b, 230));
                cv.text_mid(lx + 14.0, ly, 34.0, msg, UI_MEDIUM, 14.0, Color::WHITE);
            }
        }
        if let Some(d) = &self.drag {
            if d.active {
                let (mx, my) = self.mouse;
                let lw = fonts.measure(UI_MEDIUM, 13.0, &d.label).min(200.0) + 24.0;
                cv.shadow(mx + 8.0, my - 14.0, lw, 28.0, 8.0, 10.0, black(50));
                cv.fill_rrect(mx + 8.0, my - 14.0, lw, 28.0, 8.0, white(240));
                let lbl = fonts.ellipsize(UI_MEDIUM, 13.0, &d.label, 200.0);
                cv.text_mid(mx + 20.0, my - 14.0, 28.0, &lbl, UI_MEDIUM, 13.0, Color::rgb(30, 30, 40));
            }
        }
        if let Some((msg, t)) = &self.toast {
            let el = t.elapsed().as_secs_f32();
            if el < 3.2 {
                let a = if el > 2.8 { (3.2 - el) / 0.4 } else { (el / 0.15).min(1.0) };
                let tw = fonts.measure(UI_MEDIUM, 13.0, msg) + 32.0;
                let (x0, _, w, _) = self.content_rect();
                let x = x0 + (w - tw) / 2.0;
                let y = self.h - 64.0 + (1.0 - a) * 12.0;
                cv.shadow(x, y, tw, 36.0, 18.0, 12.0, black((60.0 * a) as u8));
                cv.fill_rrect(x, y, tw, 36.0, 18.0, Color::rgba(28, 28, 34, (235.0 * a) as u8));
                cv.text_mid(x + 16.0, y, 36.0, msg, UI_MEDIUM, 13.0, white((255.0 * a) as u8));
            } else {
                self.toast = None;
            }
        }
        if self.setup.is_some() {
            self.paint_setup(&mut cv, &th);
        }
    }

    fn paint_panes(&mut self, cv: &mut Canvas, th: &Theme) {
        let had_fish = self.fish_at.take().is_some();
        self.paint_panes_inner(cv, th);
        if had_fish && self.fish_at.is_none() {
            if let Some(g) = &mut self.fishing {
                g.hidden();
            }
            self.fish_grab = false;
            self.fish_keys.clear();
        }
    }

    fn paint_panes_inner(&mut self, cv: &mut Canvas, th: &Theme) {
        let panes = self.pane_rects();
        let split = self.space().split.is_some();
        let fonts = self.fonts.clone();
        for (pi, (r, tid, focused)) in panes.iter().enumerate() {
            let (r, tid, focused) = (*r, *tid, *focused);
            cv.shadow_ring(r.x, r.y, r.w, r.h, 10.0, 10.0, black(if th.dark { 70 } else { 28 }));
            self.hits.push((r, if split { Hit::Pane(pi == 1) } else { Hit::Page }));
            let hover_link = self.hover_link.clone();
            let mouse_in = r.contains(self.mouse.0, self.mouse.1);
            let Some(id) = tid else {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, if th.dark { Color::rgb(30, 30, 36) } else { white(235) });
                cv.text_mid(r.x, r.y + r.h / 2.0 - 20.0, 40.0, "", UI_MEDIUM, 14.0, th.sub);
                let msg = crate::platform::keys("No tab open — press Ctrl+T to start");
                let tw = fonts.measure(UI_MEDIUM, 15.0, &msg);
                cv.text_mid(r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0 - 20.0, 40.0, &msg, UI_MEDIUM, 15.0, Color::rgb(120, 120, 130));
                continue;
            };
            let scale = self.scale;
            let mut pm_slot = if pi == 0 { self.page_pm.take() } else { self.page_pm2.take() };
            let need = ((r.w * scale).round() as u32, (r.h * scale).round() as u32);
            if pm_slot.as_ref().map(|p| (p.width(), p.height()) != need).unwrap_or(true) {
                pm_slot = Pixmap::new(need.0.max(1), need.1.max(1));
            }
            let mut loading = false;
            let mut progress_t = 0.0;
            let fish_url = self.tab(id).map(|t| t.url.clone()).filter(|u| Browser::is_fishing(u));
            if let (Some(pm), Some(fu)) = (pm_slot.as_mut(), fish_url) {
                // Drift Fishing draws itself straight into the tab
                let g = self.fishing.get_or_insert_with(crate::fishing::Game::new);
                if self.fish_url != fu {
                    let u = Url::parse(&fu);
                    let q = |k: &str| u.as_ref().and_then(|u| crate::internal::q_param(u, k));
                    g.set_context(q("from"), q("err"));
                    self.fish_url = fu;
                }
                g.frame(pm);
                self.fish_at = Some((id, r));
                cv.blit_rounded(pm, r.x, r.y, 10.0);
            } else if let Some((f, (l, pt))) = self
                .tab(id)
                .and_then(|t| t.page.as_ref())
                .filter(|p| p.web)
                .and_then(|p| self.web_frames.get(&p.id).map(|f| (f.clone(), (p.loading, p.progress))))
                .filter(|(f, _)| (f.width(), f.height()) == need)
            {
                // a web page whose frame fits the slot: straight onto the window
                loading = l;
                progress_t = pt;
                cv.blit_rounded_opaque(&f, r.x, r.y, 10.0);
            } else if let Some(pm) = pm_slot.as_mut() {
                let mut opaque = false;
                let frame = self.tab(id).and_then(|t| t.page.as_ref()).filter(|p| p.web).and_then(|p| self.web_frames.get(&p.id).cloned());
                if let Some(t) = self.tab_mut(id) {
                    if let Some(p) = &mut t.page {
                        p.ensure_layout(r.w, r.h, &fonts);
                        p.clamp_scroll(r.h);
                        p.animate();
                        let mut pcv = Canvas::new(pm, &fonts, scale);
                        pcv.clear(p.bg());
                        p.paint(&mut pcv, r.h, if mouse_in { hover_link.as_deref() } else { None });
                        if p.web {
                            pcv.clear(Color::WHITE);
                            if let Some(f) = &frame {
                                pcv.blit(f, 0.0, 0.0, 1.0);
                            }
                        }
                        if p.layout.is_none() && !p.web {
                            pcv.clear(Color::WHITE);
                        }
                        // scrollbar
                        let ch = p.content_height();
                        if ch > r.h + 1.0 {
                            let bh = (r.h / ch * r.h).max(30.0);
                            let by = p.scroll / (ch - r.h) * (r.h - bh);
                            pcv.fill_rrect(r.w - 7.0, by + 2.0, 4.0, bh - 4.0, 2.0, black(70));
                        }
                        loading = p.loading;
                        progress_t = p.progress;
                        opaque = p.web || p.layout.is_none() || p.bg().a == 255;
                    } else {
                        let mut pcv = Canvas::new(pm, &fonts, scale);
                        pcv.clear(Color::WHITE);
                        opaque = true;
                    }
                }
                // the page was painted over an opaque fill: copy rows straight across
                if opaque {
                    cv.blit_rounded_opaque(pm, r.x, r.y, 10.0);
                } else {
                    cv.blit_rounded(pm, r.x, r.y, 10.0);
                }
            }
            if pi == 0 { self.page_pm = pm_slot } else { self.page_pm2 = pm_slot }
            let info = self.tab(id).and_then(|t| t.page.as_ref()).and_then(Browser::web_info);
            if info.is_some() && self.peek.is_none() {
                self.web_slot(None, info, r);
            }
            if split && focused {
                cv.stroke_rrect(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0, 12.0, 2.0, th.accent);
            }
            if loading {
                let el = self.started.elapsed().as_secs_f32();
                let p = (progress_t + (el * 1.3).sin().abs() * 0.15).min(0.95);
                cv.fill_rrect(r.x + 6.0, r.y + 2.0, (r.w - 12.0) * p, 3.0, 1.5, th.accent);
            }
            if mouse_in {
                if let Some(l) = &hover_link {
                    let txt = fonts.ellipsize(gfx::SANS, 12.0, l, r.w * 0.6);
                    let tw = fonts.measure(gfx::SANS, 12.0, &txt) + 20.0;
                    cv.fill_rrect(r.x + 8.0, r.y + r.h - 32.0, tw, 24.0, 8.0, Color::rgba(30, 30, 36, 225));
                    cv.text_mid(r.x + 18.0, r.y + r.h - 32.0, 24.0, &txt, gfx::SANS, 12.0, white(240));
                }
            }
            if focused && self.find.is_some() && self.peek.is_none() {
                self.paint_find(cv, r);
            }
            if focused && self.zap_mode && self.peek.is_none() {
                if let Some(z) = self.zap_hover {
                    cv.fill_rect(r.x + z.x, r.y + z.y, z.w, z.h, Color::rgba(255, 60, 60, 60));
                    cv.stroke_rrect(r.x + z.x, r.y + z.y, z.w, z.h, 2.0, 2.0, Color::rgb(230, 40, 40));
                }
                let msg = "Zap mode — click anything to hide it";
                let tw = fonts.measure(UI_MEDIUM, 13.0, msg) + 110.0;
                let bx = r.x + (r.w - tw) / 2.0;
                cv.shadow(bx, r.y + 14.0, tw, 38.0, 19.0, 10.0, black(50));
                cv.fill_rrect(bx, r.y + 14.0, tw, 38.0, 19.0, Color::rgb(30, 30, 38));
                icons::draw(cv, Icon::Zap, bx + 22.0, r.y + 33.0, 16.0, Color::rgb(255, 210, 80));
                cv.text_mid(bx + 38.0, r.y + 14.0, 38.0, msg, UI_MEDIUM, 13.0, white(240));
                let dr = R::new(bx + tw - 66.0, r.y + 20.0, 56.0, 26.0);
                cv.fill_rrect(dr.x, dr.y, dr.w, dr.h, 13.0, white(230));
                cv.text_mid(dr.x + 12.0, dr.y, dr.h, "Done", UI_SEMIBOLD, 13.0, Color::rgb(30, 30, 38));
                self.hits.push((dr, Hit::ZapDone));
            }
        }
        if split {
            let (a, b) = (panes[0].0, panes[1].0);
            let dr = R::new(a.x + a.w, a.y, b.x - a.x - a.w, a.h);
            if dr.contains(self.mouse.0, self.mouse.1) || self.resizing_split {
                cv.fill_rrect(dr.x + dr.w / 2.0 - 2.0, dr.y + dr.h / 2.0 - 24.0, 4.0, 48.0, 2.0, th.sub);
            }
            self.hits.push((dr, Hit::SplitDivider));
        }
    }

    fn paint_find(&mut self, cv: &mut Canvas, r: R) {
        let fonts = self.fonts.clone();
        let Some(ed) = self.find.clone() else { return };
        let w = 330.0;
        let x = r.x + r.w - w - 14.0;
        let y = r.y + 12.0;
        cv.shadow(x, y, w, 40.0, 10.0, 12.0, black(45));
        cv.fill_rrect(x, y, w, 40.0, 10.0, white(250));
        icons::draw(cv, Icon::Search, x + 18.0, y + 20.0, 14.0, Color::rgb(120, 120, 130));
        let shown = if ed.text.is_empty() { "Find in page".to_string() } else { ed.text.clone() };
        let col = if ed.text.is_empty() { Color::rgb(150, 150, 160) } else { Color::rgb(25, 25, 35) };
        let tw = cv.text_mid(x + 34.0, y, 40.0, &fonts.ellipsize(UI_MEDIUM, 14.0, &shown, 170.0), UI_MEDIUM, 14.0, col);
        if ed.select_all && !ed.text.is_empty() {
            cv.fill_rect(x + 34.0, y + 10.0, tw, 20.0, Color::rgba(60, 120, 255, 60));
        }
        let cx = x + 34.0 + fonts.measure(UI_MEDIUM, 14.0, &ed.text.chars().take(ed.cursor).collect::<String>()).min(170.0);
        if !ed.select_all {
            cv.fill_rect(cx, y + 11.0, 1.5, 18.0, Color::rgb(40, 100, 255));
        }
        let (n, i) = self.active_tab().and_then(|t| t.page.as_ref()).map(|p| (p.find.len(), p.find_idx)).unwrap_or((0, 0));
        let count = if ed.text.is_empty() { String::new() } else if n == 0 { "0/0".into() } else { format!("{}/{}", i + 1, n) };
        cv.text_mid(x + w - 118.0, y, 40.0, &count, gfx::SANS, 12.0, Color::rgb(120, 120, 130));
        for (k, (ic, hit)) in [(Icon::ChevronDown, Hit::FindPrev), (Icon::ChevronDown, Hit::FindNext), (Icon::Close, Hit::FindClose)].into_iter().enumerate() {
            let bx = x + w - 76.0 + k as f32 * 24.0;
            let br = R::new(bx - 10.0, y + 8.0, 22.0, 24.0);
            if br.contains(self.mouse.0, self.mouse.1) {
                cv.fill_rrect(br.x, br.y, br.w, br.h, 6.0, black(15));
            }
            if k == 0 {
                icons::draw(cv, Icon::ChevronDown, bx + 1.0, y + 20.0, 14.0, Color::rgb(80, 80, 90));
                // rotate visually by drawing an up chevron
            }
            match k {
                0 => {
                    cv.fill_rect(bx - 8.0, y + 12.0, 18.0, 16.0, if br.contains(self.mouse.0, self.mouse.1) { Color::rgb(240, 240, 242) } else { white(250) });
                    cv.polyline(&[(bx - 3.5, y + 22.0), (bx + 1.0, y + 17.5), (bx + 5.5, y + 22.0)], 1.6, Color::rgb(80, 80, 90));
                }
                _ => icons::draw(cv, ic, bx + 1.0, y + 20.0, if k == 2 { 11.0 } else { 14.0 }, Color::rgb(80, 80, 90)),
            }
            self.hits.push((br, hit));
        }
    }

    fn favicon(&self, cv: &mut Canvas, tab_icon: Option<&Pixmap>, title: &str, url: &str, cx: f32, cy: f32, size: f32, th: &Theme, loading: bool) {
        if loading {
            let el = self.started.elapsed().as_secs_f32() * 6.0;
            let mut pts = vec![];
            for i in 0..=12 {
                let a = el + i as f32 / 12.0 * 4.2;
                pts.push((cx + a.cos() * size * 0.38, cy + a.sin() * size * 0.38));
            }
            cv.polyline(&pts, 1.8, th.accent);
            return;
        }
        if let Some(img) = tab_icon {
            cv.image(img, cx - size / 2.0, cy - size / 2.0, size, size);
            return;
        }
        if url.starts_with("drift://") {
            let ic = match url {
                u if u.starts_with("drift://library") => Icon::Library,
                u if u.starts_with("drift://shortcuts") => Icon::Keyboard,
                u if u.starts_with("drift://about") => Icon::Info,
                u if u.starts_with("drift://settings") || u.starts_with("drift://permissions") => Icon::Cog,
                _ => Icon::Star,
            };
            cv.fill_rrect(cx - size / 2.0, cy - size / 2.0, size, size, size * 0.28, th.accent);
            icons::draw(cv, ic, cx, cy, size * 0.62, Color::WHITE);
            return;
        }
        let host = Url::parse(url).map(|u| u.host).unwrap_or_default();
        let letter = host.trim_start_matches("www.").chars().next().or(title.chars().next()).unwrap_or('•').to_ascii_uppercase();
        let hue = host.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 360;
        cv.fill_rrect(cx - size / 2.0, cy - size / 2.0, size, size, size * 0.28, Color::from_hsl(hue as f32, 0.55, 0.52));
        let s = letter.to_string();
        let lw = self.fonts.measure(UI_SEMIBOLD, size * 0.62, &s);
        cv.text_mid(cx - lw / 2.0, cy - size / 2.0, size, &s, UI_SEMIBOLD, size * 0.62, Color::WHITE);
    }

    fn icon_button(&mut self, cv: &mut Canvas, icon: Icon, cx: f32, cy: f32, hit: Hit, th: &Theme, enabled: bool) {
        let r = R::new(cx - 13.0, cy - 13.0, 26.0, 26.0);
        if enabled && r.contains(self.mouse.0, self.mouse.1) {
            cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, th.hover);
        }
        let c = if enabled { th.text } else { th.sub.with_alpha(0.6) };
        icons::draw(cv, icon, cx, cy, 15.0, c);
        self.hits.push((r, hit));
    }

    fn paint_sidebar(&mut self, cv: &mut Canvas, th: &Theme, x0: f32, floating: bool) {
        let fonts = self.fonts.clone();
        let sw = self.sidebar_w;
        let h = if floating { self.h - 6.0 } else { self.h };
        let top = if floating { 6.0 } else { 0.0 };
        // drag region
        self.hits.push((R::new(x0, top, sw, 40.0), Hit::DragArea));
        if self.drawn_buttons() && !self.win_btns.left.is_empty() {
            // the system puts its buttons on the left: same spot as macOS traffic lights
            let btns = self.win_btns.left.clone();
            self.paint_win_btns(cv, th, &btns, x0 + 10.0, top + 20.0);
        }
        let can_back = self.active_tab().map(|t| !t.back.is_empty()).unwrap_or(false) || self.peek.as_ref().map(|p| !p.back.is_empty()).unwrap_or(false);
        let can_fwd = self.active_tab().map(|t| !t.fwd.is_empty()).unwrap_or(false);
        let loading = self.active_tab().map(|t| t.loading()).unwrap_or(false);
        // the toolbar sits at the left, after any window buttons there (as in Zen)
        let mut bx = x0 + 22.0;
        if self.drawn_buttons() && !self.win_btns.left.is_empty() {
            bx += self.win_btns.left.len() as f32 * self.btn_w() + 8.0;
        } else if crate::platform::MAC && !self.decorations {
            bx += 62.0; // the traffic lights
        }
        self.icon_button(cv, Icon::Dots, bx, top + 20.0, Hit::MainMenu, th, true);
        self.icon_button(cv, Icon::Sidebar, bx + 28.0, top + 20.0, Hit::ToggleSidebar, th, true);
        self.icon_button(cv, Icon::Back, bx + 56.0, top + 20.0, Hit::Back, th, can_back);
        self.icon_button(cv, Icon::Forward, bx + 82.0, top + 20.0, Hit::Fwd, th, can_fwd);
        self.icon_button(cv, if loading { Icon::Stop } else { Icon::Reload }, bx + 108.0, top + 20.0, Hit::Reload, th, true);

        // the Library slides in from the right over the tabs, as in Arc, and back out
        let target = if self.library.is_some() { 1.0 } else { 0.0 };
        self.lib_anim += (target - self.lib_anim) * self.ease(0.28);
        if (self.lib_anim - target).abs() < 0.002 {
            self.lib_anim = target;
        }
        if self.lib_anim >= 1.0 {
            self.paint_library_rail(cv, th, x0, top, h, sw);
            if !floating {
                self.hits.push((R::new(sw - 4.0, 40.0, 8.0, self.h - 90.0), Hit::SidebarEdge));
            }
            return;
        }
        if self.lib_anim > 0.0 {
            let a = self.lib_anim;
            let (pw, ph) = (cv.pm.width(), cv.pm.height());
            if let Some(mut off) = Pixmap::new(pw, ph) {
                let (n_hits, n_rows) = (self.hits.len(), self.rows.len());
                {
                    let mut ocv = Canvas::new(&mut off, &fonts, self.scale);
                    self.paint_sidebar_body(&mut ocv, th, x0 - a * sw, floating);
                    self.paint_library_rail(&mut ocv, th, x0 + (1.0 - a) * sw, top, h, sw);
                }
                // nothing is clickable mid-slide; keep only what's inside the sidebar
                self.hits.truncate(n_hits);
                self.rows.truncate(n_rows);
                let (l, r) = (((x0 * self.scale).max(0.0) as usize).min(pw as usize), (((x0 + sw) * self.scale).ceil().max(0.0) as usize).min(pw as usize));
                let stride = pw as usize * 4;
                let data = off.data_mut();
                for row in data.chunks_mut(stride) {
                    row[..l * 4].fill(0);
                    row[r * 4..].fill(0);
                }
                cv.blit(&off, 0.0, 0.0, 1.0);
            }
            return;
        }
        self.paint_sidebar_body(cv, th, x0, floating);
    }

    /// The sidebar below its toolbar: address, favourites, the space's tabs, bottom bar.
    fn paint_sidebar_body(&mut self, cv: &mut Canvas, th: &Theme, x0: f32, floating: bool) {
        let fonts = self.fonts.clone();
        let sw = self.sidebar_w;
        let h = if floating { self.h - 6.0 } else { self.h };
        let top = if floating { 6.0 } else { 0.0 };
        let (mx, my) = self.mouse;

        // URL pill
        let pr = R::new(x0 + 10.0, top + 44.0, sw - 20.0, 36.0);
        let hov = pr.contains(mx, my);
        cv.fill_rrect(pr.x, pr.y, pr.w, pr.h, 10.0, if th.dark { white(if hov { 26 } else { 16 }) } else { white(if hov { 150 } else { 110 }) });
        let (url_txt, boosted) = if let Some(t) = self.active_tab() {
            let u = Url::parse(&t.url);
            let host = self.current_host();
            let b = self.boosts.get(&host).map(|b| b.night || b.font != 0 || !b.zaps.is_empty() || b.reader || (b.zoom > 0.0 && b.zoom != 1.0)).unwrap_or(false);
            (u.map(|u| if u.host.is_empty() { t.url.clone() } else { u.host.trim_start_matches("www.").to_string() }).unwrap_or(t.url.clone()), b)
        } else {
            ("Search or enter URL…".into(), false)
        };
        let txt = fonts.ellipsize(UI_MEDIUM, 13.0, &url_txt, pr.w - 76.0);
        cv.text_mid(pr.x + 14.0, pr.y, pr.h, &txt, UI_MEDIUM, 13.0, th.text);
        self.hits.push((pr, Hit::UrlPill));
        let brr = R::new(pr.x + pr.w - 32.0, pr.y + 5.0, 26.0, 26.0);
        if brr.contains(mx, my) || boosted {
            if brr.contains(mx, my) {
                cv.fill_rrect(brr.x, brr.y, brr.w, brr.h, 7.0, th.hover);
            }
            icons::draw(cv, Icon::Boost, brr.x + 13.0, brr.y + 13.0, 14.0, if boosted { th.accent } else { th.sub });
        } else if self.split_icon_needed() {
            icons::draw(cv, Icon::Split, brr.x + 13.0, brr.y + 13.0, 14.0, th.sub);
        }
        self.hits.push((brr, Hit::BoostPill));
        if self.active_tab().is_some() {
            self.paint_perm_indicator(cv, th, R::new(brr.x - 28.0, brr.y, 26.0, 26.0), hov);
        }

        // favorites grid
        let mut y = top + 92.0;
        let cols = if sw < 215.0 { 3 } else { 4 };
        let gap = 8.0;
        let tw = (sw - 20.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let th_ = 48.0;
        let active = self.active_id();
        let favs: Vec<(u64, String, String, Option<Pixmap>, bool)> = self.favorites.iter().map(|t| (t.id, t.display_title(), t.url.clone(), t.favicon.as_ref().map(|p| (**p).clone()), t.loading())).collect();
        for (i, (id, title, url, fav, ld)) in favs.iter().enumerate() {
            let c = i % cols;
            let rr = i / cols;
            let r = R::new(x0 + 10.0 + c as f32 * (tw + gap), y + rr as f32 * (th_ + gap), tw, th_);
            let is_active = active == Some(*id);
            let hovered = r.contains(mx, my);
            let bg = if th.dark {
                white(if is_active { 46 } else if hovered { 30 } else { 18 })
            } else {
                white(if is_active { 225 } else if hovered { 140 } else { 95 })
            };
            if is_active {
                cv.shadow(r.x, r.y, r.w, r.h, 10.0, 6.0, black(20));
            }
            cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, bg);
            self.favicon(cv, fav.as_ref(), title, url, r.x + r.w / 2.0, r.y + r.h / 2.0, 20.0, th, *ld);
            self.hits.push((r, Hit::Fav(*id)));
            self.rows.push(Row { r, before: DropTarget::Fav(i), after: DropTarget::Fav(i + 1), into: None });
        }
        let nrows = (favs.len() + cols - 1) / cols;
        if favs.is_empty() {
            // drop zone hint while dragging
            if self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                let r = R::new(x0 + 10.0, y, sw - 20.0, th_);
                cv.stroke_rrect(r.x, r.y, r.w, r.h, 10.0, 1.5, th.sub);
                cv.text_mid(r.x + 14.0, r.y, r.h, "Drop here to favorite", UI_MEDIUM, 12.0, th.sub);
                self.rows.push(Row { r, before: DropTarget::Fav(0), after: DropTarget::Fav(0), into: None });
                y += th_ + gap;
            }
        } else {
            y += nrows as f32 * (th_ + gap);
        }
        y += 6.0;

        // scrolling list region
        let list_top = y;
        let list_bot = top + h - 50.0;
        let saved_clip = cv.clip;
        cv.clip = Some((x0, list_top, sw, list_bot - list_top));
        let mut ly = list_top - self.sidebar_scroll;
        // space title
        let sp_idx = self.active_space;
        let st_r = R::new(x0 + 10.0, ly, sw - 20.0, 30.0);
        let renaming_space = matches!(self.rename.as_ref().map(|r| r.target), Some(RenameTarget::Space(i)) if i == sp_idx);
        if renaming_space {
            self.paint_inline_edit(cv, st_r, th);
        } else {
            let name = self.space().name.clone();
            icons::draw(cv, Icon::Space, st_r.x + 10.0, st_r.y + 15.0, 13.0, th.sub);
            cv.text_mid(st_r.x + 24.0, st_r.y, st_r.h, &name, UI_SEMIBOLD, 13.0, th.sub);
            if st_r.contains(mx, my) {
                let dots = "•••";
                cv.text_mid(st_r.x + st_r.w - 26.0, st_r.y, st_r.h, dots, UI_SEMIBOLD, 10.0, th.sub);
            }
        }
        self.hits.push((st_r, Hit::SpaceTitle));
        self.rows.push(Row { r: st_r, before: DropTarget::Pinned(0), after: DropTarget::Pinned(0), into: None });
        ly += 32.0;

        // pinned entries
        let pinned_len = self.space().pinned.len();
        for ei in 0..pinned_len {
            let entry_info = match &self.space().pinned[ei] {
                Entry::Tab(t) => (Some(t.id), None),
                Entry::Folder(f) => (None, Some((f.id, f.name.clone(), f.open, f.tabs.iter().map(|t| t.id).collect::<Vec<_>>()))),
            };
            match entry_info {
                (Some(id), _) => {
                    let r = R::new(x0 + 10.0, ly, sw - 20.0, ROW_H);
                    self.paint_tab_row(cv, th, id, r, true);
                    self.rows.push(Row { r, before: DropTarget::Pinned(ei), after: DropTarget::Pinned(ei + 1), into: None });
                    ly += ROW_H + 2.0;
                }
                (None, Some((fid, name, open, tabs))) => {
                    let r = R::new(x0 + 10.0, ly, sw - 20.0, ROW_H);
                    if r.contains(mx, my) {
                        cv.fill_rrect(r.x, r.y, r.w, r.h, 8.0, th.hover);
                    }
                    icons::draw(cv, if open { Icon::FolderOpen } else { Icon::Folder }, r.x + 20.0, r.y + r.h / 2.0, 15.0, th.text);
                    if matches!(self.rename.as_ref().map(|r| r.target), Some(RenameTarget::Folder(f)) if f == fid) {
                        self.paint_inline_edit(cv, R::new(r.x + 34.0, r.y + 2.0, r.w - 40.0, r.h - 4.0), th);
                    } else {
                        cv.text_mid(r.x + 38.0, r.y, r.h, &fonts.ellipsize(UI_MEDIUM, 13.0, &name, r.w - 70.0), UI_MEDIUM, 13.0, th.text);
                    }
                    icons::draw(cv, if open { Icon::ChevronDown } else { Icon::ChevronRight }, r.x + r.w - 16.0, r.y + r.h / 2.0, 11.0, th.sub);
                    self.hits.push((r, Hit::Folder(fid)));
                    self.rows.push(Row { r, before: DropTarget::Pinned(ei), after: DropTarget::Pinned(ei + 1), into: Some(DropTarget::Folder(fid, tabs.len())) });
                    ly += ROW_H + 2.0;
                    if open {
                        for (ti, tid) in tabs.iter().enumerate() {
                            let r = R::new(x0 + 24.0, ly, sw - 34.0, ROW_H);
                            self.paint_tab_row(cv, th, *tid, r, true);
                            self.rows.push(Row { r, before: DropTarget::Folder(fid, ti), after: DropTarget::Folder(fid, ti + 1), into: None });
                            ly += ROW_H + 2.0;
                        }
                        if tabs.is_empty() {
                            cv.text_mid(x0 + 40.0, ly, 24.0, "Empty folder — drag tabs here", gfx::SANS_ITALIC, 12.0, th.sub);
                            self.rows.push(Row { r: R::new(x0 + 24.0, ly, sw - 34.0, 24.0), before: DropTarget::Folder(fid, 0), after: DropTarget::Folder(fid, 0), into: None });
                            ly += 26.0;
                        }
                    }
                }
                _ => {}
            }
        }
        if pinned_len == 0 {
            cv.text_mid(x0 + 20.0, ly, 26.0, "Drag tabs here to pin them", gfx::SANS_ITALIC, 12.0, th.sub);
            self.rows.push(Row { r: R::new(x0 + 10.0, ly, sw - 20.0, 26.0), before: DropTarget::Pinned(0), after: DropTarget::Pinned(0), into: None });
            ly += 28.0;
        }
        // divider + clear
        ly += 6.0;
        cv.fill_rect(x0 + 14.0, ly + 8.0, sw - 28.0 - 64.0, 1.0, th.sub.with_alpha(0.45));
        let cr = R::new(x0 + sw - 74.0, ly - 2.0, 62.0, 20.0);
        if !self.space().today.is_empty() {
            let hc = cr.contains(mx, my);
            if hc {
                cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 6.0, th.hover);
            }
            icons::draw(cv, Icon::ArrowDown, cr.x + 12.0, cr.y + 10.0, 10.0, th.sub);
            cv.text_mid(cr.x + 22.0, cr.y, cr.h, "Clear", UI_MEDIUM, 12.0, if hc { th.text } else { th.sub });
            self.hits.push((cr, Hit::Clear));
        } else {
            cv.fill_rect(x0 + sw - 88.0, ly + 8.0, 74.0, 1.0, th.sub.with_alpha(0.45));
        }
        ly += 20.0;
        // new tab row
        let nr = R::new(x0 + 10.0, ly, sw - 20.0, ROW_H);
        if nr.contains(mx, my) {
            cv.fill_rrect(nr.x, nr.y, nr.w, nr.h, 8.0, th.hover);
        }
        icons::draw(cv, Icon::Plus, nr.x + 20.0, nr.y + nr.h / 2.0, 14.0, th.sub);
        cv.text_mid(nr.x + 38.0, nr.y, nr.h, "New Tab", UI_MEDIUM, 13.0, th.sub);
        self.hits.push((nr, Hit::NewTab));
        self.rows.push(Row { r: nr, before: DropTarget::Today(0), after: DropTarget::Today(0), into: None });
        ly += ROW_H + 2.0;
        let today: Vec<u64> = self.space().today.iter().map(|t| t.id).collect();
        for (i, id) in today.iter().enumerate() {
            let r = R::new(x0 + 10.0, ly, sw - 20.0, ROW_H);
            self.paint_tab_row(cv, th, *id, r, false);
            self.rows.push(Row { r, before: DropTarget::Today(i), after: DropTarget::Today(i + 1), into: None });
            ly += ROW_H + 2.0;
        }
        let content_h = ly + self.sidebar_scroll - list_top;
        let max_scroll = (content_h - (list_bot - list_top) + 10.0).max(0.0);
        self.sidebar_scroll = self.sidebar_scroll.clamp(0.0, max_scroll);
        // drop indicator
        if let Some(d) = &self.drag {
            if d.active {
                if let Some(t) = d.drop {
                    self.paint_drop_indicator(cv, t, th);
                }
            }
        }
        cv.clip = saved_clip;

        // bottom bar
        let by = top + h - 46.0;
        self.icon_button(cv, Icon::Library, x0 + 24.0, by + 22.0, Hit::Library, th, true);
        let n = self.spaces.len();
        let spacing = 22.0;
        let total = (n as f32 - 1.0) * spacing;
        let start = x0 + sw / 2.0 - total / 2.0;
        let mut hovered_space = None;
        for i in 0..n {
            let cx = start + i as f32 * spacing;
            let r = R::new(cx - 10.0, by + 12.0, 20.0, 20.0);
            let hov = r.contains(mx, my);
            let sc = self.spaces[i].colors();
            if i == self.active_space {
                cv.circle(cx, by + 22.0, 6.5, sc.accent);
                cv.stroke_circle(cx, by + 22.0, 8.5, 1.2, th.text.with_alpha(0.5));
            } else {
                cv.circle(cx, by + 22.0, if hov { 6.0 } else { 4.5 }, if hov { sc.accent } else { th.sub });
            }
            if hov {
                hovered_space = Some((i, cx));
            }
            self.hits.push((r, Hit::Space(i)));
            self.rows.push(Row { r, before: DropTarget::Space(i), after: DropTarget::Space(i), into: None });
        }
        self.icon_button(cv, Icon::Plus, x0 + sw - 24.0, by + 22.0, Hit::AddSpace, th, true);
        if let Some((i, cx)) = hovered_space {
            let name = self.spaces[i].name.clone();
            let tw = fonts.measure(UI_MEDIUM, 12.0, &name) + 18.0;
            let tx = (cx - tw / 2.0).clamp(x0 + 4.0, x0 + sw - tw - 4.0);
            cv.fill_rrect(tx, by - 22.0, tw, 24.0, 8.0, Color::rgba(25, 25, 32, 230));
            cv.text_mid(tx + 9.0, by - 22.0, 24.0, &name, UI_MEDIUM, 12.0, white(240));
        }
        if !floating {
            self.hits.push((R::new(sw - 4.0, 40.0, 8.0, self.h - 90.0), Hit::SidebarEdge));
        }
    }

    /// The Library in the sidebar, like Arc's: a column of sections with a back arrow.
    /// One window button in the platform's style; returns its hit box.
    fn paint_win_btn(&mut self, cv: &mut Canvas, th: &Theme, b: WinBtn, x: f32, cy: f32) -> f32 {
        let (mx, my) = self.mouse;
        let hit = match b {
            WinBtn::Min => Hit::WinMin,
            WinBtn::Max => Hit::WinMax,
            WinBtn::Close => Hit::WinClose,
        };
        let g = th.text;
        if crate::platform::WINDOWS {
            // Windows 11 caption buttons: 46 wide, close turns red
            let r = R::new(x, cy - 16.0, 46.0, 32.0);
            let hov = r.contains(mx, my);
            if hov {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 6.0, if b == WinBtn::Close { Color::rgb(196, 43, 28) } else if th.dark { white(24) } else { black(14) });
            }
            let g = if hov && b == WinBtn::Close { Color::WHITE } else { g };
            let cx = r.x + r.w / 2.0;
            match b {
                WinBtn::Min => cv.line(cx - 5.0, cy, cx + 5.0, cy, 1.0, g),
                WinBtn::Max => cv.stroke_rrect(cx - 5.0, cy - 5.0, 10.0, 10.0, 1.5, 1.0, g),
                WinBtn::Close => {
                    cv.line(cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0, 1.0, g);
                    cv.line(cx - 5.0, cy + 5.0, cx + 5.0, cy - 5.0, 1.0, g);
                }
            }
            self.hits.push((r, hit));
            return 46.0;
        }
        if self.kde_btns {
            // KDE Breeze: bare glyphs; on hover a filled disc, red for close
            let cx = x + 13.0;
            let r = R::new(x + 2.0, cy - 11.0, 22.0, 22.0);
            let hov = r.contains(mx, my);
            let mut g = g;
            if hov {
                let bg = if b == WinBtn::Close { Color::rgb(218, 68, 83) } else { th.text };
                cv.circle(cx, cy, 9.0, bg);
                g = if b == WinBtn::Close { Color::WHITE } else { th.stops[0] };
            }
            let w = 1.3;
            match b {
                WinBtn::Min => {
                    cv.line(cx - 4.0, cy - 2.0, cx, cy + 2.0, w, g);
                    cv.line(cx, cy + 2.0, cx + 4.0, cy - 2.0, w, g);
                }
                WinBtn::Max if self.maximized => {
                    // restore: a diamond
                    cv.line(cx, cy - 4.0, cx + 4.0, cy, w, g);
                    cv.line(cx + 4.0, cy, cx, cy + 4.0, w, g);
                    cv.line(cx, cy + 4.0, cx - 4.0, cy, w, g);
                    cv.line(cx - 4.0, cy, cx, cy - 4.0, w, g);
                }
                WinBtn::Max => {
                    cv.line(cx - 4.0, cy + 2.0, cx, cy - 2.0, w, g);
                    cv.line(cx, cy - 2.0, cx + 4.0, cy + 2.0, w, g);
                }
                WinBtn::Close => {
                    cv.line(cx - 3.5, cy - 3.5, cx + 3.5, cy + 3.5, w, g);
                    cv.line(cx - 3.5, cy + 3.5, cx + 3.5, cy - 3.5, w, g);
                }
            }
            self.hits.push((r, hit));
            return 26.0;
        }
        // GNOME (Adwaita) and other Linux desktops: round buttons with a soft grey disc
        let cx = x + 14.0;
        let r = R::new(x + 2.0, cy - 12.0, 24.0, 24.0);
        let hov = r.contains(mx, my);
        let a = if hov { 46 } else { 22 };
        cv.circle(cx, cy, 11.0, if th.dark { white(a) } else { black(a / 2 + 4) });
        match b {
            WinBtn::Min => cv.line(cx - 4.0, cy + 3.5, cx + 4.0, cy + 3.5, 1.6, g),
            WinBtn::Max => cv.stroke_rrect(cx - 4.0, cy - 4.0, 8.0, 8.0, 1.0, 1.5, g),
            WinBtn::Close => {
                cv.line(cx - 3.8, cy - 3.8, cx + 3.8, cy + 3.8, 1.6, g);
                cv.line(cx - 3.8, cy + 3.8, cx + 3.8, cy - 3.8, 1.6, g);
            }
        }
        self.hits.push((r, hit));
        28.0
    }

    fn paint_win_btns(&mut self, cv: &mut Canvas, th: &Theme, btns: &[WinBtn], mut x: f32, cy: f32) {
        for b in btns {
            x += self.paint_win_btn(cv, th, *b, x, cy);
        }
    }

    /// Window buttons the system puts on the right: hidden until the mouse reaches the
    /// top edge, then a strip slides in above the page (pushing it down), with the
    /// buttons at its right end, as Zen does.
    fn paint_right_btns(&mut self, cv: &mut Canvas, th: &Theme) {
        let target = self.btn_target();
        self.btn_reveal += (target - self.btn_reveal) * self.ease(0.35);
        if (self.btn_reveal - target).abs() < 0.005 {
            self.btn_reveal = target;
        }
        if self.btn_strip() == 0.0 {
            return;
        }
        let x0 = if self.sidebar_visible { self.sidebar_w } else { 8.0 };
        // the strip above the page lets the window be dragged
        let top = 8.0 + self.btn_strip() * self.btn_reveal;
        self.hits.push((R::new(x0, 0.0, self.w - x0, top), Hit::DragArea));
        if self.btn_reveal < 0.05 {
            return;
        }
        let w = self.right_btns_w();
        let cy = top / 2.0 + 1.0;
        let x = self.w - 6.0 - w;
        let btns = self.win_btns.right.clone();
        self.paint_win_btns(cv, th, &btns, x, cy);
    }

    fn paint_library_rail(&mut self, cv: &mut Canvas, th: &Theme, x0: f32, top: f32, h: f32, sw: f32) {
        let (mx, my) = self.mouse;
        let sel = self.library.unwrap_or(0);
        // heading, where the address pill sits in the tabs view
        cv.text_mid(x0 + 20.0, top + 46.0, 34.0, "Library", UI_SEMIBOLD, 19.0, th.text);
        // sections as sidebar rows, a little larger than tabs
        let row_h = 44.0;
        let mut y = top + 92.0;
        let ic = if th.dark { th.accent.mix(Color::WHITE, 0.3) } else { th.accent.mix(Color::rgb(0, 0, 0), 0.35) };
        for (i, (icon, label, _)) in LIB_SECTIONS.iter().enumerate() {
            let r = R::new(x0 + 8.0, y, sw - 16.0, row_h - 4.0);
            let hov = r.contains(mx, my);
            if i == sel {
                cv.shadow(r.x, r.y, r.w, r.h, 10.0, 6.0, black(16));
                cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, if th.dark { white(36) } else { white(205) });
            } else if hov {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, th.hover);
            }
            icons::draw(cv, *icon, r.x + 22.0, r.y + r.h / 2.0, 20.0, if i == sel { ic } else { ic.with_alpha(0.85) });
            cv.text_mid(r.x + 44.0, r.y, r.h, label, UI_MEDIUM, 15.0, if i == sel { th.text } else { th.text.with_alpha(0.82) });
            self.hits.push((r, Hit::LibItem(i)));
            y += row_h;
            // the Spaces row lists them, so a space is one click away
            if *label == "Spaces" {
                for k in 0..self.spaces.len() {
                    let rr = R::new(x0 + 22.0, y, sw - 30.0, 32.0);
                    if rr.contains(mx, my) {
                        cv.fill_rrect(rr.x, rr.y, rr.w, rr.h, 8.0, th.hover);
                    }
                    let sc = self.spaces[k].colors();
                    cv.circle(rr.x + 16.0, rr.y + 16.0, 5.0, sc.accent);
                    if k == self.active_space {
                        cv.stroke_circle(rr.x + 16.0, rr.y + 16.0, 7.0, 1.2, th.text.with_alpha(0.5));
                    }
                    let name = self.fonts.ellipsize(UI_MEDIUM, 13.5, &self.spaces[k].name, rr.w - 40.0);
                    cv.text_mid(rr.x + 32.0, rr.y, rr.h, &name, UI_MEDIUM, 13.5, th.text.with_alpha(0.75));
                    self.hits.push((rr, Hit::LibSpace(k)));
                    y += 32.0;
                }
                y += 6.0;
            }
        }
        // bottom bar: back to the tabs (the Library button, lit, does the same)
        let by = top + h - 46.0;
        self.icon_button(cv, Icon::Back, x0 + 24.0, by + 22.0, Hit::LibBack, th, true);
        let lr = R::new(x0 + sw - 40.0, by + 6.0, 32.0, 32.0);
        cv.fill_rrect(lr.x, lr.y, lr.w, lr.h, 8.0, if th.dark { white(30) } else { white(170) });
        self.icon_button(cv, Icon::Library, x0 + sw - 24.0, by + 22.0, Hit::LibBack, th, true);
    }

    /// The ··· menu: Drift's main commands, laid out like Zen's.
    pub fn open_main_menu(&mut self) {
        let it = |c: Cmd| {
            let (label, hint, icon) = cmd_info(c);
            MenuItem { label: label.to_string(), hint: hint.to_string(), icon: Some(icon), action: Action::Cmd(c) }
        };
        let sep = || MenuItem { label: "-".into(), hint: String::new(), icon: None, action: Action::None };
        let mut items = vec![it(Cmd::NewTab), it(Cmd::NewNote), it(Cmd::LittleArc), it(Cmd::NewSpace), sep(), it(Cmd::Library), it(Cmd::Downloads), it(Cmd::ReopenArchived), it(Cmd::NewBoost), sep()];
        items.extend([it(Cmd::Find), it(Cmd::Capture), it(Cmd::Reader), MenuItem { label: "zoom".into(), hint: String::new(), icon: None, action: Action::None }, sep()]);
        items.extend([it(Cmd::Settings), it(Cmd::Shortcuts), it(Cmd::About), sep(), it(Cmd::Quit)]);
        // under the ··· button
        let mut x = if self.sidebar_visible { 8.0 } else { 14.0 };
        if self.drawn_buttons() && !self.win_btns.left.is_empty() {
            x += self.win_btns.left.len() as f32 * self.btn_w() + 8.0;
        } else if crate::platform::MAC && !self.decorations {
            x += 62.0;
        }
        self.menu = Some(Menu { x, y: 36.0, items, hover: None });
    }

    /// Opens the Library in the sidebar (or closes it).
    pub fn toggle_library(&mut self) {
        if self.library.is_some() {
            self.close_library();
        } else {
            self.lib_prev = self.active_id();
            self.library_section(4);
        }
    }

    /// Shows Library section `i` in the page pane.
    pub fn library_section(&mut self, i: usize) {
        self.library = Some(i);
        let url = LIB_SECTIONS[i].2;
        // one Library tab, reused for every section
        let existing = self.visible_tabs().into_iter().find(|&id| self.tab(id).map(|t| t.url.starts_with("drift://library")).unwrap_or(false));
        match existing {
            Some(id) => {
                self.activate(id);
                if let Some(u) = Url::parse(url) {
                    self.navigate(id, u, "GET", None);
                }
                if let Some(t) = self.tab_mut(id) {
                    t.back.clear();
                }
            }
            None => {
                self.new_tab(url);
            }
        }
    }

    /// Back to the tabs: the Library tab goes away and the earlier tab returns.
    pub fn close_library(&mut self) {
        self.library = None;
        let lib = self.visible_tabs().into_iter().find(|&id| self.tab(id).map(|t| t.url.starts_with("drift://library")).unwrap_or(false));
        if let Some(id) = lib {
            let sp = self.space_mut();
            sp.today.retain(|t| t.id != id);
            if sp.active == Some(id) {
                sp.active = None;
            }
        }
        if let Some(p) = self.lib_prev.take() {
            if self.tab(p).is_some() {
                self.activate(p);
            }
        }
        if self.space().active.is_none() {
            if let Some(t) = self.space().today.first().map(|t| t.id) {
                self.activate(t);
            }
        }
        self.dirty_state = true;
    }

    fn split_icon_needed(&self) -> bool {
        self.space().split.is_some()
    }

    fn paint_drop_indicator(&self, cv: &mut Canvas, t: DropTarget, th: &Theme) {
        for row in &self.rows {
            let r = row.r;
            if row.into == Some(t) {
                cv.stroke_rrect(r.x, r.y, r.w, r.h, 8.0, 2.0, th.accent);
                return;
            }
            let fav = matches!(row.before, DropTarget::Fav(_));
            if fav {
                if row.before == t {
                    cv.fill_rrect(r.x - 5.0, r.y, 3.0, r.h, 1.5, th.accent);
                    return;
                }
                if row.after == t {
                    cv.fill_rrect(r.x + r.w + 2.0, r.y, 3.0, r.h, 1.5, th.accent);
                    return;
                }
                continue;
            }
            if let DropTarget::Space(_) = t {
                if row.before == t {
                    cv.stroke_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, 11.0, 2.0, th.accent);
                    return;
                }
                continue;
            }
            if row.before == t {
                cv.fill_rrect(r.x + 4.0, r.y - 2.0, r.w - 8.0, 2.5, 1.2, th.accent);
                return;
            }
        }
        for row in self.rows.iter().rev() {
            if row.after == t && !matches!(t, DropTarget::Fav(_) | DropTarget::Space(_)) {
                let r = row.r;
                cv.fill_rrect(r.x + 4.0, r.y + r.h, r.w - 8.0, 2.5, 1.2, th.accent);
                return;
            }
        }
    }

    fn paint_inline_edit(&self, cv: &mut Canvas, r: R, th: &Theme) {
        let Some(rn) = &self.rename else { return };
        cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, if th.dark { white(30) } else { white(230) });
        cv.stroke_rrect(r.x, r.y, r.w, r.h, 7.0, 1.5, th.accent);
        let tc = if th.dark { Color::WHITE } else { Color::rgb(25, 25, 35) };
        let tw = cv.text_mid(r.x + 10.0, r.y, r.h, &rn.edit.text, UI_MEDIUM, 13.0, tc);
        if rn.edit.select_all {
            cv.fill_rect(r.x + 10.0, r.y + 6.0, tw, r.h - 12.0, th.accent.with_alpha(0.3));
        } else {
            let pre: String = rn.edit.text.chars().take(rn.edit.cursor).collect();
            let cx = r.x + 10.0 + self.fonts.measure(UI_MEDIUM, 13.0, &pre);
            cv.fill_rect(cx, r.y + 7.0, 1.5, r.h - 14.0, th.accent);
        }
    }

    fn paint_tab_row(&mut self, cv: &mut Canvas, th: &Theme, id: TabId, r: R, pinned: bool) {
        let fonts = self.fonts.clone();
        let Some(t) = self.tab(id) else { return };
        let title = t.display_title();
        let url = t.url.clone();
        let fav = t.favicon.as_ref().map(|p| (**p).clone());
        let loading = t.loading();
        let off_home = pinned && t.home_url.as_ref().map(|h| h != &t.url).unwrap_or(false);
        let unloaded = t.page.is_none();
        let active = self.active_id() == Some(id) || self.space().split.map(|s| s.a == id || s.b == id).unwrap_or(false);
        let (mx, my) = self.mouse;
        let hov = r.contains(mx, my) && self.drag.as_ref().map(|d| !d.active).unwrap_or(true);
        let dragging_this = self.drag.as_ref().map(|d| d.active && d.tab == id).unwrap_or(false);
        if active {
            if !th.dark {
                cv.shadow(r.x, r.y, r.w, r.h, 9.0, 5.0, black(18));
            }
            cv.fill_rrect(r.x, r.y, r.w, r.h, 9.0, th.active);
        } else if hov {
            cv.fill_rrect(r.x, r.y, r.w, r.h, 9.0, th.hover);
        }
        let alpha = if dragging_this { 0.35 } else if pinned && unloaded && !active { 0.75 } else { 1.0 };
        self.favicon(cv, fav.as_ref(), &title, &url, r.x + 20.0, r.y + r.h / 2.0, 16.0, th, loading);
        let renaming = matches!(self.rename.as_ref().map(|r| r.target), Some(RenameTarget::Tab(t)) if t == id);
        if renaming {
            self.paint_inline_edit(cv, R::new(r.x + 34.0, r.y + 3.0, r.w - 40.0, r.h - 6.0), th);
        } else {
            let tw = r.w - 38.0 - if hov { 30.0 } else { 6.0 } - if off_home { 12.0 } else { 0.0 };
            let txt = fonts.ellipsize(UI_MEDIUM, 13.0, &title, tw);
            let mut x = r.x + 38.0;
            if off_home {
                cv.fill_rect(x, r.y + 10.0, 1.5, r.h - 20.0, th.sub);
                x += 8.0;
            }
            cv.text_mid(x, r.y, r.h, &txt, UI_MEDIUM, 13.0, th.text.with_alpha(alpha));
        }
        if self.space().split.map(|s| s.a == id || s.b == id).unwrap_or(false) && !hov {
            icons::draw(cv, Icon::Split, r.x + r.w - 16.0, r.y + r.h / 2.0, 12.0, th.sub);
        }
        self.hits.push((r, Hit::Tab(id)));
        if hov && !renaming {
            let cr = R::new(r.x + r.w - 28.0, r.y + 5.0, 24.0, 24.0);
            if cr.contains(mx, my) {
                cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 6.0, th.hover);
            }
            if pinned && !unloaded {
                cv.line(cr.x + 7.0, cr.y + 12.0, cr.x + 17.0, cr.y + 12.0, 1.6, th.text);
            } else if !pinned {
                icons::draw(cv, Icon::Close, cr.x + 12.0, cr.y + 12.0, 10.0, th.text);
            }
            if !pinned || !unloaded {
                self.hits.push((cr, Hit::TabClose(id)));
            }
        }
    }

    fn paint_cmd(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let Some(cb) = &self.cmd else { return };
        let el = (cb.opened.elapsed().as_secs_f32() / 0.15).min(1.0);
        let ease = 1.0 - (1.0 - el).powi(3);
        cv.fill_rect(0.0, 0.0, self.w, self.h, black((50.0 * ease) as u8));
        self.hits.push((R::new(0.0, 0.0, self.w, self.h), Hit::Overlay));
        let w = (self.w - 80.0).min(680.0);
        let x = (self.w - w) / 2.0;
        let y = self.h * 0.14 - (1.0 - ease) * 10.0;
        let n = cb.results.len();
        let total_h = 58.0 + if n > 0 { 8.0 + n as f32 * 46.0 + 8.0 } else { 0.0 };
        let bg = if th.dark { Color::rgb(36, 36, 44) } else { Color::rgb(252, 252, 253) };
        let tc = if th.dark { Color::rgb(240, 240, 246) } else { Color::rgb(24, 24, 34) };
        let sc = if th.dark { Color::rgb(160, 160, 175) } else { Color::rgb(125, 125, 138) };
        cv.shadow(x, y, w, total_h, 16.0, 26.0, black(70));
        cv.fill_rrect(x, y, w, total_h, 16.0, bg);
        self.hits.push((R::new(x, y, w, total_h), Hit::Page));
        // input
        let placeholder = match cb.mode {
            CmdMode::NewTab => "Search or Enter URL…",
            CmdMode::EditUrl => "Enter URL…",
            CmdMode::Split => "Open a tab or URL in Split View…",
        };
        icons::draw(cv, if cb.mode == CmdMode::Split { Icon::Split } else { Icon::Search }, x + 26.0, y + 29.0, 18.0, sc);
        let ed = &cb.edit;
        let shown = if ed.text.is_empty() { placeholder.to_string() } else { ed.text.clone() };
        let maxw = w - 70.0;
        // scroll text so caret is visible
        let pre: String = ed.text.chars().take(ed.cursor).collect();
        let pre_w = fonts.measure(UI_MEDIUM, 18.0, &pre);
        let shift = (pre_w - maxw + 10.0).max(0.0);
        let saved = cv.clip;
        cv.clip = Some((x + 48.0, y, maxw, 58.0));
        let tw = cv.text_mid(x + 48.0 - shift, y, 58.0, &shown, UI_MEDIUM, 18.0, if ed.text.is_empty() { sc } else { tc });
        if !ed.text.is_empty() && ed.select_all {
            cv.fill_rect(x + 48.0 - shift, y + 16.0, tw, 26.0, th.accent.with_alpha(0.28));
        } else {
            let blink = (cb.opened.elapsed().as_millis() / 530) % 2 == 0;
            if blink || true {
                cv.fill_rect(x + 48.0 - shift + if ed.text.is_empty() { 0.0 } else { pre_w }, y + 17.0, 2.0, 24.0, th.accent);
            }
        }
        cv.clip = saved;
        if n > 0 {
            cv.fill_rect(x + 14.0, y + 58.0, w - 28.0, 1.0, if th.dark { white(20) } else { black(14) });
        }
        let sel = cb.sel;
        let results: Vec<(Icon, String, String, String, Option<Pixmap>, Action)> = cb.results.iter().map(|r| (r.icon, r.title.clone(), r.sub.clone(), crate::platform::keys(&r.hint), r.favicon.as_ref().map(|p| (**p).clone()), r.action.clone())).collect();
        let mut ry = y + 66.0;
        for (i, (icon, title, sub, hint, fav, action)) in results.into_iter().enumerate() {
            let rr = R::new(x + 8.0, ry, w - 16.0, 44.0);
            if i == sel {
                cv.fill_rrect(rr.x, rr.y, rr.w, rr.h, 10.0, th.accent);
            } else if rr.contains(self.mouse.0, self.mouse.1) {
                cv.fill_rrect(rr.x, rr.y, rr.w, rr.h, 10.0, if th.dark { white(14) } else { black(10) });
            }
            let fg = if i == sel { Color::WHITE } else { tc };
            let sg = if i == sel { white(200) } else { sc };
            let url_for_icon = match &action {
                Action::Switch(id) | Action::SplitWith(id) => self.tab(*id).map(|t| t.url.clone()).unwrap_or_default(),
                Action::OpenNewTab(u) | Action::Open(u) | Action::OpenSplit(u) => u.clone(),
                _ => String::new(),
            };
            if fav.is_some() || (matches!(action, Action::Switch(_) | Action::SplitWith(_)) && !url_for_icon.is_empty()) {
                self.favicon(cv, fav.as_ref(), &title, &url_for_icon, rr.x + 22.0, rr.y + 22.0, 18.0, th, false);
            } else {
                icons::draw(cv, icon, rr.x + 22.0, rr.y + 22.0, 16.0, fg);
            }
            let hint_w = if hint.is_empty() { 0.0 } else { fonts.measure(gfx::SANS, 12.0, &hint) + 20.0 };
            let avail = rr.w - 60.0 - hint_w;
            let tt = fonts.ellipsize(UI_MEDIUM, 14.0, &title, avail * 0.62);
            let tw = cv.text_mid(rr.x + 44.0, rr.y, rr.h, &tt, UI_MEDIUM, 14.0, fg);
            let st = fonts.ellipsize(gfx::SANS, 12.5, &format!("— {}", sub), (avail - tw - 8.0).max(0.0));
            if avail - tw > 40.0 {
                cv.text_mid(rr.x + 44.0 + tw + 8.0, rr.y, rr.h, &st, gfx::SANS, 12.5, sg);
            }
            if !hint.is_empty() {
                let hw = fonts.measure(gfx::SANS, 12.0, &hint) + 14.0;
                let hx = rr.x + rr.w - hw - 10.0;
                cv.fill_rrect(hx, rr.y + 12.0, hw, 20.0, 6.0, if i == sel { white(40) } else if th.dark { white(14) } else { black(10) });
                cv.text_mid(hx + 7.0, rr.y + 12.0, 20.0, &hint, gfx::SANS, 12.0, sg);
            }
            self.hits.push((rr, Hit::CmdRow(i)));
            ry += 46.0;
        }
    }

    fn paint_menu(&mut self, cv: &mut Canvas) {
        let fonts = self.fonts.clone();
        let Some(m) = &self.menu else { return };
        let w = m.items.iter().map(|i| fonts.measure(UI_MEDIUM, 13.0, &i.label) + fonts.measure(gfx::SANS, 12.0, &crate::platform::keys(&i.hint)) + 74.0).fold(200.0, f32::max).min(360.0);
        let h: f32 = m.items.iter().map(|i| if i.label == "-" { 9.0 } else { 30.0 }).sum::<f32>() + 10.0;
        let x = m.x.min(self.w - w - 8.0).max(4.0);
        let y = if m.y + h > self.h - 8.0 { (m.y - h).max(4.0) } else { m.y };
        cv.shadow(x, y, w, h, 10.0, 16.0, black(55));
        cv.fill_rrect(x, y, w, h, 10.0, Color::rgb(250, 250, 251));
        cv.stroke_rrect(x, y, w, h, 10.0, 1.0, black(18));
        let mut iy = y + 5.0;
        let items: Vec<(String, String, Option<Icon>)> = m.items.iter().map(|i| (i.label.clone(), crate::platform::keys(&i.hint), i.icon)).collect();
        for (i, (label, hint, icon)) in items.into_iter().enumerate() {
            if label == "-" {
                cv.fill_rect(x + 10.0, iy + 4.0, w - 20.0, 1.0, black(18));
                iy += 9.0;
                continue;
            }
            let r = R::new(x + 5.0, iy, w - 10.0, 30.0);
            if label == "zoom" {
                // Zoom   −  100%  +
                let ink = Color::rgb(28, 28, 36);
                cv.text_mid(r.x + 32.0, r.y, r.h, "Zoom", UI_MEDIUM, 13.0, ink);
                let z = self.active_tab().and_then(|t| t.page.as_ref()).map(|p| p.zoom()).unwrap_or(1.0);
                let pct = format!("{}%", (z * 100.0).round());
                let (mx, my) = self.mouse;
                let plus = R::new(r.x + r.w - 34.0, r.y + 1.0, 28.0, 28.0);
                let pr = R::new(plus.x - 58.0, r.y + 1.0, 56.0, 28.0);
                let minus = R::new(pr.x - 30.0, r.y + 1.0, 28.0, 28.0);
                for (b, z) in [(minus, -1i8), (pr, 0), (plus, 1)] {
                    if b.contains(mx, my) {
                        cv.fill_rrect(b.x, b.y, b.w, b.h, 7.0, black(14));
                    }
                    self.hits.push((b, Hit::MenuZoom(z)));
                }
                cv.line(minus.x + 9.0, minus.y + 14.0, minus.x + 19.0, minus.y + 14.0, 1.3, ink);
                cv.line(plus.x + 9.0, plus.y + 14.0, plus.x + 19.0, plus.y + 14.0, 1.3, ink);
                cv.line(plus.x + 14.0, plus.y + 9.0, plus.x + 14.0, plus.y + 19.0, 1.3, ink);
                let tw = fonts.measure(gfx::SANS, 12.5, &pct);
                cv.text_mid(pr.x + (pr.w - tw) / 2.0, pr.y, pr.h, &pct, gfx::SANS, 12.5, ink);
                iy += 30.0;
                continue;
            }
            let hov = r.contains(self.mouse.0, self.mouse.1);
            let (fg, sg) = if hov { (Color::WHITE, white(200)) } else { (Color::rgb(28, 28, 36), Color::rgb(130, 130, 140)) };
            if hov {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, self.theme().accent);
            }
            if let Some(ic) = icon {
                icons::draw(cv, ic, r.x + 16.0, r.y + 15.0, 13.0, fg);
            }
            cv.text_mid(r.x + 32.0, r.y, r.h, &label, UI_MEDIUM, 13.0, fg);
            if !hint.is_empty() {
                let hw = fonts.measure(gfx::SANS, 12.0, &hint);
                cv.text_mid(r.x + r.w - hw - 10.0, r.y, r.h, &hint, gfx::SANS, 12.0, sg);
            }
            self.hits.push((r, Hit::MenuItem(i)));
            iy += 30.0;
        }
    }

    fn paint_peek(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let el = self.peek.as_ref().map(|p| (p.opened.elapsed().as_secs_f32() / 0.2).min(1.0)).unwrap_or(1.0);
        let ease = 1.0 - (1.0 - el).powi(3);
        cv.fill_rect(0.0, 0.0, self.w, self.h, black((90.0 * ease) as u8));
        self.hits.push((R::new(0.0, 0.0, self.w, self.h), Hit::Overlay));
        let (cx0, _, cw, _) = self.content_rect();
        let w = (cw * 0.86).max(300.0);
        let h = (self.h - 96.0) * (0.94 + 0.06 * ease);
        let x = cx0 + (cw - w) / 2.0;
        let y = 56.0 + (1.0 - ease) * 30.0;
        let r = R::new(x, y, w, h);
        cv.shadow(x, y, w, h, 12.0, 30.0, black(90));
        let scale = self.scale;
        let mut pm = self.page_pm2.take();
        let need = ((w * scale).round() as u32, (h * scale).round() as u32);
        if pm.as_ref().map(|p| (p.width(), p.height()) != need).unwrap_or(true) {
            pm = Pixmap::new(need.0.max(1), need.1.max(1));
        }
        let hover_link = self.hover_link.clone();
        let mut title = String::new();
        let mut loading = false;
        if let (Some(pm), Some(pk)) = (pm.as_mut(), self.peek.as_mut()) {
            let p = &mut pk.page;
            p.ensure_layout(w, h, &fonts);
            p.clamp_scroll(h);
            p.animate();
            let mut pcv = Canvas::new(pm, &fonts, scale);
            pcv.clear(p.bg());
            p.paint(&mut pcv, h, hover_link.as_deref());
            if p.web {
                pcv.clear(Color::WHITE);
                if let Some(f) = self.web_frames.get(&p.id) {
                    pcv.blit(f, 0.0, 0.0, 1.0);
                }
            }
            title = if p.title.is_empty() { p.url.host.clone() } else { p.title.clone() };
            loading = p.loading;
            cv.blit_rounded(pm, x, y, 12.0);
        }
        self.page_pm2 = pm;
        let info = self.peek.as_ref().and_then(|pk| Browser::web_info(&pk.page));
        self.web_slot(None, info, r);
        if loading {
            let t = self.started.elapsed().as_secs_f32();
            cv.fill_rrect(x + 8.0, y + 2.0, (w - 16.0) * (0.3 + (t * 1.3).sin().abs() * 0.5), 3.0, 1.5, th.accent);
        }
        self.hits.push((r, Hit::Page));
        // header above card
        let t = fonts.ellipsize(UI_MEDIUM, 13.0, &title, w - 160.0);
        cv.text_mid(x + 4.0, y - 40.0, 32.0, &t, UI_MEDIUM, 13.0, white(235));
        for (i, (ic, hit)) in [(Icon::Close, Hit::PeekClose), (Icon::Expand, Hit::PeekExpand), (Icon::Back, Hit::PeekBack)].into_iter().enumerate() {
            let bx = x + w - 18.0 - i as f32 * 40.0;
            let br = R::new(bx - 16.0, y - 42.0, 32.0, 32.0);
            let hov = br.contains(self.mouse.0, self.mouse.1);
            cv.circle(bx, y - 26.0, 16.0, if hov { white(250) } else { white(205) });
            icons::draw(cv, ic, bx, y - 26.0, if ic == Icon::Close { 11.0 } else { 14.0 }, Color::rgb(30, 30, 38));
            self.hits.push((br, hit));
        }
        if let Some(l) = &hover_link {
            if r.contains(self.mouse.0, self.mouse.1) {
                let txt = fonts.ellipsize(gfx::SANS, 12.0, l, w * 0.6);
                let tw = fonts.measure(gfx::SANS, 12.0, &txt) + 20.0;
                cv.fill_rrect(x + 8.0, y + h - 32.0, tw, 24.0, 8.0, Color::rgba(30, 30, 36, 225));
                cv.text_mid(x + 18.0, y + h - 32.0, 24.0, &txt, gfx::SANS, 12.0, white(240));
            }
        }
    }

    fn paint_boost_panel(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let host = self.current_host();
        let b = self.boosts.get(&host).cloned().unwrap_or_default();
        let w = 300.0;
        let x = if self.sidebar_visible { self.sidebar_w + 6.0 } else { 20.0 };
        let y = 52.0;
        let rows: Vec<(Icon, String, String, bool)> = vec![
            (Icon::Moon, "Night".into(), "Invert to a dark palette".into(), b.night),
            (Icon::Reader, "Reader".into(), "Strip the site's CSS".into(), b.reader),
            (Icon::Text, "Font".into(), ["Site default", "Sans-serif", "Serif", "Monospace"][b.font as usize % 4].into(), b.font != 0),
            (Icon::Zap, "Zap".into(), format!("{} element(s) hidden", b.zaps.len()), !b.zaps.is_empty()),
            (Icon::ZoomIn, "Zoom".into(), format!("{:.0}%", if b.zoom > 0.0 { b.zoom } else { 1.0 } * 100.0), b.zoom > 0.0 && b.zoom != 1.0),
        ];
        let pick_h = crate::picker::geom(&self.pick_model(crate::picker::PickTarget::BoostPanel), 0.0, 0.0, w - 20.0, 150.0).panel.h;
        let h = 64.0 + rows.len() as f32 * 48.0 + 74.0 + 48.0 + pick_h;
        cv.shadow(x, y, w, h, 14.0, 22.0, black(70));
        cv.fill_rrect(x, y, w, h, 14.0, Color::rgb(252, 252, 253));
        self.hits.push((R::new(x, y, w, h), Hit::Page));
        icons::draw(cv, Icon::Boost, x + 24.0, y + 30.0, 18.0, th.accent);
        cv.text_mid(x + 42.0, y + 12.0, 20.0, "Boost", UI_SEMIBOLD, 15.0, Color::rgb(24, 24, 34));
        cv.text_mid(x + 42.0, y + 31.0, 18.0, &fonts.ellipsize(gfx::SANS, 12.0, &host, w - 100.0), gfx::SANS, 12.0, Color::rgb(130, 130, 140));
        let cr = R::new(x + w - 38.0, y + 14.0, 26.0, 26.0);
        if cr.contains(self.mouse.0, self.mouse.1) {
            cv.fill_rrect(cr.x, cr.y, cr.w, cr.h, 7.0, black(12));
        }
        icons::draw(cv, Icon::Close, cr.x + 13.0, cr.y + 13.0, 10.0, Color::rgb(80, 80, 90));
        self.hits.push((cr, Hit::BoostClose));
        let mut ry = y + 60.0;
        for (i, (ic, name, sub, on)) in rows.into_iter().enumerate() {
            let r = R::new(x + 10.0, ry, w - 20.0, 44.0);
            if r.contains(self.mouse.0, self.mouse.1) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 10.0, black(8));
            }
            cv.fill_rrect(r.x + 8.0, r.y + 8.0, 28.0, 28.0, 8.0, if on { th.accent } else { black(14) });
            icons::draw(cv, ic, r.x + 22.0, r.y + 22.0, 14.0, if on { Color::WHITE } else { Color::rgb(70, 70, 80) });
            cv.text_mid(r.x + 46.0, r.y + 4.0, 20.0, &name, UI_SEMIBOLD, 13.0, Color::rgb(24, 24, 34));
            cv.text_mid(r.x + 46.0, r.y + 22.0, 18.0, &sub, gfx::SANS, 12.0, Color::rgb(130, 130, 140));
            if i == 4 {
                for (k, lbl) in ["−", "+"].iter().enumerate() {
                    let br = R::new(r.x + r.w - 66.0 + k as f32 * 32.0, r.y + 9.0, 26.0, 26.0);
                    cv.fill_rrect(br.x, br.y, br.w, br.h, 7.0, if br.contains(self.mouse.0, self.mouse.1) { black(25) } else { black(10) });
                    let lw = fonts.measure(UI_SEMIBOLD, 15.0, lbl);
                    cv.text_mid(br.x + (26.0 - lw) / 2.0, br.y, 26.0, lbl, UI_SEMIBOLD, 15.0, Color::rgb(40, 40, 50));
                    self.hits.push((br, Hit::BoostToggle(10 + k as u8)));
                }
            } else {
                // switch
                let sx = r.x + r.w - 50.0;
                cv.fill_rrect(sx, r.y + 13.0, 36.0, 20.0, 10.0, if on { th.accent } else { black(30) });
                cv.circle(if on { sx + 26.0 } else { sx + 10.0 }, r.y + 23.0, 7.5, Color::WHITE);
                self.hits.push((r, Hit::BoostToggle(i as u8)));
            }
            ry += 48.0;
        }
        // Colour: recolour the whole site, Arc-style, on the same wheel as Space themes
        {
            let on = b.tint.is_some();
            let amt = if b.tint_amt > 0.0 { b.tint_amt } else { 0.6 };
            let r = R::new(x + 10.0, ry, w - 20.0, 44.0 + pick_h);
            cv.fill_rrect(r.x + 8.0, r.y + 8.0, 28.0, 28.0, 8.0, match b.tint { Some(hh) => crate::boostedit::hue_swatch(hh), None => black(14) });
            icons::draw(cv, Icon::Palette, r.x + 22.0, r.y + 22.0, 14.0, if on { Color::WHITE } else { Color::rgb(70, 70, 80) });
            cv.text_mid(r.x + 46.0, r.y + 4.0, 20.0, "Color", UI_SEMIBOLD, 13.0, Color::rgb(24, 24, 34));
            let sub = if on { format!("Tinted · {:.0}%", amt * 100.0) } else { "Pick a colour to recolour the site".to_string() };
            cv.text_mid(r.x + 46.0, r.y + 22.0, 18.0, &sub, gfx::SANS, 12.0, Color::rgb(130, 130, 140));
            let off = R::new(r.x + r.w - 56.0, r.y + 10.0, 46.0, 24.0);
            if on {
                cv.fill_rrect(off.x, off.y, off.w, off.h, 8.0, if off.contains(self.mouse.0, self.mouse.1) { black(24) } else { black(10) });
                cv.text_mid(off.x + 14.0, off.y, off.h, "Off", UI_MEDIUM, 12.0, Color::rgb(60, 60, 70));
                self.hits.push((off, Hit::BoostHue(-1)));
            }
            self.paint_picker(cv, crate::picker::PickTarget::BoostPanel, r.x, r.y + 44.0, r.w, 150.0, th.dark);
            ry += 48.0 + pick_h;
        }
        let rr = R::new(x + 14.0, ry + 6.0, w - 28.0, 32.0);
        cv.fill_rrect(rr.x, rr.y, rr.w, rr.h, 9.0, if rr.contains(self.mouse.0, self.mouse.1) { black(22) } else { black(10) });
        let lbl = "Reset Boost";
        let lw = fonts.measure(UI_SEMIBOLD, 13.0, lbl);
        cv.text_mid(rr.x + (rr.w - lw) / 2.0, rr.y, rr.h, lbl, UI_SEMIBOLD, 13.0, Color::rgb(190, 40, 40));
        self.hits.push((rr, Hit::BoostToggle(20)));
        let er = R::new(x + 14.0, ry + 44.0, w - 28.0, 22.0);
        let hov = er.contains(self.mouse.0, self.mouse.1);
        icons::draw(cv, Icon::Edit, er.x + 8.0, er.y + 11.0, 11.0, th.accent);
        cv.text_mid(er.x + 20.0, er.y, er.h, "Edit custom CSS…", if hov { UI_SEMIBOLD } else { UI_MEDIUM }, 12.0, th.accent);
        self.hits.push((er, Hit::BoostToggle(30)));
    }

    /// Where the Space theme picker sits: above the bottom of the sidebar.
    pub fn picker_geom(&self) -> R {
        let (w, fh) = (300.0, 250.0);
        let m = self.pick_model(crate::picker::PickTarget::Theme);
        let h = crate::picker::geom(&m, 0.0, 0.0, w, fh).panel.h;
        let x = if self.sidebar_visible { 10.0 } else { 20.0 };
        let y = (self.h - 56.0 - h).max(8.0);
        R::new(x, y, w, h)
    }

    fn paint_theme_picker(&mut self, cv: &mut Canvas, th: &Theme) {
        let r = self.picker_geom();
        self.paint_picker(cv, crate::picker::PickTarget::Theme, r.x, r.y, r.w, 250.0, th.dark);
    }

    /// The Space-theme colour wheel, reused for Boost colours: one dot, angle = hue,
    /// distance from the centre = strength.
    pub fn paint_tint_wheel(&mut self, cv: &mut Canvas, cx: f32, cy: f32, r: f32, tint: Option<(f32, f32)>) {
        let px = (r * 2.0 * cv.scale).round() as u32;
        if !matches!(&self.tint_wheel_cache, Some((s, _)) if *s == px) {
            self.tint_wheel_cache = Some((px, gfx::color_wheel(px, false)));
        }
        let pm = self.tint_wheel_cache.as_ref().unwrap().1.clone();
        cv.shadow(cx - r, cy - r, r * 2.0, r * 2.0, r, 10.0, black(35));
        cv.blit(&pm, cx - r, cy - r, if tint.is_some() { 1.0 } else { 0.55 });
        cv.stroke_circle(cx, cy, r, 1.0, black(25));
        for k in 1..4 {
            cv.stroke_circle(cx, cy, r * k as f32 / 4.0, 1.0, white(60));
        }
        if let Some((h, a)) = tint {
            let ang = h.to_radians();
            let (dx, dy) = (cx + ang.cos() * a * r, cy + ang.sin() * a * r);
            cv.line(cx, cy, dx, dy, 1.5, white(200));
            cv.shadow(dx - 11.0, dy - 11.0, 22.0, 22.0, 11.0, 6.0, black(70));
            cv.circle(dx, dy, 11.0, Color::WHITE);
            cv.circle(dx, dy, 8.0, crate::boostedit::hue_swatch(h));
        } else {
            cv.circle(cx, cy, 4.0, white(220));
        }
    }

    /// Apply a pointer position to the active colour-picker drag.
    fn theme_drag_to(&mut self, x: f32, y: f32) {
        let Some(d) = self.theme_drag else { return };
        match d {
            ThemeDrag::Pick(t, pd) => self.pick_drag(t, pd, x, y),
            ThemeDrag::BoostAmt => self.boost_ed_drag(x),
            _ => {}
        }
    }

    /// Mouse down inside the theme editor. Returns true when consumed.
    fn theme_down(&mut self, hit: &Hit, x: f32, y: f32) -> bool {
        match *hit {
            Hit::Pick(t, h) => self.pick_down(t, h, x, y),
            Hit::ThemeClose => {
                self.theme_picker = false;
                true
            }
            _ => false,
        }
    }

    // ======================= INPUT =======================
    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| h.clone())
    }

    fn resize_dir(&self, x: f32, y: f32) -> Option<u8> {
        if self.decorations || crate::platform::MAC {
            return None;
        }
        let e = 5.0;
        let (l, r, t, b) = (x < e, x > self.w - e, y < e, y > self.h - e);
        Some(match (l, r, t, b) {
            (true, _, true, _) => 5,
            (_, true, true, _) => 4,
            (true, _, _, true) => 7,
            (_, true, _, true) => 6,
            (true, _, _, _) => 1,
            (_, true, _, _) => 0,
            (_, _, true, _) => 2,
            (_, _, _, true) => 3,
            _ => return None,
        })
    }

    /// Which page (and its pane rect) is under the point.
    fn page_under(&self, x: f32, y: f32) -> Option<(Option<TabId>, R)> {
        if self.peek.is_some() {
            let (cx0, _, cw, _) = self.content_rect();
            let w = (cw * 0.86).max(300.0);
            let h = self.h - 96.0;
            let r = R::new(cx0 + (cw - w) / 2.0, 56.0, w, h);
            return if r.contains(x, y) { Some((None, r)) } else { None };
        }
        for (r, tid, _) in self.pane_rects() {
            if r.contains(x, y) {
                return tid.map(|t| (Some(t), r));
            }
        }
        None
    }

    fn with_page<T>(&mut self, tid: Option<TabId>, f: impl FnOnce(&mut Page) -> T) -> Option<T> {
        match tid {
            None => self.peek.as_mut().map(|p| f(&mut p.page)),
            Some(id) => self.tab_mut(id).and_then(|t| t.page.as_mut()).map(f),
        }
    }

    pub fn handle(&mut self, ev: Ev) -> bool {
        self.web_route(&ev);
        match ev {
            Ev::Move(x, y) => self.on_move(x, y),
            Ev::Down(b, x, y) => self.on_down(b, x, y),
            Ev::Up(b, x, y) => self.on_up(b, x, y),
            Ev::Wheel(dx, dy) => self.on_wheel(dx, dy),
            Ev::Key(k, m) => self.on_key(k, m),
            Ev::Text(t) => self.on_text(&t),
            Ev::KeyUp(k) => {
                self.fish_keys.retain(|x| *x != k);
                if self.fish_at.is_some() {
                    if let (Some(g), Some(gk)) = (&mut self.fishing, game_key(&k)) {
                        g.key(gk, false);
                    }
                }
            }
            Ev::Leave => {
                self.mouse = (-1.0, -1.0);
                self.hover_link = None;
            }
        }
        true
    }

    /// Mouse input over a web page goes to the page too; a press there gives it the
    /// keyboard, a press anywhere else takes the keyboard back.
    fn web_route(&mut self, ev: &Ev) {
        use crate::webtab::WebInput;
        match *ev {
            Ev::Move(_, _) if self.drag.as_ref().map(|d| d.active).unwrap_or(false) => {}
            Ev::Move(x, y) => {
                if let Some(pid) = self.web_press.or_else(|| self.web_at(x, y)) {
                    self.web_input(pid, WebInput::Move(x, y));
                }
            }
            Ev::Down(b, x, y) => match self.web_at(x, y) {
                Some(pid) => {
                    self.web_input(pid, WebInput::Down(b, x, y));
                    self.web_press = Some(pid);
                    self.web_focus = Some(pid);
                }
                None => self.web_focus = None,
            },
            Ev::Up(b, x, y) => {
                if let Some(pid) = self.web_press.take() {
                    self.web_input(pid, WebInput::Up(b, x, y));
                }
            }
            Ev::Wheel(dx, dy) => {
                let (x, y) = self.mouse;
                if let Some(pid) = self.web_at(x, y) {
                    let m = self.mods;
                    self.web_input(pid, WebInput::Wheel(dx, dy, x, y, m));
                }
            }
            _ => {}
        }
    }

    /// The web page that typing goes to: the focused one, while it's on screen.
    fn web_key_target(&self) -> Option<u64> {
        let pid = self.web_focus?;
        let shown = match &self.peek {
            Some(pk) => pk.page.id == pid,
            None => self.space().split.map(|s| [s.a, s.b]).unwrap_or([self.space().active.unwrap_or(0); 2]).iter().any(|&t| self.tab(t).and_then(|t| t.page.as_ref()).map(|p| p.id) == Some(pid)),
        };
        shown.then_some(pid)
    }

    fn on_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.fish_grab {
            if let (Some(g), Some((_, r))) = (&mut self.fishing, self.fish_at) {
                g.pointer(crate::fishing::Ptr::Move, (x - r.x) * self.scale, (y - r.y) * self.scale);
            }
            return;
        }
        if self.theme_drag.is_some() {
            self.theme_drag_to(x, y);
            return;
        }
        if self.resizing_sidebar {
            self.sidebar_w = x.clamp(190.0, 420.0);
            self.dirty_state = true;
            self.cursor = CursorKind::ResizeH;
            return;
        }
        if self.resizing_split {
            let (cx, _, cw, _) = self.content_rect();
            let r = ((x - cx) / cw).clamp(0.2, 0.8);
            if let Some(s) = &mut self.space_mut().split {
                s.ratio = r;
            }
            self.cursor = CursorKind::ResizeH;
            return;
        }
        if let Some(d) = &mut self.drag {
            if !d.active && ((x - d.start.0).abs() > 5.0 || (y - d.start.1).abs() > 5.0) {
                d.active = true;
            }
            if d.active {
                let mut target = None;
                for row in &self.rows {
                    if row.r.contains(x, y) || (matches!(row.before, DropTarget::Space(_)) && R::new(row.r.x - 4.0, row.r.y - 10.0, row.r.w + 8.0, row.r.h + 20.0).contains(x, y)) {
                        if let Some(into) = row.into {
                            let rel = (y - row.r.y) / row.r.h;
                            target = Some(if rel < 0.25 { row.before } else if rel > 0.75 { row.after } else { into });
                        } else if matches!(row.before, DropTarget::Fav(_)) {
                            target = Some(if x < row.r.x + row.r.w / 2.0 { row.before } else { row.after });
                        } else {
                            target = Some(if y < row.r.y + row.r.h / 2.0 { row.before } else { row.after });
                        }
                        break;
                    }
                }
                if target.is_none() {
                    target = self.split_side_at(x, y);
                }
                if let Some(d) = &mut self.drag {
                    d.drop = target;
                }
                self.cursor = CursorKind::Grab;
                return;
            }
        }
        if let Some(m) = &mut self.menu {
            m.hover = None;
        }
        self.hover = self.hit_at(x, y);
        self.cursor = CursorKind::Default;
        self.hover_link = None;
        if self.web_at(x, y).is_some() {
            self.hover_link = self.web_hover.clone();
            self.cursor = self.web_cursor;
            return;
        }
        self.zap_hover = None;
        if let Some(dir) = self.resize_dir(x, y) {
            let _ = dir;
            self.cursor = CursorKind::ResizeH;
            return;
        }
        match &self.hover {
            Some(Hit::SidebarEdge) | Some(Hit::SplitDivider) => self.cursor = CursorKind::ResizeH,
            Some(Hit::Page) | Some(Hit::Pane(_)) if self.cmd.is_none() && self.menu.is_none() => {
                if let Some((tid, r)) = self.page_under(x, y) {
                    let (px, py) = (x - r.x, y - r.y);
                    if self.zap_mode {
                        let bx = self.with_page(tid, |p| p.box_at(px, py)).flatten();
                        self.zap_hover = bx.map(|(_, b)| b);
                        self.cursor = CursorKind::Pointer;
                        return;
                    }
                    let (link, input) = self.with_page(tid, |p| (p.link_at(px, py), p.input_at(px, py))).unwrap_or((None, None));
                    if let Some((_, k)) = input {
                        self.cursor = if matches!(k, InputKind::Text | InputKind::Password | InputKind::TextArea) { CursorKind::Text } else { CursorKind::Pointer };
                    } else if let Some(l) = link {
                        self.cursor = CursorKind::Pointer;
                        let resolved = self.with_page(tid, |p| p.resolve(&l).map(|u| u.to_string())).flatten();
                        self.hover_link = resolved.or(Some(l));
                    }
                }
            }
            Some(Hit::Tab(_)) | Some(Hit::Fav(_)) | Some(Hit::NewTab) | Some(Hit::TabClose(_)) | Some(Hit::Folder(_)) | Some(Hit::MenuItem(_)) | Some(Hit::CmdRow(_)) => self.cursor = CursorKind::Default,
            Some(Hit::UrlPill) => self.cursor = CursorKind::Default,
            _ => {}
        }
    }

    fn is_double(&mut self, x: f32, y: f32) -> bool {
        let dbl = self.last_click.map(|(lx, ly, t)| t.elapsed().as_millis() < 400 && (lx - x).abs() < 5.0 && (ly - y).abs() < 5.0).unwrap_or(false);
        self.last_click = if dbl { None } else { Some((x, y, Instant::now())) };
        dbl
    }

    fn on_down(&mut self, b: Btn, x: f32, y: f32) {
        self.mouse = (x, y);
        let dbl = if b == Btn::Left { self.is_double(x, y) } else { false };
        if b == Btn::Left {
            if let Some(dir) = self.resize_dir(x, y) {
                self.requests.push(Req::Resize(dir));
                return;
            }
        }
        let hit = self.hit_at(x, y);
        if self.setup.is_some() {
            if b == Btn::Left {
                self.setup_down(&hit, x, y);
            }
            return;
        }
        if self.boost_editor.is_none() && self.menu.is_none() && b == Btn::Left && self.perm_down(&hit, x, y) {
            return;
        }
        if let Some(Hit::Pick(t, h)) = hit {
            if self.menu.is_none() && (self.boost_editor.is_none() || t == crate::picker::PickTarget::BoostEditor) {
                if b == Btn::Left {
                    self.pick_down(t, h, x, y);
                }
                return;
            }
        }
        if self.boost_editor.is_some() && self.menu.is_none() {
            if b == Btn::Left {
                self.boost_ed_down(hit, x, y);
            }
            return;
        }
        if self.note_editor.is_some() && self.menu.is_none() && matches!(hit, Some(Hit::NoteBody | Hit::NoteTitle | Hit::NoteText | Hit::NoteDone | Hit::NoteDelete)) {
            if b == Btn::Left {
                self.note_down(hit, x, y);
            }
            return;
        }
        // menu first
        if self.menu.is_some() {
            if let Some(Hit::MenuZoom(z)) = hit {
                // the zoom row keeps the menu open
                self.run_cmd(match z {
                    -1 => Cmd::ZoomOut,
                    0 => Cmd::ZoomReset,
                    _ => Cmd::ZoomIn,
                });
                return;
            }
            if let Some(Hit::MenuItem(i)) = hit {
                if b == Btn::Left {
                    let a = self.menu.as_ref().unwrap().items[i].action.clone();
                    self.menu = None;
                    self.exec(a);
                    return;
                }
            }
            self.menu = None;
            return;
        }
        // commit a rename when clicking elsewhere
        if self.rename.is_some() {
            self.commit_rename();
        }
        if self.cmd.is_some() {
            match hit {
                Some(Hit::CmdRow(i)) => {
                    if let Some(cb) = &mut self.cmd {
                        cb.sel = i;
                    }
                    self.cmd_execute();
                }
                Some(Hit::Overlay) => self.cmd = None,
                _ => {}
            }
            return;
        }
        if self.boost_panel && !matches!(hit, Some(Hit::BoostToggle(_)) | Some(Hit::BoostClose) | Some(Hit::Page) | Some(Hit::BoostPill) | Some(Hit::BoostHue(_)) | Some(Hit::BoostAmt) | Some(Hit::BoostWheel(_))) {
            self.boost_panel = false;
        } else if self.boost_panel && matches!(hit, Some(Hit::Page)) && !self.hits.iter().rev().take(20).any(|(r, h)| matches!(h, Hit::BoostToggle(_)) && r.contains(x, y)) {
            // click inside panel area (non-control) — ignore; click on page outside panel closes it
            let inside = {
                let px = if self.sidebar_visible { self.sidebar_w + 6.0 } else { 20.0 };
                R::new(px, 52.0, 300.0, 400.0).contains(x, y)
            };
            if !inside {
                self.boost_panel = false;
            } else {
                return;
            }
        }
        if self.theme_picker {
            if let Some(h) = &hit {
                if b == Btn::Left && self.theme_down(&h.clone(), x, y) {
                    return;
                }
            }
            let inside = self.picker_geom().contains(x, y);
            if !inside {
                self.theme_picker = false;
            } else {
                return;
            }
        }
        let Some(hit) = hit else { return };
        if b == Btn::Right {
            self.context_menu(hit, x, y);
            return;
        }
        if b == Btn::Middle {
            match hit {
                Hit::Tab(id) => self.close_tab(id),
                Hit::Page | Hit::Pane(_) => {
                    if let Some((tid, r)) = self.page_under(x, y) {
                        let link = self.with_page(tid, |p| p.link_at(x - r.x, y - r.y).and_then(|l| p.resolve(&l))).flatten();
                        if let Some(u) = link {
                            self.open_background(&u.to_string());
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match hit {
            Hit::MainMenu => self.open_main_menu(),
            Hit::WinClose => self.requests.push(Req::Close),
            Hit::WinMin => self.requests.push(Req::Minimize),
            Hit::WinMax => self.requests.push(Req::Maximize),
            Hit::DragArea => {
                if dbl {
                    self.requests.push(Req::Maximize);
                } else {
                    self.requests.push(Req::Drag);
                }
            }
            Hit::Back => self.go_back(),
            Hit::Fwd => self.go_forward(),
            Hit::Reload => {
                if self.active_tab().map(|t| t.loading()).unwrap_or(false) {
                    if let Some(p) = self.active_page_mut() {
                        p.load_id += 1;
                        p.loading = false;
                    }
                } else {
                    self.reload();
                }
            }
            Hit::ToggleSidebar => self.run_cmd(Cmd::ToggleSidebar),
            Hit::UrlPill => self.open_cmd(CmdMode::EditUrl),
            Hit::BoostPill => self.boost_panel = !self.boost_panel,
            Hit::Fav(id) | Hit::Tab(id) => {
                if dbl {
                    if let Hit::Tab(_) = hit {
                        let title = self.tab(id).map(|t| t.display_title()).unwrap_or_default();
                        self.rename = Some(Rename { target: RenameTarget::Tab(id), edit: LineEdit::new(&title) });
                        self.drag = None;
                        return;
                    }
                }
                let label = self.tab(id).map(|t| t.display_title()).unwrap_or_default();
                self.drag = Some(Drag { tab: id, start: (x, y), active: false, drop: None, label });
            }
            Hit::TabClose(id) => self.close_tab(id),
            Hit::Folder(fid) => {
                if dbl {
                    self.exec(Action::FolderRename(fid));
                } else {
                    for e in &mut self.space_mut().pinned {
                        if let Entry::Folder(f) = e {
                            if f.id == fid {
                                f.open = !f.open;
                            }
                        }
                    }
                    self.dirty_state = true;
                }
            }
            Hit::NewTab => self.open_cmd(CmdMode::NewTab),
            Hit::Clear => self.run_cmd(Cmd::ClearToday),
            Hit::Space(i) => self.switch_space(i),
            Hit::AddSpace => self.new_space(),
            Hit::Library => self.toggle_library(),
            Hit::LibItem(i) => self.library_section(i),
            Hit::LibBack => self.close_library(),
            Hit::LibSpace(k) => {
                self.close_library();
                self.switch_space(k);
            }
            Hit::SpaceTitle => {
                if dbl {
                    self.run_cmd(Cmd::RenameSpace);
                }
            }
            Hit::SidebarEdge => self.resizing_sidebar = true,
            Hit::SplitDivider => self.resizing_split = true,
            Hit::PeekClose | Hit::Overlay => self.peek = None,
            Hit::PeekBack => self.go_back(),
            Hit::PeekExpand => {
                if let Some(pk) = self.peek.take() {
                    let id = self.id();
                    let mut t = Tab::new(id, &pk.page.url.to_string());
                    t.title = pk.page.title.clone();
                    t.favicon = pk.page.favicon.clone();
                    t.page = Some(pk.page);
                    self.space_mut().today.insert(0, t);
                    self.activate(id);
                }
            }
            Hit::Swatch(i) => {
                self.space_mut().hue = HUES[i];
                self.dirty_state = true;
            }
            Hit::ThemeDark => {
                let d = !self.space().dark;
                self.space_mut().dark = d;
                self.dirty_state = true;
            }
            Hit::ThemeClose => self.theme_picker = false,
            Hit::BoostClose => self.boost_panel = false,
            Hit::BoostToggle(n) => self.boost_toggle(n),
            Hit::BoostHue(i) => {
                if let Some((_, b)) = self.boost_mut() {
                    b.tint = if i < 0 { None } else { Some(crate::boostedit::BOOST_HUES[i as usize]) };
                    if b.tint_amt <= 0.0 {
                        b.tint_amt = 0.6;
                    }
                }
                self.apply_boost();
            }
            Hit::BoostAmt => {
                let (sx, sw) = self.boost_amt_track;
                self.theme_drag = Some(ThemeDrag::PanelAmt(sx, sw));
                self.theme_drag_to(x, y);
            }
            Hit::BoostWheel(ed) => {
                self.theme_drag = Some(ThemeDrag::TintWheel(ed));
                self.theme_drag_to(x, y);
            }
            Hit::FindClose => self.close_find(),
            Hit::FindNext => self.find_step(1),
            Hit::FindPrev => self.find_step(-1),
            Hit::ZapDone => {
                self.zap_mode = false;
                self.zap_hover = None;
            }
            Hit::Pane(is_b) => {
                if let Some(s) = &mut self.space_mut().split {
                    s.focus_b = is_b;
                }
                self.page_click(x, y, self.mods);
            }
            Hit::Page => self.page_click(x, y, self.mods),
            _ => {}
        }
    }

    fn on_up(&mut self, b: Btn, x: f32, y: f32) {
        if self.fish_grab && b == Btn::Left {
            self.fish_grab = false;
            if let (Some(g), Some((_, r))) = (&mut self.fishing, self.fish_at) {
                g.pointer(crate::fishing::Ptr::Up, (x - r.x) * self.scale, (y - r.y) * self.scale);
            }
            self.fish_requests();
            return;
        }
        self.theme_drag = None;
        self.resizing_sidebar = false;
        self.resizing_split = false;
        if b != Btn::Left {
            return;
        }
        if let Some(d) = self.drag.take() {
            if d.active {
                if let Some(target) = d.drop {
                    self.do_drop(d.tab, target);
                }
            } else {
                // simple click → activate
                let _ = (x, y);
                self.activate_from_sidebar(d.tab);
            }
        }
    }

    fn activate_from_sidebar(&mut self, id: TabId) {
        let was_unloaded = self.tab(id).map(|t| t.page.is_none()).unwrap_or(false);
        // pinned tab clicked while already active & off home → nothing; Arc keeps state
        self.activate(id);
        if was_unloaded {
            if let Some(t) = self.tab_mut(id) {
                if let Some(h) = t.home_url.clone() {
                    let _ = h;
                }
            }
        }
    }

    /// Dragging a tab over the outer quarter of the page offers to split with it.
    fn split_side_at(&self, x: f32, y: f32) -> Option<DropTarget> {
        let d = self.drag.as_ref()?;
        let cur = self.active_id()?;
        if self.peek.is_some() || self.library.is_some() || d.tab == cur {
            return None;
        }
        let (cx, cy, cw, ch) = self.content_rect();
        if !R::new(cx, cy, cw, ch).contains(x, y) || (!self.sidebar_visible && self.sidebar_reveal > 0.5 && x < self.sidebar_w + 10.0) {
            return None;
        }
        let edge = (cw * 0.3).min(320.0);
        if x < cx + edge {
            Some(DropTarget::SplitSide(true))
        } else if x > cx + cw - edge {
            Some(DropTarget::SplitSide(false))
        } else {
            None
        }
    }

    /// Opens `id` beside the current page, on the left or right.
    fn split_drop(&mut self, id: TabId, left: bool) {
        let Some(cur) = self.active_id() else { return };
        if cur == id {
            return;
        }
        self.ensure_page(id);
        self.ensure_page(cur);
        let (a, b) = if left { (id, cur) } else { (cur, id) };
        self.space_mut().split = Some(Split { a, b, ratio: 0.5, focus_b: !left });
        self.dirty_state = true;
    }

    fn do_drop(&mut self, id: TabId, target: DropTarget) {
        if let DropTarget::SplitSide(left) = target {
            self.split_drop(id, left);
            return;
        }
        // Compute index adjustment when moving within the same list
        let mut target = target;
        let src = self.locate(id);
        if let (Some(src), t) = (src, target) {
            target = match (src, t) {
                (DropTarget::Fav(i), DropTarget::Fav(j)) if i < j => DropTarget::Fav(j - 1),
                (DropTarget::Pinned(i), DropTarget::Pinned(j)) if i < j => DropTarget::Pinned(j - 1),
                (DropTarget::Today(i), DropTarget::Today(j)) if i < j => DropTarget::Today(j - 1),
                (DropTarget::Folder(f, i), DropTarget::Folder(g, j)) if f == g && i < j => DropTarget::Folder(g, j - 1),
                _ => t,
            };
        }
        if let DropTarget::Space(si) = target {
            if si == self.active_space {
                return;
            }
            let was_active = self.active_id() == Some(id);
            if let Some(t) = self.take_tab(id) {
                let name = self.spaces[si].name.clone();
                self.insert_tab(t, target);
                self.toast(&format!("Moved to {name}"));
                if was_active {
                    let next = self.space().today.first().map(|t| t.id);
                    self.space_mut().active = None;
                    self.space_mut().split = None;
                    if let Some(n) = next {
                        self.activate(n);
                    }
                }
            }
            return;
        }
        if let Some(t) = self.take_tab(id) {
            self.insert_tab(t, target);
            if matches!(target, DropTarget::Fav(_)) {
                self.toast("Added to Favorites — shared across all Spaces");
            }
        }
    }

    fn locate(&self, id: TabId) -> Option<DropTarget> {
        if let Some(i) = self.favorites.iter().position(|t| t.id == id) {
            return Some(DropTarget::Fav(i));
        }
        let sp = self.space();
        for (i, e) in sp.pinned.iter().enumerate() {
            match e {
                Entry::Tab(t) if t.id == id => return Some(DropTarget::Pinned(i)),
                Entry::Folder(f) => {
                    if let Some(j) = f.tabs.iter().position(|t| t.id == id) {
                        return Some(DropTarget::Folder(f.id, j));
                    }
                }
                _ => {}
            }
        }
        sp.today.iter().position(|t| t.id == id).map(DropTarget::Today)
    }

    fn on_wheel(&mut self, _dx: f32, dy: f32) {
        if self.setup.is_some() {
            return;
        }
        if self.cmd.is_some() || self.menu.is_some() {
            return;
        }
        let (x, y) = self.mouse;
        if self.peek.is_none() && (self.sidebar_visible && x < self.sidebar_w || (!self.sidebar_visible && self.sidebar_reveal > 0.5 && x < self.sidebar_w)) {
            self.sidebar_scroll = (self.sidebar_scroll - dy).max(0.0);
            return;
        }
        if let Some((tid, r)) = self.page_under(x, y) {
            self.with_page(tid, |p| {
                p.target_scroll = (p.target_scroll - dy).clamp(0.0, (p.content_height() - r.h).max(0.0));
            });
        } else if let Some(pk) = &mut self.peek {
            let _ = pk;
        }
    }

    pub fn open_internal(&mut self, url: &str) {
        // reuse an existing tab with this URL in the active space
        let existing = self.visible_tabs().into_iter().find(|&id| self.tab(id).map(|t| t.url == url).unwrap_or(false));
        if let Some(id) = existing {
            self.activate(id);
            self.reload();
        } else {
            self.new_tab(url);
        }
    }

    fn open_background(&mut self, url: &str) {
        let id = self.id();
        let t = Tab::new(id, url);
        let pos = self.space().today.iter().position(|t| Some(t.id) == self.active_id()).map(|p| p + 1).unwrap_or(0);
        self.space_mut().today.insert(pos, t);
        self.ensure_page(id);
        self.toast("Opened in background");
        self.dirty_state = true;
    }

    fn page_click(&mut self, x: f32, y: f32, mods: Mods) {
        let Some((tid, r)) = self.page_under(x, y) else { return };
        if let Some((fid, fr)) = self.fish_at {
            if tid == Some(fid) && fr.contains(x, y) && self.peek.is_none() {
                if let Some(g) = &mut self.fishing {
                    g.pointer(crate::fishing::Ptr::Down, (x - fr.x) * self.scale, (y - fr.y) * self.scale);
                    self.fish_grab = true;
                }
                self.fish_requests();
                return;
            }
        }
        let (px, py) = (x - r.x, y - r.y);
        if self.zap_mode && tid.is_some() {
            let target = self.with_page(tid, |p| p.box_at(px, py).map(|(n, _)| p.selector_for(n))).flatten();
            if let Some(sel) = target {
                if !sel.is_empty() {
                    if let Some((_, b)) = self.boost_mut() {
                        b.zaps.push(sel);
                    }
                    self.apply_boost();
                    self.zap_hover = None;
                    self.toast("Zapped! Undo anytime from the Boost panel");
                }
            }
            return;
        }
        // scripts see the click first and may cancel the default action
        let target = self.with_page(tid, |p| p.event_target(px, py)).flatten();
        if let Some(n) = target {
            let init = format!("{{\"clientX\":{px},\"clientY\":{py},\"button\":0,\"ctrlKey\":{},\"shiftKey\":{}}}", mods.ctrl, mods.shift);
            let prevented = self.with_page(tid, |p| {
                p.js_event(n as i64, "mousedown", &init, false);
                p.js_event(n as i64, "mouseup", &init, false);
                p.js_event(n as i64, "click", &init, true)
            });
            if prevented == Some(true) {
                return;
            }
        }
        let input = self.with_page(tid, |p| p.input_at(px, py)).flatten();
        if let Some((node, kind)) = input {
            match kind {
                InputKind::Checkbox | InputKind::Radio => {
                    self.with_page(tid, |p| {
                        let cur = p.form.checked.get(&node).copied().unwrap_or_else(|| p.doc.as_ref().and_then(|d| d.element(node)).map(|e| e.attr("checked").is_some()).unwrap_or(false));
                        if kind == InputKind::Radio {
                            // uncheck others with same name
                            if let Some(doc) = p.doc.clone() {
                                let name = doc.element(node).and_then(|e| e.attr("name")).unwrap_or("").to_string();
                                for n in doc.find_all("input") {
                                    if doc.element(n).and_then(|e| e.attr("name")) == Some(name.as_str()) {
                                        p.form.checked.insert(n, false);
                                    }
                                }
                            }
                            p.form.checked.insert(node, true);
                        } else {
                            p.form.checked.insert(node, !cur);
                        }
                        p.dirty = true;
                    });
                }
                InputKind::Submit => {
                    let cancelled = self.with_page(tid, |p| {
                        let form = p.doc.as_ref().and_then(|d| std::iter::once(node).chain(d.ancestors(node)).find(|&n| d.tag(n) == "form"));
                        form.map(|f| p.js_event(f as i64, "submit", "", true)).unwrap_or(false)
                    });
                    let sub = if cancelled == Some(true) { None } else { self.with_page(tid, |p| p.submit_form(node)).flatten() };
                    if let Some((u, m, body)) = sub {
                        self.nav_in(tid, u, &m, body);
                    }
                }
                InputKind::Select => {
                    let opts = self.with_page(tid, |p| p.select_options(node)).unwrap_or_default();
                    let items = opts.into_iter().map(|o| MenuItem { label: o.clone(), hint: String::new(), icon: None, action: Action::SelectOption(node, o) }).collect();
                    self.menu = Some(Menu { x, y, items, hover: None });
                    self.select_popup = Some((node, r, vec![]));
                }
                _ => {
                    self.with_page(tid, |p| {
                        p.form.focused = Some(node);
                        p.dirty = true;
                    });
                }
            }
            return;
        }
        // blur inputs
        self.with_page(tid, |p| {
            if p.form.focused.is_some() {
                p.form.focused = None;
                p.dirty = true;
            }
        });
        let link = self.with_page(tid, |p| p.link_at(px, py)).flatten();
        if std::env::var("DRIFT_DEBUG").is_ok() {
            eprintln!("page_click {px},{py} link={link:?} mods={mods:?}");
        }
        if let Some(l) = link {
            let Some(u) = self.with_page(tid, |p| p.resolve(&l)).flatten() else { return };
            if u.scheme == "javascript" {
                let code = u.raw.clone().unwrap_or_default();
                let code = code.strip_prefix("javascript:").unwrap_or(&code).to_string();
                let code = String::from_utf8_lossy(&crate::net::percent_decode(&code)).to_string();
                self.with_page(tid, |p| p.js_eval(&code));
                return;
            }
            if mods.primary() {
                self.open_background(&u.to_string());
                return;
            }
            if mods.shift {
                self.open_peek(&u.to_string());
                return;
            }
            // Arc: links from pinned/favorite tabs to another site open in Peek
            if let Some(id) = tid {
                let pinned = self.is_pinned(id) || self.is_favorite(id);
                let host = self.tab(id).and_then(|t| Url::parse(&t.url)).map(|u| u.host).unwrap_or_default();
                if pinned && !u.host.is_empty() && u.host != host && !host.is_empty() {
                    self.open_peek(&u.to_string());
                    return;
                }
            }
            self.nav_in(tid, u, "GET", None);
        }
    }

    fn nav_in(&mut self, tid: Option<TabId>, u: Url, method: &str, body: Option<Vec<u8>>) {
        match tid {
            Some(id) => self.navigate(id, u, method, body),
            None => {
                let jar = self.jar();
                if let Some(pk) = self.peek.as_mut() {
                    let cur = pk.page.url.to_string();
                    pk.back.push(cur);
                }
                if let Some(mut pk) = self.peek.take() {
                    self.start_load(&mut pk.page, u, method, body, jar);
                    self.peek = Some(pk);
                }
            }
        }
    }

    pub fn open_peek(&mut self, url: &str) {
        let Some(u) = Url::parse(url) else { return };
        let mut p = Page::new(u.clone());
        let jar = self.jar();
        self.start_load(&mut p, u, "GET", None, jar);
        self.peek = Some(Peek { page: p, opened: Instant::now(), back: vec![] });
    }

    fn context_menu(&mut self, hit: Hit, x: f32, y: f32) {
        let mi = |label: &str, hint: &str, icon: Icon, action: Action| MenuItem { label: label.into(), hint: hint.into(), icon: Some(icon), action };
        let sep = || MenuItem { label: "-".into(), hint: String::new(), icon: None, action: Action::None };
        let mut items = vec![];
        match hit {
            Hit::Tab(id) | Hit::Fav(id) => {
                let pinned = self.is_pinned(id);
                let fav = self.is_favorite(id);
                items.push(mi("Rename…", "", Icon::Edit, Action::Tab(id, TabOp::Rename)));
                items.push(mi("Duplicate", "", Icon::Duplicate, Action::Tab(id, TabOp::Duplicate)));
                items.push(mi("Copy URL", "", Icon::Link, Action::Tab(id, TabOp::CopyUrl)));
                items.push(sep());
                if !fav {
                    items.push(if pinned { mi("Unpin Tab", "Ctrl+D", Icon::Pin, Action::Tab(id, TabOp::Unpin)) } else { mi("Pin Tab", "Ctrl+D", Icon::Pin, Action::Tab(id, TabOp::Pin)) });
                    items.push(mi("Add to Favorites", "", Icon::Star, Action::Tab(id, TabOp::Favorite)));
                } else {
                    items.push(mi("Remove from Favorites", "", Icon::Star, Action::Tab(id, TabOp::Unfavorite)));
                }
                if pinned || fav {
                    items.push(mi("Go Back to Pinned URL", "", Icon::Pin, Action::Tab(id, TabOp::ResetPinned)));
                }
                if Some(id) != self.active_id() {
                    items.push(mi("Open in Split View", "", Icon::Split, Action::Tab(id, TabOp::Split)));
                }
                items.push(mi("Open in Little Drift", "", Icon::Little, Action::Tab(id, TabOp::Little)));
                if !fav {
                    for (i, s) in self.spaces.iter().enumerate() {
                        if i != self.active_space {
                            items.push(mi(&format!("Move to {}", s.name), "", Icon::Space, Action::Tab(id, TabOp::MoveToSpace(i))));
                        }
                    }
                }
                items.push(sep());
                items.push(mi(if pinned || fav { "Unload Tab" } else { "Close Tab" }, "Ctrl+W", Icon::Close, Action::Tab(id, TabOp::Close)));
            }
            Hit::NewTab => {
                items.push(mi("New Tab", "Ctrl+T", Icon::Plus, Action::Cmd(Cmd::NewTab)));
                items.push(mi("New Boost…", "", Icon::Boost, Action::Cmd(Cmd::NewBoost)));
                items.push(mi("New Little Drift Window", "Ctrl+Alt+N", Icon::Little, Action::Cmd(Cmd::LittleArc)));
                items.push(mi("New Split View", "Ctrl+Shift+=", Icon::Split, Action::Cmd(Cmd::SplitView)));
                items.push(sep());
                items.push(mi("New Folder", "", Icon::Folder, Action::Cmd(Cmd::NewFolder)));
                items.push(mi("New Space", "", Icon::Space, Action::Cmd(Cmd::NewSpace)));
            }
            Hit::Folder(fid) => {
                items.push(mi("Rename Folder…", "", Icon::Edit, Action::FolderRename(fid)));
                items.push(mi("Delete Folder", "", Icon::Trash, Action::FolderDelete(fid)));
            }
            Hit::Space(_) | Hit::SpaceTitle | Hit::AddSpace => {
                if let Hit::Space(i) = hit {
                    self.switch_space(i);
                }
                items.push(mi("Rename Space…", "", Icon::Edit, Action::Cmd(Cmd::RenameSpace)));
                items.push(mi("Edit Theme…", "", Icon::Palette, Action::Cmd(Cmd::SpaceTheme)));
                items.push(mi("New Folder", "", Icon::Folder, Action::Cmd(Cmd::NewFolder)));
                items.push(mi("New Space", "", Icon::Plus, Action::Cmd(Cmd::NewSpace)));
                items.push(sep());
                items.push(mi("Delete Space", "", Icon::Trash, Action::Cmd(Cmd::DeleteSpace)));
            }
            Hit::Page | Hit::Pane(_) => {
                let Some((tid, r)) = self.page_under(x, y) else { return };
                let link = self.with_page(tid, |p| p.link_at(x - r.x, y - r.y).and_then(|l| p.resolve(&l))).flatten();
                if let Some(u) = link {
                    let us = u.to_string();
                    items.push(mi("Open Link in New Tab", "Ctrl+Click", Icon::Plus, Action::OpenNewTab(us.clone())));
                    items.push(mi("Open Link in Peek", "Shift+Click", Icon::Expand, Action::Peek(us.clone())));
                    items.push(mi("Open Link in Split View", "", Icon::Split, Action::OpenSplit(us.clone())));
                    items.push(mi("Open Link in Little Drift", "", Icon::Little, Action::LittleLink(us.clone())));
                    items.push(mi("Copy Link", "", Icon::Link, Action::CopyText(us)));
                    items.push(sep());
                }
                items.push(mi("Back", "Alt+←", Icon::Back, Action::Cmd(Cmd::Back)));
                items.push(mi("Forward", "Alt+→", Icon::Forward, Action::Cmd(Cmd::Forward)));
                items.push(mi("Reload", "Ctrl+R", Icon::Reload, Action::Cmd(Cmd::Reload)));
                items.push(sep());
                items.push(mi("Boost This Site…", "Ctrl+Shift+B", Icon::Boost, Action::Cmd(Cmd::Boost)));
                items.push(mi("Zap Elements", "", Icon::Zap, Action::Cmd(Cmd::Zap)));
                items.push(mi("Reader Mode", "Ctrl+Shift+R", Icon::Reader, Action::Cmd(Cmd::Reader)));
                items.push(mi("Find in Page", "Ctrl+F", Icon::Search, Action::Cmd(Cmd::Find)));
                items.push(mi("Capture Page", "Ctrl+Shift+2", Icon::Camera, Action::Cmd(Cmd::Capture)));
                items.push(mi("Copy Page URL", "Ctrl+Shift+C", Icon::Copy, Action::Cmd(Cmd::CopyUrl)));
            }
            _ => return,
        }
        self.menu = Some(Menu { x, y, items, hover: None });
    }

    // ======================= KEYBOARD =======================
    fn on_text(&mut self, t: &str) {
        if t.chars().all(|c| c.is_control()) {
            return;
        }
        if let Some((fid, _)) = self.fish_at {
            if self.active_id() == Some(fid) && self.peek.is_none() && self.cmd.is_none() && self.find.is_none() && self.rename.is_none() && self.boost_editor.is_none() {
                let mut c = t.chars();
                if let (Some(ch), None) = (c.next(), c.next()) {
                    if ch != ' ' {
                        if let Some(g) = &mut self.fishing {
                            g.key(crate::fishing::GKey::Char(ch), true);
                        }
                    }
                }
                return;
            }
        }
        if self.boost_editor.is_some() {
            self.boost_ed_text(t);
            return;
        }
        if self.note_editor.is_some() && self.cmd.is_none() && self.rename.is_none() && self.find.is_none() {
            self.note_text(t);
            return;
        }
        if let Some(rn) = &mut self.rename {
            rn.edit.insert(t);
            return;
        }
        if let Some(cb) = &mut self.cmd {
            cb.edit.insert(t);
            cb.sel = 0;
            self.build_results();
            return;
        }
        if let Some(f) = &mut self.find {
            f.insert(t);
            self.update_find();
            return;
        }
        if let Some(pid) = self.web_key_target() {
            self.web_input(pid, crate::webtab::WebInput::Text(t.to_string()));
            return;
        }
        // page input
        if let Some(p) = self.active_page_mut() {
            if let Some(n) = p.form.focused {
                let doc = p.doc.clone();
                let cur = p.form.values.get(&n).cloned().unwrap_or_else(|| doc.as_ref().and_then(|d| d.element(n)).and_then(|e| e.attr("value")).unwrap_or("").to_string());
                p.form.values.insert(n, cur + t);
                p.dirty = true;
                p.js_event(n as i64, "input", &format!("{{\"data\":{:?}}}", t), false);
                return;
            }
        }
        if t == " " {
            self.scroll_page(0.85, true);
        }
    }

    fn scroll_page(&mut self, amount: f32, pages: bool) {
        let (_, vh) = self.view_size();
        if let Some(p) = self.active_page_mut() {
            let d = if pages { vh * amount } else { amount };
            p.target_scroll = (p.target_scroll + d).clamp(0.0, (p.content_height() - vh).max(0.0));
        }
    }

    fn update_find(&mut self) {
        let fonts = self.fonts.clone();
        let q = self.find.as_ref().map(|f| f.text.clone()).unwrap_or_default();
        let (_, vh) = self.view_size();
        if let Some(p) = self.active_page_mut() {
            if p.web {
                p.find_idx = 0;
                let id = p.id;
                self.web_cmds.push((id, crate::webtab::WebCmd::Find(q, 0)));
                return;
            }
            p.refine_find(&fonts, &q);
            p.scroll_to_find(vh);
        }
    }

    fn find_step(&mut self, d: i32) {
        let (_, vh) = self.view_size();
        let q = self.find.as_ref().map(|f| f.text.clone()).unwrap_or_default();
        let mut web = None;
        if let Some(p) = self.active_page_mut() {
            let n = p.find.len();
            if n > 0 {
                p.find_idx = ((p.find_idx as i32 + d).rem_euclid(n as i32)) as usize;
                if p.web {
                    web = Some((p.id, p.find_idx));
                } else {
                    p.scroll_to_find(vh);
                }
            }
        }
        if let Some((id, i)) = web {
            self.web_cmds.push((id, crate::webtab::WebCmd::Find(q, i)));
        }
    }

    fn close_find(&mut self) {
        self.find = None;
        let mut web = None;
        if let Some(p) = self.active_page_mut() {
            p.find.clear();
            web = p.web.then_some(p.id);
        }
        if let Some(id) = web {
            self.web_cmds.push((id, crate::webtab::WebCmd::Eval("document.getElementById('__drift_find')?.remove()".into())));
        }
    }

    fn commit_rename(&mut self) {
        let Some(rn) = self.rename.take() else { return };
        let name = rn.edit.text.trim().to_string();
        match rn.target {
            RenameTarget::Tab(id) => {
                if let Some(t) = self.tab_mut(id) {
                    t.custom_title = if name.is_empty() || name == t.title { None } else { Some(name) };
                }
            }
            RenameTarget::Space(i) => {
                if !name.is_empty() && i < self.spaces.len() {
                    self.spaces[i].name = name;
                }
            }
            RenameTarget::Folder(fid) => {
                for e in &mut self.space_mut().pinned {
                    if let Entry::Folder(f) = e {
                        if f.id == fid && !name.is_empty() {
                            f.name = name.clone();
                        }
                    }
                }
            }
        }
        self.dirty_state = true;
    }

    fn on_key(&mut self, k: K, m: Mods) {
        let mut clip = self.clipboard.take();
        let handled = self.on_key_inner(&k, m, &mut clip);
        self.clipboard = clip;
        let _ = handled;
    }

    fn on_key_inner(&mut self, k: &K, m: Mods, clip: &mut Option<arboard::Clipboard>) -> bool {
        if self.setup.is_some() {
            if *k == K::Enter {
                self.setup_key_enter();
            }
            return true;
        }
        if self.boost_editor.is_some() {
            return self.boost_ed_key(k, m, clip);
        }
        // the app's own shortcuts still work while writing a note
        let app_key = m.primary() && matches!(k, K::Char('t' | 'w' | 'l' | 'k' | 'n' | 'q' | 'b' | ',')) || matches!(k, K::F5 | K::F6);
        if self.note_editor.is_some() && self.cmd.is_none() && self.rename.is_none() && self.find.is_none() && self.menu.is_none() && !app_key {
            return self.note_key(k, m, clip);
        }
        if self.menu.is_some() {
            if *k == K::Esc {
                self.menu = None;
            }
            return true;
        }
        if *k == K::Esc && self.perm_esc() {
            return true;
        }
        if let Some(rn) = &mut self.rename {
            match k {
                K::Enter => self.commit_rename(),
                K::Esc => self.rename = None,
                _ => {
                    rn.edit.key(k, m, clip);
                }
            }
            return true;
        }
        if let Some(cb) = &mut self.cmd {
            match k {
                K::Esc => self.cmd = None,
                K::Enter => self.cmd_execute(),
                K::Down => cb.sel = (cb.sel + 1).min(cb.results.len().saturating_sub(1)),
                K::Up => cb.sel = cb.sel.saturating_sub(1),
                K::Tab => {
                    if m.shift {
                        cb.sel = cb.sel.saturating_sub(1)
                    } else {
                        cb.sel = (cb.sel + 1).min(cb.results.len().saturating_sub(1))
                    }
                }
                _ => {
                    if cb.edit.key(k, m, clip) {
                        cb.sel = 0;
                        self.build_results();
                    } else if m.primary() {
                        // allow global shortcuts like Ctrl+T to toggle
                        if *k == K::Char('t') || *k == K::Char('l') {
                            self.cmd = None;
                        }
                    }
                }
            }
            return true;
        }
        if let Some(f) = &mut self.find {
            match k {
                K::Esc => {
                    self.close_find();
                    return true;
                }
                K::Enter => {
                    self.find_step(if m.shift { -1 } else { 1 });
                    return true;
                }
                _ => {
                    if f.key(k, m, clip) {
                        self.update_find();
                        return true;
                    }
                }
            }
        }
        // Drift Fishing takes plain keys while it is on screen
        if let Some((fid, _)) = self.fish_at {
            if self.active_id() == Some(fid) && self.peek.is_none() && !m.primary() && !m.alt {
                if let Some(gk) = game_key(k) {
                    // ignore auto-repeat for held keys
                    if self.fish_keys.contains(k) {
                        return true;
                    }
                    if matches!(k, K::Space | K::Enter) {
                        self.fish_keys.push(k.clone());
                    }
                    let used = self.fishing.as_mut().map(|g| g.key(gk, true)).unwrap_or(false);
                    self.fish_requests();
                    if used {
                        return true;
                    }
                }
            }
        }
        // a web page with the keyboard gets plain keys and its editing shortcuts
        if let Some(pid) = self.web_key_target() {
            let editing = matches!(k, K::Char('c') | K::Char('v') | K::Char('x') | K::Char('a') | K::Char('z') | K::Char('y') | K::Back | K::Del | K::Left | K::Right | K::Home | K::End);
            if !m.alt && !matches!(k, K::F5 | K::F6) && (!m.primary() || editing) {
                // a space comes again as typed text
                if *k != K::Space || m.primary() {
                    self.web_input(pid, crate::webtab::WebInput::Key(k.clone(), m, true));
                    self.web_input(pid, crate::webtab::WebInput::Key(k.clone(), m, false));
                }
                return true;
            }
        }
        // focused page input
        let focused = self.active_page_mut().and_then(|p| p.form.focused);
        if let Some(n) = focused {
            if !m.primary() || matches!(k, K::Char('v') | K::Char('a') | K::Back) {
                match k {
                    K::Esc => {
                        if let Some(p) = self.active_page_mut() {
                            p.form.focused = None;
                            p.dirty = true;
                        }
                        return true;
                    }
                    K::Enter => {
                        let sub = self.active_page_mut().and_then(|p| p.submit_form(n));
                        if let Some((u, me, body)) = sub {
                            let tid = if self.peek.is_some() { None } else { self.active_id() };
                            self.nav_in(tid, u, &me, body);
                        }
                        return true;
                    }
                    K::Tab => {
                        // focus next text input
                        if let Some(p) = self.active_page_mut() {
                            if let Some(l) = &p.layout {
                                let ins: Vec<_> = l.out.inputs.iter().filter(|(_, _, k)| matches!(k, InputKind::Text | InputKind::Password | InputKind::TextArea)).map(|(_, n, _)| *n).collect();
                                if let Some(pos) = ins.iter().position(|&x| x == n) {
                                    p.form.focused = ins.get(pos + 1).or(ins.first()).copied();
                                    p.dirty = true;
                                }
                            }
                        }
                        return true;
                    }
                    _ => {
                        let pasted = if *k == K::Char('v') && m.primary() { clip.as_mut().and_then(|c| c.get_text().ok()) } else { None };
                        if let Some(p) = self.active_page_mut() {
                            let doc = p.doc.clone();
                            let mut cur = p.form.values.get(&n).cloned().unwrap_or_else(|| doc.as_ref().and_then(|d| d.element(n)).and_then(|e| e.attr("value")).unwrap_or("").to_string());
                            match k {
                                K::Back => {
                                    if m.primary() {
                                        cur.clear();
                                    } else {
                                        cur.pop();
                                    }
                                }
                                K::Char('a') if m.primary() => {}
                                _ => {
                                    if let Some(t) = pasted {
                                        cur.push_str(&t);
                                    } else if *k == K::Space {
                                        // handled via Text event
                                    } else {
                                        return false;
                                    }
                                }
                            }
                            p.form.values.insert(n, cur);
                            p.dirty = true;
                            p.js_event(n as i64, "input", "", false);
                        }
                        return true;
                    }
                }
            }
        }
        if *k == K::Esc {
            if self.peek.is_some() {
                self.peek = None;
            } else if self.zap_mode {
                self.zap_mode = false;
            } else if self.boost_panel || self.theme_picker {
                self.boost_panel = false;
                self.theme_picker = false;
            } else if let Some(p) = self.active_page_mut() {
                if p.loading {
                    p.load_id += 1;
                    p.loading = false;
                }
            }
            return true;
        }
        // page scripts get keys that aren't browser shortcuts
        if !m.primary() && !m.alt && self.cmd.is_none() && self.find.is_none() && self.rename.is_none() {
            if let Some(name) = crate::jsglue::key_name(k) {
                let init = format!("{{\"key\":{:?},\"shiftKey\":{}}}", name, m.shift);
                let prevented = self.active_page_mut().map(|pg| {
                    let target = pg.form.focused.map(|f| f as i64).or_else(|| pg.doc.as_ref().and_then(|d| d.find_tag(0, "body")).map(|b| b as i64)).unwrap_or(0);
                    let pr = pg.js_event(target, "keydown", &init, true);
                    pg.js_event(target, "keyup", &init, false);
                    pr
                });
                if prevented == Some(true) {
                    return true;
                }
            }
        }
        let p = m.primary();
        let cmd = match (k, p, m.shift, m.alt) {
            (K::Char('t'), true, false, _) => Some(Cmd::NewTab),
            (K::Char('t'), true, true, _) => Some(Cmd::ReopenArchived),
            (K::Char('l'), true, _, _) | (K::F6, _, _, _) => Some(Cmd::EditUrl),
            (K::Char('w'), true, _, _) => Some(Cmd::CloseTab),
            (K::Char('r'), true, false, _) | (K::F5, _, _, _) => Some(Cmd::Reload),
            (K::Char('r'), true, true, _) => Some(Cmd::Reader),
            (K::Char('s'), true, false, _) => Some(Cmd::ToggleSidebar),
            (K::Char('d'), true, false, _) => Some(Cmd::PinTab),
            (K::Char('f'), true, false, _) => Some(Cmd::Find),
            (K::Char('y'), true, false, _) => Some(Cmd::Library),
            (K::Char('y'), true, true, _) => Some(Cmd::Downloads),
            (K::Char('q'), true, false, _) => Some(Cmd::Quit),
            (K::Char('b'), true, true, _) => Some(Cmd::Boost),
            (K::Char('c'), true, true, _) => Some(Cmd::CopyUrl),
            (K::Char('k'), true, true, _) => Some(Cmd::ClearToday),
            (K::Char('n'), true, true, false) => Some(Cmd::NewNote),
            (K::Char('n'), true, _, true) | (K::Char('n'), true, false, false) => Some(Cmd::LittleArc),
            (K::Char('='), true, true, _) | (K::Char('+'), true, true, _) => Some(Cmd::SplitView),
            (K::Char('-'), true, true, _) | (K::Char('_'), true, true, _) => Some(Cmd::CloseSplit),
            (K::Char('='), true, false, _) | (K::Char('+'), true, false, _) => Some(Cmd::ZoomIn),
            (K::Char('-'), true, false, _) => Some(Cmd::ZoomOut),
            (K::Char('0'), true, false, _) => Some(Cmd::ZoomReset),
            (K::Char('2'), true, true, _) | (K::Char('@'), true, true, _) => Some(Cmd::Capture),
            (K::Char('/'), true, _, _) => Some(Cmd::Shortcuts),
            (K::Char(','), true, _, _) => Some(Cmd::Settings),
            (K::Char('['), true, _, _) => Some(Cmd::Back),
            (K::Char(']'), true, _, _) => Some(Cmd::Forward),
            (K::Left, _, _, true) if !p => Some(Cmd::Back),
            (K::Right, _, _, true) if !p => Some(Cmd::Forward),
            (K::Left, true, _, true) => Some(Cmd::PrevSpace),
            (K::Right, true, _, true) => Some(Cmd::NextSpace),
            _ => None,
        };
        if let Some(c) = cmd {
            self.run_cmd(c);
            return true;
        }
        // Cmd+Q quits on a Mac, like every Mac app
        if crate::platform::MAC && m.meta && !m.shift && *k == K::Char('q') {
            self.requests.push(Req::Close);
            return true;
        }
        if p {
            if let K::Char(c) = k {
                if let Some(d) = c.to_digit(10) {
                    if (1..=9).contains(&d) {
                        self.switch_space(d as usize - 1);
                        return true;
                    }
                }
            }
            if *k == K::Tab || *k == K::Down || *k == K::Up {
                let tabs = self.visible_tabs();
                if let Some(cur) = self.active_id().and_then(|a| tabs.iter().position(|&t| t == a)) {
                    let n = tabs.len() as i32;
                    let d = if m.shift || *k == K::Up { -1 } else { 1 };
                    let next = tabs[((cur as i32 + d).rem_euclid(n)) as usize];
                    self.activate(next);
                } else if let Some(&f) = tabs.first() {
                    self.activate(f);
                }
                return true;
            }
        }
        // page scrolling
        let (_, vh) = self.view_size();
        match k {
            K::Down => self.scroll_page(48.0, false),
            K::Up => self.scroll_page(-48.0, false),
            K::PgDn => self.scroll_page(0.85, true),
            K::PgUp => self.scroll_page(-0.85, true),
            K::Space if m.shift => self.scroll_page(-0.85, true),
            K::Home => {
                if let Some(p) = self.active_page_mut() {
                    p.target_scroll = 0.0;
                }
            }
            K::End => {
                if let Some(p) = self.active_page_mut() {
                    p.target_scroll = (p.content_height() - vh).max(0.0);
                }
            }
            K::Back if !p => self.go_back(),
            _ => return false,
        }
        true
    }

    pub fn cmd_execute(&mut self) {
        let Some(cb) = self.cmd.take() else { return };
        let action = cb.results.get(cb.sel).map(|r| r.action.clone());
        let a = match action {
            Some(a) => a,
            None => {
                if cb.edit.text.trim().is_empty() {
                    return;
                }
                let u = self.input_to_url(&cb.edit.text);
                match cb.mode {
                    CmdMode::NewTab => Action::OpenNewTab(u),
                    CmdMode::EditUrl => Action::Open(u),
                    CmdMode::Split => Action::OpenSplit(u),
                }
            }
        };
        self.exec(a);
    }

    pub fn exec(&mut self, a: Action) {
        match a {
            Action::Open(u) => {
                if let Some(url) = Url::parse(&u) {
                    if self.peek.is_some() {
                        self.nav_in(None, url, "GET", None);
                    } else if let Some(id) = self.active_id() {
                        self.navigate(id, url, "GET", None);
                    } else {
                        self.new_tab(&u);
                    }
                }
            }
            Action::OpenNewTab(u) => {
                self.new_tab(&u);
            }
            Action::OpenSplit(u) => {
                let Some(cur) = self.active_id() else {
                    self.new_tab(&u);
                    return;
                };
                let id = self.id();
                let t = Tab::new(id, &u);
                self.space_mut().today.insert(0, t);
                self.ensure_page(id);
                self.space_mut().split = Some(Split { a: cur, b: id, ratio: 0.5, focus_b: true });
                self.ensure_page(cur);
                self.dirty_state = true;
            }
            Action::Switch(id) => self.activate(id),
            Action::SplitWith(id) => {
                if let Some(cur) = self.active_id() {
                    if cur != id {
                        self.ensure_page(id);
                        self.space_mut().split = Some(Split { a: cur, b: id, ratio: 0.5, focus_b: true });
                    }
                }
            }
            Action::Cmd(c) => self.run_cmd(c),
            Action::Tab(id, op) => self.tab_op(id, op),
            Action::Peek(u) => self.open_peek(&u),
            Action::CopyText(s) => {
                if let Some(c) = &mut self.clipboard {
                    let _ = c.set_text(s);
                }
                self.toast("Copied to clipboard");
            }
            Action::SpaceGo(i) => self.switch_space(i),
            Action::FolderRename(fid) => {
                let name = self.space().pinned.iter().find_map(|e| if let Entry::Folder(f) = e { if f.id == fid { Some(f.name.clone()) } else { None } } else { None }).unwrap_or_default();
                self.rename = Some(Rename { target: RenameTarget::Folder(fid), edit: LineEdit::new(&name) });
            }
            Action::FolderDelete(fid) => {
                let sp = self.space_mut();
                if let Some(i) = sp.pinned.iter().position(|e| matches!(e, Entry::Folder(f) if f.id == fid)) {
                    if let Entry::Folder(f) = sp.pinned.remove(i) {
                        for (k, t) in f.tabs.into_iter().enumerate() {
                            sp.pinned.insert(i + k, Entry::Tab(t));
                        }
                    }
                }
                self.dirty_state = true;
            }
            Action::SelectOption(node, label) => {
                if let Some(p) = self.active_page_mut() {
                    p.form.values.insert(node, label);
                    p.dirty = true;
                }
                self.select_popup = None;
            }
            Action::LittleLink(u) => self.open_little(&u),
            Action::None => {}
        }
    }

    fn tab_op(&mut self, id: TabId, op: TabOp) {
        match op {
            TabOp::Pin => {
                if let Some(t) = self.take_tab(id) {
                    let n = self.space().pinned.len();
                    self.insert_tab(t, DropTarget::Pinned(n));
                    self.toast("Pinned");
                }
            }
            TabOp::Unpin | TabOp::Unfavorite => {
                if let Some(t) = self.take_tab(id) {
                    self.insert_tab(t, DropTarget::Today(0));
                }
            }
            TabOp::Favorite => {
                if let Some(t) = self.take_tab(id) {
                    let n = self.favorites.len();
                    self.insert_tab(t, DropTarget::Fav(n));
                    self.toast("Added to Favorites — shared across all Spaces");
                }
            }
            TabOp::Rename => {
                let title = self.tab(id).map(|t| t.display_title()).unwrap_or_default();
                self.rename = Some(Rename { target: RenameTarget::Tab(id), edit: LineEdit::new(&title) });
            }
            TabOp::Duplicate => {
                if let Some(u) = self.tab(id).map(|t| t.url.clone()) {
                    self.new_tab(&u);
                }
            }
            TabOp::CopyUrl => {
                if let Some(u) = self.tab(id).map(|t| t.url.clone()) {
                    self.exec(Action::CopyText(u));
                }
            }
            TabOp::Close => self.close_tab(id),
            TabOp::Split => self.exec(Action::SplitWith(id)),
            TabOp::MoveToSpace(si) => self.do_drop(id, DropTarget::Space(si)),
            TabOp::ResetPinned => {
                if let Some(h) = self.tab(id).and_then(|t| t.home_url.clone()) {
                    if let Some(u) = Url::parse(&h) {
                        self.activate(id);
                        self.navigate(id, u, "GET", None);
                    }
                }
            }
            TabOp::Little => {
                if let Some(u) = self.tab(id).map(|t| t.url.clone()) {
                    self.open_little(&u);
                }
            }
        }
    }

    fn boost_toggle(&mut self, n: u8) {
        if n == 3 {
            // Zap: enter zap mode, or clear if already zapped
            let has = self.boosts.get(&self.current_host()).map(|b| !b.zaps.is_empty()).unwrap_or(false);
            if has {
                if let Some((_, b)) = self.boost_mut() {
                    b.zaps.clear();
                }
                self.apply_boost();
            } else {
                self.boost_panel = false;
                self.zap_mode = true;
            }
            return;
        }
        let Some((_, b)) = self.boost_mut() else { return };
        match n {
            0 => b.night = !b.night,
            1 => b.reader = !b.reader,
            2 => b.font = (b.font + 1) % 4,
            10 => b.zoom = ((if b.zoom > 0.0 { b.zoom } else { 1.0 }) - 0.1).max(0.5),
            11 => b.zoom = ((if b.zoom > 0.0 { b.zoom } else { 1.0 }) + 0.1).min(3.0),
            20 => *b = Default::default(),
            30 => {
                self.open_boost_editor();
                return;
            }
            _ => {}
        }
        self.apply_boost();
    }

    fn zoom(&mut self, f: Option<f32>) {
        let Some((_, b)) = self.boost_mut() else { return };
        let cur = if b.zoom > 0.0 { b.zoom } else { 1.0 };
        b.zoom = match f {
            Some(d) => (cur + d).clamp(0.3, 3.0),
            None => 1.0,
        };
        let z = b.zoom;
        self.apply_boost();
        self.toast(&format!("Zoom {:.0}%", z * 100.0));
    }

    pub fn run_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::NewTab => self.open_cmd(CmdMode::NewTab),
            Cmd::EditUrl => self.open_cmd(CmdMode::EditUrl),
            Cmd::NewSpace => self.new_space(),
            Cmd::NextSpace => {
                let n = self.spaces.len();
                self.switch_space((self.active_space + 1) % n);
            }
            Cmd::PrevSpace => {
                let n = self.spaces.len();
                self.switch_space((self.active_space + n - 1) % n);
            }
            Cmd::RenameSpace => {
                let n = self.space().name.clone();
                self.rename = Some(Rename { target: RenameTarget::Space(self.active_space), edit: LineEdit::new(&n) });
            }
            Cmd::SpaceTheme => self.theme_picker = true,
            Cmd::ToggleDark => {
                let d = !self.space().dark;
                self.space_mut().dark = d;
                self.dirty_state = true;
            }
            Cmd::DeleteSpace => {
                if self.spaces.len() <= 1 {
                    self.toast("You need at least one Space");
                    return;
                }
                let sp = self.spaces.remove(self.active_space);
                for t in sp.today {
                    self.archive.insert(0, ArchS { url: t.url.clone(), title: t.display_title(), time: now(), space: sp.name.clone() });
                }
                self.active_space = self.active_space.min(self.spaces.len() - 1);
                let a = self.active_space;
                self.switch_space(a);
                self.toast(&format!("Deleted Space “{}”", sp.name));
            }
            Cmd::ToggleSidebar => {
                self.sidebar_visible = !self.sidebar_visible;
                self.sidebar_reveal = 0.0;
                self.dirty_state = true;
            }
            Cmd::PinTab => {
                if let Some(id) = self.active_id() {
                    if self.is_pinned(id) {
                        self.tab_op(id, TabOp::Unpin);
                    } else if !self.is_favorite(id) {
                        self.tab_op(id, TabOp::Pin);
                    }
                }
            }
            Cmd::Favorite => {
                if let Some(id) = self.active_id() {
                    if !self.is_favorite(id) {
                        self.tab_op(id, TabOp::Favorite);
                    }
                }
            }
            Cmd::CloseTab => {
                if self.peek.is_some() {
                    self.peek = None;
                } else if let Some(id) = self.active_id() {
                    self.close_tab(id);
                }
            }
            Cmd::ClearToday => {
                let active = self.space().active;
                let today = std::mem::take(&mut self.space_mut().today);
                let n = today.len();
                let sname = self.space().name.clone();
                for t in today {
                    self.archive.insert(0, ArchS { url: t.url.clone(), title: t.display_title(), time: now(), space: sname.clone() });
                }
                if active.map(|a| self.tab(a).is_none()).unwrap_or(false) {
                    self.space_mut().active = None;
                    self.space_mut().split = None;
                }
                self.toast(&format!("Archived {n} tab(s) — find them in the Library"));
                self.dirty_state = true;
            }
            Cmd::Duplicate => {
                if let Some(id) = self.active_id() {
                    self.tab_op(id, TabOp::Duplicate);
                }
            }
            Cmd::CopyUrl => {
                let u = if let Some(p) = &self.peek { Some(p.page.url.to_string()) } else { self.active_tab().map(|t| t.url.clone()) };
                if let Some(u) = u {
                    self.exec(Action::CopyText(u));
                }
            }
            Cmd::Reload => self.reload(),
            Cmd::Back => self.go_back(),
            Cmd::Forward => self.go_forward(),
            Cmd::SplitView => self.open_cmd(CmdMode::Split),
            Cmd::CloseSplit => {
                if let Some(s) = self.space_mut().split.take() {
                    let keep = if s.focus_b { s.b } else { s.a };
                    self.space_mut().active = Some(keep);
                }
            }
            Cmd::LittleArc => self.open_little(""),
            Cmd::NewBoost => self.open_boost_editor(),
            Cmd::NewNote => self.new_note(),
            Cmd::Boost => self.boost_panel = !self.boost_panel,
            Cmd::Zap => {
                self.zap_mode = true;
                self.boost_panel = false;
            }
            Cmd::Night => self.boost_toggle(0),
            Cmd::Reader => self.boost_toggle(1),
            Cmd::ZoomIn => self.zoom(Some(0.1)),
            Cmd::ZoomOut => self.zoom(Some(-0.1)),
            Cmd::ZoomReset => self.zoom(None),
            Cmd::Capture => self.capture(false),
            Cmd::CaptureFull => self.capture(true),
            Cmd::Find => {
                self.find = Some(LineEdit::new(self.find.as_ref().map(|f| f.text.as_str()).unwrap_or("")));
                self.update_find();
            }
            Cmd::Library => self.toggle_library(),
            Cmd::Downloads => {
                if self.library.is_none() {
                    self.lib_prev = self.active_id();
                }
                self.library_section(1);
            }
            Cmd::Quit => self.requests.push(Req::Close),
            Cmd::NewFolder => {
                let fid = self.id();
                self.space_mut().pinned.insert(0, Entry::Folder(Folder { id: fid, name: "New Folder".into(), open: true, tabs: vec![] }));
                self.rename = Some(Rename { target: RenameTarget::Folder(fid), edit: LineEdit::new("New Folder") });
                self.dirty_state = true;
            }
            Cmd::RenameTab => {
                if let Some(id) = self.active_id() {
                    self.tab_op(id, TabOp::Rename);
                }
            }
            Cmd::Shortcuts => self.open_internal("drift://shortcuts"),
            Cmd::Settings => self.open_internal("drift://settings"),
            Cmd::About => self.open_internal("drift://about"),
            Cmd::Welcome => self.open_internal("drift://welcome"),
            Cmd::ArchiveAfter => {
                self.archive_hours = match self.archive_hours {
                    12 => 24,
                    24 => 168,
                    168 => 720,
                    _ => 12,
                };
                let label = match self.archive_hours {
                    12 => "12 hours",
                    24 => "24 hours",
                    168 => "7 days",
                    _ => "30 days",
                };
                self.toast(&format!("Today tabs now auto-archive after {label}"));
                self.dirty_state = true;
            }
            Cmd::Route => {
                let host = self.current_host();
                if host.is_empty() {
                    return;
                }
                let sid = self.space().id;
                self.routes.retain(|(d, _)| *d != host);
                self.routes.push((host.clone(), sid));
                let name = self.space().name.clone();
                self.toast(&format!("{host} will always open in {name}"));
                self.dirty_state = true;
            }
            Cmd::ReopenArchived => {
                if !self.archive.is_empty() {
                    let a = self.archive.remove(0);
                    let id = self.new_tab(&a.url);
                    if let Some(t) = self.tab_mut(id) {
                        t.title = a.title;
                    }
                }
            }
            Cmd::ResetPinned => {
                if let Some(id) = self.active_id() {
                    self.tab_op(id, TabOp::ResetPinned);
                }
            }
        }
    }

    // ======================= LITTLE DRIFT WINDOWS =======================
    pub fn paint_little(&mut self, wid: u64, pm: &mut Pixmap) {
        let fonts = self.fonts.clone();
        let th = self.theme();
        let grain = self.space().grain;
        if self.grain_tile.is_none() {
            self.grain_tile = Some(gfx::noise_tile());
        }
        let tile = self.grain_tile.clone().unwrap();
        let t_now = self.started.elapsed().as_secs_f32();
        let frame = self.little.iter().find(|l| l.wid == wid).and_then(|l| self.web_frames.get(&l.page.id).cloned());
        let web_hover = self.web_hover.clone();
        let Some(l) = self.little.iter_mut().find(|l| l.wid == wid) else { return };
        l.hits.clear();
        let (w, h) = (l.w, l.h);
        let (mx, my) = l.mouse;
        let mut cv = Canvas::new(pm, &fonts, l.scale);
        cv.stops_rect(0.0, 0.0, w, h, 0.0, &th.stops[..th.nstops as usize]);
        cv.grain(&tile, 0.0, 0.0, w, h, 0.0, grain);
        l.hits.push((R::new(0.0, 0.0, w, 44.0), LHit::Drag));

        // close dot (Little Arc keeps just the one)
        let close = R::new(10.0, 12.0, 20.0, 20.0);
        cv.circle(close.x + 10.0, close.y + 10.0, 6.5, Color::rgb(255, 95, 87));
        if close.contains(mx, my) {
            icons::draw(&mut cv, Icon::Close, close.x + 10.0, close.y + 10.0, 6.0, Color::rgb(110, 20, 20));
        }
        l.hits.push((close, LHit::Close));

        let mut bx = 36.0;
        for (icon, en, hit) in [
            (Icon::Back, !l.back.is_empty(), LHit::Back),
            (Icon::Forward, !l.fwd.is_empty(), LHit::Fwd),
            (if l.page.loading { Icon::Stop } else { Icon::Reload }, true, LHit::Reload),
        ] {
            let r = R::new(bx, 9.0, 26.0, 26.0);
            if en && r.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, th.hover);
            }
            icons::draw(&mut cv, icon, r.x + 13.0, r.y + 13.0, 14.0, if en { th.text } else { th.sub.with_alpha(0.25) });
            if en {
                l.hits.push((r, hit));
            }
            bx += 28.0;
        }

        // right-side buttons
        let promote = R::new(w - 128.0, 9.0, 120.0, 26.0);
        let pin = R::new(promote.x - 32.0, 9.0, 26.0, 26.0);
        let copy = R::new(pin.x - 30.0, 9.0, 26.0, 26.0);
        cv.fill_rrect(promote.x, promote.y, promote.w, promote.h, 8.0, if promote.contains(mx, my) { white(235) } else { white(165) });
        icons::draw(&mut cv, Icon::Expand, promote.x + 16.0, promote.y + 13.0, 12.0, Color::rgb(30, 30, 40));
        cv.text_mid(promote.x + 29.0, promote.y, promote.h, "Open in Drift", UI_MEDIUM, 12.0, Color::rgb(30, 30, 40));
        l.hits.push((promote, LHit::Promote));
        for (r, icon, hit, on) in [(copy, Icon::Copy, LHit::Copy, false), (pin, Icon::Pin, LHit::Pin, l.on_top)] {
            if on {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, th.active);
            } else if r.contains(mx, my) {
                cv.fill_rrect(r.x, r.y, r.w, r.h, 7.0, th.hover);
            }
            icons::draw(&mut cv, icon, r.x + 13.0, r.y + 13.0, 13.0, th.text);
            l.hits.push((r, hit));
        }

        // address pill
        let ur = R::new(bx + 4.0, 9.0, (copy.x - 6.0) - (bx + 4.0), 26.0);
        if ur.w > 40.0 {
            let editing = l.edit.is_some();
            cv.fill_rrect(ur.x, ur.y, ur.w, ur.h, 8.0, if editing { white(240) } else if ur.contains(mx, my) { th.hover } else { Color::rgba(0, 0, 0, 0) });
            if let Some(e) = &l.edit {
                let ink = Color::rgb(28, 26, 40);
                if e.text.is_empty() {
                    cv.text_mid(ur.x + 10.0, ur.y, ur.h, "Search or enter address", gfx::SANS, 12.5, Color::rgb(150, 150, 160));
                } else {
                    let tw = fonts.measure(gfx::SANS, 12.5, &e.text);
                    if e.select_all {
                        cv.fill_rrect(ur.x + 8.0, ur.y + 5.0, tw.min(ur.w - 16.0) + 4.0, ur.h - 10.0, 3.0, th.accent.with_alpha(0.3));
                    }
                    cv.text_mid(ur.x + 10.0, ur.y, ur.h, &fonts.ellipsize(gfx::SANS, 12.5, &e.text, ur.w - 20.0), gfx::SANS, 12.5, ink);
                }
                let pre: String = e.text.chars().take(e.cursor).collect();
                let cx = ur.x + 10.0 + fonts.measure(gfx::SANS, 12.5, &pre).min(ur.w - 20.0);
                if (t_now * 2.0) as i32 % 2 == 0 {
                    cv.fill_rect(cx, ur.y + 6.0, 1.4, ur.h - 12.0, th.accent);
                }
            } else {
                let title = if l.page.title.is_empty() { l.page.url.host.clone() } else { l.page.title.clone() };
                let host = l.page.url.host.trim_start_matches("www.").to_string();
                let hw = fonts.measure(UI_SEMIBOLD, 12.0, &host);
                cv.text_mid(ur.x + 10.0, ur.y, ur.h, &host, UI_SEMIBOLD, 12.0, th.text);
                if !title.is_empty() && title != host {
                    let tx = ur.x + 18.0 + hw;
                    cv.text_mid(tx, ur.y, ur.h, &fonts.ellipsize(gfx::SANS, 12.0, &title, (ur.x + ur.w - 10.0 - tx).max(0.0)), gfx::SANS, 12.0, th.sub);
                }
            }
            l.hits.push((ur, LHit::Url));
        }

        // page card
        let pr = R::new(6.0, 44.0, w - 12.0, h - 50.0);
        let mut ppm = Pixmap::new((pr.w * l.scale).max(1.0) as u32, (pr.h * l.scale).max(1.0) as u32).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
        l.page.ensure_layout(pr.w, pr.h, &fonts);
        l.page.clamp_scroll(pr.h);
        l.page.animate();
        {
            let mut pcv = Canvas::new(&mut ppm, &fonts, l.scale);
            pcv.clear(l.page.bg());
            l.page.paint(&mut pcv, pr.h, l.hover_link.as_deref());
            if l.page.web {
                pcv.clear(Color::WHITE);
                if let Some(f) = &frame {
                    pcv.blit(f, 0.0, 0.0, 1.0);
                }
                l.hover_link = web_hover;
            }
        }
        cv.shadow(pr.x, pr.y, pr.w, pr.h, 10.0, 10.0, black(35));
        cv.blit_rounded(&ppm, pr.x, pr.y, 10.0);
        if l.page.loading {
            cv.fill_rrect(pr.x + 8.0, pr.y + 2.0, (pr.w - 16.0) * (0.3 + (t_now * 1.3).sin().abs() * 0.5), 3.0, 1.5, th.accent);
        }
        // hovered-link status pill
        if let Some(hl) = &l.hover_link {
            let s = fonts.ellipsize(gfx::SANS, 11.5, hl, pr.w * 0.7);
            let sw = fonts.measure(gfx::SANS, 11.5, &s) + 20.0;
            cv.shadow(pr.x + 8.0, pr.y + pr.h - 30.0, sw, 22.0, 8.0, 6.0, black(40));
            cv.fill_rrect(pr.x + 8.0, pr.y + pr.h - 30.0, sw, 22.0, 8.0, Color::rgb(250, 250, 252));
            cv.text_mid(pr.x + 18.0, pr.y + pr.h - 30.0, 22.0, &s, gfx::SANS, 11.5, Color::rgb(70, 70, 80));
        }
        // hover tooltip for toolbar buttons
        let tip = l.hits.iter().rev().find(|(r, _)| r.contains(mx, my)).and_then(|(r, hh)| {
            let t = match hh {
                LHit::Close => "Close (Esc)",
                LHit::Back => "Back (Alt+←)",
                LHit::Fwd => "Forward (Alt+→)",
                LHit::Reload => if l.page.loading { "Stop" } else { "Reload (Ctrl+R)" },
                LHit::Copy => "Copy link (Ctrl+Shift+C)",
                LHit::Pin => if l.on_top { "Stop floating on top" } else { "Float on top of other windows" },
                LHit::Promote => "Move to main window (Ctrl+O)",
                _ => return None,
            };
            Some((*r, t))
        });
        if let Some((r, t)) = tip {
            let tw = fonts.measure(gfx::SANS, 11.5, t) + 16.0;
            let tx = (r.x + r.w / 2.0 - tw / 2.0).clamp(4.0, w - tw - 4.0);
            let ty = r.y + r.h + 6.0;
            cv.shadow(tx, ty, tw, 22.0, 6.0, 6.0, black(50));
            cv.fill_rrect(tx, ty, tw, 22.0, 6.0, Color::rgb(28, 28, 34));
            cv.text_mid(tx + 8.0, ty, 22.0, t, gfx::SANS, 11.5, Color::WHITE);
        }
        // flash ("Link copied", "Pinned on top")
        if let Some((msg, t)) = &l.flash {
            if t.elapsed().as_secs_f32() < 1.6 {
                let fw = fonts.measure(UI_MEDIUM, 12.5, msg) + 28.0;
                let fx = (w - fw) / 2.0;
                let fy = pr.y + 14.0;
                cv.shadow(fx, fy, fw, 30.0, 15.0, 10.0, black(60));
                cv.fill_rrect(fx, fy, fw, 30.0, 15.0, Color::rgb(28, 28, 34));
                cv.text_mid(fx + 14.0, fy, 30.0, msg, UI_MEDIUM, 12.5, Color::WHITE);
            } else {
                l.flash = None;
            }
        }
        let info = Browser::web_info(&l.page);
        self.web_slot(Some(wid), info, pr);
    }

    pub fn handle_little(&mut self, wid: u64, ev: Ev) {
        let Some(idx) = self.little.iter().position(|l| l.wid == wid) else { return };
        let (w, h) = (self.little[idx].w, self.little[idx].h);
        let pr = R::new(6.0, 44.0, w - 12.0, h - 50.0);
        let hit_at = |l: &Little, x: f32, y: f32| l.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
        let edge = |x: f32, y: f32| -> Option<u8> {
            let (e, wv, n, s) = (x > w - 6.0, x < 6.0, y < 4.0, y > h - 6.0);
            Some(match (e, wv, n, s) {
                (true, _, true, _) => 4,
                (_, true, true, _) => 5,
                (true, _, _, true) => 6,
                (_, true, _, true) => 7,
                (true, _, _, _) => 0,
                (_, true, _, _) => 1,
                (_, _, true, _) => 2,
                (_, _, _, true) => 3,
                _ => return None,
            })
        };
        // a web page in Little Drift gets the mouse over it, and the keyboard unless the
        // address is being edited
        if self.little[idx].page.web {
            use crate::webtab::WebInput;
            let pid = self.little[idx].page.id;
            let editing = self.little[idx].edit.is_some();
            match &ev {
                Ev::Move(x, y) if pr.contains(*x, *y) || self.web_press == Some(pid) => {
                    self.little[idx].mouse = (*x, *y);
                    self.web_input(pid, WebInput::Move(*x, *y));
                    self.little[idx].hover_link = self.web_hover.clone();
                    self.cursor = self.web_cursor;
                    return;
                }
                Ev::Down(b, x, y) if pr.contains(*x, *y) => {
                    self.web_input(pid, WebInput::Down(*b, *x, *y));
                    self.web_press = Some(pid);
                    if !self.little[idx].page.url.to_string().starts_with("drift://little") {
                        self.little[idx].edit = None;
                    }
                    return;
                }
                Ev::Up(b, x, y) if self.web_press == Some(pid) => {
                    self.web_press = None;
                    self.web_input(pid, WebInput::Up(*b, *x, *y));
                    return;
                }
                Ev::Wheel(dx, dy) => {
                    let (x, y) = self.little[idx].mouse;
                    if pr.contains(x, y) {
                        let m = self.mods;
                        self.web_input(pid, WebInput::Wheel(*dx, *dy, x, y, m));
                        return;
                    }
                }
                Ev::Key(k, m) if !editing => {
                    let edit_key = matches!(k, K::Char('c') | K::Char('v') | K::Char('x') | K::Char('a') | K::Char('z') | K::Char('y') | K::Back | K::Del | K::Left | K::Right | K::Home | K::End);
                    if !m.alt && (!m.primary() || edit_key) {
                        if *k != K::Space || m.primary() {
                            self.web_input(pid, WebInput::Key(k.clone(), *m, true));
                            self.web_input(pid, WebInput::Key(k.clone(), *m, false));
                        }
                        return;
                    }
                }
                Ev::Text(t) if !editing => {
                    self.web_input(pid, WebInput::Text(t.clone()));
                    return;
                }
                _ => {}
            }
        }
        match ev {
            Ev::Move(x, y) => {
                let l = &mut self.little[idx];
                l.mouse = (x, y);
                l.hover_link = if pr.contains(x, y) { l.page.link_at(x - pr.x, y - pr.y).and_then(|h| l.page.resolve(&h)).map(|u| u.to_string()) } else { None };
                let over_btn = matches!(hit_at(l, x, y), Some(h) if h != LHit::Drag && h != LHit::Url);
                self.cursor = match edge(x, y) {
                    Some(0) | Some(1) => CursorKind::ResizeH,
                    _ if l.hover_link.is_some() || over_btn => CursorKind::Pointer,
                    _ if matches!(hit_at(l, x, y), Some(LHit::Url)) => CursorKind::Text,
                    _ => CursorKind::Default,
                };
            }
            Ev::Leave => self.little[idx].hover_link = None,
            Ev::Wheel(_, dy) => {
                let l = &mut self.little[idx];
                l.page.target_scroll = (l.page.target_scroll - dy).clamp(0.0, (l.page.content_height() - pr.h).max(0.0));
            }
            Ev::Down(Btn::Left, x, y) => {
                if let Some(d) = edge(x, y) {
                    self.requests.push(Req::LittleResize(wid, d));
                    return;
                }
                let hit = hit_at(&self.little[idx], x, y);
                if hit != Some(LHit::Url) && !pr.contains(x, y) {
                    // clicking elsewhere in the chrome cancels an edit, unless the page is the blank prompt
                    if !self.little[idx].page.url.to_string().starts_with("drift://little") {
                        self.little[idx].edit = None;
                    }
                }
                match hit {
                    Some(LHit::Close) => self.close_little(idx),
                    Some(LHit::Back) => self.little_back(idx, true),
                    Some(LHit::Fwd) => self.little_back(idx, false),
                    Some(LHit::Reload) => {
                        if self.little[idx].page.loading {
                            self.little[idx].page.load_id += 1;
                            self.little[idx].page.loading = false;
                        } else {
                            let u = self.little[idx].page.url.clone();
                            self.little_go(idx, u, false);
                        }
                    }
                    Some(LHit::Url) => {
                        let l = &mut self.little[idx];
                        if l.edit.is_none() {
                            let u = l.page.url.to_string();
                            l.edit = Some(LineEdit::new(if u.starts_with("drift://little") { "" } else { &u }));
                        } else if let Some(e) = &mut l.edit {
                            e.select_all = false;
                        }
                    }
                    Some(LHit::Copy) => self.little_copy(idx),
                    Some(LHit::Pin) => {
                        let l = &mut self.little[idx];
                        l.on_top = !l.on_top;
                        let on = l.on_top;
                        l.flash = Some((if on { "Floating on top".into() } else { "No longer on top".into() }, Instant::now()));
                        self.requests.push(Req::LittleOnTop(wid, on));
                    }
                    Some(LHit::Promote) => self.promote_little(idx),
                    Some(LHit::Drag) => self.requests.push(Req::LittleDrag(wid)),
                    None => {
                        if pr.contains(x, y) {
                            let l = &self.little[idx];
                            if let Some(u) = l.page.link_at(x - pr.x, y - pr.y).and_then(|h| l.page.resolve(&h)) {
                                if self.mods.primary() {
                                    // Ctrl-click: send the link to the main window as a background tab
                                    let id = self.id();
                                    self.space_mut().today.insert(0, Tab::new(id, &u.to_string()));
                                    self.little[idx].flash = Some(("Opened in Drift".into(), Instant::now()));
                                    self.dirty_state = true;
                                } else {
                                    self.little_go(idx, u, true);
                                }
                            }
                        }
                    }
                }
            }
            Ev::Text(t) => {
                if let Some(e) = &mut self.little[idx].edit {
                    e.insert(&t);
                }
            }
            Ev::Key(k, m) => {
                if self.little[idx].edit.is_some() {
                    match k {
                        K::Enter => {
                            let q = self.little[idx].edit.as_ref().unwrap().text.clone();
                            if !q.trim().is_empty() {
                                let target = self.input_to_url(&q);
                                if let Some(u) = Url::parse(&target) {
                                    self.little_go(idx, u, true);
                                }
                            }
                        }
                        K::Esc => {
                            if self.little[idx].page.url.to_string().starts_with("drift://little") {
                                self.close_little(idx);
                            } else {
                                self.little[idx].edit = None;
                            }
                        }
                        _ => {
                            let mut clip = self.clipboard.take();
                            if let Some(e) = &mut self.little[idx].edit {
                                e.key(&k, m, &mut clip);
                            }
                            self.clipboard = clip;
                        }
                    }
                    return;
                }
                let p = m.primary();
                match k {
                    K::Esc => self.close_little(idx),
                    K::Char('w') if p => self.close_little(idx),
                    K::Char('l') if p => {
                        let u = self.little[idx].page.url.to_string();
                        self.little[idx].edit = Some(LineEdit::new(&u));
                    }
                    K::Char('r') if p => {
                        let u = self.little[idx].page.url.clone();
                        self.little_go(idx, u, false);
                    }
                    K::F5 => {
                        let u = self.little[idx].page.url.clone();
                        self.little_go(idx, u, false);
                    }
                    K::Char('c') if p && m.shift => self.little_copy(idx),
                    K::Char('o') if p => self.promote_little(idx),
                    K::Left if m.alt => self.little_back(idx, true),
                    K::Right if m.alt => self.little_back(idx, false),
                    K::Down => self.little[idx].page.target_scroll += 48.0,
                    K::Up => self.little[idx].page.target_scroll = (self.little[idx].page.target_scroll - 48.0).max(0.0),
                    K::Space => self.little[idx].page.target_scroll += if m.shift { -pr.h * 0.85 } else { pr.h * 0.85 },
                    _ => {}
                }
                if let Some(l) = self.little.iter_mut().find(|l| l.wid == wid) {
                    l.page.target_scroll = l.page.target_scroll.clamp(0.0, (l.page.content_height() - pr.h).max(0.0));
                }
            }
            _ => {}
        }
        if let Some(l) = self.little.iter().find(|l| l.wid == wid) {
            let t = if l.page.title.is_empty() { "Little Drift".to_string() } else { format!("{} — Little Drift", l.page.title) };
            self.requests.push(Req::LittleTitle(wid, t));
        }
    }

    fn close_little(&mut self, idx: usize) {
        let l = self.little.remove(idx);
        self.requests.push(Req::CloseLittle(l.wid));
    }

    fn little_back(&mut self, idx: usize, back: bool) {
        let l = &mut self.little[idx];
        let cur = l.page.url.to_string();
        let next = if back { l.back.pop() } else { l.fwd.pop() };
        let Some(u) = next.and_then(|u| Url::parse(&u)) else { return };
        if back { l.fwd.push(cur) } else { l.back.push(cur) }
        self.little_go(idx, u, false);
    }

    fn little_copy(&mut self, idx: usize) {
        let u = self.little[idx].page.url.to_string();
        if let Some(c) = &mut self.clipboard {
            let _ = c.set_text(u);
        }
        self.little[idx].flash = Some(("Link copied".into(), Instant::now()));
    }
}

/// The keys Drift Fishing understands.
fn game_key(k: &K) -> Option<crate::fishing::GKey> {
    use crate::fishing::GKey;
    Some(match k {
        K::Up => GKey::Up,
        K::Down => GKey::Down,
        K::Left => GKey::Left,
        K::Right => GKey::Right,
        K::Enter => GKey::Enter,
        K::Space => GKey::Space,
        K::Esc => GKey::Esc,
        K::Char(c) => GKey::Char(*c),
        _ => return None,
    })
}
