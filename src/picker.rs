//! Drift's colour picker, used everywhere a colour is chosen (Space themes, the Boost
//! panel, the Boost editor). Layout follows Zen's picker:
//!
//! * a row of preset colours;
//! * a dark dotted field: click to add a colour, drag dots to move them (angle = hue,
//!   distance from the centre = saturation);
//! * under the field: `+` / `−` and the harmony mode (Analogous, Complementary...);
//! * a light/dark dot in the field's corner (themes only);
//! * a Contrast slider and a grain knob.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{self, Canvas, UI_MEDIUM, UI_SEMIBOLD};

/// Which colour the picker edits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PickTarget {
    Theme,
    BoostPanel,
    BoostEditor,
}

impl PickTarget {
    fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PH {
    Preset(u8),
    Field,
    Add,
    Remove,
    Mode,
    Dark,
    Slider,
    Knob,
    Panel,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PickDrag {
    Dot(usize),
    Slider,
    /// pointer start (x, y) and the value then
    Knob(f32, f32, f32),
}

/// How companion colours follow the first one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Harmony {
    Analogous,
    Complementary,
    Triadic,
    Split,
    Custom,
}

impl Harmony {
    pub const ALL: [Harmony; 5] = [Harmony::Analogous, Harmony::Complementary, Harmony::Triadic, Harmony::Split, Harmony::Custom];
    pub fn label(self) -> &'static str {
        match self {
            Harmony::Analogous => "Analogous",
            Harmony::Complementary => "Complementary",
            Harmony::Triadic => "Triadic",
            Harmony::Split => "Split",
            Harmony::Custom => "Custom",
        }
    }
    pub fn from_u8(v: u8) -> Harmony {
        *Harmony::ALL.get(v as usize).unwrap_or(&Harmony::Analogous)
    }
    pub fn to_u8(self) -> u8 {
        Harmony::ALL.iter().position(|h| *h == self).unwrap_or(0) as u8
    }
    fn offsets(self) -> [f32; 2] {
        match self {
            Harmony::Analogous => [32.0, -32.0],
            Harmony::Complementary => [180.0, 150.0],
            Harmony::Triadic => [120.0, 240.0],
            Harmony::Split => [150.0, 210.0],
            Harmony::Custom => [40.0, -40.0],
        }
    }
    /// The colours for `n` dots that start at `first`.
    pub fn spread(self, first: (f32, f32), n: usize) -> Vec<(f32, f32)> {
        let mut v = vec![first];
        for k in 0..n.saturating_sub(1).min(2) {
            v.push(((first.0 + self.offsets()[k]).rem_euclid(360.0), (first.1 * 0.92).clamp(0.05, 1.0)));
        }
        v
    }
}

/// Preset colours along the top (hue, saturation), as in Zen.
pub const PRESETS: [(f32, f32); 10] = [
    (142.0, 0.52), (272.0, 0.62), (12.0, 0.55), (212.0, 0.45), (318.0, 0.32),
    (186.0, 0.52), (284.0, 0.45), (58.0, 0.38), (152.0, 0.44), (204.0, 0.52),
];

