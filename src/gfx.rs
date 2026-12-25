//! Software rendering: fonts, glyph cache, and a Canvas over a tiny-skia Pixmap.

use crate::engine::style::{Color, FontFamily};
use std::cell::RefCell;
use std::collections::HashMap;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

pub type FontId = usize;
pub const SANS: FontId = 0;
pub const SANS_BOLD: FontId = 1;
pub const SANS_ITALIC: FontId = 2;
pub const SANS_BOLD_ITALIC: FontId = 3;
pub const SERIF: FontId = 4;
pub const SERIF_BOLD: FontId = 5;
pub const MONO: FontId = 6;
pub const MONO_BOLD: FontId = 7;
pub const FALLBACK: FontId = 8;
pub const UI_MEDIUM: FontId = 9;
pub const UI_SEMIBOLD: FontId = 10;
/// Instrument Serif, for display titles (SIL Open Font License).
pub const DISPLAY_SERIF: FontId = 11;

static FONT_DATA: [&[u8]; 12] = [
    include_bytes!("../assets/fonts/Inter-Regular.otf"),
    include_bytes!("../assets/fonts/Inter-Bold.otf"),
    include_bytes!("../assets/fonts/Inter-Italic.otf"),
    include_bytes!("../assets/fonts/Inter-BoldItalic.otf"),
    include_bytes!("../assets/fonts/DejaVuSerif.ttf"),
    include_bytes!("../assets/fonts/DejaVuSerif-Bold.ttf"),
    include_bytes!("../assets/fonts/DejaVuSansMono.ttf"),
    include_bytes!("../assets/fonts/DejaVuSansMono-Bold.ttf"),
    include_bytes!("../assets/fonts/DejaVuSans.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.otf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.otf"),
    include_bytes!("../assets/fonts/InstrumentSerif-Regular.ttf"),
];

pub struct Fonts {
    fonts: Vec<fontdue::Font>,
    /// The system's fonts for scripts the bundled ones lack (CJK, Arabic, Indic...),
    /// loaded the first time a page needs one. Their ids follow the bundled fonts.
    system: std::cell::OnceCell<Vec<fontdue::Font>>,
    advance: RefCell<HashMap<(FontId, char, u32), f32>>,
    glyphs: RefCell<HashMap<(FontId, char, u32), (fontdue::Metrics, Vec<u8>)>>,
}

pub fn pick_font(family: FontFamily, weight: u16, italic: bool) -> FontId {
    let bold = weight >= 600;
    match family {
        FontFamily::Sans => match (bold, italic) {
            (false, false) => if weight == 500 { UI_MEDIUM } else { SANS },
            (true, false) => SANS_BOLD,
            (false, true) => SANS_ITALIC,
            (true, true) => SANS_BOLD_ITALIC,
        },
        FontFamily::Serif => if bold { SERIF_BOLD } else { SERIF },
        FontFamily::Mono => if bold { MONO_BOLD } else { MONO },
    }
}

impl Fonts {
    pub fn load() -> Fonts {
        let fonts = FONT_DATA
            .iter()
            .map(|d| fontdue::Font::from_bytes(*d, fontdue::FontSettings::default()).expect("font"))
            .collect();
        Fonts { fonts, system: std::cell::OnceCell::new(), advance: RefCell::new(HashMap::new()), glyphs: RefCell::new(HashMap::new()) }
    }

    fn font(&self, id: FontId) -> &fontdue::Font {
        match id.checked_sub(self.fonts.len()) {
            Some(i) => &self.system.get().expect("system fonts")[i],
            None => &self.fonts[id],
        }
    }

    fn resolve(&self, font: FontId, c: char) -> FontId {
        if self.fonts[font].lookup_glyph_index(c) != 0 || c.is_whitespace() || c.is_control() {
            font
        } else if self.fonts[FALLBACK].lookup_glyph_index(c) != 0 {
            FALLBACK
        } else {
            let sys = self.system.get_or_init(load_system_fonts);
            match sys.iter().position(|f| f.lookup_glyph_index(c) != 0) {
                Some(i) => self.fonts.len() + i,
                None => font,
            }
        }
    }

    pub fn char_width(&self, font: FontId, size: f32, c: char) -> f32 {
        let key = (font, c, (size * 8.0) as u32);
        if let Some(w) = self.advance.borrow().get(&key) {
            return *w;
        }
        let f = self.resolve(font, c);
        let w = if c == '\u{a0}' { self.font(f).metrics(' ', size).advance_width } else { self.font(f).metrics(c, size).advance_width };
        self.advance.borrow_mut().insert(key, w);
        w
    }

