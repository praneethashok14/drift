//! Layout: block, inline, table, flex → display list with absolute page coordinates.

use super::dom::*;
use super::style::*;
use crate::gfx::{pick_font, FontId, Fonts};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

mod grid;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl R {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    fn shift(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

#[derive(Debug, Clone)]
pub enum Item {
    Rect { r: R, color: Color, radius: f32 },
    Border { r: R, w: [f32; 4], c: [Color; 4], radius: f32 },
    Text { x: f32, y: f32, text: String, font: FontId, size: f32, color: Color, underline: bool, strike: bool, node: NodeId },
    /// fit: object-fit (0 fill, 1 contain, 2 cover, 3 none, 4 scale-down)
    Image { r: R, src: String, radius: f32, fit: u8 },
    /// A CSS background image over the box `r` (its border box).
    BgImage { r: R, src: String, size: BgSize, pos: (Len, Len), repeat: (bool, bool), radius: f32, mask: Option<Color> },
    Bullet { cx: f32, cy: f32, r: f32, color: Color, kind: u8 },
    Check { r: R, checked: bool, radio: bool },
    Caret { x: f32, y: f32, h: f32, node: NodeId },
    /// What follows, up to the matching Unclip, paints only inside `r`
    /// (an `overflow: hidden` box's padding box).
    Clip { r: R },
    Unclip,
    /// A CSS gradient over the box `r`; `tile` is the area it fills when
    /// background-size / position say so (else the whole box).
    Gradient { r: R, radius: f32, g: Arc<Gradient>, tile: Option<R> },
    /// An outer box-shadow of the border box `r`.
    Shadow { r: R, radius: f32, s: Shadow },
}

impl Item {
    fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Item::Rect { r, .. } | Item::Border { r, .. } | Item::Image { r, .. } | Item::BgImage { r, .. } | Item::Check { r, .. } | Item::Clip { r } | Item::Shadow { r, .. } => r.shift(dx, dy),
            Item::Gradient { r, tile, .. } => {
                r.shift(dx, dy);
                if let Some(t) = tile {
                    t.shift(dx, dy);
                }
            }
            Item::Unclip => {}
            Item::Text { x, y, .. } | Item::Caret { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::Bullet { cx, cy, .. } => {
                *cx += dx;
                *cy += dy;
            }
        }
    }
    pub fn bounds(&self) -> (f32, f32) {
        // vertical extent for culling
        match self {
            Item::Rect { r, .. } | Item::Border { r, .. } | Item::Image { r, .. } | Item::BgImage { r, .. } | Item::Check { r, .. } | Item::Clip { r } | Item::Gradient { r, .. } => (r.y, r.y + r.h),
            Item::Shadow { r, s, .. } => {
                let e = s.blur + s.spread.max(0.0);
                (r.y + s.dy - e, r.y + r.h + s.dy + e)
            }
            Item::Unclip => (0.0, 0.0),
            Item::Text { y, size, .. } => (y - size * 1.2, y + size * 0.5),
            Item::Caret { y, h, .. } => (*y, y + h),
            Item::Bullet { cy, r, .. } => (cy - r, cy + r),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputKind {
    Text,
    Password,
    Checkbox,
    Radio,
    Submit,
    Select,
    TextArea,
}

#[derive(Default, Clone)]
pub struct Output {
    pub items: Vec<Item>,
    pub links: Vec<(R, Rc<str>)>,
    pub inputs: Vec<(R, NodeId, InputKind)>,
    pub boxes: Vec<(R, NodeId)>,
}

#[derive(Clone, Copy)]
struct Mark(usize, usize, usize, usize);

impl Output {
    fn mark(&self) -> Mark {
        Mark(self.items.len(), self.links.len(), self.inputs.len(), self.boxes.len())
    }
    /// Drops everything laid out since `m`.
    fn truncate(&mut self, m: Mark) {
        self.items.truncate(m.0);
        self.links.truncate(m.1);
        self.inputs.truncate(m.2);
        self.boxes.truncate(m.3);
    }
    fn shift_from(&mut self, m: Mark, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for i in &mut self.items[m.0..] {
            i.shift(dx, dy);
        }
        for l in &mut self.links[m.1..] {
            l.0.shift(dx, dy);
        }
        for l in &mut self.inputs[m.2..] {
            l.0.shift(dx, dy);
        }
        for l in &mut self.boxes[m.3..] {
            l.0.shift(dx, dy);
        }
    }
    /// Shift only what was painted between two marks.
    fn shift_range(&mut self, a: Mark, b: Mark, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for i in &mut self.items[a.0..b.0] {
            i.shift(dx, dy);
        }
        for l in &mut self.links[a.1..b.1] {
            l.0.shift(dx, dy);
        }
        for l in &mut self.inputs[a.2..b.2] {
            l.0.shift(dx, dy);
        }
        for l in &mut self.boxes[a.3..b.3] {
            l.0.shift(dx, dy);
        }
    }
    fn append(&mut self, mut o: Output, dx: f32, dy: f32) {
        let m = self.mark();
        self.items.append(&mut o.items);
        self.links.append(&mut o.links);
        self.inputs.append(&mut o.inputs);
        self.boxes.append(&mut o.boxes);
        self.shift_from(m, dx, dy);
    }
}

/// The `src` of an Item::Image that shows an iframe: this, then the iframe's node id.
pub const FRAME_SRC: &str = "\u{1}frame:";

pub struct FormState {
    pub values: HashMap<NodeId, String>,
    pub checked: HashMap<NodeId, bool>,
    pub focused: Option<NodeId>,
}

pub struct LayoutResult {
    pub out: Output,
    pub height: f32,
    pub width: f32,
    pub bg: Color,
}

pub struct Layout<'a> {
    pub doc: &'a Document,
    pub styles: &'a [Arc<Style>],
    pub fonts: &'a Fonts,
    pub images: &'a HashMap<String, (u32, u32)>,
    pub form: &'a FormState,
    pub out: Output,
    baseline_probe: Option<f32>,
    intrinsic_cache: HashMap<(NodeId, bool), f32>,
    depth: u32,
    /// Absolutely positioned boxes waiting for their containing block to finish:
    /// one frame per open positioned ancestor, each entry (node, static x, static y).
    abs: Vec<Vec<(NodeId, f32, f32)>>,
    /// Per frame, alongside `abs`: item ranges of in-flow positioned boxes with a
    /// positive z-index, which paint over the frame's other positioned boxes.
    raised: Vec<Vec<(usize, usize, i32)>>,
    /// Block formatting contexts, innermost last: the floats placed in each
    /// (margin box, floats right).
    bfc: Vec<Vec<(R, bool)>>,
    /// The next `block` call opens a containing-block frame even if it isn't positioned
    /// (inline-blocks are laid out apart and moved, so their abs children stay inside).
    cb_next: bool,
    /// A used height for the next `block` call (absolute boxes with top and bottom set).
    force_h: Option<f32>,
    /// Definite content heights of the boxes being laid out, innermost last, that
    /// percentage heights resolve against (None: auto, so `height: N%` is auto too).
    def_h: Vec<Option<f32>>,
    /// Inside intrinsic-size measuring of a form control.
    measuring: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum WMode {
    Fill,
    Shrink,
    Forced(f32),
    /// A flex item: the flex algorithm already settled its outer width, own
    /// width/min/max included (resolved against the flex container).
    Flexed(f32),
}

// ---------- inline items ----------
#[derive(Clone)]
struct Deco {
    bg: Color,
    bw: [f32; 4],
    bc: [Color; 4],
    radius: f32,
    pad_t: f32,
    pad_b: f32,
    asc: f32,
    desc: f32,
}

enum AtomKind {
    Image(String, f32, u8),
    Laid(Output),
    Empty,
}

enum II {
    Text { text: String, w: f32, font: FontId, size: f32, color: Color, under: bool, strike: bool, lh: f32, asc: f32, desc: f32, link: Option<Rc<str>>, node: NodeId, boxes: Rc<[usize]>, nowrap: bool },
    Space { w: f32, lh: f32, boxes: Rc<[usize]>, link: Option<Rc<str>>, keep: bool },
    Break { lh: f32 },
    /// `top`: vertical-align is top (2) or bottom (3), placed against the line box
    /// rather than the baseline
    Atom { w: f32, h: f32, baseline: f32, top: u8, kind: AtomKind, link: Option<Rc<str>>, boxes: Rc<[usize]>, node: NodeId, input: Option<InputKind> },
    Edge { w: f32, boxes: Rc<[usize]> },
}

impl II {
    fn width(&self) -> f32 {
        match self {
            II::Text { w, .. } | II::Space { w, .. } | II::Atom { w, .. } | II::Edge { w, .. } => *w,
            II::Break { .. } => 0.0,
        }
    }
}

/// The area a gradient background fills: its background-size tile at its position
/// when it doesn't repeat, else the whole box.
fn gradient_tile(st: &Style, full: R) -> Option<R> {
    let BgSize::Len(lw, lh) = st.bg_size else { return None };
    if st.bg_repeat.0 && st.bg_repeat.1 {
        return None;
    }
    let tw = if lw.is_auto() { full.w } else { lw.resolve(full.w) };
    let th = if lh.is_auto() { full.h } else { lh.resolve(full.h) };
    let px = match st.bg_pos.0 { Len::Percent(p) => (full.w - tw) * p / 100.0, l => l.resolve(full.w) };
    let py = match st.bg_pos.1 { Len::Percent(p) => (full.h - th) * p / 100.0, l => l.resolve(full.h) };
    let (x, w) = if st.bg_repeat.0 { (full.x, full.w) } else { (full.x + px, tw) };
    let (y, h) = if st.bg_repeat.1 { (full.y, full.h) } else { (full.y + py, th) };
    Some(R::new(x, y, w, h))
}

fn len_px(l: Len, base: f32) -> f32 {
    l.resolve(base)
}

fn is_hidden(st: &Style) -> bool {
    if st.display == Display::None {
        return true;
    }
    if st.overflow_hidden {
        if let Len::Px(w) = st.width {
            if w <= 1.5 {
                return true;
            }
        }
        if let Len::Px(h) = st.height {
            if h <= 1.5 {
                return true;
            }
        }
    }
    if matches!(st.position, Position::Absolute | Position::Fixed) {
        for o in [st.offsets[0], st.offsets[3], st.offsets[1]] {
            if let Len::Px(v) = o {
                if v < -500.0 {
                    return true;
                }
            }
        }
    }
    // a transparent block still takes its space (block() skips painting it); animated
    // elements are shown in their end state, which is nearly always visible
    st.opacity <= 0.01 && !st.animated && !st.display.is_block_level()
}

fn roman(mut n: usize, upper: bool) -> String {
    let t = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    for (v, r) in t {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper { s.to_uppercase() } else { s }
}

impl<'a> Layout<'a> {
    pub fn new(doc: &'a Document, styles: &'a [Arc<Style>], fonts: &'a Fonts, images: &'a HashMap<String, (u32, u32)>, form: &'a FormState) -> Self {
        Layout { doc, styles, fonts, images, form, out: Output::default(), baseline_probe: None, intrinsic_cache: HashMap::new(), depth: 0, abs: vec![], raised: vec![], bfc: vec![], cb_next: false, force_h: None, def_h: vec![Some(view_h())], measuring: false }
    }

    fn st(&self, n: NodeId) -> &Arc<Style> {
        &self.styles[n]
    }

    pub fn run(mut self, width: f32) -> LayoutResult {
        let html = self.doc.find_tag(0, "html").unwrap_or(0);
        let body = self.doc.find_tag(0, "body");
        // canvas background: html bg, else body bg
        let mut bg = self.st(html).background;
        if bg.is_transparent() {
            if let Some(b) = body {
                bg = self.st(b).background;
            }
        }
        if bg.is_transparent() {
            bg = Color::WHITE;
        }
        // the initial containing block is the viewport
        self.abs.push(vec![]);
        self.raised.push(vec![]);
        let (_, h) = self.block(html, 0.0, 0.0, width, WMode::Fill);
        let vh = crate::engine::style::view_h().max(1.0);
        self.place_abs_frame(R::new(0.0, 0.0, width, vh.max(h.min(vh))), 0);
        LayoutResult { out: self.out, height: h, width, bg }
    }

    fn element_children(&self, n: NodeId, out: &mut Vec<NodeId>) {
        for &c in &self.doc.nodes[n].children {
            match &self.doc.nodes[c].kind {
                NodeKind::Element(_) => {
                    let st = self.st(c);
                    if st.display == Display::Contents {
                        self.element_children(c, out);
                    } else if !is_hidden(st) {
                        out.push(c);
                    }
                }
                NodeKind::Text(_) => out.push(c),
                _ => {}
            }
        }
    }

    fn is_block_child(&self, n: NodeId) -> bool {
        match &self.doc.nodes[n].kind {
            NodeKind::Element(_) => {
                let st = self.st(n);
                st.display.is_block_level() || (st.float != Float::None && !matches!(self.doc.tag(n), "img" | "svg")) || (matches!(st.position, Position::Absolute | Position::Fixed) && st.display != Display::Inline)
            }
            _ => false,
        }
    }

    fn text_is_blank(&self, n: NodeId) -> bool {
        match &self.doc.nodes[n].kind {
            NodeKind::Text(t) => t.chars().all(|c| c.is_whitespace() && c != '\u{a0}') && self.st(n).white_space != WhiteSpace::Pre,
            _ => false,
        }
    }

    /// Lay out a block-level box. (x,y) is the margin-box top-left. Returns (margin-box width, margin-box height).
    fn block(&mut self, n: NodeId, x: f32, y: f32, cb_w: f32, mode: WMode) -> (f32, f32) {
        self.depth += 1;
        if self.depth > 120 {
            self.depth -= 1;
            self.cb_next = false;
            self.force_h = None;
            return (0.0, 0.0);
        }
        let st = self.st(n).clone();
        let forced_h = self.force_h.take();
        let is_cb = st.position != Position::Static || std::mem::take(&mut self.cb_next);
        if is_cb {
            self.abs.push(vec![]);
            self.raised.push(vec![]);
        }
        let new_bfc = self.makes_bfc(n, &st);
        if new_bfc {
            self.bfc.push(vec![]);
        }
        let ml = len_px(st.margin[3], cb_w);
        let mr = len_px(st.margin[1], cb_w);
        let mt = len_px(st.margin[0], cb_w);
        let mb = len_px(st.margin[2], cb_w);
        let pl = len_px(st.padding[3], cb_w);
        let pr = len_px(st.padding[1], cb_w);
        let pt = len_px(st.padding[0], cb_w);
        let pb = len_px(st.padding[2], cb_w);
        let [bt, br, bb, bl] = st.border_w;
        let hpad = pl + pr + bl + br;
        let tag = self.doc.tag(n).to_string();
        let replaced = tag == "img" || tag == "svg" || tag == "iframe";

        let avail = (cb_w - ml - mr - hpad).max(0.0);
        let mut w = match st.width.resolve_opt(cb_w) {
            Some(v) => {
                if st.border_box { (v - hpad).max(0.0) } else { v }
            }
            None => match mode {
                // an auto-width table is as wide as its columns want, up to the line
                WMode::Fill if st.display == Display::Table => {
                    let ic = self.intrinsic(n, true) - ml - mr - hpad;
                    ic.min(avail).max(0.0)
                }
                WMode::Fill => avail,
                WMode::Shrink => {
                    let ic = self.intrinsic(n, true) - ml - mr - hpad;
                    ic.min(avail).max(0.0)
                }
                WMode::Forced(fw) | WMode::Flexed(fw) => (fw - ml - mr - hpad).max(0.0),
            },
        };
        if let WMode::Flexed(fw) = mode {
            w = (fw - ml - mr - hpad).max(0.0);
        }
        if replaced && st.width.is_auto() {
            let (iw, _) = self.image_size(n, &st, avail);
            w = iw;
        }
        if let WMode::Forced(fw) = mode {
            if !st.width.is_auto() {
                w = w.min((fw - ml - mr - hpad).max(0.0));
            }
        }
        if !matches!(mode, WMode::Flexed(_)) {
            if let Some(mx) = st.max_width.resolve_opt(cb_w) {
                let mx = if st.border_box { mx - hpad } else { mx };
                w = w.min(mx.max(0.0));
            }
            if let Some(mn) = st.min_width.resolve_opt(cb_w) {
                let mn = if st.border_box { mn - hpad } else { mn };
                w = w.max(mn);
            }
        }
        // auto margins centering
        let mut ml = ml;
        if mode == WMode::Fill || matches!(mode, WMode::Forced(_)) {
            let space = cb_w - w - hpad - ml - mr;
            if space > 0.5 {
                let la = st.margin[3].is_auto();
                let ra = st.margin[1].is_auto();
                if (la && ra) || (!la && !ra && self.parent_centers(n)) {
                    ml += space / 2.0;
                } else if la {
                    ml += space;
                }
            }
        }
        let bx = x + ml;
        let by = y + mt;
        let cx = bx + bl + pl;
        let cy = by + bt + pt;
        // reserve background
        let paint_idx = self.out.items.len();
        if let Some(sh) = st.shadow {
            self.out.items.push(Item::Shadow { r: R::default(), radius: st.radius, s: sh });
        }
        let bg_idx = self.out.items.len();
        let has_bg = !st.background.is_transparent() || st.bg_image.is_some() || st.mask_image.is_some() || st.bg_gradient.is_some();
        let has_border = bt + br + bb + bl > 0.0;
        if has_bg {
            self.out.items.push(Item::Rect { r: R::default(), color: st.background, radius: st.radius });
            if let Some(g) = &st.bg_gradient {
                self.out.items.push(Item::Gradient { r: R::default(), radius: st.radius, g: g.clone(), tile: None });
            } else if let Some(m) = &st.mask_image {
                // the background colour, shown through the mask
                self.out.items.push(Item::BgImage { r: R::default(), src: m.clone(), size: st.mask_size, pos: st.mask_pos, repeat: st.mask_repeat, radius: st.radius, mask: Some(st.background) });
            } else if let Some(src) = &st.bg_image {
                self.out.items.push(Item::BgImage { r: R::default(), src: src.clone(), size: st.bg_size, pos: st.bg_pos, repeat: st.bg_repeat, radius: st.radius, mask: None });
            }
        }
        let border_idx = self.out.items.len();
        if has_border {
            self.out.items.push(Item::Rect { r: R::default(), color: Color::TRANSPARENT, radius: 0.0 });
        }
        let mark = self.out.mark();
        // a definite height, known before the contents, for percentages inside to use
        let vpad = pt + pb + bt + bb;
        let parent_h = self.def_h.last().copied().flatten();
        let definite = match st.height {
            Len::Px(v) => Some(if st.border_box { (v - vpad).max(0.0) } else { v }),
            Len::Percent(_) | Len::Calc(..) => parent_h.map(|ph| {
                let v = st.height.resolve(ph);
                if st.border_box { (v - vpad).max(0.0) } else { v }
            }),
            Len::Auto => forced_h.map(|fh| (fh - mt - mb - vpad).max(0.0)),
        };
        self.def_h.push(definite);
        let content_h = if replaced {
            let (_, ih) = self.image_size(n, &st, w);
            let ratio_h = ih * if st.width.is_auto() { 1.0 } else { w / self.image_size(n, &st, avail).0.max(1.0) };
            let h = match st.height {
                // a percentage of a definite height, else auto (keep the aspect ratio)
                Len::Percent(_) | Len::Calc(..) => definite.unwrap_or(ratio_h),
                _ => st.height.resolve_opt(0.0).unwrap_or(ratio_h),
            };
            let src = self.paint_src(n, &st);
            self.out.items.push(Item::Image { r: R::new(cx, cy, w, h), src, radius: st.radius, fit: st.object_fit });
            h
        } else {
            match st.display {
                Display::Table => self.table(n, cx, cy, w, mode != WMode::Fill || st.width.is_auto()),
                Display::Flex | Display::InlineFlex if !st.flex_column => self.flex_row(n, cx, cy, w),
                Display::Flex | Display::InlineFlex => self.flex_column(n, cx, cy, w),
                Display::Grid | Display::InlineGrid => self.grid(n, cx, cy, w),
                _ => self.block_contents(n, cx, cy, w),
            }
        };
        self.def_h.pop();
        let mut content_h = content_h;
        if new_bfc {
            // a formatting context grows to hold its floats
            let fl = self.bfc.pop().unwrap_or_default();
            let bottom = fl.iter().map(|(r, _)| r.y + r.h).fold(cy, f32::max);
            content_h = content_h.max(bottom - cy);
        }
        let mut h = match st.height {
            Len::Px(v) => {
                if st.border_box { (v - pt - pb - bt - bb).max(0.0) } else { v }
            }
            Len::Percent(_) | Len::Calc(..) if definite.is_some() && !replaced => definite.unwrap_or(content_h),
            Len::Percent(_) | Len::Calc(..) if replaced => content_h,
            _ => match forced_h {
                Some(fh) => (fh - mt - mb - pt - pb - bt - bb).max(0.0),
                None => content_h,
            },
        };
        if let Some(mn) = st.min_height.resolve_opt(0.0) {
            let mn = if st.border_box { mn - pt - pb - bt - bb } else { mn };
            h = h.max(mn);
        }
        if let Len::Px(mx) = st.max_height {
            h = h.min(mx);
        }
        let bw = w + hpad;
        let bh = h + pt + pb + bt + bb;
        if has_bg {
            let fill = if st.mask_image.is_some() { Color::TRANSPARENT } else { st.background };
            self.out.items[bg_idx] = Item::Rect { r: R::new(bx, by, bw, bh), color: fill, radius: st.radius };
            let full = R::new(bx, by, bw, bh);
            let tile = gradient_tile(&st, full);
            match self.out.items.get_mut(bg_idx + 1) {
                Some(Item::BgImage { r, .. }) => *r = full,
                Some(Item::Gradient { r, tile: t, .. }) => {
                    *r = full;
                    *t = tile;
                }
                _ => {}
            }
        }
        if st.shadow.is_some() {
            if let Some(Item::Shadow { r, .. }) = self.out.items.get_mut(paint_idx) {
                *r = R::new(bx, by, bw, bh);
            }
        }
        if has_border {
            self.out.items[border_idx] = Item::Border { r: R::new(bx, by, bw, bh), w: st.border_w, c: st.border_c, radius: st.radius };
        }
        // list marker
        if st.display == Display::ListItem && st.list_style != ListStyle::None {
            self.marker(n, &st, cx, cy);
        }
        if is_cb {
            // our absolutely positioned descendants, against our padding box
            self.place_abs_frame(R::new(bx + bl, by + bt, w + pl + pr, h + pt + pb), mark.0);
        }
        if st.overflow_hidden && self.out.items.len() > mark.0 && !matches!(self.doc.tag(n), "html" | "body") {
            // our contents (and positioned descendants we contain) stay in our padding box
            self.out.items.insert(mark.0, Item::Clip { r: R::new(bx + bl, by + bt, w + pl + pr, h + pt + pb) });
            self.out.items.push(Item::Unclip);
        }
        if st.position == Position::Relative {
            let dx = st.offsets[3].resolve_opt(cb_w).or(st.offsets[1].resolve_opt(cb_w).map(|v| -v)).unwrap_or(0.0);
            let dy = st.offsets[0].resolve_opt(0.0).unwrap_or(0.0);
            if dx != 0.0 || dy != 0.0 {
                self.out.shift_from(Mark(paint_idx, mark.1, mark.2, mark.3), dx, dy);
            }
        }
        if let Some((tx, ty)) = st.translate {
            let dx = tx.resolve(bw);
            let dy = ty.resolve(bh);
            if dx != 0.0 || dy != 0.0 {
                self.out.shift_from(Mark(paint_idx, mark.1, mark.2, mark.3), dx, dy);
            }
        }
        if st.opacity <= 0.01 && !st.animated {
            // invisible but still in the flow: keep the space, drop what it painted
            self.out.items.truncate(paint_idx);
            self.out.links.truncate(mark.1);
            self.out.inputs.truncate(mark.2);
            self.out.boxes.truncate(mark.3);
            self.depth -= 1;
            return (ml + bw + mr, mt + bh + mb);
        }
        if !st.visible {
            for it in &mut self.out.items[paint_idx..] {
                if let Item::Rect { color, .. } = it {
                    *color = Color::TRANSPARENT;
                }
            }
        }
        if !matches!(tag.as_str(), "html" | "body") {
            self.out.boxes.push((R::new(bx, by, bw, bh), n));
        }
        if matches!(st.position, Position::Relative | Position::Sticky) {
            if let (Some(z), Some(f)) = (st.z_index.filter(|&z| z > 0), self.raised.last_mut()) {
                f.push((paint_idx, self.out.items.len(), z));
            }
        }
        self.depth -= 1;
        (ml + bw + mr, mt + bh + mb)
    }

    fn marker(&mut self, n: NodeId, st: &Style, cx: f32, cy: f32) {
        let font = pick_font(st.family, 400, false);
        let lh = st.line_height_px();
        let asc = self.fonts.ascent(font, st.font_size);
        let desc = self.fonts.descent(font, st.font_size);
        let baseline = cy + (lh - (asc + desc)) / 2.0 + asc;
        match st.list_style {
            ListStyle::Disc | ListStyle::Circle | ListStyle::Square => {
                let r = (st.font_size * 0.18).max(2.0);
                let kind = match st.list_style { ListStyle::Disc => 0, ListStyle::Circle => 1, _ => 2 };
                self.out.items.push(Item::Bullet { cx: cx - st.font_size * 0.8, cy: baseline - st.font_size * 0.32, r, color: st.color, kind });
            }
            ListStyle::None => {}
            ls => {
                // index among li siblings
                let parent = self.doc.nodes[n].parent.unwrap_or(0);
                let start = self.doc.element(parent).and_then(|e| e.attr("start")).and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
                let idx = self.doc.nodes[parent].children.iter().filter(|&&c| self.doc.tag(c) == "li").position(|&c| c == n).unwrap_or(0) as i64;
                let num = (start + idx).max(1) as usize;
                let label = match ls {
                    ListStyle::LowerAlpha => ((b'a' + ((num - 1) % 26) as u8) as char).to_string(),
                    ListStyle::UpperAlpha => ((b'A' + ((num - 1) % 26) as u8) as char).to_string(),
                    ListStyle::LowerRoman => roman(num, false),
                    ListStyle::UpperRoman => roman(num, true),
                    _ => num.to_string(),
                } + ".";
                let w = self.fonts.measure(font, st.font_size, &label);
                self.out.items.push(Item::Text { x: cx - w - st.font_size * 0.4, y: baseline, text: label, font, size: st.font_size, color: st.color, underline: false, strike: false, node: n });
            }
        }
    }

    fn image_size(&self, n: NodeId, st: &Style, avail: f32) -> (f32, f32) {
        let e = self.doc.element(n);
        let src = e.and_then(|e| e.attr("src")).unwrap_or("");
        let nat = self.images.get(src).map(|&(w, h)| (w as f32, h as f32));
        // an svg not decoded yet still has its size (or at least its shape) in its attributes
        let attr_size = || -> Option<(f32, f32)> {
            let e = e?;
            let num = |k: &str| e.attr(k).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|v| *v > 0.0);
            if let (Some(w), Some(h)) = (num("width"), num("height")) {
                return Some((w, h));
            }
            let vb: Vec<f32> = e.attr("viewbox").or(e.attr("viewBox"))?.split([' ', ',']).filter_map(|t| t.parse().ok()).collect();
            (vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0).then(|| (vb[2], vb[3]))
        };
        let mut wh = nat.filter(|&(w, h)| w > 0.0 && h > 0.0).or_else(attr_size);
        if e.is_some_and(|e| e.tag == "iframe") {
            // a frame's own size: its width / height attributes, else 300 x 150
            let num = |k: &str| e.and_then(|e| e.attr(k)).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|v| *v >= 0.0);
            wh = Some((num("width").unwrap_or(300.0), num("height").unwrap_or(150.0)));
        }
        let (nw, nh) = wh.unwrap_or((0.0, 0.0));
        let cw = st.width.resolve_opt(avail);
        // a percentage height needs a definite height to resolve against; without one it is auto
        let ch = match st.height {
            Len::Percent(_) | Len::Calc(..) => self.def_h.last().copied().flatten().map(|ph| st.height.resolve(ph)),
            _ => st.height.resolve_opt(0.0),
        };
        let (mut w, mut h) = match (cw, ch) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, if nw > 0.0 { w * nh / nw } else { w.min(0.0) }),
            (None, Some(h)) => (if nh > 0.0 { h * nw / nh } else { 0.0 }, h),
            (None, None) => (nw, nh),
        };
        if let Some(mx) = st.max_width.resolve_opt(avail) {
            if w > mx && w > 0.0 {
                h *= mx / w;
                w = mx;
            }
        }
        if let Len::Px(mh) = st.max_height {
            if h > mh && h > 0.0 {
                w *= mh / h;
                h = mh;
            }
        }
        (w, h)
    }

    /// Lay out the children of a block container into content box at (x,y) with width w. Returns content height.
    fn block_contents(&mut self, n: NodeId, x: f32, y: f32, w: f32) -> f32 {
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        let any_block = kids.iter().any(|&c| self.is_block_child(c));
        if !any_block {
            if kids.iter().all(|&c| self.text_is_blank(c)) {
                return 0.0;
            }
            let st = self.st(n).clone();
            return self.inline_layout(&kids, x, y, w, &st);
        }
        let parent_st = self.st(n).clone();
        let mut cy = y;
        let mut pending_margin = 0.0f32;
        let mut run: Vec<NodeId> = vec![];
        let mut i = 0;
        while i <= kids.len() {
            let flush = i == kids.len() || self.is_block_child(kids[i]);
            if flush && !run.is_empty() {
                if !run.iter().all(|&c| self.text_is_blank(c)) {
                    cy += pending_margin;
                    pending_margin = 0.0;
                    let h = self.inline_layout(&run, x, cy, w, &parent_st);
                    cy += h;
                }
                run.clear();
            }
            if i == kids.len() {
                break;
            }
            let c = kids[i];
            if !flush {
                run.push(c);
                i += 1;
                continue;
            }
            let cst = self.st(c).clone();
            if matches!(cst.position, Position::Absolute | Position::Fixed) {
                // placed when its containing block is done; this is its static position
                self.defer_abs(c, cst.position, x, cy + pending_margin);
                i += 1;
                continue;
            }
            if cst.float != Float::None {
                // out of the flow: lines and formatting contexts after it go around it
                self.place_float(c, x, cy + pending_margin.max(0.0), w);
                i += 1;
                continue;
            }
            let mt = len_px(cst.margin[0], w);
            let mb = len_px(cst.margin[2], w);
            // collapse adjacent vertical margins: the largest positive one plus the most
            // negative one (so a negative margin pulls the box up)
            let m = pending_margin.max(mt).max(0.0) + pending_margin.min(mt).min(0.0);
            let mut top = cy + m - mt;
            if cst.clear != 0 {
                // clearance: the border box starts below the floats it clears
                let below = self.clear_y(cst.clear);
                if below > top + mt {
                    top = below - mt;
                }
            }
            let (mut bx, mut bw) = (x, w);
            if self.has_floats() && self.makes_bfc(c, &cst) {
                // a formatting context doesn't overlap floats: beside them if it fits, else below
                let need = if cst.width.is_auto() { 0.0 } else { cst.width.resolve(w) };
                for _ in 0..50 {
                    let (off, avail) = self.band(top + mt, 1.0, x, w);
                    if avail + 0.5 >= need.max(1.0) {
                        bx = x + off;
                        bw = avail;
                        break;
                    }
                    match self.next_float_bottom(top + mt, x, w) {
                        Some(ny) => top = ny - mt,
                        None => break,
                    }
                }
            }
            let (_, h) = self.block(c, bx, top, bw, WMode::Fill);
            cy = top + h - mb;
            pending_margin = mb;
            i += 1;
        }
        cy += pending_margin;
        cy - y
    }

    /// Whether `n` starts its own block formatting context (its floats stay inside,
    /// and it doesn't overlap floats outside).
    fn makes_bfc(&self, n: NodeId, st: &Style) -> bool {
        if self.doc.element(n).is_none() {
            return false;
        }
        st.new_bfc
            || st.overflow_hidden
            || st.float != Float::None
            || matches!(st.position, Position::Absolute | Position::Fixed)
            || matches!(st.display, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::Flex | Display::Grid | Display::Table | Display::TableCell)
            || matches!(self.doc.tag(n), "html" | "img" | "svg" | "input" | "button" | "select" | "textarea" | "iframe" | "video" | "canvas")
            || self.doc.nodes[n].parent.is_some_and(|p| self.doc.element(p).is_some() && matches!(self.st(p).display, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid))
    }

    fn has_floats(&self) -> bool {
        self.bfc.last().is_some_and(|f| !f.is_empty())
    }

    /// The part of [x, x + w] that floats leave free over the band y..y+h:
    /// (offset from x, width).
    fn band(&self, y: f32, h: f32, x: f32, w: f32) -> (f32, f32) {
        let (mut l, mut r) = (x, x + w);
        if let Some(fl) = self.bfc.last() {
            for (fr, right) in fl {
                if fr.h > 0.0 && fr.w > 0.0 && fr.y < y + h && fr.y + fr.h > y {
                    if *right {
                        r = r.min(fr.x);
                    } else {
                        l = l.max(fr.x + fr.w);
                    }
                }
            }
        }
        ((l - x).max(0.0), (r - l).max(0.0))
    }

    /// The nearest float bottom below y among the floats beside [x, x + w] at y.
    fn next_float_bottom(&self, y: f32, x: f32, w: f32) -> Option<f32> {
        let fl = self.bfc.last()?;
        fl.iter()
            .filter(|(fr, _)| fr.h > 0.0 && fr.y <= y + 0.01 && fr.y + fr.h > y + 0.01 && fr.x < x + w && fr.x + fr.w > x)
            .map(|(fr, _)| fr.y + fr.h)
            .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))))
    }

    /// The bottom of the floats `clear` (1 left, 2 right, 3 both) moves below.
    fn clear_y(&self, clear: u8) -> f32 {
        self.bfc
            .last()
            .map(|fl| fl.iter().filter(|(_, right)| if *right { clear & 2 != 0 } else { clear & 1 != 0 }).map(|(r, _)| r.y + r.h).fold(f32::MIN, f32::max))
            .unwrap_or(f32::MIN)
    }

    /// Places float `f` in the current formatting context: as high as it may go at
    /// or below y, at the left or right of the space other floats leave in [x, x + w].
    fn place_float(&mut self, f: NodeId, x: f32, y: f32, w: f32) {
        let st = self.st(f).clone();
        let fw = if st.width.is_auto() { self.intrinsic(f, true).min(w) } else { st.width.resolve(w) + len_px(st.margin[1], w) + len_px(st.margin[3], w) + if st.border_box { 0.0 } else { st.border_w[1] + st.border_w[3] + len_px(st.padding[1], w) + len_px(st.padding[3], w) } };
        let fw = fw.min(w).max(0.0);
        let right = st.float == Float::Right;
        // no higher than an earlier float, and below what it clears
        let mut py = y;
        if let Some(last) = self.bfc.last().and_then(|f| f.last()) {
            py = py.max(last.0.y);
        }
        if st.clear != 0 {
            py = py.max(self.clear_y(st.clear));
        }
        let fit = |me: &Self, py: f32, h: f32| -> Option<f32> {
            let (off, avail) = me.band(py, h, x, w);
            (avail + 0.5 >= fw || !me.has_floats()).then(|| if right { x + off + avail - fw } else { x + off })
        };
        let mut px = x;
        for _ in 0..50 {
            if let Some(p) = fit(self, py, 1.0) {
                px = p;
                break;
            }
            match self.next_float_bottom(py, x, w) {
                Some(ny) => py = ny,
                None => break,
            }
        }
        let m = self.out.mark();
        let (bw, bh) = self.block(f, px, py, fw, WMode::Forced(fw));
        // over its whole height it may run into floats further down
        let (mut nx, mut ny) = (px, py);
        for _ in 0..50 {
            if let Some(p) = fit(self, ny, bh.max(1.0)) {
                nx = p;
                break;
            }
            let h = bh.max(1.0);
            let blocker = self.bfc.last().and_then(|fl| {
                fl.iter()
                    .filter(|(fr, _)| fr.h > 0.0 && fr.y < ny + h && fr.y + fr.h > ny + 0.01 && fr.x < x + w && fr.x + fr.w > x)
                    .map(|(fr, _)| fr.y + fr.h)
                    .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))))
            });
            match blocker {
                Some(b) if b > ny => ny = b,
                _ => break,
            }
        }
        if nx != px || ny != py {
            self.out.shift_from(m, nx - px, ny - py);
        }
        if let Some(fl) = self.bfc.last_mut() {
            fl.push((R::new(nx, ny, bw, bh), right));
        }
    }

    // ---------- inline formatting ----------
    fn gather(&mut self, n: NodeId, items: &mut Vec<II>, decos: &mut Vec<Deco>, link: Option<Rc<str>>, boxes: Rc<[usize]>, avail: f32) {
        match &self.doc.nodes[n].kind {
            NodeKind::Text(t) => {
                let st = self.st(n).clone();
                let font = pick_font(st.family, st.font_weight, st.italic);
                let size = st.font_size;
                let lh = st.line_height_px();
                let asc = self.fonts.ascent(font, size);
                let desc = self.fonts.descent(font, size);
                let color = if st.visible { st.color } else { Color::TRANSPARENT };
                let under = st.underline || st.decoration_inherited.0;
                let strike = st.line_through || st.decoration_inherited.1;
                let mut text = match st.text_transform {
                    TextTransform::Upper => t.to_uppercase(),
                    TextTransform::Lower => t.to_lowercase(),
                    TextTransform::Capitalize => {
                        let mut s = String::new();
                        let mut prev_ws = true;
                        for c in t.chars() {
                            if prev_ws { s.extend(c.to_uppercase()) } else { s.push(c) }
                            prev_ws = c.is_whitespace();
                        }
                        s
                    }
                    TextTransform::None => t.clone(),
                };
                text = text.replace('\u{ad}', "").replace('\r', "");
                let space_w = self.fonts.char_width(font, size, ' ') + st.letter_spacing;
                let measure = |s: &str| self.fonts.measure(font, size, s) + st.letter_spacing * s.chars().count() as f32;
                let mk = |s: String, w: f32, nowrap: bool| II::Text { text: s, w, font, size, color, under, strike, lh, asc, desc, link: link.clone(), node: n, boxes: boxes.clone(), nowrap };
                match st.white_space {
                    WhiteSpace::Normal | WhiteSpace::NoWrap => {
                        let nowrap = st.white_space == WhiteSpace::NoWrap;
                        let mut word = String::new();
                        let push_space = |items: &mut Vec<II>| {
                            if !matches!(items.last(), Some(II::Space { .. }) | None | Some(II::Break { .. })) {
                                items.push(II::Space { w: space_w, lh, boxes: boxes.clone(), link: link.clone(), keep: nowrap });
                            }
                        };
                        for c in text.chars() {
                            if c.is_whitespace() && c != '\u{a0}' {
                                if !word.is_empty() {
                                    let w = measure(&word);
                                    items.push(mk(std::mem::take(&mut word), w, nowrap));
                                }
                                push_space(items);
                            } else {
                                word.push(c);
                            }
                        }
                        if !word.is_empty() {
                            let w = measure(&word);
                            items.push(mk(word, w, nowrap));
                        }
                    }
                    WhiteSpace::Pre | WhiteSpace::PreWrap => {
                        let wrap = st.white_space == WhiteSpace::PreWrap;
                        let lines: Vec<&str> = text.split('\n').collect();
                        for (li, line) in lines.iter().enumerate() {
                            if li > 0 {
                                items.push(II::Break { lh });
                            }
                            let line = line.replace('\t', "    ");
                            if wrap {
                                let mut first = true;
                                for part in line.split(' ') {
                                    if !first {
                                        items.push(II::Space { w: space_w, lh, boxes: boxes.clone(), link: link.clone(), keep: true });
                                    }
                                    first = false;
                                    if !part.is_empty() {
                                        let w = measure(part);
                                        items.push(mk(part.to_string(), w, false));
                                    }
                                }
                            } else if !line.is_empty() {
                                let w = measure(&line);
                                items.push(mk(line, w, true));
                            }
                        }
                    }
                }
            }
            NodeKind::Element(e) => {
                let st = self.st(n).clone();
                if is_hidden(&st) {
                    return;
                }
                if matches!(st.position, Position::Absolute | Position::Fixed) && self.depth > 0 {
                    // out of the text flow; its static position isn't known here
                    self.defer_abs(n, st.position, f32::NAN, f32::NAN);
                    return;
                }
                let tag = e.tag.as_str();
                let lh = st.line_height_px();
                let link = if tag == "a" { e.attr("href").map(|h| Rc::from(h.trim())).or(link) } else { link };
                if tag == "br" {
                    items.push(II::Break { lh });
                    return;
                }
                if tag == "img" || tag == "svg" {
                    let (w, h) = self.image_size(n, &st, avail);
                    if w <= 0.0 || h <= 0.0 {
                        // alt text fallback
                        if let Some(alt) = e.attr("alt") {
                            if !alt.trim().is_empty() && !self.images.contains_key(e.attr("src").unwrap_or("")) {
                                let font = pick_font(st.family, st.font_weight, true);
                                let alt = alt.trim().to_string();
                                let w = self.fonts.measure(font, st.font_size, &alt);
                                items.push(II::Text { text: alt, w, font, size: st.font_size, color: Color::rgb(120, 120, 120), under: false, strike: false, lh, asc: self.fonts.ascent(font, st.font_size), desc: self.fonts.descent(font, st.font_size), link: link.clone(), node: n, boxes: boxes.clone(), nowrap: false });
                            }
                        }
                        return;
                    }
                    let ml = len_px(st.margin[3], avail);
                    let mr = len_px(st.margin[1], avail);
                    let src = self.paint_src(n, &st);
                    if ml > 0.0 {
                        items.push(II::Edge { w: ml, boxes: boxes.clone() });
                    }
                    let (baseline, top) = self.atom_align(n, &st, h, h);
                    items.push(II::Atom { w, h, baseline, top, kind: AtomKind::Image(src, st.radius, st.object_fit), link, boxes: boxes.clone(), node: n, input: None });
                    if mr > 0.0 {
                        items.push(II::Edge { w: mr, boxes });
                    }
                    return;
                }
                if matches!(tag, "input" | "select" | "textarea") {
                    self.form_control(n, e, &st, items, link, boxes, avail);
                    return;
                }
                let atomic = matches!(st.display, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid) || st.float != Float::None || tag == "button";
                if atomic || st.display.is_block_level() {
                    let mode = if st.display.is_block_level() && st.float == Float::None { WMode::Fill } else { WMode::Shrink };
                    if mode == WMode::Fill {
                        items.push(II::Break { lh: 0.0 });
                    }
                    let saved = std::mem::take(&mut self.out);
                    let probe = self.baseline_probe.take();
                    self.cb_next = true;
                    // laid out at (0, 0) and moved into its line later: floats outside
                    // are in other coordinates, so it gets a context of its own
                    self.bfc.push(vec![]);
                    let (w, h) = self.block(n, 0.0, 0.0, avail, mode);
                    self.bfc.pop();
                    // its last line's baseline; the bottom edge when it has none or clips
                    let base = if st.overflow_hidden { h } else { self.baseline_probe.unwrap_or(h).min(h) };
                    self.baseline_probe = probe;
                    let sub = std::mem::replace(&mut self.out, saved);
                    let input = if tag == "button" { Some(InputKind::Submit) } else { None };
                    let (base, top) = self.atom_align(n, &st, h, base);
                    items.push(II::Atom { w, h, baseline: base, top, kind: AtomKind::Laid(sub), link, boxes: boxes.clone(), node: n, input });
                    if mode == WMode::Fill {
                        items.push(II::Break { lh: 0.0 });
                    }
                    return;
                }
                // plain inline element
                // margins sit outside the background; padding and border inside it
                let pl = len_px(st.padding[3], avail) + st.border_w[3];
                let pr = len_px(st.padding[1], avail) + st.border_w[1];
                let (ml, mr) = (len_px(st.margin[3], avail), len_px(st.margin[1], avail));
                let outer = boxes.clone();
                let decorated = !st.background.is_transparent() || st.border_w.iter().any(|&b| b > 0.0);
                let boxes = if decorated {
                    let font = pick_font(st.family, st.font_weight, st.italic);
                    decos.push(Deco {
                        bg: st.background,
                        bw: st.border_w,
                        bc: st.border_c,
                        radius: st.radius,
                        pad_t: len_px(st.padding[0], avail) + st.border_w[0],
                        pad_b: len_px(st.padding[2], avail) + st.border_w[2],
                        asc: self.fonts.ascent(font, st.font_size),
                        desc: self.fonts.descent(font, st.font_size),
                    });
                    let mut b: Vec<usize> = boxes.to_vec();
                    b.push(decos.len() - 1);
                    Rc::from(b)
                } else {
                    boxes
                };
                if ml != 0.0 {
                    items.push(II::Edge { w: ml, boxes: outer.clone() });
                }
                if pl > 0.0 {
                    items.push(II::Edge { w: pl, boxes: boxes.clone() });
                }
                let kids: Vec<NodeId> = self.doc.nodes[n].children.clone();
                for c in kids {
                    self.gather(c, items, decos, link.clone(), boxes.clone(), avail);
                }
                if pr > 0.0 {
                    items.push(II::Edge { w: pr, boxes });
                }
                if mr != 0.0 {
                    items.push(II::Edge { w: mr, boxes: outer });
                }
            }
            _ => {}
        }
    }

    fn form_control(&mut self, n: NodeId, e: &Element, st: &Style, items: &mut Vec<II>, link: Option<Rc<str>>, boxes: Rc<[usize]>, avail: f32) {
        let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
        let tag = e.tag.as_str();
        let kind = match (tag, ty.as_str()) {
            ("select", _) => InputKind::Select,
            ("textarea", _) => InputKind::TextArea,
            (_, "checkbox") => InputKind::Checkbox,
            (_, "radio") => InputKind::Radio,
            (_, "submit" | "button" | "reset" | "image") => InputKind::Submit,
            (_, "password") => InputKind::Password,
            (_, "hidden") => return,
            _ => InputKind::Text,
        };
        let font = pick_font(st.family, st.font_weight, st.italic);
        let size = st.font_size;
        let asc = self.fonts.ascent(font, size);
        let desc = self.fonts.descent(font, size);
        let pad = [len_px(st.padding[0], avail), len_px(st.padding[1], avail), len_px(st.padding[2], avail), len_px(st.padding[3], avail)];
        let bw = st.border_w;
        let mut o = Output::default();
        let (w, h);
        if matches!(kind, InputKind::Checkbox | InputKind::Radio) {
            w = 14.0;
            h = 14.0;
            let checked = self.form.checked.get(&n).copied().unwrap_or(e.attr("checked").is_some());
            o.items.push(Item::Check { r: R::new(0.0, 0.0, w, h), checked, radio: kind == InputKind::Radio });
            o.inputs.push((R::new(0.0, 0.0, w, h), n, kind));
            items.push(II::Edge { w: 3.0, boxes: boxes.clone() });
            items.push(II::Atom { w, h, baseline: h - 1.0, top: 0, kind: AtomKind::Laid(o), link, boxes: boxes.clone(), node: n, input: Some(kind) });
            items.push(II::Edge { w: 3.0, boxes });
            return;
        }
        let text: String;
        let mut placeholder = false;
        match kind {
            InputKind::Submit => {
                text = e.attr("value").map(|s| s.to_string()).unwrap_or_else(|| if ty == "reset" { "Reset".into() } else { "Submit".into() });
            }
            InputKind::Select => {
                let opts: Vec<NodeId> = self.doc.find_all("option").into_iter().filter(|&o| self.doc.ancestors(o).any(|a| a == n)).collect();
                let sel = self.form.values.get(&n).cloned().or_else(|| {
                    let o = opts.iter().find(|&&o| self.doc.element(o).unwrap().attr("selected").is_some()).or(opts.first())?;
                    Some(self.doc.text_content(*o).trim().to_string())
                });
                text = format!("{}  ▾", sel.unwrap_or_default());
            }
            _ => {
                let v = self.form.values.get(&n).cloned().unwrap_or_else(|| if tag == "textarea" { self.doc.text_content(n) } else { e.attr("value").unwrap_or("").to_string() });
                if v.is_empty() {
                    placeholder = true;
                    text = e.attr("placeholder").unwrap_or("").to_string();
                } else if kind == InputKind::Password {
                    text = "•".repeat(v.chars().count());
                } else {
                    text = v;
                }
            }
        }
        let tw = self.fonts.measure(font, size, &text);
        let lh = (asc + desc) * 1.15;
        // while measuring intrinsic sizes a percentage width has nothing to resolve
        // against: the control's default width counts instead
        let own_w = if self.measuring && matches!(st.width, Len::Percent(_) | Len::Calc(..)) { None } else { st.width.resolve_opt(avail) };
        let content_w = match own_w {
            Some(v) => if st.border_box { v - pad[1] - pad[3] - bw[1] - bw[3] } else { v },
            None => match kind {
                InputKind::Submit | InputKind::Select => tw,
                InputKind::TextArea => e.attr("cols").and_then(|c| c.parse::<f32>().ok()).unwrap_or(30.0) * size * 0.6,
                _ => e.attr("size").and_then(|c| c.parse::<f32>().ok()).map(|s| s * size * 0.55).unwrap_or(size * 13.0),
            },
        }
        .min(avail - pad[1] - pad[3] - bw[1] - bw[3])
        .max(8.0);
        let content_h = match kind {
            InputKind::TextArea => e.attr("rows").and_then(|c| c.parse::<f32>().ok()).unwrap_or(2.0) * lh,
            _ => match st.height {
                Len::Px(v) => if st.border_box { (v - pad[0] - pad[2] - bw[0] - bw[2]).max(lh) } else { v },
                _ => lh,
            },
        };
        w = content_w + pad[1] + pad[3] + bw[1] + bw[3];
        h = content_h + pad[0] + pad[2] + bw[0] + bw[2];
        let r = R::new(0.0, 0.0, w, h);
        o.items.push(Item::Rect { r, color: st.background, radius: st.radius });
        o.items.push(Item::Border { r, w: bw, c: st.border_c, radius: st.radius });
        let focused = self.form.focused == Some(n);
        if focused {
            o.items.push(Item::Border { r: R::new(-2.0, -2.0, w + 4.0, h + 4.0), w: [2.0; 4], c: [Color::rgb(80, 120, 255); 4], radius: st.radius + 2.0 });
        }
        let tx = bw[3] + pad[3];
        // one-line controls centre their text in whatever height they were given
        let line_box = if kind == InputKind::TextArea { lh } else { content_h };
        let base = bw[0] + pad[0] + (line_box - (asc + desc)) / 2.0 + asc;
        let shown = self.fonts.ellipsize(font, size, &text, content_w + 1.0);
        let tx = if kind == InputKind::Submit { tx + (content_w - self.fonts.measure(font, size, &shown)).max(0.0) / 2.0 } else { tx };
        let color = if placeholder { Color::rgb(140, 140, 140) } else { st.color };
        let tw2 = self.fonts.measure(font, size, &shown);
        o.items.push(Item::Text { x: tx, y: base, text: shown, font, size, color, underline: false, strike: false, node: n });
        if focused && matches!(kind, InputKind::Text | InputKind::Password | InputKind::TextArea) {
            let cx = if placeholder { tx } else { (tx + tw2).min(w - 2.0) };
            o.items.push(Item::Caret { x: cx, y: base - asc, h: asc + desc, node: n });
        }
        o.inputs.push((r, n, kind));
        let ml = len_px(st.margin[3], avail);
        let mr = len_px(st.margin[1], avail);
        if ml > 0.0 {
            items.push(II::Edge { w: ml, boxes: boxes.clone() });
        }
        items.push(II::Atom { w, h, baseline: base + desc * 0.0, top: 0, kind: AtomKind::Laid(o), link, boxes: boxes.clone(), node: n, input: Some(kind) });
        if mr > 0.0 {
            items.push(II::Edge { w: mr, boxes });
        }
    }

    fn inline_layout(&mut self, nodes: &[NodeId], x: f32, y: f32, w: f32, cst: &Style) -> f32 {
        let mut items = vec![];
        let mut decos = vec![];
        let empty: Rc<[usize]> = Rc::from(Vec::new());
        // Link context from block-level <a> ancestors.
        let anc_link: Option<Rc<str>> = nodes.first().and_then(|&n| {
            self.doc.ancestors(n).find_map(|a| self.doc.element(a).filter(|e| e.tag == "a").and_then(|e| e.attr("href")).map(|h| Rc::from(h.trim())))
        });
        for &n in nodes {
            self.gather(n, &mut items, &mut decos, anc_link.clone(), empty.clone(), w);
        }
        // strip leading/trailing spaces
        while matches!(items.last(), Some(II::Space { keep: false, .. })) {
            items.pop();
        }
        if items.is_empty() {
            return 0.0;
        }
        // text-indent: the block's first line starts further in
        let indent = len_px(cst.text_indent, w);
        if indent != 0.0 {
            let first = nodes.first().copied();
            let starts_block = first.map_or(false, |f| {
                let Some(p) = self.doc.nodes[f].parent else { return false };
                let sibs = &self.doc.nodes[p].children;
                let k = sibs.iter().position(|&c| c == f).unwrap_or(0);
                sibs[..k].iter().all(|&c| self.text_is_blank(c) || matches!(self.doc.nodes[c].kind, NodeKind::Comment(_)))
            });
            if starts_block {
                let at = items.iter().position(|i| !matches!(i, II::Space { keep: false, .. })).unwrap_or(0);
                items.insert(at, II::Edge { w: indent, boxes: empty.clone() });
            }
        }
        let strut_font = pick_font(cst.family, cst.font_weight, cst.italic);
        let s_asc = self.fonts.ascent(strut_font, cst.font_size);
        let s_desc = self.fonts.descent(strut_font, cst.font_size);
        let s_lh = cst.line_height_px();
        let strut = (s_asc + (s_lh - s_asc - s_desc) / 2.0, s_lh - (s_asc + (s_lh - s_asc - s_desc) / 2.0));

        // break into lines
        let mut lines: Vec<Vec<(usize, f32)>> = vec![vec![]];
        let mut line_breaks_lh: Vec<f32> = vec![0.0];
        let mut cur_x = 0.0f32;
        let mut pending_space: Option<(usize, f32)> = None;
        let mut idx = 0;
        let mut split_items: Vec<II> = vec![];
        // Pre-split overly long words
        for it in items.into_iter() {
            if let II::Text { ref text, w: tw, nowrap: false, .. } = it {
                if tw > w && w > 20.0 && text.chars().count() > 1 {
                    if let II::Text { text, font, size, color, under, strike, lh, asc, desc, link, node, boxes, .. } = it {
                        let mut chunk = String::new();
                        let mut cw = 0.0;
                        for c in text.chars() {
                            let a = self.fonts.char_width(font, size, c);
                            if cw + a > w && !chunk.is_empty() {
                                split_items.push(II::Text { text: std::mem::take(&mut chunk), w: cw, font, size, color, under, strike, lh, asc, desc, link: link.clone(), node, boxes: boxes.clone(), nowrap: false });
                                cw = 0.0;
                            }
                            chunk.push(c);
                            cw += a;
                        }
                        if !chunk.is_empty() {
                            split_items.push(II::Text { text: chunk, w: cw, font, size, color, under, strike, lh, asc, desc, link, node, boxes, nowrap: false });
                        }
                    }
                    continue;
                }
            }
            split_items.push(it);
        }
        let mut items = split_items;
        let nowrap_container = cst.white_space == WhiteSpace::NoWrap || cst.white_space == WhiteSpace::Pre;
        let mut prev_keep = false;
        // Floats beside the lines: each line gets the band they leave free at its
        // (estimated) height, and drops below them when nothing fits.
        let floats = self.has_floats();
        let mut est_y = y;
        let first_band = if floats { self.band(y, s_lh, x, w) } else { (0.0, w) };
        let mut line_off: Vec<f32> = vec![first_band.0];
        let mut line_w: Vec<f32> = vec![first_band.1];
        let mut line_drop: Vec<Option<f32>> = vec![None];
        let mut cur_w = first_band.1;
        let line_est_h = |line: &[(usize, f32)], items: &[II]| line.iter().map(|&(i, _)| match &items[i] { II::Text { lh, .. } => *lh, II::Atom { h, .. } => *h, _ => 0.0 }).fold(s_lh, f32::max);
        while idx < items.len() {
            let it = &items[idx];
            match it {
                II::Break { lh } => {
                    let l = lines.len() - 1;
                    line_breaks_lh[l] = *lh;
                    if floats {
                        est_y += line_est_h(&lines[l], &items).max(*lh);
                        let b = self.band(est_y, s_lh, x, w);
                        line_off.push(b.0);
                        line_w.push(b.1);
                        cur_w = b.1;
                    } else {
                        line_off.push(0.0);
                        line_w.push(w);
                    }
                    line_drop.push(None);
                    lines.push(vec![]);
                    line_breaks_lh.push(0.0);
                    cur_x = 0.0;
                    pending_space = None;
                }
                II::Space { w: sw, keep, .. } => {
                    if *keep {
                        lines.last_mut().unwrap().push((idx, cur_x));
                        cur_x += sw;
                        prev_keep = true;
                    } else if !lines.last().unwrap().is_empty() {
                        pending_space = Some((idx, *sw));
                    }
                }
                _ => {
                    let iw = it.width();
                    let ps = pending_space.map(|p| p.1).unwrap_or(0.0);
                    let can_wrap = match it {
                        II::Text { nowrap, .. } => !*nowrap && !nowrap_container,
                        _ => !nowrap_container,
                    } && !(prev_keep && pending_space.is_none() && matches!(it, II::Text { nowrap: true, .. }));
                    // CSS break opportunities exist only at spaces (long words are pre-split above).
                    let prev_split = matches!((items.get(idx.wrapping_sub(1)), it), (Some(II::Text { node: a, .. }), II::Text { node: b, .. }) if a == b);
                    let break_ok = pending_space.is_some() || prev_keep || prev_split || matches!(items.get(idx.wrapping_sub(1)), Some(II::Atom { .. })) && matches!(it, II::Atom { .. });
                    // width of the unbreakable run starting here
                    let mut run_w = iw;
                    if break_ok {
                        let mut j = idx + 1;
                        while j < items.len() {
                            match &items[j] {
                                II::Space { .. } | II::Break { .. } => break,
                                II::Atom { .. } if matches!(it, II::Atom { .. }) => break,
                                other => run_w += other.width(),
                            }
                            j += 1;
                        }
                    }
                    if can_wrap && break_ok && cur_x + ps + run_w > cur_w + 0.01 && !lines.last().unwrap().is_empty() {
                        if floats {
                            est_y += line_est_h(lines.last().unwrap(), &items);
                            let b = self.band(est_y, s_lh, x, w);
                            line_off.push(b.0);
                            line_w.push(b.1);
                            cur_w = b.1;
                        } else {
                            line_off.push(0.0);
                            line_w.push(w);
                        }
                        line_drop.push(None);
                        lines.push(vec![]);
                        line_breaks_lh.push(0.0);
                        cur_x = 0.0;
                        pending_space = None;
                    }
                    if floats && lines.last().unwrap().is_empty() && run_w > cur_w + 0.01 {
                        // not even the first word fits beside the floats: go below them
                        while let Some(ny) = self.next_float_bottom(est_y, x, w) {
                            est_y = ny;
                            let b = self.band(est_y, s_lh, x, w);
                            *line_off.last_mut().unwrap() = b.0;
                            *line_w.last_mut().unwrap() = b.1;
                            *line_drop.last_mut().unwrap() = Some(est_y);
                            cur_w = b.1;
                            if run_w <= cur_w + 0.01 {
                                break;
                            }
                        }
                    }
                    if let Some((si, sw)) = pending_space.take() {
                        lines.last_mut().unwrap().push((si, cur_x));
                        cur_x += sw;
                    }
                    lines.last_mut().unwrap().push((idx, cur_x));
                    cur_x += iw;
                    prev_keep = false;
                }
            }
            idx += 1;
        }
        // text-overflow: ellipsis cuts what overflows its line and ends it with "…"
        if cst.ellipsis && cst.overflow_hidden {
            for (li, line) in lines.iter_mut().enumerate() {
                let lwid = line_w[li];
                let end = line.last().map(|&(i, x)| x + items[i].width()).unwrap_or(0.0);
                if end <= lwid + 0.5 {
                    continue;
                }
                // the last text item that starts inside the line
                let Some(pos) = line.iter().rposition(|&(i, x)| x < lwid && matches!(items[i], II::Text { .. })) else { continue };
                let (ti, tx) = line[pos];
                if let II::Text { text, w: tw, font, size, .. } = &mut items[ti] {
                    let dots = self.fonts.measure(*font, *size, "\u{2026}");
                    let room = lwid - tx - dots;
                    let mut cut = String::new();
                    let mut cw = 0.0;
                    for c in text.chars() {
                        let a = self.fonts.char_width(*font, *size, c);
                        if cw + a > room {
                            break;
                        }
                        cut.push(c);
                        cw += a;
                    }
                    let cut = cut.trim_end().to_string();
                    let cw = self.fonts.measure(*font, *size, &cut);
                    *text = format!("{cut}\u{2026}");
                    *tw = cw + dots;
                }
                line.truncate(pos + 1);
            }
        }
        // place lines
        let mut ly = y;
        for (li, line) in lines.iter().enumerate() {
            if let Some(d) = line_drop[li] {
                ly = ly.max(d);
            }
            let (loff, lwid) = (line_off[li], line_w[li]);
            let mut above = 0.0f32;
            let mut below = 0.0f32;
            let mut has_content = false;
            let mut tall = 0.0f32;
            for &(i, _) in line {
                match &items[i] {
                    II::Text { lh, asc, desc, .. } => {
                        let half = (lh - (asc + desc)) / 2.0;
                        above = above.max(asc + half);
                        below = below.max(desc + half);
                        has_content = true;
                    }
                    II::Atom { h, top, .. } if *top != 0 => {
                        tall = tall.max(*h);
                        has_content = true;
                    }
                    II::Atom { h, baseline, .. } => {
                        above = above.max(*baseline);
                        below = below.max(h - baseline);
                        has_content = true;
                    }
                    II::Space { .. } | II::Edge { .. } => has_content = true,
                    _ => {}
                }
            }
            let line_has_text = line.iter().any(|&(i, _)| matches!(items[i], II::Text { .. } | II::Space { .. }));
            if line_has_text || (!has_content && line_breaks_lh[li] > 0.0) {
                above = above.max(strut.0);
                below = below.max(strut.1);
            }
            if !has_content && line_breaks_lh[li] == 0.0 {
                continue;
            }
            // top- and bottom-aligned boxes make the line as tall as they need
            if tall > above + below {
                below = tall - above;
            }
            let lw = line
                .iter()
                .rev()
                .find(|&&(i, _)| !matches!(items[i], II::Space { keep: false, .. }))
                .map(|&(i, lx)| lx + items[i].width())
                .unwrap_or(0.0);
            let shift = loff + match cst.text_align {
                TextAlign::Left => 0.0,
                TextAlign::Center => ((lwid - lw) / 2.0).max(0.0),
                TextAlign::Right => (lwid - lw).max(0.0),
            };
            let baseline = ly + above;
            // an inline-block's baseline is its last line's
            self.baseline_probe = Some(baseline);
            let line_h = above + below;
            // decoration backgrounds
            if !decos.is_empty() {
                let mut ext: HashMap<usize, (f32, f32)> = HashMap::new();
                for &(i, lx) in line {
                    let (bx, iw) = match &items[i] {
                        II::Text { boxes, w, .. } | II::Atom { boxes, w, .. } => (boxes, *w),
                        II::Space { boxes, w, .. } => (boxes, *w),
                        II::Edge { boxes, w } => (boxes, *w),
                        _ => continue,
                    };
                    for &b in bx.iter() {
                        let e = ext.entry(b).or_insert((f32::MAX, f32::MIN));
                        e.0 = e.0.min(lx);
                        e.1 = e.1.max(lx + iw);
                    }
                }
                let mut keys: Vec<_> = ext.into_iter().collect();
                keys.sort_by_key(|k| k.0);
                for (b, (x0, x1)) in keys {
                    let d = &decos[b];
                    let r = R::new(x + shift + x0, baseline - d.asc - d.pad_t, x1 - x0, d.asc + d.desc + d.pad_t + d.pad_b);
                    if !d.bg.is_transparent() {
                        self.out.items.push(Item::Rect { r, color: d.bg, radius: d.radius });
                    }
                    if d.bw.iter().any(|&v| v > 0.0) {
                        self.out.items.push(Item::Border { r, w: d.bw, c: d.bc, radius: d.radius });
                    }
                }
            }
            for (k, &(i, lx)) in line.iter().enumerate() {
                let ix = x + shift + lx;
                // a space between underlined (or struck) words carries the line across
                if let II::Space { w: sw, .. } = &items[i] {
                    let around = (k.checked_sub(1).and_then(|p| line.get(p)), line.get(k + 1));
                    if let (Some(&(a, _)), Some(&(b, _))) = around {
                        if let (II::Text { under: ua, strike: sa, color: ca, size: za, .. }, II::Text { under: ub, strike: sb, color: cb, .. }) = (&items[a], &items[b]) {
                            let th = (za / 14.0).max(1.0);
                            if *ua && *ub && ca == cb {
                                self.out.items.push(Item::Rect { r: R::new(ix, baseline + za * 0.12, *sw, th), color: *ca, radius: 0.0 });
                            }
                            if *sa && *sb && ca == cb {
                                self.out.items.push(Item::Rect { r: R::new(ix, baseline - za * 0.3, *sw, th), color: *ca, radius: 0.0 });
                            }
                        }
                    }
                }
                match &items[i] {
                    II::Text { text, w: tw, font, size, color, under, strike, link, node, .. } => {
                        self.out.items.push(Item::Text { x: ix, y: baseline, text: text.clone(), font: *font, size: *size, color: *color, underline: *under, strike: *strike, node: *node });
                        if let Some(l) = link {
                            self.out.links.push((R::new(ix, ly, *tw, line_h), l.clone()));
                        }
                    }
                    II::Space { w: sw, link, .. } => {
                        if let Some(l) = link {
                            self.out.links.push((R::new(ix, ly, *sw, line_h), l.clone()));
                        }
                    }
                    II::Atom { w: aw, h, baseline: ab, top: va, kind, link, node, input, .. } => {
                        let top = match va {
                            2 => baseline - above,
                            3 => baseline + below - h,
                            _ => baseline - ab,
                        };
                        match kind {
                            AtomKind::Image(src, radius, fit) => {
                                self.out.items.push(Item::Image { r: R::new(ix, top, *aw, *h), src: src.clone(), radius: *radius, fit: *fit });
                                self.out.boxes.push((R::new(ix, top, *aw, *h), *node));
                            }
                            AtomKind::Laid(_) => {}
                            AtomKind::Empty => {}
                        }
                        if let Some(l) = link {
                            self.out.links.push((R::new(ix, top, *aw, *h), l.clone()));
                        }
                        if *input == Some(InputKind::Submit) {
                            self.out.inputs.push((R::new(ix, top, *aw, *h), *node, InputKind::Submit));
                        }
                    }
                    _ => {}
                }
            }
            // move laid-out atoms (need ownership) — done in second pass below
            ly += line_h;
        }
        // Second pass to append laid-out sub outputs (requires moving out of items)
        let mut items = items;
        let mut ly2 = y;
        for (li, line) in lines.iter().enumerate() {
            if let Some(d) = line_drop[li] {
                ly2 = ly2.max(d);
            }
            let (loff, lwid) = (line_off[li], line_w[li]);
            let mut above = 0.0f32;
            let mut below = 0.0f32;
            let mut has_content = false;
            let mut tall = 0.0f32;
            for &(i, _) in line {
                match &items[i] {
                    II::Text { lh, asc, desc, .. } => {
                        let half = (lh - (asc + desc)) / 2.0;
                        above = above.max(asc + half);
                        below = below.max(desc + half);
                        has_content = true;
                    }
                    II::Atom { h, top, .. } if *top != 0 => {
                        tall = tall.max(*h);
                        has_content = true;
                    }
                    II::Atom { h, baseline, .. } => {
                        above = above.max(*baseline);
                        below = below.max(h - baseline);
                        has_content = true;
                    }
                    II::Space { .. } | II::Edge { .. } => has_content = true,
                    _ => {}
                }
            }
            let line_has_text = line.iter().any(|&(i, _)| matches!(items[i], II::Text { .. } | II::Space { .. }));
            if line_has_text || (!has_content && line_breaks_lh[li] > 0.0) {
                above = above.max(strut.0);
                below = below.max(strut.1);
            }
            if !has_content && line_breaks_lh[li] == 0.0 {
                continue;
            }
            // top- and bottom-aligned boxes make the line as tall as they need
            if tall > above + below {
                below = tall - above;
            }
            let lw = line
                .iter()
                .rev()
                .find(|&&(i, _)| !matches!(items[i], II::Space { keep: false, .. }))
                .map(|&(i, lx)| lx + items[i].width())
                .unwrap_or(0.0);
            let shift = loff + match cst.text_align {
                TextAlign::Left => 0.0,
                TextAlign::Center => ((lwid - lw) / 2.0).max(0.0),
                TextAlign::Right => (lwid - lw).max(0.0),
            };
            let baseline = ly2 + above;
            for &(i, lx) in line {
                if let II::Atom { kind, baseline: ab, top: va, h, .. } = &mut items[i] {
                    if let AtomKind::Laid(_) = kind {
                        let top = match *va {
                            2 => baseline - above,
                            3 => baseline + below - *h,
                            _ => baseline - *ab,
                        };
                        let AtomKind::Laid(sub) = std::mem::replace(kind, AtomKind::Empty) else { unreachable!() };
                        self.out.append(sub, x + shift + lx, top);
                    }
                }
            }
            ly2 += above + below;
        }
        ly - y
    }

    /// An inline box's baseline for its vertical-align (its own baseline `base`
    /// when that's `baseline`), and whether it goes against the line's top or bottom.
    fn atom_align(&self, n: NodeId, st: &Style, h: f32, base: f32) -> (f32, u8) {
        let pfs = self.doc.nodes.get(n).and_then(|nd| nd.parent).filter(|&p| self.doc.element(p).is_some()).map(|p| self.st(p).font_size).unwrap_or(st.font_size);
        match st.valign {
            // its middle on the parent's baseline plus half an x-height
            1 => (h / 2.0 + pfs * 0.25, 0),
            2 | 3 => (base, st.valign),
            4 => (pfs * 0.9, 0),
            5 => (h - pfs * 0.22, 0),
            _ => (base, 0),
        }
    }

    // ---------- intrinsic sizes ----------
    /// Queues an absolutely (or fixed) positioned box with its static position.
    fn defer_abs(&mut self, c: NodeId, pos: Position, sx: f32, sy: f32) {
        let frame = if pos == Position::Fixed { self.abs.first_mut() } else { self.abs.last_mut() };
        match frame {
            Some(f) => f.push((c, sx, sy)),
            None => {
                // no frame open (shouldn't happen): lay it out where it stands
                let mode = if self.st(c).width.is_auto() { WMode::Shrink } else { WMode::Fill };
                self.block(c, sx, sy, 300.0, mode);
            }
        }
    }

    /// Splits absolutely positioned children out of a flex container's items.
    fn take_abs_kids(&mut self, kids: Vec<NodeId>, x: f32, y: f32) -> Vec<NodeId> {
        let mut rest = Vec::with_capacity(kids.len());
        for c in kids {
            let pos = if self.doc.element(c).is_some() { self.st(c).position } else { Position::Static };
            if matches!(pos, Position::Absolute | Position::Fixed) {
                self.defer_abs(c, pos, x, y);
            } else {
                rest.push(c);
            }
        }
        rest
    }

    /// Lays out the boxes queued in the innermost frame against containing block `cb`.
    /// `content_at`: where the containing block's own contents start in the paint list
    /// (after its background and border); boxes with a negative z-index paint there.
    fn place_abs_frame(&mut self, cb: R, content_at: usize) {
        let probe = self.baseline_probe;
        self.place_abs_frame_inner(cb, content_at);
        // out-of-flow boxes don't give their container a baseline
        self.baseline_probe = probe;
    }

    fn place_abs_frame_inner(&mut self, cb: R, content_at: usize) {
        let Some(mut list) = self.abs.pop() else { return };
        let mut raised = self.raised.pop().unwrap_or_default();
        // paint order by z-index: negative under the contents, then auto/0, then positive
        list.sort_by_key(|&(c, _, _)| self.st(c).z_index.unwrap_or(0));
        let mut seen = std::collections::HashSet::new();
        let mut under = content_at;
        for (c, sx, sy) in list {
            if !seen.insert(c) {
                continue;
            }
            let (sx, sy) = (if sx.is_nan() { cb.x } else { sx }, if sy.is_nan() { cb.y } else { sy });
            let st = self.st(c).clone();
            let left = st.offsets[3].resolve_opt(cb.w);
            let right = st.offsets[1].resolve_opt(cb.w);
            let top = st.offsets[0].resolve_opt(cb.h);
            let bottom = st.offsets[2].resolve_opt(cb.h);
            let (cbw, mode) = match (left, right) {
                (Some(l), Some(r)) if st.width.is_auto() => ((cb.w - l - r).max(0.0), WMode::Forced((cb.w - l - r).max(0.0))),
                (Some(l), Some(r)) => ((cb.w - l - r).max(0.0), WMode::Fill),
                _ if st.width.is_auto() => ((cb.w - left.or(right).unwrap_or(0.0)).max(0.0), WMode::Shrink),
                _ => (cb.w, WMode::Fill),
            };
            if let (Some(t), Some(b), true) = (top, bottom, st.height.is_auto()) {
                self.force_h = Some((cb.h - t - b).max(0.0));
            }
            let m = self.out.mark();
            let (bw, bh) = self.block(c, 0.0, 0.0, cbw, mode);
            self.force_h = None;
            let px = match (left, right) {
                (Some(l), _) => cb.x + l,
                (None, Some(r)) => cb.x + cb.w - r - bw,
                _ => sx,
            };
            let py = match (top, bottom) {
                (Some(t), _) => cb.y + t,
                (None, Some(b)) => cb.y + cb.h - b - bh,
                _ => sy,
            };
            self.out.shift_from(m, px, py);
            if st.z_index.is_some_and(|z| z < 0) && m.0 > under && under <= self.out.items.len() {
                let moved: Vec<Item> = self.out.items.drain(m.0..).collect();
                let k = moved.len();
                self.out.items.splice(under..under, moved);
                for r in raised.iter_mut().filter(|r| r.0 >= under) {
                    r.0 += k;
                    r.1 += k;
                }
                under += k;
            }
        }
        // in-flow boxes with a positive z-index paint over all of that, lowest first
        let len = self.out.items.len();
        raised.retain(|r| r.0 < r.1 && r.1 <= len);
        if !raised.is_empty() {
            raised.sort_by_key(|r| std::cmp::Reverse(r.0));
            let mut taken: Vec<(i32, usize, Vec<Item>)> = raised.iter().map(|&(a, b, z)| (z, a, self.out.items.drain(a..b).collect())).collect();
            taken.sort_by_key(|t| (t.0, t.1));
            for (_, _, items) in taken {
                self.out.items.extend(items);
            }
        }
    }

    /// The image an `img`/`svg` paints. An inline SVG drawn in `currentColor` gets its
    /// text colour appended (`#cc=rrggbb`); the page renders that coloured copy.
    fn paint_src(&self, n: NodeId, st: &Style) -> String {
        let Some(e) = self.doc.element(n) else { return String::new() };
        if e.tag == "iframe" {
            // painted from the frame's own page (see Page::frames)
            return format!("{FRAME_SRC}{n}");
        }
        let src = e.attr("src").unwrap_or("");
        if e.attr("data-drift-cc").is_some() {
            let c = st.color;
            return format!("{src}#cc={:02x}{:02x}{:02x}", c.r, c.g, c.b);
        }
        src.to_string()
    }

    pub fn intrinsic(&mut self, n: NodeId, max: bool) -> f32 {
        if let Some(v) = self.intrinsic_cache.get(&(n, max)) {
            return *v;
        }
        self.depth += 1;
        let v = if self.depth > 100 { 0.0 } else { self.intrinsic_inner(n, max) };
        self.depth -= 1;
        self.intrinsic_cache.insert((n, max), v);
        v
    }

    fn intrinsic_inner(&mut self, n: NodeId, max: bool) -> f32 {
        match &self.doc.nodes[n].kind {
            NodeKind::Text(t) => {
                let st = self.st(n).clone();
                let font = pick_font(st.family, st.font_weight, st.italic);
                let size = st.font_size;
                let text = if st.text_transform == TextTransform::Upper { t.to_uppercase() } else { t.clone() };
                let pre = matches!(st.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
                if max || st.white_space == WhiteSpace::NoWrap || st.white_space == WhiteSpace::Pre {
                    if pre {
                        text.split('\n').map(|l| self.fonts.measure(font, size, &l.replace('\t', "    "))).fold(0.0, f32::max)
                    } else {
                        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        let lead = if text.starts_with(char::is_whitespace) { self.fonts.char_width(font, size, ' ') } else { 0.0 };
                        let trail = if text.ends_with(char::is_whitespace) && !collapsed.is_empty() { self.fonts.char_width(font, size, ' ') } else { 0.0 };
                        self.fonts.measure(font, size, &collapsed) + lead + trail + st.letter_spacing * collapsed.chars().count() as f32
                    }
                } else {
                    text.split_whitespace().map(|wd| self.fonts.measure(font, size, wd)).fold(0.0, f32::max)
                }
            }
            NodeKind::Element(e) => {
                let st = self.st(n).clone();
                if is_hidden(&st) {
                    return 0.0;
                }
                let tag = e.tag.clone();
                let hp = |l: Len| if let Len::Px(v) = l { v } else { 0.0 };
                let edges = hp(st.margin[1]) + hp(st.margin[3]) + hp(st.padding[1]) + hp(st.padding[3]) + st.border_w[1] + st.border_w[3];
                if let Len::Px(wv) = st.width {
                    let inner = if st.border_box { wv } else { wv + hp(st.padding[1]) + hp(st.padding[3]) + st.border_w[1] + st.border_w[3] };
                    return inner + hp(st.margin[1]) + hp(st.margin[3]);
                }
                if tag == "img" || tag == "svg" || tag == "iframe" {
                    let (w, _) = self.image_size(n, &st, 10000.0);
                    return if !max && matches!(st.max_width, Len::Percent(_)) { 0.0f32.max(w.min(50.0)) } else { w } + edges;
                }
                if matches!(tag.as_str(), "input" | "select" | "textarea") {
                    let mut items = vec![];
                    let mut decos = vec![];
                    let was = std::mem::replace(&mut self.measuring, true);
                    self.gather(n, &mut items, &mut decos, None, Rc::from(Vec::new()), 10000.0);
                    self.measuring = was;
                    return items.iter().map(|i| i.width()).sum();
                }
                let mut kids = vec![];
                self.element_children(n, &mut kids);
                // absolutely positioned children are out of flow: they don't widen their parent
                kids.retain(|&c| self.doc.element(c).is_none() || !matches!(self.st(c).position, Position::Absolute | Position::Fixed));
                let mut result;
                match st.display {
                    Display::Table | Display::TableRowGroup => {
                        // sum of cell widths across a row, max across rows
                        result = 0.0;
                        let sp = self.table_spacing(n);
                        for (_, cells) in self.table_rows(n) {
                            let ws: Vec<f32> = cells.iter().map(|&c| self.intrinsic(c, max)).collect();
                            let mut s: f32 = ws.iter().sum();
                            if max {
                                // percentage columns: the table is as wide as it must be
                                // for each to get its share and the rest what they want
                                let pcts: Vec<Option<f32>> = cells.iter().map(|&c| match self.st(c).width { Len::Percent(p) if p > 0.0 => Some(p / 100.0), _ => None }).collect();
                                let total_p: f32 = pcts.iter().flatten().sum();
                                if total_p > 0.0 {
                                    let rest: f32 = ws.iter().zip(&pcts).filter(|(_, p)| p.is_none()).map(|(w, _)| *w).sum();
                                    let mut need = s;
                                    for (w, p) in ws.iter().zip(&pcts) {
                                        if let Some(p) = p {
                                            need = need.max(w / p);
                                        }
                                    }
                                    if total_p < 0.999 {
                                        need = need.max(rest / (1.0 - total_p));
                                    }
                                    s = need;
                                }
                            }
                            result = f32::max(result, s + sp * (cells.len() as f32 + 1.0));
                        }
                    }
                    Display::Grid | Display::InlineGrid => {
                        result = self.grid_intrinsic(n, &kids, max);
                    }
                    Display::Flex | Display::InlineFlex if !st.flex_column && (max || !st.flex_wrap) => {
                        let ws: Vec<f32> = kids.iter().map(|&c| self.intrinsic(c, max)).collect();
                        result = if max { ws.iter().sum::<f32>() + st.gap * (ws.len().saturating_sub(1)) as f32 } else { ws.iter().cloned().fold(0.0, f32::max) };
                    }
                    _ => {
                        let any_block = kids.iter().any(|&c| self.is_block_child(c));
                        if max && !any_block {
                            // inline run: sum, splitting at <br>
                            let mut best = 0.0f32;
                            let mut cur = 0.0f32;
                            self.inline_max(&kids, &mut cur, &mut best);
                            result = best.max(cur);
                        } else if max {
                            result = 0.0;
                            let mut run = 0.0f32;
                            for &c in &kids {
                                // floats sit side by side at max-content width, so they add up
                                let float = self.doc.element(c).is_some() && self.st(c).float != Float::None;
                                if self.is_block_child(c) && !float {
                                    result = result.max(run);
                                    run = 0.0;
                                    result = result.max(self.intrinsic(c, true));
                                } else {
                                    run += self.intrinsic(c, true);
                                }
                            }
                            result = result.max(run);
                        } else {
                            result = kids.iter().map(|&c| self.intrinsic(c, false)).fold(0.0, f32::max);
                        }
                    }
                }
                if let Some(mx) = st.max_width.resolve_opt(f32::MAX) {
                    if let Len::Px(_) = st.max_width {
                        result = result.min(mx);
                    }
                }
                if let Len::Px(mn) = st.min_width {
                    result = result.max(mn);
                }
                result + edges
            }
            _ => 0.0,
        }
    }

    fn inline_max(&mut self, kids: &[NodeId], cur: &mut f32, best: &mut f32) {
        for &c in kids {
            if self.doc.tag(c) == "br" {
                *best = best.max(*cur);
                *cur = 0.0;
                continue;
            }
            let is_plain_inline = matches!(self.doc.nodes[c].kind, NodeKind::Element(_)) && self.st(c).display == Display::Inline && !matches!(self.doc.tag(c), "img" | "svg" | "input" | "select" | "textarea" | "button");
            if is_plain_inline {
                let st = self.st(c).clone();
                let hp = |l: Len| if let Len::Px(v) = l { v } else { 0.0 };
                *cur += hp(st.padding[1]) + hp(st.padding[3]) + hp(st.margin[1]) + hp(st.margin[3]) + st.border_w[1] + st.border_w[3];
                let mut gk = vec![];
                self.element_children(c, &mut gk);
                self.inline_max(&gk, cur, best);
            } else {
                *cur += self.intrinsic(c, true);
            }
        }
    }

    // ---------- tables ----------
    /// Is `n` inside a <center> (or an align=center element), which centres the
    /// blocks in it as well as the text?
    fn parent_centers(&self, n: NodeId) -> bool {
        let Some(p) = self.doc.nodes.get(n).and_then(|nd| nd.parent) else { return false };
        let Some(e) = self.doc.element(p) else { return false };
        e.tag == "center" || (matches!(e.tag.as_str(), "div" | "td" | "th" | "p") && e.attr("align").is_some_and(|a| a.eq_ignore_ascii_case("center") || a.eq_ignore_ascii_case("middle")))
    }

    /// A table's rows with their cells. A row is None when it's anonymous: cells
    /// placed straight in the table (or a row group) share one.
    fn table_rows(&self, n: NodeId) -> Vec<(Option<NodeId>, Vec<NodeId>)> {
        let mut rows: Vec<(Option<NodeId>, Vec<NodeId>)> = vec![];
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        let mut anon: Vec<NodeId> = vec![];
        for c in kids {
            if self.doc.element(c).is_none() {
                continue;
            }
            match self.st(c).display {
                Display::TableCell => {
                    anon.push(c);
                    continue;
                }
                Display::TableRow => {
                    if !anon.is_empty() {
                        rows.push((None, std::mem::take(&mut anon)));
                    }
                    rows.push((Some(c), self.row_cells(c)));
                }
                Display::TableRowGroup => {
                    if !anon.is_empty() {
                        rows.push((None, std::mem::take(&mut anon)));
                    }
                    rows.extend(self.table_rows(c));
                }
                _ => {}
            }
        }
        if !anon.is_empty() {
            rows.push((None, anon));
        }
        rows
    }

    /// Space between a table's cells: the cellspacing attribute, else 2px for a
    /// <table> (the UA sheet's border-spacing) and none for other table boxes.
    fn table_spacing(&self, n: NodeId) -> f32 {
        if self.st(n).collapse {
            return 0.0;
        }
        let Some(e) = self.doc.element(n) else { return 0.0 };
        e.attr("cellspacing").and_then(|s| s.parse::<f32>().ok()).unwrap_or(if e.tag == "table" { 2.0 } else { 0.0 })
    }
    fn row_cells(&self, r: NodeId) -> Vec<NodeId> {
        let mut kids = vec![];
        self.element_children(r, &mut kids);
        kids.into_iter().filter(|&c| self.doc.element(c).is_some()).collect()
    }

    fn table(&mut self, n: NodeId, x: f32, y: f32, w: f32, auto_w: bool) -> f32 {
        let table_rows = self.table_rows(n);
        let rows: Vec<Option<NodeId>> = table_rows.iter().map(|r| r.0).collect();
        let spacing = self.table_spacing(n);
        let e = self.doc.element(n).unwrap();
        let cellpad = e.attr("cellpadding").and_then(|s| s.parse::<f32>().ok());
        // a definite height the rows share out (that's what centres a middle cell)
        let table_h = self.def_h.last().copied().flatten();
        let mut grid: Vec<Vec<(NodeId, usize)>> = vec![];
        let mut ncols = 0;
        for (_, row_cells) in table_rows {
            let cells: Vec<(NodeId, usize)> = row_cells
                .into_iter()
                .map(|c| (c, self.doc.element(c).and_then(|e| e.attr("colspan")).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).clamp(1, 50)))
                .collect();
            ncols = ncols.max(cells.iter().map(|c| c.1).sum());
            grid.push(cells);
        }
        // caption & other non-row children
        let mut cy = y;
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        for c in kids {
            if self.doc.element(c).is_some() && self.st(c).display == Display::Block {
                let (_, h) = self.block(c, x, cy, w, WMode::Fill);
                cy += h;
            }
        }
        if ncols == 0 {
            return cy - y;
        }
        let mut cmin = vec![0.0f32; ncols];
        let mut cmax = vec![0.0f32; ncols];
        let mut fixed = vec![None::<f32>; ncols];
        let pad_extra = cellpad.map(|p| 2.0 * p).unwrap_or(0.0);
        for row in &grid {
            let mut col = 0;
            for &(c, span) in row {
                if col >= ncols {
                    break;
                }
                let mn = self.intrinsic(c, false) + pad_extra;
                let mx = self.intrinsic(c, true) + pad_extra;
                if span == 1 {
                    cmin[col] = cmin[col].max(mn);
                    cmax[col] = cmax[col].max(mx);
                    match self.st(c).width {
                        Len::Px(v) => fixed[col] = Some(fixed[col].unwrap_or(0.0).max(v)),
                        Len::Percent(p) => fixed[col] = Some(fixed[col].unwrap_or(0.0).max(w * p / 100.0)),
                        _ => {}
                    }
                } else {
                    let end = (col + span).min(ncols);
                    let cur_min: f32 = cmin[col..end].iter().sum();
                    let cur_max: f32 = cmax[col..end].iter().sum();
                    let k = (end - col) as f32;
                    if mn > cur_min {
                        for v in &mut cmin[col..end] {
                            *v += (mn - cur_min) / k;
                        }
                    }
                    if mx > cur_max {
                        for v in &mut cmax[col..end] {
                            *v += (mx - cur_max) / k;
                        }
                    }
                }
                col += span;
            }
        }
        for i in 0..ncols {
            if let Some(f) = fixed[i] {
                cmax[i] = f.max(cmin[i]);
            }
            cmax[i] = cmax[i].max(cmin[i]);
        }
        let avail = w - spacing * (ncols as f32 + 1.0);
        let smin: f32 = cmin.iter().sum();
        let smax: f32 = cmax.iter().sum();
        let mut cols: Vec<f32> = if smax <= avail {
            if auto_w {
                cmax.clone()
            } else {
                // stretch to fill
                let extra = avail - smax;
                let tot = smax.max(1.0);
                cmax.iter().map(|v| v + extra * v / tot).collect()
            }
        } else if smin >= avail {
            cmin.clone()
        } else {
            let t = (avail - smin) / (smax - smin).max(1.0);
            (0..ncols).map(|i| cmin[i] + (cmax[i] - cmin[i]) * t).collect()
        };
        if cols.iter().all(|&c| c == 0.0) {
            cols = vec![avail / ncols as f32; ncols];
        }
        let start_y = cy;
        let start = self.out.mark();
        let mut min_h = vec![0.0f32; grid.len()];
        let mut pass = 0;
        loop {
        cy = start_y + spacing;
        let mut row_hs = vec![];
        for (ri, row) in grid.iter().enumerate() {
            let row_mark = self.out.items.len();
            let mut cx = x + spacing;
            let mut col = 0;
            let mut cells_info = vec![];
            for &(c, span) in row {
                if col >= ncols {
                    break;
                }
                let end = (col + span).min(ncols);
                let cw: f32 = cols[col..end].iter().sum::<f32>() + spacing * (end - col - 1) as f32;
                let m = self.out.mark();
                let before = self.baseline_probe.take();
                let (_, h) = self.cell(c, cx, cy, cw, cellpad);
                let probe = self.baseline_probe;
                self.baseline_probe = probe.or(before);
                cells_info.push((c, m, h, cx, cw, probe));
                cx += cw + spacing;
                col = end;
            }
            let row_h = cells_info.iter().map(|c| c.2).fold(min_h[ri], f32::max);
            row_hs.push(row_h);
            // row background
            if let Some(&Some(r)) = rows.get(ri) {
                let rbg = self.st(r).background;
                if !rbg.is_transparent() {
                    self.out.items.insert(row_mark, Item::Rect { r: R::new(x, cy, w, row_h), color: rbg, radius: 0.0 });
                    for ci in &mut cells_info {
                        ci.1 .0 += 1;
                    }
                }
            }
            for (c, m, h, cx, cw, probe) in cells_info {
                // stretch cell background/border to row height
                let st = self.st(c).clone();
                if h < row_h {
                    if st.vertical_middle {
                        let dy = (row_h - h) / 2.0;
                        let skip = (!st.background.is_transparent()) as usize + (st.border_w.iter().any(|&b| b > 0.0)) as usize;
                        self.out.shift_from(Mark(m.0 + skip, m.1, m.2, m.3), 0.0, dy);
                        if probe.is_some() && self.baseline_probe == probe {
                            self.baseline_probe = probe.map(|p| p + dy);
                        }
                    }
                    let mut k = m.0;
                    if !st.background.is_transparent() {
                        if let Some(Item::Rect { r, .. }) = self.out.items.get_mut(k) {
                            *r = R::new(cx, cy, cw, row_h);
                        }
                        k += 1;
                    }
                    if st.border_w.iter().any(|&b| b > 0.0) {
                        if let Some(Item::Border { r, .. }) = self.out.items.get_mut(k) {
                            *r = R::new(cx, cy, cw, row_h);
                        }
                    }
                }
            }
            cy += row_h + spacing;
        }
        // rows shorter than the table's own height grow to fill it, evenly: lay them
        // out again with that as their least height
        match table_h {
            Some(th) if pass == 0 && cy - y + 0.5 < th && !row_hs.is_empty() => {
                let extra = (th - (cy - y)) / row_hs.len() as f32;
                min_h = row_hs.iter().map(|h| h + extra).collect();
                self.out.truncate(start);
                pass += 1;
            }
            _ => break,
        }
        }
        cy - y
    }

    fn cell(&mut self, c: NodeId, x: f32, y: f32, w: f32, cellpad: Option<f32>) -> (f32, f32) {
        if let Some(p) = cellpad {
            // emulate cellpadding by temporarily wrapping
            let st = self.st(c).clone();
            if st.padding.iter().all(|&l| l == Len::Px(0.0) || l == Len::Px(1.0) || l == Len::Px(2.0) || l == Len::Px(4.0)) {
                let m = self.out.mark();
                let (bw, bh) = self.block(c, x + p, y + p, w - 2.0 * p, WMode::Forced(w - 2.0 * p));
                // background should cover padding area
                if let Some(Item::Rect { r, .. }) = self.out.items.get_mut(m.0) {
                    if !st.background.is_transparent() {
                        *r = R::new(x, y, w, bh + 2.0 * p);
                    }
                }
                return (bw + 2.0 * p, bh + 2.0 * p);
            }
        }
        self.block(c, x, y, w, WMode::Forced(w))
    }

    // ---------- flex ----------
    /// Grows a stretched flex item's own background and border (the first things it
    /// painted, after `m`) by `dh`. An item with neither has nothing to grow: what it
    /// painted first belongs to its children.
    fn stretch_item(&mut self, m: Mark, c: NodeId, dh: f32) {
        if self.doc.element(c).is_none() {
            return;
        }
        let st = self.st(c);
        let has_img = st.bg_image.is_some() || st.mask_image.is_some() || st.bg_gradient.is_some();
        let has_bg = !st.background.is_transparent() || has_img;
        let has_border = st.border_w.iter().any(|&b| b > 0.0);
        let n = st.shadow.is_some() as usize + has_bg as usize + (has_bg && has_img) as usize + has_border as usize;
        for k in m.0..(m.0 + n).min(self.out.items.len()) {
            match self.out.items.get_mut(k) {
                Some(Item::Rect { r, .. }) | Some(Item::Border { r, .. }) | Some(Item::BgImage { r, .. }) | Some(Item::Gradient { r, .. }) | Some(Item::Shadow { r, .. }) => r.h += dh,
                _ => {}
            }
        }
    }

    fn flex_row(&mut self, n: NodeId, x: f32, y: f32, w: f32) -> f32 {
        let st = self.st(n).clone();
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        let kids = self.take_abs_kids(kids, x, y);
        let kids: Vec<NodeId> = kids.into_iter().filter(|&c| !self.text_is_blank(c)).collect();
        // text children become anonymous items: lay them out inline
        let gap = st.gap;
        let mut bases = vec![];
        let mut limits: Vec<(f32, f32)> = vec![];
        for &c in &kids {
            let b = if self.doc.element(c).is_some() {
                let cs = self.st(c).clone();
                let basis = if cs.flex_basis.is_auto() { cs.width } else { cs.flex_basis };
                match basis {
                    Len::Px(_) | Len::Percent(_) | Len::Calc(..) => {
                        let inner = basis.resolve(w);
                        let hp = len_px(cs.padding[1], w) + len_px(cs.padding[3], w) + cs.border_w[1] + cs.border_w[3];
                        (if cs.border_box { inner } else { inner + hp }) + len_px(cs.margin[1], w) + len_px(cs.margin[3], w)
                    }
                    Len::Auto => self.intrinsic(c, true),
                }
            } else {
                self.intrinsic(c, true)
            };
            let el = self.doc.element(c).is_some();
            let mn = if el { self.intrinsic(c, false) } else { 0.0 };
            let (grow, shrink) = if el { (self.st(c).flex_grow, self.st(c).flex_shrink) } else { (0.0, 1.0) };
            // an explicit basis may start below min-content; the item still won't end up narrower
            let floor = if el && !self.st(c).flex_basis.is_auto() && !self.st(c).overflow_hidden && self.st(c).width.is_auto() { mn } else { 0.0 };
            // min-width / max-width, as outer sizes, against the container
            let (lo, hi) = if el {
                let cs = self.st(c);
                let hp = len_px(cs.padding[1], w) + len_px(cs.padding[3], w) + cs.border_w[1] + cs.border_w[3];
                let mar = len_px(cs.margin[1], w) + len_px(cs.margin[3], w);
                let outer = |v: f32| (if cs.border_box { v.max(hp) } else { v + hp }) + mar;
                (cs.min_width.resolve_opt(w).map(outer).unwrap_or(0.0), cs.max_width.resolve_opt(w).map(outer).unwrap_or(f32::INFINITY))
            } else {
                (0.0, f32::INFINITY)
            };
            let b = b.min(hi).max(lo);
            bases.push((b, if shrink <= 0.0 { b } else { mn.min(b).max(lo) }, grow, floor.max(lo).min(hi.max(lo))));
            limits.push((lo, hi.max(lo)));
        }
        // split into lines
        let mut lines: Vec<Vec<usize>> = vec![vec![]];
        let mut acc = 0.0;
        for (i, b) in bases.iter().enumerate() {
            let add = if lines.last().unwrap().is_empty() { b.0 } else { b.0 + gap };
            if st.flex_wrap && acc + add > w + 0.5 && !lines.last().unwrap().is_empty() {
                lines.push(vec![]);
                acc = b.0;
            } else {
                acc += add;
            }
            lines.last_mut().unwrap().push(i);
        }
        let mut cy = y;
        for (li, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let total_gap = gap * (line.len() - 1) as f32;
            let mut widths: Vec<f32> = line.iter().map(|&i| bases[i].0).collect();
            let sum: f32 = widths.iter().sum::<f32>() + total_gap;
            if sum > w {
                // shrink proportionally down to min-content
                let over = sum - w;
                let shrinkable: f32 = line.iter().map(|&i| (bases[i].0 - bases[i].1).max(0.0)).sum();
                if shrinkable > 0.0 {
                    let k = (over / shrinkable).min(1.0);
                    for (j, &i) in line.iter().enumerate() {
                        widths[j] -= (bases[i].0 - bases[i].1).max(0.0) * k;
                    }
                }
            } else {
                // grow; an item that reaches its max-width freezes and the rest
                // share what it couldn't take
                let mut frozen = vec![false; line.len()];
                for _ in 0..line.len() {
                    let grow: f32 = line.iter().enumerate().filter(|(j, _)| !frozen[*j]).map(|(_, &i)| bases[i].2).sum();
                    let free = w - widths.iter().sum::<f32>() - total_gap;
                    if grow <= 0.0 || free <= 0.01 {
                        break;
                    }
                    let mut clamped = false;
                    for (j, &i) in line.iter().enumerate() {
                        if frozen[j] {
                            continue;
                        }
                        let want = widths[j] + free * bases[i].2 / grow;
                        if want > limits[i].1 {
                            widths[j] = limits[i].1;
                            frozen[j] = true;
                            clamped = true;
                        }
                    }
                    if !clamped {
                        for (j, &i) in line.iter().enumerate() {
                            if !frozen[j] {
                                widths[j] += free * bases[i].2 / grow;
                            }
                        }
                        break;
                    }
                }
            }
            for (j, &i) in line.iter().enumerate() {
                widths[j] = widths[j].max(bases[i].3);
            }
            let used: f32 = widths.iter().sum::<f32>() + total_gap;
            let free = (w - used).max(0.0);
            let k = line.len() as f32;
            // auto margins take the free space first (margin: 0 auto centres an item)
            let autos: Vec<(bool, bool)> = line
                .iter()
                .map(|&i| self.doc.element(kids[i]).map(|_| (self.st(kids[i]).margin[3].is_auto(), self.st(kids[i]).margin[1].is_auto())).unwrap_or((false, false)))
                .collect();
            let n_auto = autos.iter().map(|a| a.0 as u32 + a.1 as u32).sum::<u32>();
            let auto_m = if n_auto > 0 { free / n_auto as f32 } else { 0.0 };
            let justify = if n_auto > 0 { Justify::Start } else { st.justify };
            let (mut cx, between) = match justify {
                Justify::Start => (x, gap),
                Justify::End => (x + free, gap),
                Justify::Center => (x + free / 2.0, gap),
                Justify::SpaceBetween => (x, gap + if k > 1.0 { free / (k - 1.0) } else { 0.0 }),
                Justify::SpaceAround => (x + free / k / 2.0, gap + free / k),
                Justify::SpaceEvenly => (x + free / (k + 1.0), gap + free / (k + 1.0)),
            };
            let mut placed = vec![];
            for (j, &i) in line.iter().enumerate() {
                let c = kids[i];
                if autos[j].0 {
                    cx += auto_m;
                }
                let m = self.out.mark();
                // flex items are blockified: an inline element lays out as a block
                let h = if self.doc.element(c).is_some() {
                    self.block(c, cx, cy, widths[j], WMode::Flexed(widths[j])).1
                } else {
                    self.inline_layout(&[c], cx, cy, widths[j] + 1.0, &st)
                };
                placed.push((m, h));
                cx += widths[j] + between;
                if autos[j].1 {
                    cx += auto_m;
                }
            }
            let line_h = placed.iter().map(|p| p.1).fold(0.0, f32::max);
            // a single line fills the container's definite height (and is centred in it)
            let line_h = match self.def_h.last().copied().flatten() {
                Some(dh) if lines.len() == 1 && li == 0 => line_h.max(dh),
                _ => line_h,
            };
            // ... and its min-height, which also decides the container's final height
            let line_h = if lines.len() == 1 && li == 0 {
                let parent_h = self.def_h.len().checked_sub(2).and_then(|i| self.def_h[i]);
                let mh = match st.min_height {
                    Len::Px(v) => Some(v),
                    Len::Percent(_) | Len::Calc(..) => parent_h.map(|ph| st.min_height.resolve(ph)),
                    Len::Auto => None,
                };
                match mh {
                    Some(v) => {
                        let vpad = len_px(st.padding[0], w) + len_px(st.padding[2], w) + st.border_w[0] + st.border_w[2];
                        line_h.max(if st.border_box { v - vpad } else { v })
                    }
                    None => line_h,
                }
            } else {
                line_h
            };
            let item_nodes: Vec<NodeId> = line.iter().map(|&i| kids[i]).collect();
            let end = self.out.mark();
            let marks: Vec<Mark> = placed.iter().map(|p| p.0).collect();
            for (pi, (m, h)) in placed.into_iter().enumerate() {
                let dy = match st.align_items {
                    Align::Center => (line_h - h) / 2.0,
                    Align::End => line_h - h,
                    _ => 0.0,
                };
                if dy > 0.0 {
                    // just this item: shifting from its mark on would move the ones after it too
                    let next = marks.get(pi + 1).copied().unwrap_or(end);
                    self.out.shift_range(m, next, 0.0, dy);
                } else if st.align_items == Align::Stretch && h < line_h {
                    self.stretch_item(m, item_nodes[pi], line_h - h);
                }
            }
            cy += line_h + if li + 1 < lines.len() { gap } else { 0.0 };
        }
        cy - y
    }

    fn flex_column(&mut self, n: NodeId, x: f32, y: f32, w: f32) -> f32 {
        let st = self.st(n).clone();
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        let kids = self.take_abs_kids(kids, x, y);
        let mut cy = y;
        let mut first = true;
        for c in kids {
            if self.text_is_blank(c) {
                continue;
            }
            if !first {
                cy += st.gap;
            }
            first = false;
            if self.doc.element(c).is_none() || self.st(c).display == Display::Inline && !matches!(self.doc.tag(c), "img" | "svg" | "input" | "button" | "select") {
                cy += self.inline_layout(&[c], x, cy, w, &st);
                continue;
            }
            let mode = if st.align_items == Align::Stretch { WMode::Fill } else { WMode::Shrink };
            let m = self.out.mark();
            let (bw, h) = self.block(c, x, cy, w, mode);
            if mode == WMode::Shrink {
                let dx = match st.align_items {
                    Align::Center => (w - bw) / 2.0,
                    Align::End => w - bw,
                    _ => 0.0,
                };
                self.out.shift_from(m, dx.max(0.0), 0.0);
            }
            cy += h;
        }
        cy - y
    }
}