/// What the picker shows and edits.
#[derive(Clone, Debug)]
pub struct Model {
    pub pts: Vec<(f32, f32)>,
    pub contrast: f32,
    pub grain: Option<f32>,
    pub dark: Option<bool>,
    pub harmony: Option<Harmony>,
    pub max: usize,
    pub label: &'static str,
    /// One colour whose strength is both the dot's distance and the slider (Boosts).
    pub linked: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Geom {
    pub panel: R,
    pub field: R,
    pub c: (f32, f32),
    pub rad: f32,
    pub row_y: f32,
    pub row_x0: f32,
    pub row_step: f32,
    pub dot_r: f32,
    pub track: R,
    pub knob: (f32, f32, f32),
    pub add: R,
    pub remove: R,
    pub mode: R,
    pub dark: (f32, f32, f32),
}

pub fn swatch(h: f32, s: f32) -> Color {
    Color::from_hsl(h, (0.12 + s * 0.8).min(1.0), 0.70)
}

/// Surface colours: Zen's dark picker in dark mode, a light one in light mode.
#[derive(Clone, Copy)]
struct Pal {
    panel: Color,
    edge: Color,
    field: Color,
    grid: Color,
    ring: Color,
    txt: Color,
    dim: Color,
    /// translucent "ink" for hovers, tracks and buttons (white on dark, black on light)
    ink: fn(u8) -> Color,
    knob: Color,
    off: Color,
}

fn white(a: u8) -> Color {
    Color::rgba(255, 255, 255, a)
}
fn black(a: u8) -> Color {
    Color::rgba(0, 0, 0, a)
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal { panel: Color::rgb(38, 38, 40), edge: white(14), field: Color::rgb(47, 47, 50), grid: white(16), ring: white(22), txt: Color::rgb(236, 236, 240), dim: Color::rgb(150, 150, 158), ink: white, knob: Color::rgb(30, 30, 32), off: white(50) }
    } else {
        Pal { panel: Color::rgb(252, 252, 253), edge: black(16), field: Color::rgb(242, 241, 244), grid: black(22), ring: black(20), txt: Color::rgb(30, 30, 38), dim: Color::rgb(120, 120, 130), ink: black, knob: Color::rgb(255, 255, 255), off: black(40) }
    }
}

/// Layout for a picker `w` wide at (x, y) whose field is `fh` tall.
pub fn geom(m: &Model, x: f32, y: f32, w: f32, fh: f32) -> Geom {
    let pad = if w < 240.0 { 10.0 } else { 12.0 };
    let n = PRESETS.len() as f32;
    let row_step = (w - pad * 2.0) / n;
    let dot_r = (row_step * 0.33).min(7.5);
    let row_y = y + pad + dot_r + 2.0;
    let field = R::new(x + pad, row_y + dot_r + 10.0, w - pad * 2.0, fh);
    let tool = m.harmony.is_some();
    let c = (field.x + field.w / 2.0, field.y + (field.h - if tool { 28.0 } else { 0.0 }) / 2.0);
    let rad = (field.w.min(field.h - if tool { 28.0 } else { 0.0 }) / 2.0 - 14.0).max(20.0);
    let ty = field.y + field.h - 26.0;
    let add = R::new(c.0 - 74.0, ty, 22.0, 20.0);
    let remove = R::new(c.0 - 48.0, ty, 22.0, 20.0);
    let mode = R::new(c.0 - 20.0, ty, 104.0, 20.0);
    let sy = field.y + field.h + 12.0;
    let kr = if m.grain.is_some() { 16.0 } else { 0.0 };
    let track = R::new(x + pad, sy + 18.0, w - pad * 2.0 - if kr > 0.0 { kr * 2.0 + 16.0 } else { 0.0 }, 14.0);
    let knob = (x + w - pad - kr, sy + 18.0, kr);
    let dark = (field.x + field.w - 18.0, field.y + 18.0, 7.0);
    let panel = R::new(x, y, w, track.y + track.h + pad + 2.0 - y);
    Geom { panel, field, c, rad, row_y, row_x0: x + pad + row_step / 2.0, row_step, dot_r, track, knob, add, remove, mode, dark }
}

impl Browser {
    pub fn pick_model(&self, t: PickTarget) -> Model {
        match t {
            PickTarget::Theme => {
                let sp = self.space();
                Model {
                    pts: sp.points(),
                    contrast: sp.intensity,
                    grain: Some(sp.grain),
                    dark: Some(sp.dark),
                    harmony: Some(Harmony::from_u8(sp.harmony)),
                    max: 3,
                    label: "Contrast",
                    linked: false,
                }
            }
            PickTarget::BoostPanel => {
                let b = self.boosts.get(&self.current_host()).cloned().unwrap_or_default();
                let amt = if b.tint_amt > 0.0 { b.tint_amt } else { 0.6 };
                Model { pts: b.tint.map(|h| vec![(h, amt)]).unwrap_or_default(), contrast: amt, grain: None, dark: None, harmony: None, max: 1, label: "Strength", linked: true }
            }
            PickTarget::BoostEditor => {
                let (tint, amt) = self.boost_editor.as_ref().map(|e| (e.tint, e.tint_amt)).unwrap_or((None, 0.6));
                Model { pts: tint.map(|h| vec![(h, amt)]).unwrap_or_default(), contrast: amt, grain: None, dark: None, harmony: None, max: 1, label: "Strength", linked: true }
            }
        }
    }