    pub fn measure(&self, font: FontId, size: f32, text: &str) -> f32 {
        text.chars().map(|c| self.char_width(font, size, c)).sum()
    }

    pub fn ascent(&self, font: FontId, size: f32) -> f32 {
        self.fonts[font].horizontal_line_metrics(size).map(|m| m.ascent).unwrap_or(size * 0.8)
    }
    pub fn descent(&self, font: FontId, size: f32) -> f32 {
        self.fonts[font].horizontal_line_metrics(size).map(|m| -m.descent).unwrap_or(size * 0.2)
    }

    /// Truncate text with ellipsis to fit width.
    pub fn ellipsize(&self, font: FontId, size: f32, text: &str, max_w: f32) -> String {
        if self.measure(font, size, text) <= max_w {
            return text.to_string();
        }
        let ell = self.measure(font, size, "…");
        let mut w = 0.0;
        let mut out = String::new();
        for c in text.chars() {
            let cw = self.char_width(font, size, c);
            if w + cw + ell > max_w {
                break;
            }
            w += cw;
            out.push(c);
        }
        out.push('…');
        out
    }

    fn with_glyph<R>(&self, font: FontId, c: char, px: f32, f: impl FnOnce(&fontdue::Metrics, &[u8]) -> R) -> R {
        let key = (font, c, (px * 4.0) as u32);
        if !self.glyphs.borrow().contains_key(&key) {
            let real = self.resolve(font, c);
            let g = self.font(real).rasterize(c, px);
            let mut cache = self.glyphs.borrow_mut();
            if cache.len() > 20000 {
                cache.clear();
            }
            cache.insert(key, g);
        }
        let cache = self.glyphs.borrow();
        let (m, bm) = cache.get(&key).unwrap();
        f(m, bm)
    }
}

pub fn paint_of(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.r, c.g, c.b, c.a);
    p.anti_alias = true;
    p
}

pub fn rrect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = 0.5523 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

type ShadowKey = (u32, u32, u32, u32, (u8, u8, u8, u8), u32);
thread_local! {
    /// rendered shadows by size, radius, blur, colour and scale
    static SHADOWS: RefCell<HashMap<ShadowKey, std::rc::Rc<Pixmap>>> = RefCell::new(HashMap::new());
}

pub struct Canvas<'a> {
    pub pm: &'a mut Pixmap,
    pub fonts: &'a Fonts,
    pub scale: f32,
    pub clip: Option<(f32, f32, f32, f32)>,
    pub dx: f32,
    pub dy: f32,
    /// set while blitting a source known to be opaque (web page frames)
    assume_opaque: bool,
    /// `clip` as a mask, for shapes and images that cross its edge (device rect key)
    mask_cache: Option<((i32, i32, i32, i32), tiny_skia::Mask)>,
}

