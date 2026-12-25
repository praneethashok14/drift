//! Cascade + computed styles.

use super::css::*;
use super::dom::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Viewport height in CSS px for `vh`/`vmin`/`vmax`; set by the page before styling.
pub static VIEW_H: AtomicU32 = AtomicU32::new(0x4416_0000); // 600.0
pub fn view_h() -> f32 { f32::from_bits(VIEW_H.load(Ordering::Relaxed)) }
pub fn set_view_h(h: f32) { VIEW_H.store(h.max(1.0).to_bits(), Ordering::Relaxed) }

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub fn with_alpha(self, a: f32) -> Self {
        Color { a: (self.a as f32 * a).round().clamp(0.0, 255.0) as u8, ..self }
    }
    pub fn is_transparent(self) -> bool {
        self.a == 0
    }
    pub fn luminance(self) -> f32 {
        (0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32) / 255.0
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color { r: l(self.r, o.r), g: l(self.g, o.g), b: l(self.b, o.b), a: l(self.a, o.a) }
    }
    pub fn from_hsl(h: f32, s: f32, l: f32) -> Color {
        let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        let f = |mut t: f32| {
            if t < 0.0 { t += 1.0 }
            if t > 1.0 { t -= 1.0 }
            let v = if t < 1.0 / 6.0 { p + (q - p) * 6.0 * t } else if t < 0.5 { q } else if t < 2.0 / 3.0 { p + (q - p) * (2.0 / 3.0 - t) * 6.0 } else { p };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        };
        Color::rgb(f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Px(f32),
    Percent(f32),
    /// `calc()` mixing both: px + percent% of the base.
    Calc(f32, f32),
    Auto,
}

impl Len {
    pub fn resolve(self, base: f32) -> f32 {
        match self {
            Len::Px(p) => p,
            Len::Percent(p) => base * p / 100.0,
            Len::Calc(px, p) => px + base * p / 100.0,
            Len::Auto => 0.0,
        }
    }
    pub fn resolve_opt(self, base: f32) -> Option<f32> {
        match self {
            Len::Auto => None,
            _ => Some(self.resolve(base)),
        }
    }
    pub fn is_auto(self) -> bool {
        self == Len::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    Table,
    TableRowGroup,
    TableRow,
    TableCell,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Contents,
}

impl Display {
    pub fn is_block_level(self) -> bool {
        matches!(self, Display::Block | Display::ListItem | Display::Table | Display::TableRowGroup | Display::TableRow | Display::TableCell | Display::Flex | Display::Grid)
    }
}

/// One grid track size: a length, `fr`, `auto` (also min-/max-/fit-content), or minmax().
#[derive(Debug, Clone, PartialEq)]
pub enum Track {
    Len(Len),
    Fr(f32),
    Auto,
    MinMax(Box<Track>, Box<Track>),
}

/// A grid-template-columns/rows value. `auto_repeat` holds repeat(auto-fill|auto-fit, ...)
/// (true for auto-fit), whose count depends on the container's width.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tracks {
    pub list: Vec<Track>,
    pub auto_repeat: Option<(Vec<Track>, bool)>,
}

/// One end of a grid-column/grid-row placement.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum GLine {
    #[default]
    Auto,
    Line(i32),
    Span(u32),
    /// A grid-template-areas name (its start or end line, by which side it's on).
    Name(String),
}

/// Where a grid item asked to go.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridPlace {
    pub col: (GLine, GLine),
    pub row: (GLine, GLine),
}

fn parse_track(t: &str, em: f32, vw: f32) -> Option<Track> {
    let t = t.trim().to_ascii_lowercase();
    if let Some(f) = t.strip_suffix("fr") {
        return f.trim().parse().ok().map(Track::Fr);
    }
    if let Some(inner) = t.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
        let parts = split_top(inner, ',');
        if parts.len() == 2 {
            return Some(Track::MinMax(Box::new(parse_track(&parts[0], em, vw)?), Box::new(parse_track(&parts[1], em, vw)?)));
        }
        return None;
    }
    if t.starts_with("fit-content(") {
        return Some(Track::Auto);
    }
    match parse_len(&t, em, vw)? {
        Len::Auto => Some(Track::Auto),
        l => Some(Track::Len(l)),
    }
}

/// Parses a track list such as `200px 1fr`, `repeat(3, 1fr)`, `[a] 1fr [b] auto` or
/// `repeat(auto-fill, minmax(12rem, 1fr))`. Line names in brackets are skipped.
pub fn parse_tracks(v: &str, em: f32, vw: f32) -> Option<Tracks> {
    let mut out = Tracks::default();
    // drop [line names]
    let mut clean = String::new();
    let mut depth = 0;
    for c in v.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth > 0 => {}
            _ => clean.push(c),
        }
    }
    let lv = clean.trim().to_ascii_lowercase();
    if lv.is_empty() || lv == "none" || lv == "subgrid" || lv.starts_with("masonry") {
        return None;
    }
    for part in split_top(&lv, ' ') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some(inner) = part.strip_prefix("repeat(").and_then(|r| r.strip_suffix(')')) {
            let args = split_top(inner, ',');
            if args.len() < 2 {
                continue;
            }
            let body: Vec<Track> = split_top(&args[1..].join(","), ' ').iter().filter(|x| !x.trim().is_empty()).filter_map(|x| parse_track(x, em, vw)).collect();
            if body.is_empty() {
                continue;
            }
            match args[0].trim() {
                "auto-fill" => out.auto_repeat = Some((body, false)),
                "auto-fit" => out.auto_repeat = Some((body, true)),
                n => {
                    let k: usize = n.parse().unwrap_or(1);
                    for _ in 0..k.min(100) {
                        out.list.extend(body.iter().cloned());
                    }
                }
            }
        } else if let Some(t) = parse_track(part, em, vw) {
            out.list.push(t);
        }
    }
    if out.list.is_empty() && out.auto_repeat.is_none() {
        None
    } else {
        Some(out)
    }
}

/// `"head head" "side main"` → rows of area names (`.` is an empty cell).
pub fn parse_areas(v: &str) -> Option<Vec<Vec<String>>> {
    let rows: Vec<Vec<String>> = v
        .split(['"', '\''])
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, r)| r.split_whitespace().map(|c| c.to_string()).collect::<Vec<_>>())
        .filter(|r| !r.is_empty())
        .collect();
    if rows.is_empty() { None } else { Some(rows) }
}

fn parse_gline(t: &str) -> GLine {
    let t = t.trim();
    let mut it = t.split_whitespace();
    match (it.next(), it.next()) {
        (Some("span"), Some(n)) => GLine::Span(n.parse().unwrap_or(1).max(1)),
        (Some(n), Some("span")) => GLine::Span(n.parse().unwrap_or(1).max(1)),
        (Some("auto"), None) | (None, _) => GLine::Auto,
        (Some(a), _) => match a.parse::<i32>() {
            Ok(k) if k != 0 => GLine::Line(k),
            Ok(_) => GLine::Auto,
            Err(_) => GLine::Name(a.to_string()),
        },
    }
}

/// `1 / 3`, `span 2`, `1 / -1`, `main` → (start, end).
fn parse_gpair(v: &str) -> (GLine, GLine) {
    let mut parts = v.split('/');
    let a = parse_gline(parts.next().unwrap_or("auto"));
    let b = match parts.next() {
        Some(e) => parse_gline(e),
        // a lone name means the whole area on this axis
        None => if let GLine::Name(n) = &a { GLine::Name(n.clone()) } else { GLine::Auto },
    };
    (a, b)
}

/// The translation in a transform list (`translateX(-50%) rotate(3deg)` → (-50%, 0)).
/// Other functions are ignored, so they paint untransformed.
fn parse_translate(v: &str, bare: bool, em: f32, vw: f32) -> Option<(Len, Len)> {
    if v == "none" {
        return None;
    }
    let l = |t: &str| match parse_len(t.trim(), em, vw) {
        Some(Len::Auto) | None => Len::Px(0.0),
        Some(x) => x,
    };
    if bare {
        let p: Vec<&str> = v.split_whitespace().collect();
        return Some((l(p.first()?), p.get(1).map(|t| l(t)).unwrap_or(Len::Px(0.0))));
    }
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut xp, mut yp) = (0.0f32, 0.0f32);
    let mut found = false;
    let mut add = |len: Len, horiz: bool| {
        let (px, pc) = match len {
            Len::Px(v) => (v, 0.0),
            Len::Percent(p) => (0.0, p),
            Len::Calc(v, p) => (v, p),
            Len::Auto => (0.0, 0.0),
        };
        if horiz { x += px; xp += pc } else { y += px; yp += pc }
    };
    let mut rest = v;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().rsplit(|c: char| c.is_whitespace() || c == ')').next().unwrap_or("").to_string();
        let Some(close) = rest[open..].find(')') else { break };
        let args: Vec<&str> = rest[open + 1..open + close].split(',').collect();
        match name.as_str() {
            "translate" | "translate3d" => {
                found = true;
                add(l(args[0]), true);
                if let Some(a) = args.get(1) {
                    add(l(a), false);
                }
            }
            "translatex" => { found = true; add(l(args[0]), true) }
            "translatey" => { found = true; add(l(args[0]), false) }
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    if !found {
        return None;
    }
    // mixed px + % in one axis can't be one Len; percentages win when present
    let ax = if xp != 0.0 { Len::Percent(xp) } else { Len::Px(x) };
    let ay = if yp != 0.0 { Len::Percent(yp) } else { Len::Px(y) };
    Some((ax, ay))
}