    fn pick_apply(&mut self, t: PickTarget, m: Model) {
        match t {
            PickTarget::Theme => {
                let sp = self.space_mut();
                if let Some(&(h, _)) = m.pts.first() {
                    sp.hue = h;
                }
                sp.colors = m.pts;
                sp.intensity = m.contrast;
                if let Some(g) = m.grain {
                    sp.grain = g;
                }
                if let Some(d) = m.dark {
                    sp.dark = d;
                }
                if let Some(h) = m.harmony {
                    sp.harmony = h.to_u8();
                }
                self.dirty_state = true;
            }
            PickTarget::BoostPanel => {
                if let Some((_, b)) = self.boost_mut() {
                    b.tint = m.pts.first().map(|p| p.0);
                    b.tint_amt = m.contrast;
                }
                self.apply_boost();
            }
            PickTarget::BoostEditor => {
                match m.pts.first() {
                    Some(&(h, _)) => self.boost_ed_set_tint(h, m.contrast),
                    None => {
                        if let Some(ed) = &mut self.boost_editor {
                            ed.tint = None;
                        }
                        self.boost_ed_preview();
                    }
                }
            }
        }
    }

    // ---------------- paint ----------------

    /// Paint the picker for `t` at (x, y), `w` wide with a field `fh` tall. Returns its geometry.
    pub fn paint_picker(&mut self, cv: &mut Canvas, t: PickTarget, x: f32, y: f32, w: f32, fh: f32, dark: bool) -> Geom {
        let fonts = self.fonts.clone();
        let p = pal(dark);
        let (txt, ink) = (p.txt, p.ink);
        let m = self.pick_model(t);
        let g = geom(&m, x, y, w, fh);
        let (mx, my) = self.mouse;
        // free-standing (theme) casts a shadow; inside a Boost card it sits flat
        if t == PickTarget::Theme {
            cv.shadow(g.panel.x, g.panel.y, g.panel.w, g.panel.h, 14.0, 22.0, Color::rgba(0, 0, 0, if dark { 90 } else { 45 }));
        }
        cv.fill_rrect(g.panel.x, g.panel.y, g.panel.w, g.panel.h, 14.0, p.panel);
        cv.stroke_rrect(g.panel.x + 0.5, g.panel.y + 0.5, g.panel.w - 1.0, g.panel.h - 1.0, 14.0, 1.0, p.edge);
        self.hits.push((g.panel, Hit::Pick(t, PH::Panel)));
        // presets
        for (i, &(h, s)) in PRESETS.iter().enumerate() {
            let cx = g.row_x0 + i as f32 * g.row_step;
            let hov = (mx - cx).hypot(my - g.row_y) < g.dot_r + 3.0;
            let cur = m.pts.first().map(|p| (p.0 - h).abs() < 0.5 && (p.1 - s).abs() < 0.01).unwrap_or(false);
            if cur || hov {
                cv.stroke_circle(cx, g.row_y, g.dot_r + 2.5, 1.5, if cur { txt } else { ink(90) });
            }
            cv.circle(cx, g.row_y, g.dot_r, Color::from_hsl(h, (s + 0.15).min(1.0), 0.58));
            let r = g.dot_r + 3.0;
            self.hits.push((R::new(cx - r, g.row_y - r, r * 2.0, r * 2.0), Hit::Pick(t, PH::Preset(i as u8))));
        }
        // field with a dotted grid and a faint ring
        let f = g.field;
        cv.fill_rrect(f.x, f.y, f.w, f.h, 10.0, p.field);
        let step = 9.0;
        let mut yy = f.y + 6.0;
        while yy < f.y + f.h - 4.0 {
            let mut xx = f.x + 6.0;
            while xx < f.x + f.w - 4.0 {
                cv.fill_rect(xx, yy, 1.2, 1.2, p.grid);
                xx += step;
            }
            yy += step;
        }
        cv.stroke_circle(g.c.0, g.c.1, g.rad, 1.0, p.ring);
        cv.stroke_circle(g.c.0, g.c.1, g.rad * 0.5, 1.0, ink(10));
        self.hits.push((f, Hit::Pick(t, PH::Field)));
        let pos = |(h, s): (f32, f32)| {
            let a = h.to_radians();
            (g.c.0 + a.cos() * s * g.rad, g.c.1 + a.sin() * s * g.rad)
        };
        if m.pts.is_empty() {
            let lbl = "Click to add a color";
            let lw = fonts.measure(UI_MEDIUM, 12.0, lbl);
            cv.text_mid(g.c.0 - lw / 2.0, g.c.1 - 10.0, 20.0, lbl, UI_MEDIUM, 12.0, txt);
        } else {
            let ps: Vec<(f32, f32)> = m.pts.iter().map(|&p| pos(p)).collect();
            // companions first so the main colour sits on top, as in Zen
            for k in (0..m.pts.len()).rev() {
                let (dx, dy) = ps[k];
                let (h, s) = m.pts[k];
                let r = if k == 0 { if w < 240.0 { 13.0 } else { 17.0 } } else if w < 240.0 { 8.0 } else { 10.0 };
                cv.shadow(dx - r, dy - r, r * 2.0, r * 2.0, r, 8.0, Color::rgba(0, 0, 0, if dark { 110 } else { 60 }));
                cv.circle(dx, dy, r, Color::from_hsl(h, (0.12 + s * 0.8).min(1.0), 0.82));
                cv.circle(dx, dy, r - 2.0, swatch(h, s));
            }
        }
        // light / dark (themes)
        if let Some(d) = m.dark {
            let (cx, cy, r) = g.dark;
            cv.circle(cx, cy, r, if d { Color::rgb(14, 14, 16) } else { Color::rgb(238, 238, 242) });
            cv.stroke_circle(cx, cy, r, 1.0, ink(40));
            self.hits.push((R::new(cx - r - 5.0, cy - r - 5.0, r * 2.0 + 10.0, r * 2.0 + 10.0), Hit::Pick(t, PH::Dark)));
        }
        // + − and harmony
        if let Some(hm) = m.harmony {
            let n = m.pts.len();
            for (r, add, en) in [(g.add, true, n < m.max), (g.remove, false, n > 1)] {
                if en && r.contains(mx, my) {
                    cv.fill_rrect(r.x, r.y, r.w, r.h, 6.0, ink(18));
                }
                let c = if en { txt } else { p.off };
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                cv.line(cx - 4.5, cy, cx + 4.5, cy, 1.4, c);
                if add {
                    cv.line(cx, cy - 4.5, cx, cy + 4.5, 1.4, c);
                }
                if en {
                    self.hits.push((r, Hit::Pick(t, if add { PH::Add } else { PH::Remove })));
                }
            }
            let r = g.mode;
            let lbl = hm.label();
            let lw = fonts.measure(UI_MEDIUM, 11.5, lbl);
            let bw = lw + 30.0;
            let rr = R::new(r.x, r.y, bw, r.h);
            cv.fill_rrect(rr.x, rr.y, rr.w, rr.h, 6.0, ink(if rr.contains(mx, my) { 30 } else { 14 }));
            // small "palette" glyph: three overlapping dots
            for (k, dx) in [0.0f32, 4.0, 8.0].iter().enumerate() {
                cv.circle(rr.x + 9.0 + dx, rr.y + 10.0, 3.0, ink([200, 150, 100][k]));
            }
            cv.text_mid(rr.x + 24.0, rr.y, rr.h, lbl, UI_MEDIUM, 11.5, txt);
            self.hits.push((rr, Hit::Pick(t, PH::Mode)));
        }
        // contrast / strength
        let tr = g.track;
        cv.text_mid(tr.x, tr.y - 18.0, 16.0, m.label, UI_SEMIBOLD, 11.5, txt);
        let cy = tr.y + tr.h / 2.0;
        let accent = m.pts.first().map(|&(h, s)| swatch(h, s)).unwrap_or(Color::rgb(120, 120, 128));
        cv.fill_rrect(tr.x, cy - 2.0, tr.w, 4.0, 2.0, ink(28));
        let v = m.contrast.clamp(0.0, 1.0);
        cv.fill_rrect(tr.x, cy - 2.0, (tr.w * v).max(4.0), 4.0, 2.0, accent);
        let kx = tr.x + tr.w * v;
        cv.fill_rrect(kx - 5.0, cy - 8.0, 10.0, 16.0, 4.0, p.knob);
        cv.stroke_rrect(kx - 5.0, cy - 8.0, 10.0, 16.0, 4.0, 1.2, ink(70));
        self.hits.push((R::new(tr.x - 8.0, tr.y - 6.0, tr.w + 16.0, tr.h + 12.0), Hit::Pick(t, PH::Slider)));
        // grain knob
        if let Some(gv) = m.grain {
            let (kx, ky, kr) = g.knob;
            for i in 0..24 {
                let a = (-225.0 + 270.0 * i as f32 / 23.0f32).to_radians();
                let on = (i as f32 / 23.0) <= gv + 0.001;
                cv.circle(kx + a.cos() * (kr + 5.0), ky + a.sin() * (kr + 5.0), 1.1, ink(if on { 170 } else { 40 }));
            }
            cv.circle(kx, ky, kr, p.knob);
            cv.stroke_circle(kx, ky, kr, 1.0, ink(30));
            let a = (-225.0 + 270.0 * gv).to_radians();
            cv.line(kx + a.cos() * kr * 0.35, ky + a.sin() * kr * 0.35, kx + a.cos() * kr * 0.8, ky + a.sin() * kr * 0.8, 2.0, txt);
            let lw = fonts.measure(gfx::SANS, 10.0, "Grain");
            cv.text_mid(kx - lw / 2.0, ky - kr - 22.0, 12.0, "Grain", gfx::SANS, 10.0, p.dim);
            self.hits.push((R::new(kx - kr - 6.0, ky - kr - 6.0, kr * 2.0 + 12.0, kr * 2.0 + 12.0), Hit::Pick(t, PH::Knob)));
        }
        self.pick_geoms[t.idx()] = Some(g);
        g
    }