impl<'a> Canvas<'a> {
    pub fn new(pm: &'a mut Pixmap, fonts: &'a Fonts, scale: f32) -> Self {
        Canvas { pm, fonts, scale, clip: None, dx: 0.0, dy: 0.0, assume_opaque: false, mask_cache: None }
    }
    pub fn width(&self) -> f32 {
        self.pm.width() as f32 / self.scale
    }
    pub fn height(&self) -> f32 {
        self.pm.height() as f32 / self.scale
    }
    fn tf(&self) -> Transform {
        Transform::from_row(self.scale, 0.0, 0.0, self.scale, self.dx * self.scale, self.dy * self.scale)
    }
    fn clipped(&self, x: f32, y: f32, w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
        match self.clip {
            None => Some((x, y, w, h)),
            Some((cx, cy, cw, ch)) => {
                let x0 = x.max(cx);
                let y0 = y.max(cy);
                let x1 = (x + w).min(cx + cw);
                let y1 = (y + h).min(cy + ch);
                if x1 <= x0 || y1 <= y0 { None } else { Some((x0, y0, x1 - x0, y1 - y0)) }
            }
        }
    }
    /// The clip in device pixels (x0, y0, x1, y1).
    fn device_clip(&self) -> Option<(i32, i32, i32, i32)> {
        self.clip.map(|(cx, cy, cw, ch)| {
            (((cx + self.dx) * self.scale).floor() as i32, ((cy + self.dy) * self.scale).floor() as i32, ((cx + cw + self.dx) * self.scale).ceil() as i32, ((cy + ch + self.dy) * self.scale).ceil() as i32)
        })
    }
    /// Whether a shape covering (x, y, w, h) is wholly outside the clip.
    fn outside_clip(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.clip.is_some_and(|(cx, cy, cw, ch)| x + w <= cx || y + h <= cy || x >= cx + cw || y >= cy + ch)
    }
    /// Readies the clip mask when a shape covering (x, y, w, h) pokes out of the clip;
    /// false when it's wholly inside (or there's no clip), so no mask is needed.
    fn need_mask(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some((cx, cy, cw, ch)) = self.clip else { return false };
        if x >= cx && y >= cy && x + w <= cx + cw && y + h <= cy + ch {
            return false;
        }
        let Some(key) = self.device_clip() else { return false };
        if self.mask_cache.as_ref().map(|c| c.0) != Some(key) {
            let Some(mut m) = tiny_skia::Mask::new(self.pm.width(), self.pm.height()) else { return false };
            if let Some(r) = Rect::from_ltrb(key.0 as f32, key.1 as f32, key.2 as f32, key.3 as f32) {
                m.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, false, Transform::identity());
            }
            self.mask_cache = Some((key, m));
        }
        true
    }
    pub fn clear(&mut self, c: Color) {
        self.pm.fill(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a));
    }
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        if c.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some((x, y, w, h)) = self.clipped(x, y, w, h) else { return };
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            let mut p = paint_of(c);
            p.anti_alias = false;
            let tf = self.tf();
            self.pm.fill_rect(r, &p, tf, None);
        }
    }
    pub fn fill_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if c.a == 0 || w <= 0.0 || h <= 0.0 {
            return;
        }
        if self.outside_clip(x, y, w, h) {
            return;
        }
        if r <= 0.0 {
            return self.fill_rect(x, y, w, h, c);
        }
        if let Some(path) = rrect_path(x, y, w, h, r) {
            let tf = self.tf();
            let m = self.need_mask(x, y, w, h);
            self.pm.fill_path(&path, &paint_of(c), FillRule::Winding, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    pub fn stroke_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Color) {
        if c.a == 0 {
            return;
        }
        if self.outside_clip(x, y, w, h) {
            return;
        }
        if let Some(path) = rrect_path(x + width / 2.0, y + width / 2.0, w - width, h - width, r) {
            let stroke = Stroke { width, ..Stroke::default() };
            let tf = self.tf();
            let m = self.need_mask(x, y, w, h);
            self.pm.stroke_path(&path, &paint_of(c), &stroke, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        if self.outside_clip(cx - r, cy - r, r * 2.0, r * 2.0) {
            return;
        }
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            let tf = self.tf();
            let m = self.need_mask(cx - r, cy - r, r * 2.0, r * 2.0);
            self.pm.fill_path(&p, &paint_of(c), FillRule::Winding, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, w: f32, c: Color) {
        let e = r + w;
        if self.outside_clip(cx - e, cy - e, e * 2.0, e * 2.0) {
            return;
        }
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            let tf = self.tf();
            let m = self.need_mask(cx - e, cy - e, e * 2.0, e * 2.0);
            self.pm.stroke_path(&p, &paint_of(c), &Stroke { width: w, ..Stroke::default() }, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    pub fn polyline(&mut self, pts: &[(f32, f32)], w: f32, c: Color) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        if let Some(path) = pb.finish() {
            let b = path.bounds();
            let (bx, by, bw, bh) = (b.x() - w, b.y() - w, b.width() + w * 2.0, b.height() + w * 2.0);
            if self.outside_clip(bx, by, bw, bh) {
                return;
            }
            let stroke = Stroke { width: w, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
            let tf = self.tf();
            let m = self.need_mask(bx, by, bw, bh);
            self.pm.stroke_path(&path, &paint_of(c), &stroke, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    pub fn polygon(&mut self, pts: &[(f32, f32)], c: Color) {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let tf = self.tf();
            self.pm.fill_path(&path, &paint_of(c), FillRule::Winding, tf, None);
        }
    }
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, w: f32, c: Color) {
        self.polyline(&[(x1, y1), (x2, y2)], w, c);
    }
    /// A shadow for an opaque box drawn on top of it afterwards: only the part outside
    /// the box is painted. It is rendered once per size into a cache and then only its
    /// rim is copied, so a page-sized shadow costs next to nothing per frame.
    pub fn shadow_ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, blur: f32, c: Color) {
        if w <= 0.0 || h <= 0.0 || c.a == 0 {
            return;
        }
        let s = self.scale;
        let m = blur + 2.0; // margin around the box the shadow can reach
        let (cw, ch) = (((w + m * 2.0) * s).ceil() as u32, ((h + m * 2.0 + blur * 0.3) * s).ceil() as u32);
        let key = ((w * s).round() as u32, (h * s).round() as u32, r.to_bits(), blur.to_bits(), (c.r, c.g, c.b, c.a), s.to_bits());
        let cached = SHADOWS.with(|cache| cache.borrow().get(&key).cloned());
        let spm = match cached {
            Some(p) => p,
            None => {
                let Some(mut spm) = Pixmap::new(cw.max(1), ch.max(1)) else { return };
                let steps = 10;
                let tf = Transform::from_scale(s, s);
                for i in 0..steps {
                    let t = (i + 1) as f32 / steps as f32;
                    let grow = blur * (1.0 - t);
                    let a = c.a as f32 * 0.2 * t * t;
                    if a < 1.0 {
                        continue;
                    }
                    let mut pb = PathBuilder::new();
                    if let Some(outer) = rrect_path(m - grow, m - grow + blur * 0.3, w + grow * 2.0, h + grow * 2.0, r + grow) {
                        pb.push_path(&outer);
                    }
                    // the hole, a hair inside the box so no seam shows at its edge
                    if let Some(inner) = rrect_path(m + 1.0, m + 1.0, w - 2.0, h - 2.0, r) {
                        pb.push_path(&inner);
                    }
                    if let Some(path) = pb.finish() {
                        spm.fill_path(&path, &paint_of(Color { a: a as u8, ..c }), FillRule::EvenOdd, tf, None);
                    }
                }
                let spm = std::rc::Rc::new(spm);
                SHADOWS.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    if cache.len() > 48 {
                        cache.clear();
                    }
                    cache.insert(key, spm.clone());
                });
                spm
            }
        };
        // copy only the rim: the bands above and below (they hold the corners) and
        // the strips beside the box; the inside of the ring is empty
        let ox = ((x - m + self.dx) * s).round() as i32;
        let oy = ((y - m + self.dy) * s).round() as i32;
        let (cw, ch) = (spm.width() as i32, spm.height() as i32);
        let top = (((m + r + 2.0) * s).ceil() as i32).min(ch);
        let bot = ((((m + h - r - 2.0) * s).floor() as i32).max(top)).min(ch);
        let side = (((m + 2.0) * s).ceil() as i32).min(cw);
        let rside = (((m + w - 2.0) * s).floor() as i32).max(side).min(cw);
        self.blit_sub(&spm, 0, 0, cw, top, ox, oy, 256);
        self.blit_sub(&spm, 0, bot, cw, ch - bot, ox, oy + bot, 256);
        self.blit_sub(&spm, 0, top, side, bot - top, ox, oy + top, 256);
        self.blit_sub(&spm, rside, top, cw - rside, bot - top, ox + rside, oy + top, 256);
    }

    /// A soft shadow around a box that is about to be drawn on top. Only the rim
    /// outside the box is painted: filling the whole area ten times over made big
    /// cards (pages, Little Drift, Peek) cost several milliseconds a frame.
    pub fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, blur: f32, c: Color) {
        self.shadow_ring(x, y, w, h, r, blur, c);
    }
    /// Draw text with its baseline at y. Returns advance width.
    pub fn text(&mut self, x: f32, y: f32, s: &str, font: FontId, size: f32, c: Color) -> f32 {
        if c.a == 0 {
            return self.fonts.measure(font, size, s);
        }
        let px = size * self.scale;
        let mut pen = x;
        let pw = self.pm.width() as i32;
        let ph = self.pm.height() as i32;
        let clip = self.clip.map(|(cx, cy, cw, ch)| {
            (((cx + self.dx) * self.scale) as i32, ((cy + self.dy) * self.scale) as i32, ((cx + cw + self.dx) * self.scale).ceil() as i32, ((cy + ch + self.dy) * self.scale).ceil() as i32)
        });
        let (ox, oy) = (self.dx, self.dy);
        let scale = self.scale;
        let fonts = self.fonts;
        let data = self.pm.data_mut();
        for ch in s.chars() {
            let adv = fonts.char_width(font, size, ch);
            if !ch.is_whitespace() {
                fonts.with_glyph(font, ch, px, |m, bm| {
                    let gx = ((pen + ox) * scale).round() as i32 + m.xmin;
                    let gy = ((y + oy) * scale).round() as i32 - m.height as i32 - m.ymin;
                    for row in 0..m.height as i32 {
                        let py = gy + row;
                        if py < 0 || py >= ph {
                            continue;
                        }
                        if let Some((_, cy0, _, cy1)) = clip {
                            if py < cy0 || py >= cy1 {
                                continue;
                            }
                        }
                        for col in 0..m.width as i32 {
                            let pxx = gx + col;
                            if pxx < 0 || pxx >= pw {
                                continue;
                            }
                            if let Some((cx0, _, cx1, _)) = clip {
                                if pxx < cx0 || pxx >= cx1 {
                                    continue;
                                }
                            }
                            let cov = bm[(row * m.width as i32 + col) as usize] as u32;
                            if cov == 0 {
                                continue;
                            }
                            let a = cov * c.a as u32 / 255;
                            let i = ((py * pw + pxx) * 4) as usize;
                            let inv = 255 - a;
                            data[i] = ((c.r as u32 * a + data[i] as u32 * inv) / 255) as u8;
                            data[i + 1] = ((c.g as u32 * a + data[i + 1] as u32 * inv) / 255) as u8;
                            data[i + 2] = ((c.b as u32 * a + data[i + 2] as u32 * inv) / 255) as u8;
                            data[i + 3] = (a + data[i + 3] as u32 * inv / 255) as u8;
                        }
                    }
                });
            }
            pen += adv;
        }
        pen - x
    }
    /// Text vertically centered in a box of height h starting at y.
    pub fn text_mid(&mut self, x: f32, y: f32, h: f32, s: &str, font: FontId, size: f32, c: Color) -> f32 {
        let asc = self.fonts.ascent(font, size);
        let desc = self.fonts.descent(font, size);
        let base = y + (h - (asc + desc)) / 2.0 + asc;
        self.text(x, base, s, font, size, c)
    }
    pub fn image(&mut self, img: &Pixmap, x: f32, y: f32, w: f32, h: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let sx = w / img.width() as f32;
        let sy = h / img.height() as f32;
        if self.outside_clip(x, y, w, h) {
            return;
        }
        let tf = Transform::from_row(sx * self.scale, 0.0, 0.0, sy * self.scale, (x + self.dx) * self.scale, (y + self.dy) * self.scale);
        let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() };
        let m = self.need_mask(x, y, w, h);
        self.pm.draw_pixmap(0, 0, img.as_ref(), &paint, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
    }
    /// Paint `img` scaled to (iw, ih) with its top-left at (ix, iy), tiled in x and/or y
    /// when `repeat` says so, clipped to the (rounded) box (x, y, w, h). This is how CSS
    /// background images are drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn image_fill(&mut self, img: &Pixmap, ix: f32, iy: f32, iw: f32, ih: f32, repeat: (bool, bool), x: f32, y: f32, w: f32, h: f32, radius: f32) {
        if iw < 0.5 || ih < 0.5 || w <= 0.0 || h <= 0.0 {
            return;
        }
        // without tiling in an axis the painted area stops at the image's edge
        let (mut x0, mut x1, mut y0, mut y1) = (x, x + w, y, y + h);
        if !repeat.0 {
            x0 = x0.max(ix);
            x1 = x1.min(ix + iw);
        }
        if !repeat.1 {
            y0 = y0.max(iy);
            y1 = y1.min(iy + ih);
        }
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let spread = if repeat.0 || repeat.1 { tiny_skia::SpreadMode::Repeat } else { tiny_skia::SpreadMode::Pad };
        let sx = iw / img.width() as f32;
        let sy = ih / img.height() as f32;
        let shader = tiny_skia::Pattern::new(img.as_ref(), spread, tiny_skia::FilterQuality::Bilinear, 1.0, Transform::from_row(sx, 0.0, 0.0, sy, ix, iy));
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        let path = if radius > 0.0 && (x0, y0, x1, y1) == (x, y, x + w, y + h) {
            rrect_path(x, y, w, h, radius)
        } else {
            Rect::from_xywh(x0, y0, x1 - x0, y1 - y0).map(PathBuilder::from_rect)
        };
        if self.outside_clip(x0, y0, x1 - x0, y1 - y0) {
            return;
        }
        if let Some(path) = path {
            let tf = self.tf();
            let m = self.need_mask(x0, y0, x1 - x0, y1 - y0);
            self.pm.fill_path(&path, &paint, FillRule::Winding, tf, if m { self.mask_cache.as_ref().map(|c| &c.1) } else { None });
        }
    }
    /// Blit a pixmap already at device scale, at logical position.
    /// Premultiplied source-over at a whole-pixel offset, without tiny-skia's general
    /// (and much slower) pixmap pipeline: opaque runs are copied, clear pixels skipped.
    pub fn blit(&mut self, src: &Pixmap, x: f32, y: f32, opacity: f32) {
        if opacity <= 0.0 {
            return;
        }
        let ox = ((x + self.dx) * self.scale).round() as i32;
        let oy = ((y + self.dy) * self.scale).round() as i32;
        let op = (opacity.clamp(0.0, 1.0) * 256.0) as u32;
        self.blit_sub(src, 0, 0, src.width() as i32, src.height() as i32, ox, oy, op);
    }
    /// Source-over of the (sx, sy, w, h) part of `src` to device pixel (dx, dy);
    /// `op` is opacity out of 256.
    #[allow(clippy::too_many_arguments)]
    fn blit_sub(&mut self, src: &Pixmap, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32, op: u32) {
        let sw = src.width() as i32;
        let (dw, dh) = (self.pm.width() as i32, self.pm.height() as i32);
        // clip against the destination, and the clip rect
        let (mut cx0, mut cy0) = ((-dx).max(0), (-dy).max(0));
        let (mut cx1, mut cy1) = (w.min(dw - dx), h.min(dh - dy));
        if let Some((k0, k1, k2, k3)) = self.device_clip() {
            cx0 = cx0.max(k0 - dx);
            cy0 = cy0.max(k1 - dy);
            cx1 = cx1.min(k2 - dx);
            cy1 = cy1.min(k3 - dy);
        }
        if cx1 <= cx0 || cy1 <= cy0 || w <= 0 || h <= 0 {
            return;
        }
        let sd = src.data();
        let dd = self.pm.data_mut();
        for row in cy0..cy1 {
            let so = (((sy + row) * sw + sx + cx0) * 4) as usize;
            let srow = &sd[so..so + ((cx1 - cx0) * 4) as usize];
            let di = (((dy + row) * dw + dx + cx0) * 4) as usize;
            let drow = &mut dd[di..di + srow.len()];
            if op >= 256 && srow.chunks_exact(4).all(|p| p[3] == 255) {
                drow.copy_from_slice(srow);
                continue;
            }
            for (s, d) in srow.chunks_exact(4).zip(drow.chunks_exact_mut(4)) {
                let a = if op >= 256 { s[3] as u32 } else { s[3] as u32 * op >> 8 };
                if a == 0 {
                    continue;
                }
                if a == 255 {
                    d.copy_from_slice(s);
                    continue;
                }
                let inv = 255 - a;
                for k in 0..4 {
                    let sv = if op >= 256 { s[k] as u32 } else { s[k] as u32 * op >> 8 };
                    d[k] = (sv + (d[k] as u32 * inv + 127) / 255).min(255) as u8;
                }
            }
        }
    }
    /// `blit_rounded` for a fully opaque source, skipping the per-row alpha scan.
    pub fn blit_rounded_opaque(&mut self, src: &Pixmap, x: f32, y: f32, r: f32) {
        self.assume_opaque = true;
        self.blit_rounded(src, x, y, r);
        self.assume_opaque = false;
    }
    /// Blit with rounded-corner mask.
    /// Copies `src` (device pixels) to (x, y) with rounded corners. Rows clear of the
    /// corners are copied straight across; only corner rows are blended.
    pub fn blit_rounded(&mut self, src: &Pixmap, x: f32, y: f32, r: f32) {
        let s = self.scale;
        let ox = ((x + self.dx) * s).round() as i32;
        let oy = ((y + self.dy) * s).round() as i32;
        let (sw, sh) = (src.width() as i32, src.height() as i32);
        let (dw, dh) = (self.pm.width() as i32, self.pm.height() as i32);
        let rr = (r * s).min(sw as f32 / 2.0).min(sh as f32 / 2.0).max(0.0);
        let x0 = (-ox).max(0);
        let x1 = sw.min(dw - ox);
        if x1 <= x0 {
            return;
        }
        let sd = src.data();
        let dd = self.pm.data_mut();
        for row in 0..sh {
            let dy = oy + row;
            if dy < 0 || dy >= dh {
                continue;
            }
            let fy = row as f32 + 0.5;
            let cy = if fy < rr { rr - fy } else if fy > sh as f32 - rr { fy - (sh as f32 - rr) } else { -1.0 };
            let srow = (row * sw) as usize * 4;
            let drow = (dy * dw + ox) as usize * 4;
            let opaque = cy < 0.0 && (self.assume_opaque || sd[srow + x0 as usize * 4..srow + x1 as usize * 4].chunks_exact(4).all(|p| p[3] == 255));
            for col in x0..x1 {
                let cover = if cy < 0.0 {
                    1.0
                } else {
                    let fx = col as f32 + 0.5;
                    let cx = if fx < rr { rr - fx } else if fx > sw as f32 - rr { fx - (sw as f32 - rr) } else { -1.0 };
                    if cx < 0.0 { 1.0 } else { (rr - (cx * cx + cy * cy).sqrt() + 0.5).clamp(0.0, 1.0) }
                };
                if cy < 0.0 && opaque {
                    break; // a row clear of the corners: copied below in one go
                }
                let si = srow + col as usize * 4;
                let di = drow + col as usize * 4;
                let sa = sd[si + 3] as f32 * cover / 255.0;
                for k in 0..4 {
                    let v = sd[si + k] as f32 * cover + dd[di + k] as f32 * (1.0 - sa);
                    dd[di + k] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
            if opaque && cy < 0.0 {
                let (a, b) = (x0 as usize * 4, x1 as usize * 4);
                dd[drow + a..drow + b].copy_from_slice(&sd[srow + a..srow + b]);
            }
        }
    }
}

impl<'a> Canvas<'a> {
    /// Vertical/diagonal linear gradient fill.
    pub fn gradient_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c0: Color, c1: Color, diagonal: bool) {
        let stops = vec![
            tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(c0.r, c0.g, c0.b, c0.a)),
            tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(c1.r, c1.g, c1.b, c1.a)),
        ];
        let end = if diagonal { tiny_skia::Point::from_xy(x + w, y + h) } else { tiny_skia::Point::from_xy(x, y + h) };
        let Some(shader) = tiny_skia::LinearGradient::new(tiny_skia::Point::from_xy(x, y), end, stops, tiny_skia::SpreadMode::Pad, Transform::identity()) else {
            return self.fill_rrect(x, y, w, h, r, c0);
        };
        let mut paint = Paint::default();
        paint.shader = shader;
        paint.anti_alias = true;
        if let Some(path) = rrect_path(x, y, w, h, r) {
            let tf = self.tf();
            self.pm.fill_path(&path, &paint, FillRule::Winding, tf, None);
        }
    }

    /// Multi-stop diagonal gradient (Arc/Zen style space background). With 3 stops the
    /// third colour blooms from the bottom-right corner as a soft radial wash.
    pub fn stops_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, stops: &[Color]) {
        if stops.len() < 2 {
            return self.fill_rrect(x, y, w, h, r, stops.first().copied().unwrap_or(Color::WHITE));
        }
        self.gradient_rect(x, y, w, h, r, stops[0], stops[1], true);
        if stops.len() >= 3 {
            let c = stops[2];
            let gs = vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(c.r, c.g, c.b, 255)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(c.r, c.g, c.b, 0)),
            ];
            let rad = (w * w + h * h).sqrt() * 0.62;
            if let Some(shader) = tiny_skia::RadialGradient::new(
                tiny_skia::Point::from_xy(x + w, y + h),
                tiny_skia::Point::from_xy(x + w, y + h),
                rad,
                gs,
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            ) {
                let mut paint = Paint::default();
                paint.shader = shader;
                paint.anti_alias = true;
                if let Some(path) = rrect_path(x, y, w, h, r) {
                    let tf = self.tf();
                    self.pm.fill_path(&path, &paint, FillRule::Winding, tf, None);
                }
            }
        }
    }

    /// Tile a noise texture over an area at the given opacity (film grain).
    pub fn grain(&mut self, tile: &Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, opacity: f32) {
        if opacity <= 0.01 {
            return;
        }
        let mut paint = Paint::default();
        paint.shader = tiny_skia::Pattern::new(
            tile.as_ref(),
            tiny_skia::SpreadMode::Repeat,
            tiny_skia::FilterQuality::Nearest,
            (opacity * 0.55).min(1.0),
            Transform::from_scale(1.0 / self.scale, 1.0 / self.scale),
        );
        if let Some(path) = rrect_path(x, y, w, h, r) {
            let tf = self.tf();
            self.pm.fill_path(&path, &paint, FillRule::Winding, tf, None);
        }
    }
}