fn parse_align(v: &str) -> Align {
    match v.trim_start_matches("safe ").trim_start_matches("unsafe ") {
        "center" => Align::Center,
        "flex-start" | "start" | "self-start" | "left" => Align::Start,
        "flex-end" | "end" | "self-end" | "right" => Align::End,
        "baseline" | "first baseline" | "last baseline" => Align::Baseline,
        _ => Align::Stretch,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Position { Static, Relative, Absolute, Fixed, Sticky }

/// CSS custom properties in scope for an element: the ones it declares itself, over its
/// parent's. Sharing the parent's layer keeps pages that define thousands of variables
/// (GitHub) from copying all of them for every element that sets one.
#[derive(Debug, Default)]
pub struct Vars {
    local: HashMap<String, String>,
    parent: Option<Arc<Vars>>,
    depth: u16,
}

impl Vars {
    pub fn get(&self, name: &str) -> Option<&String> {
        let mut cur = Some(self);
        while let Some(v) = cur {
            if let Some(x) = v.local.get(name) {
                return Some(x);
            }
            cur = v.parent.as_deref();
        }
        None
    }
    /// A layer with `local` over `parent`; past a few dozen layers the chain is
    /// flattened, so lookups stay short.
    fn over(parent: &Arc<Vars>, local: HashMap<String, String>) -> Vars {
        if parent.depth < 32 {
            return Vars { local, parent: Some(parent.clone()), depth: parent.depth + 1 };
        }
        let mut all: HashMap<String, String> = HashMap::new();
        let mut chain = vec![];
        let mut cur = Some(&**parent);
        while let Some(v) = cur {
            chain.push(v);
            cur = v.parent.as_deref();
        }
        for v in chain.into_iter().rev() {
            for (k, x) in &v.local {
                all.insert(k.clone(), x.clone());
            }
        }
        all.extend(local);
        Vars { local: all, parent: None, depth: 0 }
    }
}
/// `background-size`
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BgSize { Auto, Cover, Contain, Len(Len, Len) }

/// A CSS linear or radial gradient.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub radial: bool,
    pub repeating: bool,
    /// linear: degrees, 0 = to top, clockwise
    pub angle: f32,
    /// radial: a circle (else an ellipse fitted to the box), and its centre
    pub circle: bool,
    pub center: (Len, Len),
    /// colour and position along the line (None = spread evenly)
    pub stops: Vec<(Color, Option<Len>)>,
}

/// One outer `box-shadow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

fn parse_gradient(v: &str, current: Color, em: f32, vw: f32) -> Option<Gradient> {
    let lv = v.trim().to_ascii_lowercase();
    let open = lv.find('(')?;
    let fname = lv[..open].trim();
    let fname = fname.strip_prefix("-webkit-").unwrap_or(fname);
    let (radial, repeating) = match fname {
        "linear-gradient" => (false, false),
        "repeating-linear-gradient" => (false, true),
        "radial-gradient" => (true, false),
        "repeating-radial-gradient" => (true, true),
        _ => return None,
    };
    let close = lv.rfind(')')?;
    let inner = &v.trim()[open + 1..close];
    let parts = split_top(inner, ',');
    let mut g = Gradient { radial, repeating, angle: 180.0, circle: false, center: (Len::Percent(50.0), Len::Percent(50.0)), stops: vec![] };
    for (k, part) in parts.iter().enumerate() {
        let toks = split_top(part.trim(), ' ');
        let Some(first) = toks.first() else { continue };
        if let Some(c) = parse_color(first, current) {
            let pos = toks.get(1).and_then(|t| parse_len(t, em, vw));
            g.stops.push((c, pos));
            // "red 10% 20%": a second position repeats the colour there
            if let Some(p2) = toks.get(2).and_then(|t| parse_len(t, em, vw)) {
                g.stops.push((c, Some(p2)));
            }
            continue;
        }
        if k != 0 {
            continue; // a colour hint: not drawn
        }
        let pl = part.trim().to_ascii_lowercase();
        if radial {
            g.circle = pl.contains("circle");
            if let Some(at) = pl.find("at ") {
                g.center = parse_bg_pos(&pl[at + 3..], em, vw);
            }
        } else if let Some(side) = pl.strip_prefix("to ") {
            let has = |w: &str| side.split_whitespace().any(|x| x == w);
            g.angle = match (has("top"), has("bottom"), has("left"), has("right")) {
                (true, _, false, false) => 0.0,
                (_, true, false, false) => 180.0,
                (false, false, true, _) => 270.0,
                (false, false, _, true) => 90.0,
                (true, _, _, true) => 45.0,
                (_, true, _, true) => 135.0,
                (_, true, true, _) => 225.0,
                (true, _, true, _) => 315.0,
                _ => 180.0,
            };
        } else if let Some(a) = parse_angle(&pl) {
            g.angle = a;
        }
    }
    (g.stops.len() >= 1).then_some(g)
}

fn parse_angle(s: &str) -> Option<f32> {
    let s = s.trim();
    let num = |t: &str| t.trim().parse::<f32>().ok();
    if let Some(v) = s.strip_suffix("deg") { return num(v); }
    if let Some(v) = s.strip_suffix("grad") { return num(v).map(|x| x * 0.9); }
    if let Some(v) = s.strip_suffix("rad") { return num(v).map(|x| x.to_degrees()); }
    if let Some(v) = s.strip_suffix("turn") { return num(v).map(|x| x * 360.0); }
    if s == "0" { return Some(0.0); }
    None
}

/// The first outer shadow of a `box-shadow` list (inset shadows aren't drawn).
fn parse_shadow(v: &str, current: Color, em: f32, vw: f32) -> Option<Shadow> {
    for layer in split_top(v, ',') {
        let toks = split_top(layer.trim(), ' ');
        if toks.iter().any(|t| t.eq_ignore_ascii_case("inset")) {
            continue;
        }
        let mut lens = vec![];
        let mut color = None;
        for t in &toks {
            if let Some(c) = parse_color(t, current) {
                color = Some(c);
            } else if let Some(Len::Px(px)) = parse_len(t, em, vw) {
                lens.push(px);
            }
        }
        if lens.len() < 2 {
            continue;
        }
        let color = color.unwrap_or(current);
        if color.a == 0 {
            continue;
        }
        return Some(Shadow { dx: lens[0], dy: lens[1], blur: lens.get(2).copied().unwrap_or(0.0).max(0.0), spread: lens.get(3).copied().unwrap_or(0.0), color });
    }
    None
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontFamily { Sans, Serif, Mono }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextAlign { Left, Center, Right }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WhiteSpace { Normal, Pre, NoWrap, PreWrap }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListStyle { None, Disc, Circle, Square, Decimal, LowerAlpha, UpperAlpha, LowerRoman, UpperRoman }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextTransform { None, Upper, Lower, Capitalize }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Justify { Start, Center, End, SpaceBetween, SpaceAround, SpaceEvenly }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align { Stretch, Start, Center, End, Baseline }
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Float { None, Left, Right }

#[derive(Debug, Clone)]
pub struct Style {
    // inherited
    pub color: Color,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub family: FontFamily,
    pub line_height: Option<f32>, // px; None = normal
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    pub list_style: ListStyle,
    pub visible: bool,
    pub text_transform: TextTransform,
    pub letter_spacing: f32,
    pub vars: Arc<Vars>,
    pub cursor_pointer: bool,
    // non-inherited
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub background: Color,
    pub bg_image: Option<String>,
    pub bg_size: BgSize,
    /// background-position (x, y); percentages place the image's own point there too
    pub bg_pos: (Len, Len),
    /// background-repeat in (x, y)
    pub bg_repeat: (bool, bool),
    /// mask-image: the box (its background) shows only where this image is opaque
    pub mask_image: Option<String>,
    pub bg_gradient: Option<Arc<Gradient>>,
    pub shadow: Option<Shadow>,
    /// text-overflow: ellipsis
    pub ellipsis: bool,
    /// object-fit: 0 fill, 1 contain, 2 cover, 3 none, 4 scale-down
    pub object_fit: u8,
    pub text_indent: Len,
    /// `content` as written (for ::before / ::after); None = none / normal
    pub content: Option<Arc<str>>,
    pub mask_size: BgSize,
    pub mask_pos: (Len, Len),
    pub mask_repeat: (bool, bool),
    pub underline: bool,
    pub line_through: bool,
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub border_w: [f32; 4],
    pub border_c: [Color; 4],
    pub radius: f32,
    pub width: Len,
    pub height: Len,
    pub min_width: Len,
    pub max_width: Len,
    pub min_height: Len,
    pub max_height: Len,
    pub border_box: bool,
    pub opacity: f32,
    /// `z-index` (None: auto)
    pub z_index: Option<i32>,
    pub offsets: [Len; 4], // top right bottom left
    pub flex_column: bool,
    pub flex_wrap: bool,
    pub justify: Justify,
    pub align_items: Align,
    pub gap: f32,
    /// Gap between grid rows (`gap: <row> <column>`, `row-gap`).
    pub row_gap: f32,
    pub justify_items: Align,
    /// Has a CSS animation. Drift doesn't run animations, so it paints their end state.
    pub animated: bool,
    pub anim_infinite: bool,
    /// The translate part of `transform` / `translate`, as (x, y); percentages are of the box.
    pub translate: Option<(Len, Len)>,
    pub align_self: Option<Align>,
    pub justify_self: Option<Align>,
    pub grid_cols: Option<Arc<Tracks>>,
    pub grid_rows: Option<Arc<Tracks>>,
    pub grid_auto_rows: Option<Arc<Tracks>>,
    pub grid_areas: Option<Arc<Vec<Vec<String>>>>,
    pub grid_place: Option<Arc<GridPlace>>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    /// `auto` means "use width" (or the content size).
    pub flex_basis: Len,
    pub overflow_hidden: bool,
    /// starts its own block formatting context (overflow other than visible, flow-root)
    pub new_bfc: bool,
    /// clear: 0 none, 1 left, 2 right, 3 both
    pub clear: u8,
    pub vertical_middle: bool,
    /// vertical-align: 0 baseline, 1 middle, 2 top, 3 bottom, 4 text-top, 5 text-bottom
    pub valign: u8,
    pub collapse: bool,
    pub decoration_inherited: (bool, bool, Color),
}

impl Default for Style {
    fn default() -> Self {
        Style {
            color: Color::BLACK,
            font_size: 16.0,
            font_weight: 400,
            italic: false,
            family: FontFamily::Sans,
            line_height: None,
            text_align: TextAlign::Left,
            white_space: WhiteSpace::Normal,
            list_style: ListStyle::Disc,
            visible: true,
            text_transform: TextTransform::None,
            letter_spacing: 0.0,
            vars: Arc::new(Vars::default()),
            cursor_pointer: false,
            display: Display::Inline,
            position: Position::Static,
            float: Float::None,
            background: Color::TRANSPARENT,
            content: None,
            bg_gradient: None,
            shadow: None,
            ellipsis: false,
            object_fit: 0,
            text_indent: Len::Px(0.0),
            mask_image: None,
            mask_size: BgSize::Auto,
            mask_pos: (Len::Percent(0.0), Len::Percent(0.0)),
            mask_repeat: (true, true),
            bg_image: None,
            bg_size: BgSize::Auto,
            bg_pos: (Len::Percent(0.0), Len::Percent(0.0)),
            bg_repeat: (true, true),
            underline: false,
            line_through: false,
            margin: [Len::Px(0.0); 4],
            padding: [Len::Px(0.0); 4],
            border_w: [0.0; 4],
            border_c: [Color::BLACK; 4],
            radius: 0.0,
            width: Len::Auto,
            height: Len::Auto,
            min_width: Len::Auto,
            max_width: Len::Auto,
            min_height: Len::Auto,
            max_height: Len::Auto,
            border_box: false,
            opacity: 1.0,
            z_index: None,
            offsets: [Len::Auto; 4],
            flex_column: false,
            flex_wrap: false,
            justify: Justify::Start,
            align_items: Align::Stretch,
            gap: 0.0,
            row_gap: 0.0,
            justify_items: Align::Stretch,
            anim_infinite: false,
            animated: false,
            translate: None,
            align_self: None,
            justify_self: None,
            grid_cols: None,
            grid_rows: None,
            grid_auto_rows: None,
            grid_areas: None,
            grid_place: None,
            flex_shrink: 1.0,
            flex_basis: Len::Auto,
            flex_grow: 0.0,
            new_bfc: false,
            clear: 0,
            overflow_hidden: false,
            vertical_middle: false,
            valign: 0,
            collapse: false,
            decoration_inherited: (false, false, Color::BLACK),
        }
    }
}

impl Style {
    fn inherit_from(p: &Style) -> Style {
        Style {
            color: p.color,
            font_size: p.font_size,
            font_weight: p.font_weight,
            italic: p.italic,
            family: p.family,
            line_height: p.line_height.map(|l| l), // already px; factor-based handled at apply
            text_align: p.text_align,
            text_indent: p.text_indent,
            white_space: p.white_space,
            list_style: p.list_style,
            visible: p.visible,
            text_transform: p.text_transform,
            letter_spacing: p.letter_spacing,
            vars: p.vars.clone(),
            cursor_pointer: p.cursor_pointer,
            decoration_inherited: if p.underline || p.line_through {
                (p.underline || p.decoration_inherited.0, p.line_through || p.decoration_inherited.1, p.color)
            } else {
                p.decoration_inherited
            },
            opacity: 1.0,
            ..Style::default()
        }
    }
    pub fn line_height_px(&self) -> f32 {
        self.line_height.unwrap_or(self.font_size * 1.3)
    }
}

fn inherited_prop(name: &str) -> bool {
    matches!(
        name,
        "color" | "font" | "font-size" | "font-weight" | "font-style" | "font-family" | "line-height" | "text-align"
            | "white-space" | "list-style" | "list-style-type" | "visibility" | "text-transform" | "letter-spacing" | "cursor"
    )
}

/// Copies one CSS property's fields from `src` (keyword values: inherit / initial / unset).
fn copy_prop(name: &str, st: &mut Style, src: &Style) {
    let side = |n: &str| match n.rsplit('-').next() { Some("top") => Some(0), Some("right") => Some(1), Some("bottom") => Some(2), Some("left") => Some(3), _ => None };
    match name {
        "color" => st.color = src.color,
        "font" => { st.font_size = src.font_size; st.font_weight = src.font_weight; st.italic = src.italic; st.family = src.family; st.line_height = src.line_height; }
        "font-size" => st.font_size = src.font_size,
        "font-weight" => st.font_weight = src.font_weight,
        "font-style" => st.italic = src.italic,
        "font-family" => st.family = src.family,
        "line-height" => st.line_height = src.line_height,
        "text-align" => st.text_align = src.text_align,
        "white-space" => st.white_space = src.white_space,
        "list-style" | "list-style-type" => st.list_style = src.list_style,
        "visibility" => st.visible = src.visible,
        "text-transform" => st.text_transform = src.text_transform,
        "letter-spacing" => st.letter_spacing = src.letter_spacing,
        "cursor" => st.cursor_pointer = src.cursor_pointer,
        "display" => st.display = src.display,
        "position" => st.position = src.position,
        "float" => st.float = src.float,
        "background" => { st.background = src.background; st.bg_image = src.bg_image.clone(); st.bg_gradient = src.bg_gradient.clone(); st.bg_size = src.bg_size; st.bg_pos = src.bg_pos; st.bg_repeat = src.bg_repeat; }
        "background-color" => st.background = src.background,
        "background-image" => { st.bg_image = src.bg_image.clone(); st.bg_gradient = src.bg_gradient.clone(); }
        "box-shadow" => st.shadow = src.shadow,
        "text-indent" => st.text_indent = src.text_indent,
        "text-overflow" => st.ellipsis = src.ellipsis,
        "object-fit" => st.object_fit = src.object_fit,
        "background-size" => st.bg_size = src.bg_size,
        "background-position" => st.bg_pos = src.bg_pos,
        "background-repeat" => st.bg_repeat = src.bg_repeat,
        "mask" | "-webkit-mask" => { st.mask_image = src.mask_image.clone(); st.mask_size = src.mask_size; st.mask_pos = src.mask_pos; st.mask_repeat = src.mask_repeat; }
        "mask-image" | "-webkit-mask-image" => st.mask_image = src.mask_image.clone(),
        "text-decoration" | "text-decoration-line" => { st.underline = src.underline; st.line_through = src.line_through; }
        "margin" => st.margin = src.margin,
        "padding" => st.padding = src.padding,
        "border" => { st.border_w = src.border_w; st.border_c = src.border_c; }
        "border-width" => st.border_w = src.border_w,
        "border-color" => st.border_c = src.border_c,
        "border-radius" => st.radius = src.radius,
        "width" => st.width = src.width,
        "height" => st.height = src.height,
        "min-width" => st.min_width = src.min_width,
        "max-width" => st.max_width = src.max_width,
        "min-height" => st.min_height = src.min_height,
        "max-height" => st.max_height = src.max_height,
        "box-sizing" => st.border_box = src.border_box,
        "opacity" => st.opacity = src.opacity,
        "z-index" => st.z_index = src.z_index,
        "inset" => st.offsets = src.offsets,
        "top" => st.offsets[0] = src.offsets[0],
        "right" => st.offsets[1] = src.offsets[1],
        "bottom" => st.offsets[2] = src.offsets[2],
        "left" => st.offsets[3] = src.offsets[3],
        "flex-direction" => st.flex_column = src.flex_column,
        "flex-wrap" => st.flex_wrap = src.flex_wrap,
        "flex-flow" => { st.flex_column = src.flex_column; st.flex_wrap = src.flex_wrap; }
        "justify-content" => st.justify = src.justify,
        "align-items" => st.align_items = src.align_items,
        "align-self" => st.align_self = src.align_self,
        "justify-self" => st.justify_self = src.justify_self,
        "justify-items" => st.justify_items = src.justify_items,
        "gap" => { st.gap = src.gap; st.row_gap = src.row_gap; }
        "column-gap" => st.gap = src.gap,
        "row-gap" => st.row_gap = src.row_gap,
        "flex" => { st.flex_grow = src.flex_grow; st.flex_shrink = src.flex_shrink; st.flex_basis = src.flex_basis; }
        "flex-grow" => st.flex_grow = src.flex_grow,
        "flex-shrink" => st.flex_shrink = src.flex_shrink,
        "flex-basis" => st.flex_basis = src.flex_basis,
        "grid-template-columns" => st.grid_cols = src.grid_cols.clone(),
        "grid-template-rows" => st.grid_rows = src.grid_rows.clone(),
        "grid-auto-rows" => st.grid_auto_rows = src.grid_auto_rows.clone(),
        "grid-template-areas" => st.grid_areas = src.grid_areas.clone(),
        "transform" | "translate" => st.translate = src.translate,
        "overflow" | "overflow-x" | "overflow-y" => { st.overflow_hidden = src.overflow_hidden; st.new_bfc = src.new_bfc; }
        "clear" => st.clear = src.clear,
        "vertical-align" => {
            st.vertical_middle = src.vertical_middle;
            st.valign = src.valign;
        }
        n if n.starts_with("margin-") => { if let Some(i) = side(n) { st.margin[i] = src.margin[i]; } }
        n if n.starts_with("padding-") => { if let Some(i) = side(n) { st.padding[i] = src.padding[i]; } }
        n if n.starts_with("border-") && n.ends_with("-width") => { if let Some(i) = side(n.trim_end_matches("-width")) { st.border_w[i] = src.border_w[i]; } }
        n if n.starts_with("border-") && n.ends_with("-color") => { if let Some(i) = side(n.trim_end_matches("-color")) { st.border_c[i] = src.border_c[i]; } }
        n if n.starts_with("border-") => { if let Some(i) = side(n) { st.border_w[i] = src.border_w[i]; st.border_c[i] = src.border_c[i]; } }
        _ => {}
    }
}

pub const UA_CSS: &str = r#"
html, body, div, p, h1, h2, h3, h4, h5, h6, ul, ol, li, dl, dt, dd, pre, blockquote, form, header, footer, nav,
section, article, aside, main, figure, figcaption, address, hr, fieldset, legend, details, summary, center,
dialog, menu, hgroup, search, picture { display: block }
li { display: list-item }
iframe { display: inline-block; border: 2px inset #767676 }
iframe[frameborder="0"], iframe[frameborder=no] { border: 0 }
head, script, style, title, meta, link, template, base, noscript[hidden], [hidden], datalist, video, audio, canvas, object, embed, dialog, map, area, param, source, track { display: none }
table { display: table; border-collapse: separate }
thead, tbody, tfoot { display: table-row-group; vertical-align: middle }
tr { display: table-row; vertical-align: inherit }
table { vertical-align: middle }
td, th { display: table-cell; padding: 2px 4px; vertical-align: inherit }
th { font-weight: bold; text-align: center }
caption { display: block; text-align: center }
body { margin: 8px; line-height: 1.4 }
p, dl, figure, blockquote { margin: 1em 0 }
blockquote, figure { margin-left: 40px; margin-right: 40px }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
ul, ol, menu { margin: 1em 0; padding-left: 40px }
ul ul, ol ul, ul ol, ol ol { margin: 0 }
ol { list-style-type: decimal }
ul ul { list-style-type: circle }
ul ul ul { list-style-type: square }
dd { margin-left: 40px }
dt { font-weight: bold }
b, strong { font-weight: bold }
i, em, cite, var, dfn, address { font-style: italic }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }
small { font-size: 0.83em }
big { font-size: 1.17em }
sub, sup { font-size: 0.75em }
code, kbd, samp, tt, pre { font-family: monospace; font-size: 0.9em }
pre { white-space: pre; margin: 1em 0 }
pre code { font-size: 1em }
a:link { color: #0b57d0; text-decoration: underline; cursor: pointer }
a { cursor: pointer }
hr { border: 1px solid #c8c8c8; margin: 0.5em 0; height: 0 }
center { text-align: center }
img { display: inline-block }
input, button, select, textarea { display: inline-block; font-size: 13.3px; border: 1px solid #8f8f9d; padding: 3px 6px; border-radius: 4px; background-color: #fff }
button { background-color: #e9e9ed; cursor: pointer }
input[type=hidden] { display: none }
input[type=submit], input[type=button], input[type=reset] { background-color: #e9e9ed; cursor: pointer }
button, input[type=submit], input[type=button], input[type=reset], input[type=image] { box-sizing: border-box }
textarea { font-family: monospace }
select { background-color: #e9e9ed }
option, optgroup { display: none }
mark { background-color: yellow; color: black }
fieldset { border: 1px solid #c0c0c0; padding: 0.35em 0.75em 0.625em; margin: 0 2px }
legend { padding: 0 2px }
summary { font-weight: bold }
abbr[title] { text-decoration: underline }
"#;

pub fn parse_color(s: &str, current: Color) -> Option<Color> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let hex = |x: &str| u8::from_str_radix(x, 16).ok();
        let d = |c: &str| hex(&c.repeat(2));
        return match h.len() {
            3 => Some(Color::rgb(d(&h[0..1])?, d(&h[1..2])?, d(&h[2..3])?)),
            4 => Some(Color::rgba(d(&h[0..1])?, d(&h[1..2])?, d(&h[2..3])?, d(&h[3..4])?)),
            6 => Some(Color::rgb(hex(&h[0..2])?, hex(&h[2..4])?, hex(&h[4..6])?)),
            8 => Some(Color::rgba(hex(&h[0..2])?, hex(&h[2..4])?, hex(&h[4..6])?, hex(&h[6..8])?)),
            _ => None,
        };
    }
    if let Some(open) = s.find('(') {
        let f = &s[..open];
        let inner = s[open + 1..].trim_end_matches(')');
        let parts: Vec<&str> = inner.split(|c: char| c == ',' || c == ' ' || c == '/').filter(|p| !p.is_empty()).collect();
        let num = |p: &str, scale: f32| -> Option<f32> {
            if let Some(x) = p.strip_suffix('%') {
                x.parse::<f32>().ok().map(|v| v / 100.0 * scale)
            } else {
                p.trim_end_matches("deg").parse::<f32>().ok()
            }
        };
        let alpha = parts.get(3).and_then(|p| {
            if let Some(x) = p.strip_suffix('%') { x.parse::<f32>().ok().map(|v| v / 100.0) } else { p.parse::<f32>().ok() }
        }).unwrap_or(1.0);
        return match f {
            "rgb" | "rgba" if parts.len() >= 3 => Some(Color::rgba(
                num(parts[0], 255.0)?.round().clamp(0.0, 255.0) as u8,
                num(parts[1], 255.0)?.round().clamp(0.0, 255.0) as u8,
                num(parts[2], 255.0)?.round().clamp(0.0, 255.0) as u8,
                (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
            )),
            "hsl" | "hsla" if parts.len() >= 3 => {
                let h = num(parts[0], 360.0)?;
                let sat = parts[1].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
                let l = parts[2].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
                Some(Color::from_hsl(h, sat, l).with_alpha(alpha))
            }
            _ => None,
        };
    }
    Some(match s.as_str() {
        "transparent" => Color::TRANSPARENT,
        "currentcolor" => current,
        "black" => Color::BLACK,
        "white" => Color::WHITE,
        "red" => Color::rgb(255, 0, 0),
        "green" => Color::rgb(0, 128, 0),
        "blue" => Color::rgb(0, 0, 255),
        "yellow" => Color::rgb(255, 255, 0),
        "orange" => Color::rgb(255, 165, 0),
        "purple" => Color::rgb(128, 0, 128),
        "gray" | "grey" => Color::rgb(128, 128, 128),
        "silver" => Color::rgb(192, 192, 192),
        "maroon" => Color::rgb(128, 0, 0),
        "navy" => Color::rgb(0, 0, 128),
        "teal" => Color::rgb(0, 128, 128),
        "olive" => Color::rgb(128, 128, 0),
        "lime" => Color::rgb(0, 255, 0),
        "aqua" | "cyan" => Color::rgb(0, 255, 255),
        "fuchsia" | "magenta" => Color::rgb(255, 0, 255),
        "pink" => Color::rgb(255, 192, 203),
        "brown" => Color::rgb(165, 42, 42),
        "gold" => Color::rgb(255, 215, 0),
        "indigo" => Color::rgb(75, 0, 130),
        "violet" => Color::rgb(238, 130, 238),
        "coral" => Color::rgb(255, 127, 80),
        "salmon" => Color::rgb(250, 128, 114),
        "tomato" => Color::rgb(255, 99, 71),
        "crimson" => Color::rgb(220, 20, 60),
        "darkred" => Color::rgb(139, 0, 0),
        "darkgreen" => Color::rgb(0, 100, 0),
        "darkblue" => Color::rgb(0, 0, 139),
        "darkgray" | "darkgrey" => Color::rgb(169, 169, 169),
        "dimgray" | "dimgrey" => Color::rgb(105, 105, 105),
        "lightgray" | "lightgrey" => Color::rgb(211, 211, 211),
        "gainsboro" => Color::rgb(220, 220, 220),
        "whitesmoke" => Color::rgb(245, 245, 245),
        "lightblue" => Color::rgb(173, 216, 230),
        "lightgreen" => Color::rgb(144, 238, 144),
        "lightyellow" => Color::rgb(255, 255, 224),
        "skyblue" => Color::rgb(135, 206, 235),
        "steelblue" => Color::rgb(70, 130, 180),
        "royalblue" => Color::rgb(65, 105, 225),
        "dodgerblue" => Color::rgb(30, 144, 255),
        "slategray" | "slategrey" => Color::rgb(112, 128, 144),
        "beige" => Color::rgb(245, 245, 220),
        "ivory" => Color::rgb(255, 255, 240),
        "khaki" => Color::rgb(240, 230, 140),
        "lavender" => Color::rgb(230, 230, 250),
        "linen" => Color::rgb(250, 240, 230),
        "tan" => Color::rgb(210, 180, 140),
        "chocolate" => Color::rgb(210, 105, 30),
        "firebrick" => Color::rgb(178, 34, 34),
        "seagreen" => Color::rgb(46, 139, 87),
        "forestgreen" => Color::rgb(34, 139, 34),
        "aliceblue" => Color::rgb(240, 248, 255),
        "ghostwhite" => Color::rgb(248, 248, 255),
        "honeydew" => Color::rgb(240, 255, 240),
        "mintcream" => Color::rgb(245, 255, 250),
        "snow" => Color::rgb(255, 250, 250),
        "seashell" => Color::rgb(255, 245, 238),
        "darkorange" => Color::rgb(255, 140, 0),
        "darkslategray" | "darkslategrey" => Color::rgb(47, 79, 79),
        "midnightblue" => Color::rgb(25, 25, 112),
        "rebeccapurple" => Color::rgb(102, 51, 153),
        _ => return None,
    })
}

/// Parse a length. `em` = font-size, `rem` = root font size, `vw` uses viewport.
/// Where `url(` ... `)` ends in `s` (which starts with `url(`), quotes respected.
/// Where the function call starting at s (name then parentheses) ends, nesting included.
fn call_end(s: &str) -> usize {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    s.len()
}

fn url_end(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 4;
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
        let q = b[i];
        i += 1;
        while i < b.len() && b[i] != q {
            i += 1;
        }
    }
    while i < b.len() && b[i] != b')' {
        i += 1;
    }
    (i + 1).min(s.len())
}

fn parse_bg_size(v: &str, em: f32, vw: f32) -> Option<BgSize> {
    let v = v.trim();
    match v {
        "cover" => return Some(BgSize::Cover),
        "contain" => return Some(BgSize::Contain),
        "" => return None,
        _ => {}
    }
    let mut it = v.split_whitespace();
    let one = |t: &str| if t == "auto" { Some(Len::Auto) } else { parse_len(t, em, vw) };
    let w = one(it.next()?)?;
    let h = it.next().and_then(one).unwrap_or(Len::Auto);
    if w == Len::Auto && h == Len::Auto {
        return Some(BgSize::Auto);
    }
    Some(BgSize::Len(w, h))
}

/// background-position: keywords, lengths and percentages, one or two of them
/// (`right 10px top 5px` style offsets are read as just the keywords).
fn parse_bg_pos(v: &str, em: f32, vw: f32) -> (Len, Len) {
    let kw = |t: &str| match t {
        "left" | "top" => Some(Len::Percent(0.0)),
        "center" => Some(Len::Percent(50.0)),
        "right" | "bottom" => Some(Len::Percent(100.0)),
        _ => None,
    };
    let toks: Vec<&str> = v.split_whitespace().collect();
    let (mut x, mut y) = (None, None);
    let mut loose = vec![];
    for t in &toks {
        match *t {
            "left" | "right" => x = kw(t),
            "top" | "bottom" => y = kw(t),
            "center" => loose.push(Len::Percent(50.0)),
            _ => {
                if let Some(l) = parse_len(t, em, vw) {
                    loose.push(l)
                }
            }
        }
    }
    // keyword-free values go x then y; "center" fills whichever is left
    for l in loose {
        if x.is_none() {
            x = Some(l);
        } else if y.is_none() {
            y = Some(l);
        }
    }
    (x.unwrap_or(Len::Percent(50.0)), y.unwrap_or(Len::Percent(50.0)))
}

pub fn parse_len(s: &str, em: f32, vw: f32) -> Option<Len> {
    let s = s.trim().to_ascii_lowercase();
    if s == "auto" || s == "none" || s == "fit-content" || s == "max-content" || s == "min-content" {
        return Some(Len::Auto);
    }
    if s.starts_with("calc(") || s.starts_with("min(") || s.starts_with("max(") || s.starts_with("clamp(") {
        if let Some(v) = calc_len(&s, em, vw) {
            return Some(v);
        }
    }
    if let Some(inner) = s.strip_prefix("min(").or_else(|| s.strip_prefix("max(")).or_else(|| s.strip_prefix("clamp(")).and_then(|r| r.strip_suffix(')')) {
        // pick a reasonable component: for clamp the middle one, for min/max the first px-like.
        let parts = split_top(inner, ',');
        let pick = if s.starts_with("clamp(") && parts.len() == 3 { &parts[1] } else { &parts[0] };
        let v = parse_len(pick, em, vw);
        if let Some(Len::Px(_)) | Some(Len::Percent(_)) = v {
            return v;
        }
        return parts.iter().find_map(|p| parse_len(p, em, vw));
    }
    let (num, unit) = split_unit(&s)?;
    Some(match unit {
        "px" | "" => {
            if unit.is_empty() && num != 0.0 {
                return None;
            }
            Len::Px(num)
        }
        "%" => Len::Percent(num),
        "em" => Len::Px(num * em),
        "rem" => Len::Px(num * 16.0),
        "ex" | "ch" => Len::Px(num * em * 0.5),
        "pt" => Len::Px(num * 4.0 / 3.0),
        "pc" => Len::Px(num * 16.0),
        "in" => Len::Px(num * 96.0),
        "cm" => Len::Px(num * 37.8),
        "mm" => Len::Px(num * 3.78),
        "vw" => Len::Px(num * vw / 100.0),
        "vh" => Len::Px(num * view_h() / 100.0),
        "vmin" => Len::Px(num * vw.min(view_h()) / 100.0),
        "vmax" => Len::Px(num * vw.max(view_h()) / 100.0),
        _ => return None,
    })
}

fn split_unit(s: &str) -> Option<(f32, &str)> {
    let idx = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e')).unwrap_or(s.len());
    // guard against 'em' being eaten: e must be followed by digit
    let mut idx = idx;
    if let Some(p) = s[..idx].find('e') {
        if !s[p + 1..].starts_with(|c: char| c.is_ascii_digit() || c == '-') {
            idx = p;
        }
    }
    let n: f32 = s[..idx].parse().ok()?;
    Some((n, &s[idx..]))
}

/// A calc() value: `px` + `pct`% of the base, or a plain number when `num`.
#[derive(Clone, Copy, Debug)]
struct CalcV {
    px: f32,
    pct: f32,
    num: bool,
}

/// Evaluates calc()/min()/max()/clamp() (nested, with + - * / and parentheses) to a
/// length. min/max/clamp over values that mix in percentages can't be decided without
/// the base, so those give up and the caller picks an argument.
fn calc_len(s: &str, em: f32, vw: f32) -> Option<Len> {
    let b = s.as_bytes();
    let mut i = 0;
    let v = calc_expr(b, &mut i, em, vw)?;
    if v.num {
        return if v.px == 0.0 { Some(Len::Px(0.0)) } else { None };
    }
    Some(if v.pct == 0.0 {
        Len::Px(v.px)
    } else if v.px == 0.0 {
        Len::Percent(v.pct)
    } else {
        Len::Calc(v.px, v.pct)
    })
}

fn calc_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

// sum := product (('+' | '-') product)*
fn calc_expr(b: &[u8], i: &mut usize, em: f32, vw: f32) -> Option<CalcV> {
    let mut acc = calc_product(b, i, em, vw)?;
    loop {
        calc_ws(b, i);
        let Some(&op) = b.get(*i) else { break };
        if op != b'+' && op != b'-' {
            break;
        }
        *i += 1;
        let r = calc_product(b, i, em, vw)?;
        let k = if op == b'+' { 1.0 } else { -1.0 };
        if acc.num != r.num {
            // 0 mixed with a length is fine; any other number + length is invalid
            if (acc.num && acc.px != 0.0) || (r.num && r.px != 0.0) {
                return None;
            }
        }
        acc = CalcV { px: acc.px + k * r.px, pct: acc.pct + k * r.pct, num: acc.num && r.num };
    }
    Some(acc)
}

// product := unit (('*' | '/') unit)*
fn calc_product(b: &[u8], i: &mut usize, em: f32, vw: f32) -> Option<CalcV> {
    let mut acc = calc_unit(b, i, em, vw)?;
    loop {
        calc_ws(b, i);
        let Some(&op) = b.get(*i) else { break };
        if op != b'*' && op != b'/' {
            break;
        }
        *i += 1;
        let r = calc_unit(b, i, em, vw)?;
        if op == b'*' {
            acc = if acc.num {
                CalcV { px: r.px * acc.px, pct: r.pct * acc.px, num: r.num }
            } else if r.num {
                CalcV { px: acc.px * r.px, pct: acc.pct * r.px, num: false }
            } else {
                return None;
            };
        } else {
            if !r.num || r.px == 0.0 {
                return None;
            }
            acc = CalcV { px: acc.px / r.px, pct: acc.pct / r.px, num: acc.num };
        }
    }
    Some(acc)
}

fn calc_unit(b: &[u8], i: &mut usize, em: f32, vw: f32) -> Option<CalcV> {
    calc_ws(b, i);
    let rest = std::str::from_utf8(&b[*i..]).ok()?;
    // a function or a bracket
    for f in ["calc(", "min(", "max(", "clamp(", "("] {
        if rest.starts_with(f) {
            *i += f.len();
            let mut args = vec![calc_expr(b, i, em, vw)?];
            loop {
                calc_ws(b, i);
                match b.get(*i) {
                    Some(b',') => {
                        *i += 1;
                        args.push(calc_expr(b, i, em, vw)?);
                    }
                    Some(b')') => {
                        *i += 1;
                        break;
                    }
                    _ => return None,
                }
            }
            return match f {
                "calc(" | "(" if args.len() == 1 => Some(args[0]),
                "min(" | "max(" | "clamp(" => {
                    if args.iter().any(|a| a.pct != 0.0) {
                        return None;
                    }
                    let vals: Vec<f32> = args.iter().map(|a| a.px).collect();
                    let num = args.iter().all(|a| a.num);
                    let v = match f {
                        "min(" => vals.iter().cloned().fold(f32::INFINITY, f32::min),
                        "max(" => vals.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
                        _ if vals.len() == 3 => vals[1].max(vals[0]).min(vals[2]),
                        _ => return None,
                    };
                    Some(CalcV { px: v, pct: 0.0, num })
                }
                _ => None,
            };
        }
    }
    // a number with an optional unit
    let start = *i;
    let mut j = *i;
    if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
        j += 1;
    }
    while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
        j += 1;
    }
    if j < b.len() && (b[j] == b'e' || b[j] == b'E') && b.get(j + 1).map(|c| c.is_ascii_digit() || *c == b'-').unwrap_or(false) && !b[j..].starts_with(b"em") && !b[j..].starts_with(b"ex") {
        j += 2;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
    }
    let num: f32 = std::str::from_utf8(&b[start..j]).ok()?.parse().ok()?;
    let us = j;
    while j < b.len() && (b[j].is_ascii_alphabetic() || b[j] == b'%') {
        j += 1;
    }
    let unit = std::str::from_utf8(&b[us..j]).ok()?;
    *i = j;
    if unit.is_empty() {
        return Some(CalcV { px: num, pct: 0.0, num: true });
    }
    match parse_len(&format!("{num}{unit}"), em, vw)? {
        Len::Px(p) => Some(CalcV { px: p, pct: 0.0, num: false }),
        Len::Percent(p) => Some(CalcV { px: 0.0, pct: p, num: false }),
        _ => None,
    }
}

#[allow(dead_code)]
fn calc(expr: &str, em: f32, vw: f32) -> Option<f32> {
    // very small evaluator: terms separated by + and - (spaces required per spec), * and / with numbers
    let toks: Vec<&str> = expr.split_whitespace().collect();
    let mut total = 0.0;
    let mut sign = 1.0;
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        match t {
            "+" => sign = 1.0,
            "-" => sign = -1.0,
            _ => {
                let mut v = match parse_len(t.trim_matches(|c| c == '(' || c == ')'), em, vw)? {
                    Len::Px(p) => p,
                    Len::Percent(_) | Len::Calc(..) => return None,
                    Len::Auto => return None,
                };
                while i + 2 < toks.len() && (toks[i + 1] == "*" || toks[i + 1] == "/") {
                    let n: f32 = toks[i + 2].parse().ok()?;
                    if toks[i + 1] == "*" { v *= n } else { v /= n }
                    i += 2;
                }
                total += sign * v;
            }
        }
        i += 1;
    }
    Some(total)
}

fn resolve_vars(v: &str, vars: &Vars, depth: u32) -> Option<String> {
    resolve_vars_in(v, vars, depth, &mut Vec::new())
}

/// Expands var() references. `seen` holds the custom properties being expanded:
/// one that refers back to itself is a cycle, which CSS treats as undefined, so
/// its var() takes the fallback (Wikipedia sets --x: var(--x, 1rem)).
fn resolve_vars_in(v: &str, vars: &Vars, depth: u32, seen: &mut Vec<String>) -> Option<String> {
    if !v.contains("var(") {
        return Some(v.to_string());
    }
    if depth > 16 {
        return None;
    }
    let p = v.find("var(")?;
    let rest = &v[p + 4..];
    let mut d = 1;
    let mut end = None;
    for (i, c) in rest.char_indices() {
        if c == '(' { d += 1 }
        if c == ')' {
            d -= 1;
            if d == 0 { end = Some(i); break; }
        }
    }
    let end = end?;
    let inner = &rest[..end];
    let (name, fallback) = match inner.split_once(',') {
        Some((n, f)) => (n.trim(), Some(f.trim())),
        None => (inner.trim(), None),
    };
    let defined = vars.get(name).filter(|_| !seen.iter().any(|s| s == name));
    let sub = match defined {
        Some(x) => {
            seen.push(name.to_string());
            let r = resolve_vars_in(x, vars, depth + 1, seen);
            seen.pop();
            match r {
                Some(r) => r,
                // a cycle further down: the fallback, as for an undefined property
                None => resolve_vars_in(fallback?, vars, depth + 1, seen)?,
            }
        }
        None => resolve_vars_in(fallback?, vars, depth + 1, seen)?,
    };
    let out = format!("{}{}{}", &v[..p], sub, &rest[end + 1..]);
    resolve_vars_in(&out, vars, depth + 1, seen)
}

fn four<T: Copy>(vals: &[T]) -> Option<[T; 4]> {
    Some(match vals.len() {
        1 => [vals[0]; 4],
        2 => [vals[0], vals[1], vals[0], vals[1]],
        3 => [vals[0], vals[1], vals[2], vals[1]],
        4 => [vals[0], vals[1], vals[2], vals[3]],
        _ => return None,
    })
}

fn font_size_kw(s: &str, parent: f32) -> Option<f32> {
    Some(match s {
        "xx-small" => 9.0, "x-small" => 10.0, "small" => 13.0, "medium" => 16.0, "large" => 18.0,
        "x-large" => 24.0, "xx-large" => 32.0, "xxx-large" => 48.0,
        "smaller" => parent * 0.83, "larger" => parent * 1.2,
        _ => return None,
    })
}

fn parse_family(v: &str) -> Option<FontFamily> {
    let l = v.to_ascii_lowercase();
    for f in l.split(',') {
        let f = f.trim().trim_matches(|c| c == '"' || c == '\'');
        if f.contains("mono") || f.contains("courier") || f.contains("consol") || f == "menlo" || f.contains("code") {
            return Some(FontFamily::Mono);
        }
        if f == "serif" || f.contains("times") || f.contains("georgia") || f.contains("garamond") || f.contains("palatino") || f.contains("cambria") || f == "charter" || f.contains("merriweather") || f == "linux libertine" {
            return Some(FontFamily::Serif);
        }
        if f == "sans-serif" || f.contains("arial") || f.contains("helvetica") || f.contains("system-ui") || f.contains("inter") || f.contains("segoe") || f.contains("roboto") || f.contains("-apple-system") || f.contains("verdana") {
            return Some(FontFamily::Sans);
        }
    }
    None
}

struct Ctx<'a> {
    parent: &'a Style,
    vw: f32,
}

fn apply(st: &mut Style, name: &str, raw: &str, cx: &Ctx) {
    let Some(value) = resolve_vars(raw, &st.vars, 0) else { return };
    let v = value.trim();
    let lv = v.to_ascii_lowercase();
    let em = st.font_size;
    let len = |s: &str| parse_len(s, em, cx.vw);
    let p = cx.parent;
    if matches!(lv.as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        // inherit takes the parent's value; initial the property's own; unset and
        // revert inherit the inherited properties and reset the rest (revert keeps
        // display, whose browser default depends on the element)
        let from_parent = lv == "inherit" || (lv != "initial" && inherited_prop(name));
        if from_parent {
            copy_prop(name, st, p);
        } else if !(name == "display" && lv.starts_with("revert")) {
            copy_prop(name, st, &Style::default());
        }
        return;
    }
    match name {
        "display" => {
            let first = lv.split_whitespace().next().unwrap_or("");
            if lv.contains("flow-root") {
                st.new_bfc = true;
            }
            st.display = match first {
                "none" => Display::None,
                "grid" | "-ms-grid" => Display::Grid,
                "block" | "flow-root" | "-webkit-box" | "-ms-flexbox" | "run-in" => {
                    if lv.contains("flex") { Display::Flex } else if lv.contains("grid") { Display::Grid } else { Display::Block }
                }
                "inline" => {
                    if lv.contains("flex") { Display::InlineFlex } else if lv.contains("grid") { Display::InlineGrid } else if lv.contains("block") { Display::InlineBlock } else { Display::Inline }
                }
                "inline-grid" => Display::InlineGrid,
                "inline-block" | "inline-table" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "table" => Display::Table,
                "table-row-group" | "table-header-group" | "table-footer-group" => Display::TableRowGroup,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                "flex" | "-webkit-flex" => Display::Flex,
                "inline-flex" => Display::InlineFlex,
                "contents" => Display::Contents,
                "table-caption" => Display::Block,
                "table-column" | "table-column-group" => Display::None,
                _ => st.display,
            }
        }
        "box-shadow" | "-webkit-box-shadow" => st.shadow = if lv == "none" { None } else { parse_shadow(v, st.color, em, cx.vw) },
        "text-overflow" => st.ellipsis = lv.contains("ellipsis"),
        "object-fit" => st.object_fit = match lv.as_str() { "contain" => 1, "cover" => 2, "none" => 3, "scale-down" => 4, _ => 0 },
        "text-indent" => {
            if let Some(l) = len(v.split_whitespace().next().unwrap_or("")) {
                st.text_indent = l;
            }
        }
        "content" => st.content = if lv == "none" || lv == "normal" { None } else { Some(Arc::from(v.trim())) },
        "position" => {
            st.position = match lv.as_str() {
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" | "-webkit-sticky" => Position::Sticky,
                _ => Position::Static,
            }
        }
        "float" => st.float = match lv.as_str() { "left" => Float::Left, "right" => Float::Right, _ => Float::None },
        "color" => {
            if let Some(c) = parse_color(v, p.color) {
                st.color = c
            }
        }
        "background-color" => {
            if let Some(c) = parse_color(v, st.color) {
                st.background = c
            }
        }
        "background" | "background-image" => {
            if lv == "none" {
                if name == "background" {
                    st.background = Color::TRANSPARENT;
                }
                st.bg_image = None;
                st.bg_gradient = None;
                return;
            }
            // the top layer decides: a gradient, or an image
            let layers = split_top(v, ',');
            let top = layers.first().cloned().unwrap_or_default();
            let top_l = top.to_ascii_lowercase();
            if top_l.trim_start().contains("gradient(") && !top_l.trim_start().starts_with("url(") {
                // back from "gradient(" to the start of the function's name
                let gi = top_l.find("gradient(").unwrap_or(0);
                let gs = top_l[..gi].rfind(|c: char| !(c.is_ascii_alphabetic() || c == '-')).map(|i| i + 1).unwrap_or(0);
                let gend = gs + call_end(&top_l[gs..]).max(1);
                let gtext = &top[gs..gend.min(top.len())];
                st.bg_gradient = parse_gradient(gtext, st.color, em, cx.vw).map(Arc::new);
                st.bg_image = None;
                if name == "background" {
                    st.background = Color::TRANSPARENT;
                    st.bg_size = BgSize::Auto;
                    st.bg_pos = (Len::Percent(0.0), Len::Percent(0.0));
                    st.bg_repeat = (true, true);
                    let rest = format!("{} {}", &top_l[..gs], &top_l[gend.min(top_l.len())..]);
                    let (pos_part, size_part) = match rest.split_once('/') {
                        Some((a, b)) => (a.to_string(), Some(b.to_string())),
                        None => (rest.clone(), None),
                    };
                    let mut pos_toks = vec![];
                    for t in pos_part.split_whitespace() {
                        match t {
                            "no-repeat" => st.bg_repeat = (false, false),
                            "repeat-x" => st.bg_repeat = (true, false),
                            "repeat-y" => st.bg_repeat = (false, true),
                            "left" | "right" | "top" | "bottom" | "center" => pos_toks.push(t.to_string()),
                            _ if t.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => pos_toks.push(t.to_string()),
                            _ => {}
                        }
                    }
                    if !pos_toks.is_empty() {
                        st.bg_pos = parse_bg_pos(&pos_toks.join(" "), em, cx.vw);
                    }
                    if let Some(sz) = size_part {
                        let toks: Vec<&str> = sz.split_whitespace().take(2).collect();
                        if let Some(b) = parse_bg_size(&toks.join(" "), em, cx.vw) {
                            st.bg_size = b;
                        }
                    }
                    // the colour comes with the last layer
                    if let Some(last) = layers.last() {
                        for part in split_top(last, ' ') {
                            if !part.contains('(') || part.starts_with("rgb") || part.starts_with("hsl") {
                                if let Some(c) = parse_color(&part, st.color) {
                                    if layers.len() > 1 || !part.contains('(') {
                                        st.background = c;
                                    }
                                }
                            }
                        }
                    }
                }
                return;
            }
            st.bg_gradient = None;
            if let Some(u) = v.find("url(") {
                if let Some(url) = extract_url(&v[u..]) {
                    st.bg_image = Some(url);
                }
            }
            if name == "background" {
                // the shorthand resets colour, size, position and repeat, then sets what it names
                st.background = Color::TRANSPARENT;
                if !lv.contains("url(") {
                    st.bg_image = None;
                }
                st.bg_size = BgSize::Auto;
                st.bg_pos = (Len::Percent(0.0), Len::Percent(0.0));
                st.bg_repeat = (true, true);
                let rest = match lv.find("url(") {
                    Some(u) => {
                        let tail = &lv[u..];
                        let close = url_end(tail);
                        format!("{} {}", &lv[..u], &tail[close..])
                    }
                    None => lv.clone(),
                };
                let (pos_part, size_part) = match rest.split_once('/') {
                    Some((a, b)) => (a.to_string(), Some(b.to_string())),
                    None => (rest.clone(), None),
                };
                let mut pos_toks = vec![];
                for t in pos_part.split_whitespace() {
                    match t {
                        "no-repeat" => st.bg_repeat = (false, false),
                        "repeat-x" => st.bg_repeat = (true, false),
                        "repeat-y" => st.bg_repeat = (false, true),
                        "repeat" => st.bg_repeat = (true, true),
                        "left" | "right" | "top" | "bottom" | "center" => pos_toks.push(t.to_string()),
                        _ if t.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => pos_toks.push(t.to_string()),
                        _ => {}
                    }
                }
                if !pos_toks.is_empty() {
                    st.bg_pos = parse_bg_pos(&pos_toks.join(" "), em, cx.vw);
                }
                if let Some(sz) = size_part {
                    // the size is the first one or two tokens after the slash
                    let toks: Vec<&str> = sz.split_whitespace().take_while(|t| *t == "cover" || *t == "contain" || *t == "auto" || t.starts_with(|c: char| c.is_ascii_digit() || c == '.')).take(2).collect();
                    if let Some(b) = parse_bg_size(&toks.join(" "), em, cx.vw) {
                        st.bg_size = b;
                    }
                }
                for part in split_top(v, ' ') {
                    if let Some(c) = parse_color(&part, st.color) {
                        st.background = c;
                    }
                }
            }
        }
        "font-size" => {
            if let Some(px) = font_size_kw(&lv, p.font_size) {
                st.font_size = px;
            } else if let Some(l) = parse_len(v, p.font_size, cx.vw) {
                st.font_size = match l {
                    Len::Px(x) => x,
                    Len::Percent(pc) => p.font_size * pc / 100.0,
                    Len::Calc(x, pc) => x + p.font_size * pc / 100.0,
                    Len::Auto => p.font_size,
                }
                .clamp(1.0, 1000.0);
            }
        }
        "font-weight" => {
            st.font_weight = match lv.as_str() {
                "bold" | "bolder" => 700,
                "normal" | "lighter" => 400,
                n => n.parse().unwrap_or(st.font_weight),
            }
        }
        "font-style" => st.italic = lv.starts_with("italic") || lv.starts_with("oblique"),
        "font-family" => {
            if let Some(f) = parse_family(v) {
                st.family = f
            }
        }
        "font" => {
            // [style] [weight] size[/line-height] family
            let toks: Vec<&str> = v.split_whitespace().collect();
            let mut i = 0;
            while i < toks.len() {
                let t = toks[i].to_ascii_lowercase();
                if t == "italic" || t == "oblique" {
                    st.italic = true;
                } else if t == "bold" || t == "bolder" {
                    st.font_weight = 700;
                } else if let Ok(w) = t.parse::<u16>() {
                    st.font_weight = w;
                } else if t.starts_with(|c: char| c.is_ascii_digit() || c == '.') || font_size_kw(&t, p.font_size).is_some() {
                    let (sz, lh) = t.split_once('/').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((t.clone(), None));
                    apply(st, "font-size", &sz, cx);
                    if let Some(lh) = lh {
                        apply(st, "line-height", &lh, cx);
                    }
                    let fam = toks[i + 1..].join(" ");
                    if let Some(f) = parse_family(&fam) {
                        st.family = f;
                    }
                    break;
                }
                i += 1;
            }
        }
        "line-height" => {
            st.line_height = if lv == "normal" {
                None
            } else if let Ok(f) = lv.parse::<f32>() {
                Some(f * st.font_size)
            } else {
                match len(v) {
                    Some(Len::Px(x)) => Some(x),
                    Some(Len::Percent(pc)) => Some(st.font_size * pc / 100.0),
                    _ => st.line_height,
                }
            }
        }
        "text-align" => {
            st.text_align = match lv.as_str() {
                "center" | "-webkit-center" | "-moz-center" => TextAlign::Center,
                "right" | "end" | "-webkit-right" => TextAlign::Right,
                _ => TextAlign::Left,
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if lv.contains("none") {
                st.underline = false;
                st.line_through = false;
                st.decoration_inherited = (false, false, st.color);
            }
            if lv.contains("underline") {
                st.underline = true;
            }
            if lv.contains("line-through") {
                st.line_through = true;
            }
        }
        "text-transform" => {
            st.text_transform = match lv.as_str() {
                "uppercase" => TextTransform::Upper,
                "lowercase" => TextTransform::Lower,
                "capitalize" => TextTransform::Capitalize,
                _ => TextTransform::None,
            }
        }
        "letter-spacing" => {
            if let Some(Len::Px(x)) = len(v) {
                st.letter_spacing = x
            } else if lv == "normal" {
                st.letter_spacing = 0.0
            }
        }
        "white-space" | "white-space-collapse" | "text-wrap-mode" => {
            st.white_space = match lv.as_str() {
                "pre" => WhiteSpace::Pre,
                "nowrap" => WhiteSpace::NoWrap,
                "pre-wrap" | "pre-line" | "break-spaces" | "preserve" => WhiteSpace::PreWrap,
                _ => WhiteSpace::Normal,
            }
        }
        "list-style-type" | "list-style" => {
            for t in lv.split_whitespace() {
                st.list_style = match t {
                    "none" => ListStyle::None,
                    "disc" => ListStyle::Disc,
                    "circle" => ListStyle::Circle,
                    "square" => ListStyle::Square,
                    "decimal" | "decimal-leading-zero" => ListStyle::Decimal,
                    "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
                    "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
                    "lower-roman" => ListStyle::LowerRoman,
                    "upper-roman" => ListStyle::UpperRoman,
                    _ => continue,
                };
            }
        }
        "background-size" => {
            if let Some(b) = parse_bg_size(lv.split(',').next().unwrap_or(""), em, cx.vw) {
                st.bg_size = b;
            }
        }
        "background-position" => st.bg_pos = parse_bg_pos(lv.split(',').next().unwrap_or(""), em, cx.vw),
        "background-repeat" => {
            st.bg_repeat = match lv.split(',').next().unwrap_or("").trim() {
                "no-repeat" | "no-repeat no-repeat" => (false, false),
                "repeat-x" | "repeat no-repeat" => (true, false),
                "repeat-y" | "no-repeat repeat" => (false, true),
                _ => (true, true),
            }
        }
        "mask-image" | "-webkit-mask-image" => {
            st.mask_image = if lv.contains("url(") { v.find("url(").and_then(|u| extract_url(&v[u..])) } else { None };
        }
        "mask-size" | "-webkit-mask-size" => {
            if let Some(b) = parse_bg_size(lv.split(',').next().unwrap_or(""), em, cx.vw) {
                st.mask_size = b;
            }
        }
        "mask-position" | "-webkit-mask-position" => st.mask_pos = parse_bg_pos(lv.split(',').next().unwrap_or(""), em, cx.vw),
        "mask-repeat" | "-webkit-mask-repeat" => {
            st.mask_repeat = match lv.split(',').next().unwrap_or("").trim() {
                "no-repeat" | "no-repeat no-repeat" => (false, false),
                "repeat-x" | "repeat no-repeat" => (true, false),
                "repeat-y" | "no-repeat repeat" => (false, true),
                _ => (true, true),
            }
        }
        "mask" | "-webkit-mask" => {
            // the shorthand: an image, then position / size and repeat
            st.mask_image = None;
            st.mask_size = BgSize::Auto;
            st.mask_pos = (Len::Percent(0.0), Len::Percent(0.0));
            st.mask_repeat = (true, true);
            if lv == "none" || !lv.contains("url(") {
                return;
            }
            let u = v.find("url(").unwrap_or(0);
            st.mask_image = extract_url(&v[u..]);
            let lu = lv.find("url(").unwrap_or(0);
            let tail = &lv[lu..];
            let rest = format!("{} {}", &lv[..lu], &tail[url_end(tail)..]);
            let (pos_part, size_part) = match rest.split_once('/') {
                Some((a, b)) => (a.to_string(), Some(b.to_string())),
                None => (rest.clone(), None),
            };
            let mut pos_toks = vec![];
            for t in pos_part.split_whitespace() {
                match t {
                    "no-repeat" => st.mask_repeat = (false, false),
                    "repeat-x" => st.mask_repeat = (true, false),
                    "repeat-y" => st.mask_repeat = (false, true),
                    "left" | "right" | "top" | "bottom" | "center" => pos_toks.push(t.to_string()),
                    _ if t.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => pos_toks.push(t.to_string()),
                    _ => {}
                }
            }
            if !pos_toks.is_empty() {
                st.mask_pos = parse_bg_pos(&pos_toks.join(" "), em, cx.vw);
            }
            if let Some(sz) = size_part {
                let toks: Vec<&str> = sz.split_whitespace().filter(|t| !t.contains("repeat")).take(2).collect();
                if let Some(b) = parse_bg_size(&toks.join(" "), em, cx.vw) {
                    st.mask_size = b;
                }
                if sz.contains("no-repeat") {
                    st.mask_repeat = (false, false);
                }
            }
        }
        "visibility" => st.visible = lv == "visible",
        "cursor" => st.cursor_pointer = lv == "pointer",
        // shown in its end state, which an infinite animation (a pulse, a blink) doesn't
        // have: those keep their own opacity
        "animation" | "animation-name" => {
            if name == "animation" {
                st.anim_infinite = lv.split(|c: char| c == ' ' || c == ',').any(|w| w == "infinite");
            }
            st.animated = !(lv == "none" || lv.is_empty() || lv.starts_with("none ")) && !st.anim_infinite;
        }
        "animation-iteration-count" => {
            st.anim_infinite = lv.contains("infinite");
            if st.anim_infinite {
                st.animated = false;
            }
        }
        "transform" | "translate" => st.translate = parse_translate(&lv, name == "translate", em, cx.vw),
        "z-index" => st.z_index = lv.trim().parse::<i32>().ok(),
        "opacity" => {
            if let Ok(o) = lv.parse::<f32>() {
                st.opacity = o.clamp(0.0, 1.0)
            }
        }
        "margin" | "padding" | "inset" => {
            let vals: Vec<Len> = split_top(v, ' ').iter().filter_map(|t| len(t)).collect();
            if let Some(f) = four(&vals) {
                match name {
                    "margin" => st.margin = f,
                    "padding" => st.padding = f,
                    _ => st.offsets = f,
                }
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" | "top" | "right" | "bottom" | "left" => {
            if let Some(l) = len(v) {
                let side = match name.rsplit('-').next().unwrap() { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                if name.starts_with("margin") {
                    st.margin[side] = l
                } else if name.starts_with("padding") {
                    st.padding[side] = l
                } else {
                    st.offsets[side] = l
                }
            }
        }
        "margin-inline" | "padding-inline" | "margin-block" | "padding-block" => {
            let vals: Vec<Len> = split_top(v, ' ').iter().filter_map(|t| len(t)).collect();
            if vals.is_empty() { return; }
            let (a, b) = (vals[0], *vals.get(1).unwrap_or(&vals[0]));
            let arr = if name.starts_with("margin") { &mut st.margin } else { &mut st.padding };
            if name.ends_with("inline") { arr[3] = a; arr[1] = b; } else { arr[0] = a; arr[2] = b; }
        }
        "margin-inline-start" => { if let Some(l) = len(v) { st.margin[3] = l } }
        "margin-inline-end" => { if let Some(l) = len(v) { st.margin[1] = l } }
        "padding-inline-start" => { if let Some(l) = len(v) { st.padding[3] = l } }
        "padding-inline-end" => { if let Some(l) = len(v) { st.padding[1] = l } }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut w = None;
            let mut c = None;
            let mut none = false;
            for t in split_top(v, ' ') {
                let tl = t.to_ascii_lowercase();
                match tl.as_str() {
                    "none" | "hidden" => none = true,
                    "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {}
                    "thin" => w = Some(1.0),
                    "medium" => w = Some(3.0),
                    "thick" => w = Some(5.0),
                    _ => {
                        if let Some(Len::Px(x)) = len(&t) {
                            w = Some(x);
                        } else if let Some(col) = parse_color(&t, st.color) {
                            c = Some(col);
                        }
                    }
                }
            }
            let w = if none { 0.0 } else { w.unwrap_or(3.0) };
            let sides: &[usize] = match name { "border-top" => &[0], "border-right" => &[1], "border-bottom" => &[2], "border-left" => &[3], _ => &[0, 1, 2, 3] };
            for &s in sides {
                st.border_w[s] = w;
                st.border_c[s] = c.unwrap_or(st.color);
            }
        }
        "border-width" => {
            let vals: Vec<f32> = split_top(v, ' ').iter().filter_map(|t| match len(t) { Some(Len::Px(x)) => Some(x), _ => None }).collect();
            if let Some(f) = four(&vals) {
                st.border_w = f
            }
        }
        "border-color" => {
            let vals: Vec<Color> = split_top(v, ' ').iter().filter_map(|t| parse_color(t, st.color)).collect();
            if let Some(f) = four(&vals) {
                st.border_c = f
            }
        }
        "border-style" => {
            if lv == "none" || lv == "hidden" {
                st.border_w = [0.0; 4]
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            if let Some(Len::Px(x)) = len(v) {
                let s = match name.split('-').nth(1).unwrap() { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                st.border_w[s] = x;
            }
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            if let Some(c) = parse_color(v, st.color) {
                let s = match name.split('-').nth(1).unwrap() { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                st.border_c[s] = c;
            }
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            if lv == "none" || lv == "hidden" {
                let s = match name.split('-').nth(1).unwrap() { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                st.border_w[s] = 0.0;
            }
        }
        "border-radius" => {
            if let Some(first) = v.split_whitespace().next() {
                match len(first.split('/').next().unwrap_or(first)) {
                    Some(Len::Px(x)) => st.radius = x,
                    Some(Len::Percent(pc)) => st.radius = if pc >= 50.0 { 9999.0 } else { pc / 5.0 },
                    _ => {}
                }
            }
        }
        "width" => { if let Some(l) = len(v) { st.width = l } }
        "height" => { if let Some(l) = len(v) { st.height = l } }
        "min-width" => { if let Some(l) = len(v) { st.min_width = l } }
        "max-width" => { if let Some(l) = len(v) { st.max_width = l } }
        "min-height" => { if let Some(l) = len(v) { st.min_height = l } }
        "max-height" => { if let Some(l) = len(v) { st.max_height = l } }
        "box-sizing" => st.border_box = lv == "border-box",
        "flex-direction" => st.flex_column = lv.starts_with("column"),
        "flex-wrap" => st.flex_wrap = lv == "wrap" || lv == "wrap-reverse",
        "flex-flow" => {
            st.flex_column = lv.contains("column");
            st.flex_wrap = lv.contains("wrap") && !lv.contains("nowrap");
        }
        "justify-content" => {
            st.justify = match lv.as_str() {
                "center" => Justify::Center,
                "flex-end" | "end" | "right" => Justify::End,
                "space-between" => Justify::SpaceBetween,
                "space-around" => Justify::SpaceAround,
                "space-evenly" => Justify::SpaceEvenly,
                _ => Justify::Start,
            }
        }
        "align-items" => st.align_items = parse_align(&lv),
        "justify-items" => st.justify_items = parse_align(&lv),
        "align-self" => st.align_self = if lv == "auto" { None } else { Some(parse_align(&lv)) },
        "justify-self" => st.justify_self = if lv == "auto" { None } else { Some(parse_align(&lv)) },
        "place-items" | "place-self" => {
            let mut it = lv.split_whitespace();
            let a = it.next().map(parse_align).unwrap_or(Align::Stretch);
            let j = it.next().map(parse_align).unwrap_or(a);
            if name == "place-items" {
                st.align_items = a;
                st.justify_items = j;
            } else {
                st.align_self = Some(a);
                st.justify_self = Some(j);
            }
        }
        "gap" | "grid-gap" => {
            let parts = split_top(v, ' ');
            let parts: Vec<&String> = parts.iter().filter(|p| !p.trim().is_empty()).collect();
            if let Some(Len::Px(x)) = parts.first().and_then(|f| len(f)) {
                st.row_gap = x;
            }
            if let Some(Len::Px(x)) = parts.last().and_then(|f| len(f)) {
                st.gap = x;
            }
        }
        "column-gap" | "grid-column-gap" => {
            if let Some(Len::Px(x)) = len(v) {
                st.gap = x
            }
        }
        "row-gap" | "grid-row-gap" => {
            if let Some(Len::Px(x)) = len(v) {
                st.row_gap = x
            }
        }
        "grid-template-columns" => st.grid_cols = parse_tracks(v, em, cx.vw).map(Arc::new),
        "grid-template-rows" => st.grid_rows = parse_tracks(v, em, cx.vw).map(Arc::new),
        "grid-auto-rows" => st.grid_auto_rows = parse_tracks(v, em, cx.vw).map(Arc::new),
        "grid-template-areas" => st.grid_areas = parse_areas(v).map(Arc::new),
        "grid-template" | "grid" if !lv.contains("auto-flow") => {
            // [areas and row sizes] / [columns]
            let (left, right) = v.split_once('/').unwrap_or((v, ""));
            if let Some(a) = parse_areas(left) {
                st.grid_areas = Some(Arc::new(a));
            }
            let rows: String = left.split(['"', '\'']).enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, r)| r).collect::<Vec<_>>().join(" ");
            st.grid_rows = parse_tracks(&rows, em, cx.vw).map(Arc::new);
            if !right.trim().is_empty() {
                st.grid_cols = parse_tracks(right, em, cx.vw).map(Arc::new);
            }
        }
        "grid-column" | "grid-row" | "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" | "grid-area" => {
            let mut gp = st.grid_place.as_deref().cloned().unwrap_or_default();
            match name {
                "grid-column" => gp.col = parse_gpair(v),
                "grid-row" => gp.row = parse_gpair(v),
                "grid-column-start" => gp.col.0 = parse_gline(v),
                "grid-column-end" => gp.col.1 = parse_gline(v),
                "grid-row-start" => gp.row.0 = parse_gline(v),
                "grid-row-end" => gp.row.1 = parse_gline(v),
                _ => {
                    // row-start / column-start / row-end / column-end, or one area name
                    let p: Vec<GLine> = v.split('/').map(parse_gline).collect();
                    if p.len() == 1 {
                        if let GLine::Name(n) = &p[0] {
                            gp.row = (GLine::Name(n.clone()), GLine::Name(n.clone()));
                            gp.col = (GLine::Name(n.clone()), GLine::Name(n.clone()));
                        }
                    } else {
                        let g = |i: usize| p.get(i).cloned().unwrap_or_default();
                        gp.row = (g(0), g(2));
                        gp.col = (g(1), g(3));
                    }
                }
            }
            st.grid_place = Some(Arc::new(gp));
        }
        "flex" => {
            // none | auto | initial | <grow> [<shrink>] [<basis>] | <basis>
            let (g, sh, b) = match lv.as_str() {
                "none" => (0.0, 0.0, Len::Auto),
                "auto" => (1.0, 1.0, Len::Auto),
                "initial" => (0.0, 1.0, Len::Auto),
                _ => {
                    let (mut g, mut sh, mut b) = (None, None, None);
                    for t in lv.split_whitespace() {
                        match t.parse::<f32>() {
                            Ok(n) if g.is_none() => g = Some(n),
                            Ok(n) if sh.is_none() => sh = Some(n),
                            _ => b = if t == "content" { Some(Len::Auto) } else { len(t) },
                        }
                    }
                    // a bare number means a 0% basis
                    let b = b.unwrap_or(if g.is_some() { Len::Percent(0.0) } else { Len::Auto });
                    (g.unwrap_or(1.0), sh.unwrap_or(1.0), b)
                }
            };
            st.flex_grow = g;
            st.flex_shrink = sh;
            st.flex_basis = b;
        }
        "flex-grow" => st.flex_grow = lv.parse().unwrap_or(0.0),
        "flex-shrink" => st.flex_shrink = lv.parse().unwrap_or(1.0),
        "flex-basis" => st.flex_basis = if lv == "content" { Len::Auto } else { len(&lv).unwrap_or(Len::Auto) },
        "overflow" | "overflow-x" | "overflow-y" => {
            st.overflow_hidden = lv == "hidden" || lv == "clip";
            st.new_bfc = !lv.split_whitespace().all(|v| v == "visible" || v == "clip");
        }
        "clear" => st.clear = match lv.as_str() { "left" | "inline-start" => 1, "right" | "inline-end" => 2, "both" | "all" => 3, _ => 0 },
        "vertical-align" => {
            st.vertical_middle = lv == "middle";
            st.valign = match lv.as_str() { "middle" => 1, "top" => 2, "bottom" => 3, "text-top" => 4, "text-bottom" => 5, _ => 0 };
        }
        "border-collapse" => st.collapse = lv == "collapse",
        _ => {}
    }
}

/// Index of rules by rightmost compound key.
pub struct RuleIndex {
    by_id: HashMap<String, Vec<(u32, u32)>>,
    by_class: HashMap<String, Vec<(u32, u32)>>,
    by_tag: HashMap<String, Vec<(u32, u32)>>,
    /// selectors whose subject needs an attribute (`[data-mode=dark]`, `[hidden]`)
    by_attr: HashMap<String, Vec<(u32, u32)>>,
    universal: Vec<(u32, u32)>,
    /// for each rule's selectors, the tags, ids and classes its ancestors must
    /// have, as a Bloom filter (see `Bloom`)
    anc: Vec<Vec<Bloom>>,
}

/// A 256-bit Bloom filter of tag, id and class names. An element keeps one of all
/// its ancestors' names; a selector like `.menu a` one of the names its ancestor
/// parts need (`menu`). If the selector's bits aren't all in the element's, no
/// ancestor can match and the tree walk is skipped: that walk was most of the
/// time spent styling a page.
pub type Bloom = [u64; 4];

fn bloom_add(b: &mut Bloom, kind: u8, name: &str) {
    // FNV-1a
    let mut h: u64 = 0xcbf29ce484222325 ^ kind as u64;
    h = h.wrapping_mul(0x100000001b3);
    for &c in name.as_bytes() {
        h ^= c as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    for bit in [h & 255, (h >> 8) & 255] {
        b[(bit >> 6) as usize] |= 1 << (bit & 63);
    }
}

fn bloom_element(b: &mut Bloom, e: &Element) {
    bloom_add(b, b'T', &e.tag);
    if let Some(id) = &e.id {
        bloom_add(b, b'#', id);
    }
    for c in &e.classes {
        bloom_add(b, b'.', c);
    }
}

fn bloom_selector(sel: &Selector) -> Bloom {
    let mut b = [0; 4];
    for k in 1..sel.parts.len() {
        // an ancestor of the subject when it's reached through a parent link
        // (`A > B + C`: A is B's parent, so C's too; in `A + B C`, A is only B's sibling)
        if !matches!(sel.parts[k - 1].1, Combinator::Child | Combinator::Descendant) {
            continue;
        }
        let c = &sel.parts[k].0;
        if let Some(t) = &c.tag {
            bloom_add(&mut b, b'T', t);
        }
        if let Some(id) = &c.id {
            bloom_add(&mut b, b'#', id);
        }
        for cl in &c.classes {
            bloom_add(&mut b, b'.', cl);
        }
    }
    b
}

#[inline]
fn bloom_has(have: &Bloom, need: &Bloom) -> bool {
    (0..4).all(|i| need[i] & !have[i] == 0)
}

pub struct Origin<'a> {
    pub sheet: &'a Stylesheet,
    pub level: u8,
}

enum Key {
    Id(String),
    Class(String),
    Tag(String),
    Attr(String),
}

/// Names an element must have for the compound to match it: one of them is
/// enough to make it a candidate. None: any element may match.
fn compound_keys(c: &Compound) -> Option<Vec<Key>> {
    if let Some(id) = &c.id {
        return Some(vec![Key::Id(id.clone())]);
    }
    if let Some(cl) = c.classes.first() {
        return Some(vec![Key::Class(cl.clone())]);
    }
    if let Some(t) = &c.tag {
        return Some(vec![Key::Tag(t.clone())]);
    }
    if let Some((a, _)) = c.attrs.first() {
        return Some(vec![Key::Attr(a.clone())]);
    }
    for p in &c.pseudos {
        match p {
            // matched as the html element
            Pseudo::Root => return Some(vec![Key::Tag("html".into())]),
            // :is(.a, .b) needs what one of its selectors needs
            Pseudo::Is(list) | Pseudo::Where(list) if !list.is_empty() => {
                let mut keys = vec![];
                let mut all = true;
                for sel in list {
                    if list.len() > 8 {
                        all = false;
                        break;
                    }
                    match sel.parts.first().and_then(|(c, _)| compound_keys(c)) {
                        Some(k) if sel.pseudo_el == 0 => keys.extend(k),
                        _ => {
                            all = false;
                            break;
                        }
                    }
                }
                // a long list (often nested CSS repeating its parents) stays universal
                if all && keys.len() <= 8 {
                    return Some(keys);
                }
            }
            _ => {}
        }
    }
    None
}

/// A stylesheet's index, built once for each parsed sheet (pages keep their
/// parsed sheets between restyles; GitHub's takes 20 ms to index).
fn index_of(sheet: &Arc<Stylesheet>) -> Arc<RuleIndex> {
    thread_local! {
        static CACHE: std::cell::RefCell<Vec<(std::sync::Weak<Stylesheet>, Arc<RuleIndex>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.retain(|(w, _)| w.strong_count() > 0);
        if let Some((_, i)) = c.iter().find(|(w, _)| std::ptr::eq(w.as_ptr(), Arc::as_ptr(sheet))) {
            return i.clone();
        }
        let i = Arc::new(build_index(sheet));
        c.push((Arc::downgrade(sheet), i.clone()));
        i
    })
}

pub fn build_index(sheet: &Stylesheet) -> RuleIndex {
    let mut idx = RuleIndex { by_id: HashMap::new(), by_class: HashMap::new(), by_tag: HashMap::new(), by_attr: HashMap::new(), universal: vec![], anc: vec![] };
    idx.anc = sheet.rules.iter().map(|r| r.selectors.iter().map(bloom_selector).collect()).collect();
    for (ri, r) in sheet.rules.iter().enumerate() {
        for (si, s) in r.selectors.iter().enumerate() {
            let e = (ri as u32, si as u32);
            match compound_keys(&s.parts[0].0) {
                None => idx.universal.push(e),
                Some(keys) => {
                    for k in keys {
                        match k {
                            Key::Id(x) => idx.by_id.entry(x).or_default().push(e),
                            Key::Class(x) => idx.by_class.entry(x).or_default().push(e),
                            Key::Tag(x) => idx.by_tag.entry(x).or_default().push(e),
                            Key::Attr(x) => idx.by_attr.entry(x).or_default().push(e),
                        }
                    }
                }
            }
        }
    }
    // a selector under two keys (`:is(.a, .b)`) must be listed once in each
    for v in idx.by_id.values_mut().chain(idx.by_class.values_mut()).chain(idx.by_tag.values_mut()).chain(idx.by_attr.values_mut()) {
        v.dedup();
    }
    idx
}

pub struct StyledDoc {
    pub styles: Vec<Option<Arc<Style>>>,
}

/// Compute styles for every node. `sheets` are in cascade order (UA first).
pub fn compute(doc: &Document, sheets: &[(Arc<Stylesheet>, u8)], vw: f32) -> Vec<Arc<Style>> {
    compute_full(doc, sheets, vw).1
}

/// Elements whose `::before` / `::after` browsers don't draw.
fn no_generated_content(tag: &str) -> bool {
    matches!(tag, "img" | "input" | "br" | "wbr" | "select" | "textarea" | "iframe" | "video" | "audio" | "canvas" | "svg" | "object" | "embed" | "picture" | "option" | "meter" | "progress")
}

/// Styles every node. When rules give elements `::before` / `::after` content, also
/// returns a copy of the document with those boxes added (as `::before` / `::after`
/// elements holding one text node, after every real node), styled at the end.
pub fn compute_full(doc: &Document, sheets: &[(Arc<Stylesheet>, u8)], vw: f32) -> (Option<Document>, Vec<Arc<Style>>) {
    let indices: Vec<Arc<RuleIndex>> = sheets.iter().map(|(s, _)| index_of(s)).collect();
    let pe_rules: Vec<Vec<bool>> = sheets.iter().map(|(s, _)| s.rules.iter().map(|r| r.selectors.iter().any(|x| x.pseudo_el != 0)).collect()).collect();
    let any_pe = pe_rules.iter().any(|v| v.iter().any(|&b| b));
    let root_style = Arc::new(Style { display: Display::Block, ..Style::default() });
    let mut out: Vec<Option<Arc<Style>>> = vec![None; doc.nodes.len()];
    out[0] = Some(root_style);
    // Parents before children: tree order from the root. (Node ids are creation order,
    // and a script can move an older node under a newer one.) Detached nodes come
    // after, in id order, styled under whatever ancestor is already done.
    let mut order = Vec::with_capacity(doc.nodes.len());
    let mut stack: Vec<NodeId> = doc.nodes[0].children.iter().rev().copied().collect();
    let mut seen = vec![false; doc.nodes.len()];
    seen[0] = true;
    while let Some(n) = stack.pop() {
        if n >= seen.len() || seen[n] {
            continue;
        }
        seen[n] = true;
        order.push(n);
        stack.extend(doc.nodes[n].children.iter().rev().copied());
    }
    order.extend((1..doc.nodes.len()).filter(|&n| !seen[n]));
    let mut want: Vec<(NodeId, u8)> = vec![];
    // each element's ancestors' names; a parent's is ready before its children's
    // except for detached nodes, whose ancestors are walked
    let mut blooms: Vec<Bloom> = vec![[0; 4]; doc.nodes.len()];
    let mut bloomed = vec![false; doc.nodes.len()];
    bloomed[0] = true;
    for n in order {
        let parent = doc.nodes[n].parent.unwrap_or(0);
        let pst = out[parent].clone().unwrap_or_else(|| out[0].clone().unwrap());
        let mut b = if bloomed[parent] {
            blooms[parent]
        } else {
            let mut b = [0; 4];
            for a in doc.ancestors(parent) {
                if let Some(e) = doc.element(a) {
                    bloom_element(&mut b, e);
                }
            }
            b
        };
        if let Some(e) = doc.element(parent) {
            bloom_element(&mut b, e);
        }
        blooms[n] = b;
        bloomed[n] = true;
        let bloom = &blooms[n];
        match &doc.nodes[n].kind {
            NodeKind::Text(_) | NodeKind::Comment(_) | NodeKind::Document => {
                out[n] = Some(pst);
            }
            NodeKind::Element(e) => {
                let (st, pe) = style_one(doc, n, e, e, &pst, sheets, &indices, if any_pe { Some(&pe_rules) } else { None }, vw, bloom);
                if pe != 0 && st.display != Display::None && !no_generated_content(&e.tag) && !doc.ancestors(n).any(|a| doc.tag(a) == "svg") {
                    want.push((n, pe));
                }
                out[n] = Some(Arc::new(st));
            }
        }
    }
    let mut out: Vec<Arc<Style>> = out.into_iter().map(|s| s.unwrap()).collect();
    if want.is_empty() {
        return (None, out);
    }
    let mut aug = doc.clone();
    for (n, mask) in want {
        let Some(owner) = doc.element(n) else { continue };
        for pe in [PE_BEFORE, PE_AFTER] {
            if mask & pe == 0 {
                continue;
            }
            let tag = if pe == PE_BEFORE { "::before" } else { "::after" };
            let el = super::dom::Element::new(tag.to_string(), vec![]);
            let id = aug.add(n, NodeKind::Element(el.clone()));
            if pe == PE_BEFORE {
                let kids = &mut aug.nodes[n].children;
                kids.pop();
                kids.insert(0, id);
            }
            let tid = aug.add(id, NodeKind::Text(String::new()));
            let pst = out[n].clone();
            let (mut st, _) = style_one(&aug, id, &el, owner, &pst, sheets, &indices, None, vw, &blooms[n]);
            match st.content.as_deref().and_then(|c| resolve_content(c, owner)) {
                Some(text) => {
                    if let NodeKind::Text(t) = &mut aug.nodes[tid].kind {
                        *t = text;
                    }
                }
                None => st.display = Display::None,
            }
            let st = Arc::new(st);
            out.push(st.clone());
            out.push(st);
        }
    }
    (Some(aug), out)
}

/// The text a `content` value makes for `owner`'s generated box; None for none / normal.
fn resolve_content(v: &str, owner: &super::dom::Element) -> Option<String> {
    let v = v.trim();
    if v.is_empty() || v == "none" || v == "normal" {
        return None;
    }
    let mut out = String::new();
    let c: Vec<char> = v.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '"' | '\'' => {
                let q = c[i];
                i += 1;
                while i < c.len() && c[i] != q {
                    if c[i] == '\\' && i + 1 < c.len() {
                        i += 1;
                        let mut hex = String::new();
                        while i < c.len() && hex.len() < 6 && c[i].is_ascii_hexdigit() {
                            hex.push(c[i]);
                            i += 1;
                        }
                        if hex.is_empty() {
                            if c[i] != '\n' {
                                out.push(c[i]);
                            }
                            i += 1;
                        } else {
                            if i < c.len() && c[i] == ' ' {
                                i += 1;
                            }
                            if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                                out.push(ch);
                            }
                        }
                        continue;
                    }
                    out.push(c[i]);
                    i += 1;
                }
                i += 1;
            }
            '/' => break, // alternative text follows
            ch if ch.is_alphabetic() || ch == '-' => {
                let st = i;
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '-' || c[i] == '_') {
                    i += 1;
                }
                let word: String = c[st..i].iter().collect::<String>().to_ascii_lowercase();
                let mut arg = String::new();
                if i < c.len() && c[i] == '(' {
                    let mut depth = 0;
                    i += 1;
                    while i < c.len() {
                        if c[i] == '(' { depth += 1; }
                        if c[i] == ')' { if depth == 0 { break; } depth -= 1; }
                        arg.push(c[i]);
                        i += 1;
                    }
                    i += 1;
                }
                match word.as_str() {
                    "attr" => {
                        let name = arg.split(|ch: char| ch == ',' || ch.is_whitespace()).next().unwrap_or("").trim().to_ascii_lowercase();
                        out.push_str(owner.attr(&name).unwrap_or(""));
                    }
                    "open-quote" => out.push('\u{201c}'),
                    "close-quote" => out.push('\u{201d}'),
                    "none" | "normal" if out.is_empty() => return None,
                    // counters and images: not drawn
                    _ => {}
                }
            }
            _ => i += 1,
        }
    }
    // private-use characters are icon-font glyphs; without the font they'd be boxes
    out.retain(|ch| !matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0x10FFFF));
    Some(out)
}

/// One element's style. `key` is the element whose id / classes / tag find the
/// candidate rules (the owner, for a generated box). With `pe_rules`, also says which
/// pseudo-elements (PE_BEFORE | PE_AFTER bits) the element's rules give it.
#[allow(clippy::too_many_arguments)]
fn style_one(
    doc: &Document,
    n: NodeId,
    e: &super::dom::Element,
    key: &super::dom::Element,
    pst: &Arc<Style>,
    sheets: &[(Arc<Stylesheet>, u8)],
    indices: &[Arc<RuleIndex>],
    pe_rules: Option<&Vec<Vec<bool>>>,
    vw: f32,
    bloom: &Bloom,
) -> (Style, u8) {
    let generated = !std::ptr::eq(e, key);
    let mut pe_mask = 0u8;
    let mut matched: Vec<(u8, u32, u32, u32, &Decl)> = vec![];
    for (si, (sheet, level)) in sheets.iter().enumerate() {
        let idx = &indices[si];
        // Each selector is filed under one name only, so these lists never share
        // one and need no merging: the cascade sorts what matches afterwards.
        // (Sorting or merging them for every element was most of the time spent
        // on pages with big stylesheets.) Two selectors of one rule can still match
        // from different lists; their declarations then go in twice, and the
        // higher specificity, sorted later, wins as it should.
        let mut lists: Vec<&[(u32, u32)]> = Vec::with_capacity(8);
        if let Some(id) = &key.id {
            if let Some(v) = idx.by_id.get(id) {
                lists.push(v);
            }
        }
        for (i, cl) in key.classes.iter().enumerate() {
            if key.classes[..i].contains(cl) {
                continue; // class="a a"
            }
            if let Some(v) = idx.by_class.get(cl) {
                lists.push(v);
            }
        }
        if let Some(v) = idx.by_tag.get(&key.tag) {
            lists.push(v);
        }
        if !idx.by_attr.is_empty() {
            for (i, (a, _)) in key.attrs.iter().enumerate() {
                if key.attrs[..i].iter().any(|(b, _)| b == a) {
                    continue;
                }
                if let Some(v) = idx.by_attr.get(a) {
                    lists.push(v);
                }
            }
        }
        if !idx.universal.is_empty() {
            lists.push(&idx.universal);
        }

        for cands in lists {
        // only the selectors filed under this element's id, classes or tag can
        // match (a rule's other selectors need a name it doesn't have)
        let mut k = 0;
        while k < cands.len() {
            let ri = cands[k].0;
            let mut end = k;
            while end < cands.len() && cands[end].0 == ri {
                end += 1;
            }
            let group = &cands[k..end];
            k = end;
            let rule = &sheet.rules[ri as usize];
            let anc = &idx.anc[ri as usize];
            let usable = |sj: u32| bloom_has(bloom, &anc[sj as usize]);
            if let Some(pr) = pe_rules {
                if pr[si][ri as usize] {
                    for &(_, sj) in group {
                        let sel = &rule.selectors[sj as usize];
                        if sel.pseudo_el != 0 && pe_mask & sel.pseudo_el == 0 && usable(sj) && selector_matches_owner(doc, n, sel) {
                            pe_mask |= sel.pseudo_el;
                        }
                    }
                }
            }
            let best = group
                .iter()
                .filter(|&&(_, sj)| usable(sj) && selector_matches(doc, n, &rule.selectors[sj as usize]))
                .map(|&(_, sj)| rule.selectors[sj as usize].specificity)
                .max();
            if let Some(spec) = best {
                // unlayered rules beat layered ones at the same level
                let spec = if rule.layered { spec } else { spec + (1 << 24) };
                for d in rule.decls.iter() {
                    let lvl = if d.important { 10 + level } else { *level };
                    matched.push((lvl, spec, (si as u32) << 20 | ri, 0, d));
                }
            }
        }
        }
    }
    let inline;
    if let Some(s) = e.attr("style").filter(|_| !generated) {
        inline = parse_declarations(s);
        for d in &inline {
            let lvl = if d.important { 20 } else { 5 };
            matched.push((lvl, u32::MAX, u32::MAX, 0, d));
        }
    }
    matched.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    let mut st = Style::inherit_from(pst);
    if !generated && e.tag == "font" {
        presentational_font(e, &mut st);
    }
    // custom properties first
    let mut vars: Option<HashMap<String, String>> = None;
    for m in &matched {
        if m.4.name.starts_with("--") {
            vars.get_or_insert_with(HashMap::new).insert(m.4.name.clone(), m.4.value.clone());
        }
    }
    if let Some(mut v) = vars {
        // a value the element already inherits needs no layer of its own
        v.retain(|k, x| pst.vars.get(k) != Some(x));
        if !v.is_empty() {
            st.vars = Arc::new(Vars::over(&pst.vars, v));
        }
    }
    let cx = Ctx { parent: pst, vw };
    for m in &matched {
        if m.4.name == "font-size" || m.4.name == "font" {
            apply(&mut st, &m.4.name, &m.4.value, &cx);
        }
    }
    // presentational attributes (align, bgcolor, width...) come between the
    // browser's own sheet and the page's
    let mut hinted = generated;
    for m in &matched {
        if !hinted && m.0 >= 1 {
            presentational(e, &mut st);
            hinted = true;
        }
        if !m.4.name.starts_with("--") && m.4.name != "font-size" {
            apply(&mut st, &m.4.name, &m.4.value, &cx);
        }
    }
    if !hinted {
        presentational(e, &mut st);
    }
    if pst.display == Display::None {
        st.display = Display::None;
    }
    (st, pe_mask)
}

/// <font color size face>: before any rule, so that em sizes inside see the size.
fn presentational_font(e: &Element, st: &mut Style) {
    if let Some(c) = e.attr("color").and_then(|c| parse_color(c, st.color)) {
        st.color = c;
    }
    if let Some(sz) = e.attr("size").and_then(|s| s.trim().parse::<i32>().ok()) {
        st.font_size = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0][(sz.clamp(1, 7) - 1) as usize];
    }
    if let Some(f) = e.attr("face").and_then(parse_family) {
        st.family = f;
    }
}

fn presentational(e: &Element, st: &mut Style) {
    if let Some(c) = e.attr("bgcolor").and_then(|c| parse_color(c, st.color)) {
        st.background = c;
    }
    if let Some(a) = e.attr("align") {
        match a.to_ascii_lowercase().as_str() {
            "center" | "middle" => st.text_align = TextAlign::Center,
            "right" => st.text_align = TextAlign::Right,
            _ => {}
        }
    }
    for (attr, is_w) in [("width", true), ("height", false)] {
        if let Some(v) = e.attr(attr) {
            if matches!(e.tag.as_str(), "img" | "svg" | "table" | "td" | "th" | "input" | "iframe" | "video" | "canvas" | "hr") {
                let v = v.trim();
                let l = if let Some(p) = v.strip_suffix('%') { p.parse().ok().map(Len::Percent) } else { v.trim_end_matches("px").parse().ok().map(Len::Px) };
                if let Some(l) = l {
                    if is_w { st.width = l } else { st.height = l }
                }
            }
        }
    }
    if matches!(e.tag.as_str(), "td" | "th" | "tr" | "tbody" | "thead" | "tfoot") {
        if matches!(e.tag.as_str(), "td" | "th") && e.attr("nowrap").is_some() {
            st.white_space = WhiteSpace::NoWrap;
        }
        if let Some(v) = e.attr("valign") {
            st.valign = match v.to_ascii_lowercase().as_str() { "top" => 2, "bottom" => 3, "middle" | "center" => 1, _ => 0 };
            st.vertical_middle = st.valign == 1;
        }
    }
    if e.tag == "table" {
        if let Some(b) = e.attr("border").and_then(|b| b.parse::<f32>().ok()) {
            if b > 0.0 {
                st.border_w = [b; 4];
                st.border_c = [Color::rgb(128, 128, 128); 4];
            }
        }
    }
    if e.attr("hidden").is_some() {
        st.display = Display::None;
    }
}

#[cfg(test)]
mod calc_tests {
    use super::*;
    #[test]
    fn calc_values() {
        let l = |s: &str| parse_len(s, 16.0, 1000.0);
        assert_eq!(l("calc(-1 * 20px)"), Some(Len::Px(-20.0)));
        assert_eq!(l("calc(100% - 20px)"), Some(Len::Calc(-20.0, 100.0)));
        assert_eq!(l("calc((64px + 4px) - 1px)"), Some(Len::Px(67.0)));
        assert_eq!(l("calc(50% / 2)"), Some(Len::Percent(25.0)));
        assert_eq!(l("calc(2 * (1em + 2px))"), Some(Len::Px(36.0)));
        assert_eq!(l("min(10px, 2em)"), Some(Len::Px(10.0)));
        assert_eq!(l("clamp(10px, 5vw, 40px)"), Some(Len::Px(40.0)));
        assert_eq!(l("calc(1.5e1px)"), Some(Len::Px(15.0)));
    }
}

#[cfg(test)]
mod generated_tests {
    use super::*;
    fn styled(html: &str, css: &str) -> (Document, Vec<Arc<Style>>) {
        let doc = crate::engine::html::parse(html);
        let sheets = vec![(Arc::new(parse_stylesheet(css, 1000.0)), 1u8)];
        let (aug, st) = compute_full(&doc, &sheets, 1000.0);
        (aug.unwrap_or(doc), st)
    }
    fn text_of(doc: &Document, styles: &[Arc<Style>], tag: &str) -> Vec<String> {
        (0..doc.nodes.len())
            .filter(|&n| doc.tag(n) == tag && styles[n].display != Display::None)
            .map(|n| doc.text_content(n))
            .collect()
    }
    #[test]
    fn content_values() {
        let e = super::super::dom::Element::new("a".into(), vec![("href".into(), "/x".into())]);
        assert_eq!(resolve_content("\"(\" attr(href) \")\"", &e).as_deref(), Some("(/x)"));
        assert_eq!(resolve_content("\"\\203A\"", &e).as_deref(), Some("\u{203a}"));
        assert_eq!(resolve_content("open-quote", &e).as_deref(), Some("\u{201c}"));
        assert_eq!(resolve_content("\"\\f015\"", &e).as_deref(), Some(""));
        assert_eq!(resolve_content("none", &e), None);
        assert_eq!(resolve_content("\"\"", &e).as_deref(), Some(""));
        assert_eq!(resolve_content("\"x\" / \"alt\"", &e).as_deref(), Some("x"));
    }
    #[test]
    fn before_and_after_boxes() {
        let (doc, st) = styled(
            r#"<p class=q>hi</p><ul><li id=a>A</li><li id=b>B</li></ul><img class=q src=x>"#,
            r#".q::before{content:"<"} .q::after{content:">"} li+li::before{content:"/"} li:first-child{color:red} .none::after{content:none}"#,
        );
        assert_eq!(text_of(&doc, &st, "::before"), vec!["<", "/"]);
        assert_eq!(text_of(&doc, &st, "::after"), vec![">"]);
        // the generated box isn't a sibling for selectors
        let a = doc.find_id("a").unwrap();
        assert_eq!(st[a].color, Color::rgb(255, 0, 0));
        let p = (0..doc.nodes.len()).find(|&n| doc.tag(n) == "p").unwrap();
        assert_eq!(doc.tag(doc.nodes[p].children[0]), "::before");
    }
    #[test]
    fn keyword_values() {
        let (doc, st) = styled(r#"<div id=a class=b><span id=c>x</span></div>"#, "#a{position:absolute;color:red} #a.b{position:initial} #c{color:blue} #a #c{color:unset}");
        let a = doc.find_id("a").unwrap();
        let c = doc.find_id("c").unwrap();
        assert_eq!(st[a].position, Position::Static);
        assert_eq!(st[c].color, Color::rgb(255, 0, 0));
    }
}