    // ---------------- input ----------------

    fn field_point(&self, g: &Geom, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = (x - g.c.0, y - g.c.1);
        (dy.atan2(dx).to_degrees().rem_euclid(360.0), ((dx * dx + dy * dy).sqrt() / g.rad).clamp(0.05, 1.0))
    }

    /// Mouse down on a picker part. Returns true when handled.
    pub fn pick_down(&mut self, t: PickTarget, h: PH, x: f32, y: f32) -> bool {
        let Some(g) = self.pick_geoms[t.idx()] else { return false };
        let mut m = self.pick_model(t);
        match h {
            PH::Panel => return true,
            PH::Preset(i) => {
                let p = PRESETS[i as usize];
                let n = m.pts.len().max(1);
                m.pts = match m.harmony {
                    Some(hm) if hm != Harmony::Custom => hm.spread(p, n),
                    _ => {
                        let mut v = m.pts.clone();
                        if v.is_empty() {
                            v.push(p);
                        } else {
                            v[0] = p;
                        }
                        v
                    }
                };
                if m.linked {
                    m.pts[0].1 = m.contrast.max(0.3);
                }
            }
            PH::Field => {
                let p = self.field_point(&g, x, y);
                let pos = |(h, s): (f32, f32)| {
                    let a = h.to_radians();
                    (g.c.0 + a.cos() * s * g.rad, g.c.1 + a.sin() * s * g.rad)
                };
                let near = m.pts.iter().enumerate().map(|(i, &q)| (i, (pos(q).0 - x).hypot(pos(q).1 - y))).min_by(|a, b| a.1.total_cmp(&b.1));
                let i = match near {
                    Some((i, d)) if d < 20.0 => i,
                    _ => 0,
                };
                self.theme_drag = Some(ThemeDrag::Pick(t, PickDrag::Dot(i)));
                if m.pts.is_empty() {
                    m.pts.push(p);
                }
                self.pick_apply(t, m);
                self.pick_drag(t, PickDrag::Dot(i), x, y);
                return true;
            }
            PH::Add => {
                if m.pts.len() < m.max {
                    let n = m.pts.len() + 1;
                    m.pts = match m.harmony {
                        Some(hm) if hm != Harmony::Custom => hm.spread(m.pts[0], n),
                        _ => {
                            let (h, s) = *m.pts.last().unwrap();
                            let mut v = m.pts.clone();
                            v.push(((h + 40.0).rem_euclid(360.0), s));
                            v
                        }
                    };
                }
            }
            PH::Remove => {
                if m.pts.len() > 1 {
                    m.pts.pop();
                }
            }
            PH::Mode => {
                if let Some(hm) = m.harmony {
                    let i = Harmony::ALL.iter().position(|x| *x == hm).unwrap_or(0);
                    let next = Harmony::ALL[(i + 1) % Harmony::ALL.len()];
                    m.harmony = Some(next);
                    if next != Harmony::Custom && !m.pts.is_empty() {
                        m.pts = next.spread(m.pts[0], m.pts.len());
                    }
                }
            }
            PH::Dark => {
                m.dark = m.dark.map(|d| !d);
            }
            PH::Slider => {
                self.theme_drag = Some(ThemeDrag::Pick(t, PickDrag::Slider));
                self.pick_drag(t, PickDrag::Slider, x, y);
                return true;
            }
            PH::Knob => {
                let v = m.grain.unwrap_or(0.0);
                self.theme_drag = Some(ThemeDrag::Pick(t, PickDrag::Knob(x, y, v)));
                return true;
            }
        }
        self.pick_apply(t, m);
        true
    }