/// Build a 128x128 tile of monochrome noise for the grain overlay.
pub fn noise_tile() -> Pixmap {
    let n = 128u32;
    let mut pm = Pixmap::new(n, n).unwrap();
    let mut seed: u32 = 0x9e37_79b9;
    for px in pm.pixels_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let a = (seed & 0xff) as u8 / 3; // 0..85
        let white = (seed >> 8) & 1 == 1;
        let v = if white { a } else { 0 };
        *px = tiny_skia::PremultipliedColorU8::from_rgba(v, v, v, a).unwrap();
    }
    pm
}

/// Render an Arc-style pastel colour wheel: hue by angle (0 deg = 3 o'clock, clockwise),
/// saturation by radius. `dark` renders a deeper wheel for dark spaces.
pub fn color_wheel(size: u32, dark: bool) -> Pixmap {
    let mut pm = Pixmap::new(size.max(1), size.max(1)).unwrap();
    let c = size as f32 / 2.0;
    let w = size as usize;
    let data = pm.pixels_mut();
    for yy in 0..size {
        for xx in 0..size {
            let dx = xx as f32 + 0.5 - c;
            let dy = yy as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt() / c;
            if d > 1.0 + 1.0 / c {
                continue;
            }
            let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            let s = d.min(1.0);
            let col = if dark { Color::from_hsl(hue, s * 0.7, 0.42 - s * 0.1 + (1.0 - s) * 0.1) } else { Color::from_hsl(hue, s * 0.85, 0.96 - s * 0.26) };
            let a = ((1.0 + 1.0 / c - d) * c).clamp(0.0, 1.0); // antialiased rim
            let a8 = (a * 255.0) as u8;
            let pr = |v: u8| ((v as u32 * a8 as u32) / 255) as u8;
            data[yy as usize * w + xx as usize] = tiny_skia::PremultipliedColorU8::from_rgba(pr(col.r), pr(col.g), pr(col.b), a8).unwrap();
        }
    }
    pm
}

/// Fonts the system offers for scripts Drift's bundled fonts don't cover, best first.
/// Only files that exist are loaded; a missing one is simply skipped.
fn load_system_fonts() -> Vec<fontdue::Font> {
    let mut files: Vec<(std::path::PathBuf, u32)> = vec![];
    if cfg!(target_os = "windows") {
        let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("Fonts");
        for f in ["msyh.ttc", "YuGothM.ttc", "meiryo.ttc", "msgothic.ttc", "malgun.ttf", "simsun.ttc", "Nirmala.ttf", "arial.ttf", "tahoma.ttf", "seguisym.ttf", "ebrima.ttf"] {
            files.push((dir.join(f), 0));
        }
    } else if cfg!(target_os = "macos") {
        for f in [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/GeezaPro.ttc",
            "/System/Library/Fonts/Kohinoor.ttc",
            "/System/Library/Fonts/Thonburi.ttc",
            "/System/Library/Fonts/Apple Symbols.ttf",
        ] {
            files.push((f.into(), 0));
        }
    } else {
        // Linux and friends: look through the usual font folders for well-known fallbacks
        let home = crate::platform::home();
        let roots = [std::path::PathBuf::from("/usr/share/fonts"), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")];
        let wanted = [
            "NotoSansCJK-Regular.ttc", "NotoSansCJKsc-Regular.otf", "NotoSansCJKjp-Regular.otf", "NotoSansSC-Regular", "NotoSansJP-Regular",
            "SourceHanSans-Regular", "SourceHanSansSC-Regular", "wqy-microhei.ttc", "wqy-zenhei.ttc", "DroidSansFallbackFull.ttf", "DroidSansFallback.ttf",
            "NotoSansKR-Regular", "NotoSansArabic-Regular", "NotoNaskhArabic-Regular", "NotoSansHebrew-Regular", "NotoSansDevanagari-Regular",
            "NotoSansBengali-Regular", "NotoSansTamil-Regular", "NotoSansThai-Regular", "NotoSansSymbols2-Regular", "NotoSans-Regular",
        ];
        let mut found: Vec<(usize, std::path::PathBuf)> = vec![];
        fn walk(dir: &std::path::Path, depth: u32, wanted: &[&str], found: &mut Vec<(usize, std::path::PathBuf)>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if depth < 5 {
                        walk(&p, depth + 1, wanted, found);
                    }
                } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if let Some(rank) = wanted.iter().position(|w| name.starts_with(w)) {
                        found.push((rank, p));
                    }
                }
            }
        }
        for r in &roots {
            walk(r, 0, &wanted, &mut found);
        }
        found.sort();
        found.dedup_by(|a, b| a.0 == b.0);
        files.extend(found.into_iter().map(|(_, p)| (p, 0)));
    }
    files
        .into_iter()
        .filter_map(|(p, idx)| {
            let data = std::fs::read(&p).ok()?;
            fontdue::Font::from_bytes(data, fontdue::FontSettings { collection_index: idx, ..Default::default() }).ok()
        })
        .take(8)
        .collect()
}