    pub fn pick_drag(&mut self, t: PickTarget, d: PickDrag, x: f32, y: f32) {
        let Some(g) = self.pick_geoms[t.idx()] else { return };
        let mut m = self.pick_model(t);
        match d {
            PickDrag::Dot(i) => {
                let p = self.field_point(&g, x, y);
                if m.pts.is_empty() {
                    m.pts.push(p);
                }
                if i == 0 {
                    match m.harmony {
                        Some(hm) if hm != Harmony::Custom => m.pts = hm.spread(p, m.pts.len()),
                        _ => m.pts[0] = p,
                    }
                } else if i < m.pts.len() {
                    // moving a companion by hand makes the palette custom
                    m.pts[i] = p;
                    if m.harmony.is_some() {
                        m.harmony = Some(Harmony::Custom);
                    }
                }
                if m.linked {
                    m.contrast = m.pts[0].1;
                }
            }
            PickDrag::Slider => {
                let v = ((x - g.track.x) / g.track.w).clamp(if m.linked { 0.05 } else { 0.0 }, 1.0);
                m.contrast = v;
                if m.linked {
                    if let Some(p) = m.pts.first_mut() {
                        p.1 = v;
                    } else {
                        m.pts.push((PRESETS[1].0, v));
                    }
                }
            }
            PickDrag::Knob(sx, sy, v0) => {
                m.grain = Some((v0 + ((x - sx) - (y - sy)) / 140.0).clamp(0.0, 1.0));
            }
        }
        self.pick_apply(t, m);
    }
}
