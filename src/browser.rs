//! Browser model: Spaces, tabs, favorites, history, archive, commands.

use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::Fonts;
use crate::icons::Icon;
use crate::net::{CookieJar, Jar, Url};
use crate::page::{self, Boost, LoadKind, LoadMsg, Page, Source, Waker};
use crate::state::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tiny_skia::Pixmap;

pub type TabId = u64;

pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub home_url: Option<String>,
    pub page: Option<Page>,
    pub back: Vec<(String, f32)>,
    pub fwd: Vec<(String, f32)>,
    pub last_active: u64,
    pub favicon: Option<Arc<Pixmap>>,
}

impl Tab {
    pub fn new(id: TabId, url: &str) -> Tab {
        Tab { id, url: url.to_string(), title: String::new(), custom_title: None, home_url: None, page: None, back: vec![], fwd: vec![], last_active: now(), favicon: None }
    }
    pub fn display_title(&self) -> String {
        if let Some(c) = &self.custom_title {
            return c.clone();
        }
        if !self.title.is_empty() {
            return self.title.clone();
        }
        Url::parse(&self.url).map(|u| if u.host.is_empty() { self.url.clone() } else { u.host }).unwrap_or_else(|| self.url.clone())
    }
    pub fn loading(&self) -> bool {
        self.page.as_ref().map(|p| p.loading).unwrap_or(false)
    }
    fn to_s(&self) -> TabS {
        TabS { id: self.id, url: self.url.clone(), title: self.title.clone(), custom_title: self.custom_title.clone(), last_active: self.last_active, home_url: self.home_url.clone() }
    }
    fn from_s(s: &TabS) -> Tab {
        Tab { custom_title: s.custom_title.clone(), title: s.title.clone(), last_active: s.last_active, home_url: s.home_url.clone(), ..Tab::new(s.id, &s.url) }
    }
}

pub struct Folder {
    pub id: u64,
    pub name: String,
    pub open: bool,
    pub tabs: Vec<Tab>,
}

pub enum Entry {
    Tab(Tab),
    Folder(Folder),
}

#[derive(Clone, Copy)]
pub struct Split {
    pub a: TabId,
    pub b: TabId,
    pub ratio: f32,
    pub focus_b: bool,
}

pub struct Space {
    pub id: u64,
    pub name: String,
    pub hue: f32,
    pub dark: bool,
    pub pinned: Vec<Entry>,
    pub today: Vec<Tab>,
    pub active: Option<TabId>,
    pub jar: Jar,
    pub split: Option<Split>,
    /// Arc/Zen-style gradient: up to 3 (hue, saturation) points picked on the color wheel.
    pub colors: Vec<(f32, f32)>,
    /// 0 = soft/pastel, 1 = vivid.
    pub intensity: f32,
    /// Film-grain texture strength 0..1.
    pub grain: f32,
    /// Colour-picker harmony (picker::Harmony as u8).
    pub harmony: u8,
}

impl Space {
    pub fn colors(&self) -> Theme {
        if self.colors.is_empty() {
            return look(&[(self.hue, 0.65), (self.hue + 28.0, 0.6)], 0.5, self.dark);
        }
        look(&self.colors, self.intensity, self.dark)
    }
    pub fn points(&self) -> Vec<(f32, f32)> {
        if self.colors.is_empty() { vec![(self.hue, 0.65), (self.hue + 28.0, 0.6)] } else { self.colors.clone() }
    }
}

/// Build a full theme from wheel points, Arc/Zen style.
pub fn look(pts: &[(f32, f32)], intensity: f32, dark: bool) -> Theme {
    let i = intensity.clamp(0.0, 1.0);
    let n = pts.len().clamp(1, 3);
    let mut stops = [Color::BLACK; 3];
    for k in 0..n {
        let (h, s) = pts[k];
        stops[k] = if dark {
            Color::from_hsl(h, (s * (0.35 + 0.45 * i)).min(1.0), 0.10 + 0.13 * i - k as f32 * 0.02)
        } else {
            Color::from_hsl(h, (s * (0.55 + 0.45 * i)).min(1.0), 0.90 - 0.22 * i - k as f32 * 0.04)
        };
    }
    if n == 1 {
        let (h, s) = pts[0];
        stops[1] = if dark { Color::from_hsl(h + 25.0, s * (0.35 + 0.45 * i), 0.08 + 0.1 * i) } else { Color::from_hsl(h + 25.0, s * (0.5 + 0.45 * i), 0.84 - 0.22 * i) };
    }
    let used = n.max(2);
    let lum = (0..used).map(|k| stops[k].luminance()).sum::<f32>() / used as f32;
    let light_text = lum < 0.5;
    let (h0, s0) = pts[0];
    let text = if light_text { Color::rgb(240, 240, 246) } else { Color::rgb(28, 26, 40) };
    Theme {
        top: stops[0],
        bottom: stops[1],
        stops,
        nstops: used as u8,
        text,
        sub: text.with_alpha(0.55),
        hover: if light_text { Color::rgba(255, 255, 255, 24) } else { Color::rgba(255, 255, 255, 70) },
        active: if light_text { Color::rgba(255, 255, 255, 42) } else { Color::rgba(255, 255, 255, 175) },
        accent: if light_text { Color::from_hsl(h0, s0.max(0.55), 0.66) } else { Color::from_hsl(h0, s0.max(0.55) * 0.9, 0.46) },
        dark: light_text,
    }
}

pub const PRESETS: [(&[(f32, f32)], f32, bool); 10] = [
    (&[(255.0, 0.7), (290.0, 0.6)], 0.5, false),
    (&[(200.0, 0.8), (170.0, 0.6)], 0.55, false),
    (&[(25.0, 0.85), (340.0, 0.7)], 0.55, false),
    (&[(95.0, 0.6), (150.0, 0.6)], 0.45, false),
    (&[(45.0, 0.9), (15.0, 0.8), (330.0, 0.6)], 0.6, false),
    (&[(320.0, 0.7), (260.0, 0.7), (200.0, 0.7)], 0.5, false),
    (&[(230.0, 0.5), (260.0, 0.5)], 0.6, true),
    (&[(160.0, 0.6), (200.0, 0.5)], 0.6, true),
    (&[(10.0, 0.7), (340.0, 0.6)], 0.5, true),
    (&[(0.0, 0.0), (0.0, 0.0)], 0.5, false),
];

#[derive(Clone, Copy)]
pub struct Theme {
    pub top: Color,
    pub bottom: Color,
    pub stops: [Color; 3],
    pub nstops: u8,
    pub text: Color,
    pub sub: Color,
    pub hover: Color,
    pub active: Color,
    pub accent: Color,
    pub dark: bool,
}

pub fn theme(hue: f32, dark: bool) -> Theme {
    look(&[(hue, 0.65), (hue + 28.0, 0.6)], 0.5, dark)
}

pub const HUES: [f32; 10] = [255.0, 210.0, 180.0, 150.0, 95.0, 45.0, 25.0, 350.0, 320.0, 285.0];

// ---------------- editing ----------------
#[derive(Clone, Default)]
pub struct LineEdit {
    pub text: String,
    pub cursor: usize, // char index
    pub select_all: bool,
}

impl LineEdit {
    pub fn new(s: &str) -> LineEdit {
        LineEdit { text: s.to_string(), cursor: s.chars().count(), select_all: !s.is_empty() }
    }
    fn byte(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.text.len())
    }
    pub fn insert(&mut self, s: &str) {
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        let b = self.byte(self.cursor);
        self.text.insert_str(b, &s);
        self.cursor += s.chars().count();
    }
    /// Returns true if handled.
    pub fn key(&mut self, k: &K, m: Mods, clip: &mut Option<arboard::Clipboard>) -> bool {
        match k {
            K::Back => {
                if self.select_all {
                    self.text.clear();
                    self.cursor = 0;
                    self.select_all = false;
                } else if m.primary() || m.alt {
                    // delete word
                    let chars: Vec<char> = self.text.chars().collect();
                    let mut i = self.cursor;
                    while i > 0 && chars[i - 1].is_whitespace() {
                        i -= 1;
                    }
                    while i > 0 && !chars[i - 1].is_whitespace() && chars[i - 1] != '/' && chars[i - 1] != '.' {
                        i -= 1;
                    }
                    let (a, b) = (self.byte(i), self.byte(self.cursor));
                    self.text.replace_range(a..b, "");
                    self.cursor = i;
                } else if self.cursor > 0 {
                    let (a, b) = (self.byte(self.cursor - 1), self.byte(self.cursor));
                    self.text.replace_range(a..b, "");
                    self.cursor -= 1;
                }
            }
            K::Del => {
                if self.select_all {
                    self.text.clear();
                    self.cursor = 0;
                    self.select_all = false;
                } else if self.cursor < self.text.chars().count() {
                    let (a, b) = (self.byte(self.cursor), self.byte(self.cursor + 1));
                    self.text.replace_range(a..b, "");
                }
            }
            K::Left => {
                if self.select_all {
                    self.cursor = 0;
                } else {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                self.select_all = false;
            }
            K::Right => {
                if self.select_all {
                    self.cursor = self.text.chars().count();
                } else {
                    self.cursor = (self.cursor + 1).min(self.text.chars().count());
                }
                self.select_all = false;
            }
            K::Home => {
                self.cursor = 0;
                self.select_all = false;
            }
            K::End => {
                self.cursor = self.text.chars().count();
                self.select_all = false;
            }
            K::Char('a') if m.primary() => self.select_all = true,
            K::Char('c') if m.primary() => {
                if let Some(c) = clip {
                    let _ = c.set_text(self.text.clone());
                }
            }
            K::Char('x') if m.primary() => {
                if let Some(c) = clip {
                    let _ = c.set_text(self.text.clone());
                }
                self.text.clear();
                self.cursor = 0;
                self.select_all = false;
            }
            K::Char('v') if m.primary() => {
                if let Some(c) = clip {
                    if let Ok(t) = c.get_text() {
                        let t = t.replace('\n', " ");
                        self.insert(&t);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

// ---------------- input events ----------------
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}
impl Mods {
    pub fn primary(&self) -> bool {
        self.ctrl || self.meta
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    Enter,
    Esc,
    Back,
    Del,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PgUp,
    PgDn,
    Space,
    F5,
    F6,
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Btn {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug)]
pub enum Ev {
    Move(f32, f32),
    Down(Btn, f32, f32),
    Up(Btn, f32, f32),
    Wheel(f32, f32),
    Key(K, Mods),
    Text(String),
    /// A key was released (only sent for keys a game cares about).
    KeyUp(K),
    Leave,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CursorKind {
    Default,
    Pointer,
    Text,
    ResizeH,
    Grab,
}

/// The Library rail, like Arc's: icon, label, page.
pub const LIB_SECTIONS: [(crate::icons::Icon, &str, &str); 6] = [
    (crate::icons::Icon::Image, "Media", "drift://library/media"),
    (crate::icons::Icon::Download, "Downloads", "drift://library/downloads"),
    (crate::icons::Icon::Boost, "Boosts", "drift://library/boosts"),
    (crate::icons::Icon::Space, "Spaces", "drift://library/spaces"),
    (crate::icons::Icon::Archive, "History", "drift://library/archive"),
    (crate::icons::Icon::Edit, "Notes", "drift://library/notes"),
];

/// (key, name, query prefix)
pub const SEARCH_ENGINES: &[(&str, &str, &str)] = &[
    ("duckduckgo", "DuckDuckGo", "https://html.duckduckgo.com/html/?q="),
    ("google", "Google", "https://www.google.com/search?q="),
    ("bing", "Bing", "https://www.bing.com/search?q="),
    ("brave", "Brave Search", "https://search.brave.com/search?q="),
    ("startpage", "Startpage", "https://www.startpage.com/do/search?query="),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q="),
];

/// Logos for SEARCH_ENGINES, in the same order (SVG Logos and Simple Icons, both CC0;
/// the marks belong to their owners and only identify each service).
pub const ENGINE_ICONS: [&[u8]; 6] = [
    include_bytes!("../assets/engines/duckduckgo.png"),
    include_bytes!("../assets/engines/google.png"),
    include_bytes!("../assets/engines/bing.png"),
    include_bytes!("../assets/engines/brave.png"),
    include_bytes!("../assets/engines/startpage.png"),
    include_bytes!("../assets/engines/ecosia.png"),
];

/// The decoded logo of search engine `i`.
pub fn engine_icon(i: usize) -> Option<&'static tiny_skia::Pixmap> {
    static ICONS: std::sync::OnceLock<Vec<Option<tiny_skia::Pixmap>>> = std::sync::OnceLock::new();
    ICONS.get_or_init(|| ENGINE_ICONS.iter().map(|d| tiny_skia::Pixmap::decode_png(d).ok()).collect()).get(i).and_then(|p| p.as_ref())
}

pub enum Req {
    Close,
    Minimize,
    Maximize,
    Drag,
    Resize(u8), // 0=E 1=W 2=N 3=S 4=NE 5=NW 6=SE 7=SW
    OpenLittle(u64),
    CloseLittle(u64),
    LittleDrag(u64),
    LittleResize(u64, u8),
    LittleOnTop(u64, bool),
    LittleTitle(u64, String),
    /// Make sure the main window exists (Little Drift may run on its own).
    ShowMain,
    Title(String),
    Fullscreen(bool),
}

// ---------------- overlays ----------------
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    NewTab,
    NewNote,
    NewSpace,
    NextSpace,
    PrevSpace,
    RenameSpace,
    SpaceTheme,
    ToggleDark,
    DeleteSpace,
    ToggleSidebar,
    PinTab,
    Favorite,
    CloseTab,
    ClearToday,
    Duplicate,
    CopyUrl,
    Settings,
    Reload,
    Back,
    Forward,
    SplitView,
    CloseSplit,
    LittleArc,
    Boost,
    Zap,
    Night,
    Reader,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Capture,
    CaptureFull,
    Find,
    Library,
    NewFolder,
    RenameTab,
    Shortcuts,
    About,
    ArchiveAfter,
    Route,
    ReopenArchived,
    Welcome,
    ResetPinned,
    EditUrl,
    NewBoost,
    Downloads,
    Quit,
}

pub fn cmd_info(c: Cmd) -> (&'static str, &'static str, Icon) {
    match c {
        Cmd::NewTab => ("New Tab", "Ctrl+T", Icon::Plus),
        Cmd::NewBoost => ("New Boost…", "", Icon::Boost),
        Cmd::NewNote => ("New Note", "Ctrl+Shift+N", Icon::Edit),
        Cmd::NewSpace => ("New Space", "", Icon::Space),
        Cmd::NextSpace => ("Next Space", "Ctrl+Alt+→", Icon::Forward),
        Cmd::PrevSpace => ("Previous Space", "Ctrl+Alt+←", Icon::Back),
        Cmd::RenameSpace => ("Rename Space", "", Icon::Edit),
        Cmd::SpaceTheme => ("Edit Space Theme", "", Icon::Palette),
        Cmd::ToggleDark => ("Toggle Dark Space", "", Icon::Moon),
        Cmd::DeleteSpace => ("Delete Space", "", Icon::Trash),
        Cmd::ToggleSidebar => ("Toggle Sidebar", "Ctrl+S", Icon::Sidebar),
        Cmd::PinTab => ("Pin / Unpin Tab", "Ctrl+D", Icon::Pin),
        Cmd::Favorite => ("Add to Favorites", "", Icon::Star),
        Cmd::CloseTab => ("Close Tab", "Ctrl+W", Icon::Close),
        Cmd::ClearToday => ("Clear Today's Tabs", "Ctrl+Shift+K", Icon::ArrowDown),
        Cmd::Duplicate => ("Duplicate Tab", "", Icon::Duplicate),
        Cmd::CopyUrl => ("Copy URL", "Ctrl+Shift+C", Icon::Link),
        Cmd::Reload => ("Reload Page", "Ctrl+R", Icon::Reload),
        Cmd::Back => ("Go Back", "Alt+←", Icon::Back),
        Cmd::Forward => ("Go Forward", "Alt+→", Icon::Forward),
        Cmd::SplitView => ("Add Split View", "Ctrl+Shift+=", Icon::Split),
        Cmd::CloseSplit => ("Close Split View", "Ctrl+Shift+-", Icon::Split),
        Cmd::LittleArc => ("New Little Drift Window", "Ctrl+Alt+N", Icon::Little),
        Cmd::Boost => ("Boost This Site", "Ctrl+Shift+B", Icon::Boost),
        Cmd::Zap => ("Zap Elements", "", Icon::Zap),
        Cmd::Night => ("Toggle Night Boost", "", Icon::Moon),
        Cmd::Reader => ("Toggle Reader Mode", "Ctrl+Shift+R", Icon::Reader),
        Cmd::ZoomIn => ("Zoom In", "Ctrl+=", Icon::ZoomIn),
        Cmd::ZoomOut => ("Zoom Out", "Ctrl+-", Icon::ZoomOut),
        Cmd::ZoomReset => ("Actual Size", "Ctrl+0", Icon::Search),
        Cmd::Capture => ("Capture Visible Page", "Ctrl+Shift+2", Icon::Camera),
        Cmd::CaptureFull => ("Capture Full Page", "", Icon::Camera),
        Cmd::Find => ("Find in Page", "Ctrl+F", Icon::Search),
        Cmd::Library => ("Open Library", "Ctrl+Y", Icon::Library),
        Cmd::NewFolder => ("New Folder", "", Icon::Folder),
        Cmd::RenameTab => ("Rename Tab", "", Icon::Edit),
        Cmd::Shortcuts => ("Keyboard Shortcuts", "Ctrl+/", Icon::Keyboard),
        Cmd::About => ("About Drift", "", Icon::Info),
        Cmd::Settings => ("Settings", "Ctrl+,", Icon::Cog),
        Cmd::ArchiveAfter => ("Change Auto-Archive Time", "", Icon::Archive),
        Cmd::Route => ("Always Open This Site in This Space", "", Icon::Route),
        Cmd::ReopenArchived => ("Reopen Last Archived Tab", "Ctrl+Shift+T", Icon::Clock),
        Cmd::Welcome => ("Welcome Tour", "", Icon::Info),
        Cmd::ResetPinned => ("Go Back to Pinned URL", "", Icon::Pin),
        Cmd::EditUrl => ("Edit URL", "Ctrl+L", Icon::Link),
        Cmd::Downloads => ("Downloads", "Ctrl+Shift+Y", Icon::Download),
        Cmd::Quit => ("Quit Drift", "Ctrl+Q", Icon::Close),
    }
}

pub const ALL_CMDS: &[Cmd] = &[
    Cmd::NewTab, Cmd::NewNote, Cmd::NewBoost, Cmd::EditUrl, Cmd::SplitView, Cmd::CloseSplit, Cmd::LittleArc, Cmd::Boost, Cmd::Zap, Cmd::Night, Cmd::Reader,
    Cmd::Capture, Cmd::CaptureFull, Cmd::Find, Cmd::PinTab, Cmd::Favorite, Cmd::Duplicate, Cmd::CopyUrl, Cmd::RenameTab,
    Cmd::CloseTab, Cmd::ReopenArchived, Cmd::ClearToday, Cmd::NewFolder, Cmd::NewSpace, Cmd::RenameSpace, Cmd::SpaceTheme,
    Cmd::ToggleDark, Cmd::NextSpace, Cmd::PrevSpace, Cmd::DeleteSpace, Cmd::Route, Cmd::ToggleSidebar, Cmd::Library,
    Cmd::ArchiveAfter, Cmd::ZoomIn, Cmd::ZoomOut, Cmd::ZoomReset, Cmd::Reload, Cmd::Back, Cmd::Forward, Cmd::ResetPinned,
    Cmd::Settings, Cmd::Shortcuts, Cmd::Welcome, Cmd::About, Cmd::Downloads, Cmd::Quit,
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TabOp {
    Pin,
    Unpin,
    Rename,
    Duplicate,
    Favorite,
    Unfavorite,
    CopyUrl,
    Close,
    Split,
    MoveToSpace(usize),
    ResetPinned,
    Little,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(String),
    OpenNewTab(String),
    OpenSplit(String),
    Switch(TabId),
    SplitWith(TabId),
    Cmd(Cmd),
    Tab(TabId, TabOp),
    Peek(String),
    CopyText(String),
    SpaceGo(usize),
    FolderRename(u64),
    FolderDelete(u64),
    SelectOption(usize, String),
    LittleLink(String),
    None,
}

pub struct CmdResult {
    pub icon: Icon,
    pub title: String,
    pub sub: String,
    pub hint: String,
    pub action: Action,
    pub favicon: Option<Arc<Pixmap>>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum CmdMode {
    NewTab,
    EditUrl,
    Split,
}

pub struct CmdBar {
    pub edit: LineEdit,
    pub mode: CmdMode,
    pub sel: usize,
    pub results: Vec<CmdResult>,
    pub opened: Instant,
}

pub struct MenuItem {
    pub label: String,
    pub hint: String,
    pub icon: Option<Icon>,
    pub action: Action,
}

pub struct Menu {
    pub x: f32,
    pub y: f32,
    pub items: Vec<MenuItem>, // label "-" = separator
    pub hover: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RenameTarget {
    Tab(TabId),
    Space(usize),
    Folder(u64),
}

pub struct Rename {
    pub target: RenameTarget,
    pub edit: LineEdit,
}

pub struct Peek {
    pub page: Page,
    pub opened: Instant,
    pub back: Vec<String>,
}

pub struct Little {
    pub wid: u64,
    pub page: Page,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub hits: Vec<(R, LHit)>,
    pub mouse: (f32, f32),
    pub hover_link: Option<String>,
    pub back: Vec<String>,
    pub fwd: Vec<String>,
    /// Address bar being edited (Little Arc opens with it focused).
    pub edit: Option<LineEdit>,
    /// Float above other windows.
    pub on_top: bool,
    pub flash: Option<(String, Instant)>,
}

/// Clickable regions of a Little Drift window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LHit {
    Close,
    Back,
    Fwd,
    Reload,
    Url,
    Copy,
    Pin,
    Promote,
    Drag,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DropTarget {
    Fav(usize),
    Pinned(usize),
    Folder(u64, usize),
    Today(usize),
    Space(usize),
    /// The left (true) or right edge of the open page: make a Split View
    SplitSide(bool),
}

pub struct Drag {
    pub tab: TabId,
    pub start: (f32, f32),
    pub active: bool,
    pub drop: Option<DropTarget>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Setup(crate::setup::SH),
    Pick(crate::picker::PickTarget, crate::picker::PH),
    Perm(crate::permui::PermHit),
    WinClose,
    WinMin,
    WinMax,
    Back,
    Fwd,
    Reload,
    ToggleSidebar,
    UrlPill,
    Fav(TabId),
    Tab(TabId),
    TabClose(TabId),
    Folder(u64),
    NewTab,
    Clear,
    Space(usize),
    AddSpace,
    Library,
    /// A section of the Library rail (see LIB_SECTIONS), and its back arrow.
    LibItem(usize),
    LibSpace(usize),
    NoteBody,
    NoteTitle,
    NoteText,
    NoteDone,
    NoteDelete,
    LibBack,
    LibSearch,
    LibFilter,
    LibNewNote,
    LibNote(u64),
    LibOpen(String),
    LibFile(String),
    LibTheme,
    LibSpaceTheme(usize),
    LibSpaceTab(usize, TabId),
    SpaceTitle,
    SidebarEdge,
    DragArea,
    PeekExpand,
    PeekClose,
    PeekBack,
    MenuItem(usize),
    /// The ··· button at the top of the sidebar
    MainMenu,
    /// The zoom row of the main menu: -1 out, 0 reset, 1 in
    MenuZoom(i8),
    CmdRow(usize),
    Swatch(usize),
    ThemeDark,
    BoostToggle(u8),
    BoostClose,
    FindClose,
    FindNext,
    FindPrev,
    SplitDivider,
    Pane(bool),
    Page,
    Overlay,
    ZapDone,
    BoostPill,
    ThemeClose,
    ThemeWheel,
    ThemeSlider(u8),
    ThemeDots(bool),
    ThemeMode(bool),
    ThemePreset(usize),
    BoostHue(i16),
    /// Colour wheel for boosts (true = in the New Boost editor).
    BoostWheel(bool),
    BoostAmt,
    NewBoostSite,
    NewBoostCode,
    NewBoostHue(i16),
    NewBoostAmt,
    NewBoostFont(u8),
    NewBoostSnippet(usize),
    NewBoostSave,
    NewBoostCancel,
}

pub struct Row {
    pub r: R,
    pub before: DropTarget,
    pub after: DropTarget,
    pub into: Option<DropTarget>,
}

pub struct Browser {
    pub fonts: Rc<Fonts>,
    pub spaces: Vec<Space>,
    pub active_space: usize,
    pub favorites: Vec<Tab>,
    /// The first-run walkthrough, while it is showing.
    pub setup: Option<crate::setup::Setup>,
    /// Drift Fishing, created the first time drift://fishing is shown.
    pub fishing: Option<crate::fishing::Game>,
    /// Where the game was drawn this frame (tab and pane rect).
    pub fish_at: Option<(TabId, R)>,
    /// The drift://fishing URL whose ?from=&err= context the game holds.
    pub fish_url: String,
    pub fish_grab: bool,
    /// While a click inside an iframe is handled: the frame it's in (see Page::frame_at).
    pub frame_path: Vec<usize>,
    pub fish_keys: Vec<K>,
    pub setup_done: bool,
    pub history: Vec<HistS>,
    pub archive: Vec<ArchS>,
    pub downloads: Vec<DownloadS>,
    pub boosts: HashMap<String, BoostS>,
    pub routes: Vec<(String, u64)>,
    pub archive_hours: u64,
    /// Search engine key from SEARCH_ENGINES.
    pub search: String,
    /// Links from other apps (sign-ins, "open in browser") open in Little Drift.
    pub external_little: bool,
    /// Saved engine for web pages ("servo" or "drift"); used from the next launch.
    pub engine_pref: String,
    /// Never write tabs and settings back to the profile (headless test runs).
    pub read_only: bool,
    pub sidebar_w: f32,
    pub sidebar_visible: bool,
    pub sidebar_reveal: f32,
    /// Where the system puts its window buttons
    pub win_btns: crate::platform::ButtonLayout,
    /// How far the top-right window buttons are revealed (0..1)
    pub btn_reveal: f32,
    /// KDE Breeze-style window buttons
    pub kde_btns: bool,
    /// Whether the main window is maximised (KDE shows restore as a diamond)
    pub maximized: bool,
    /// Seconds since the previous frame, for animations that follow the clock
    pub dt: f32,
    pub last_paint: Option<std::time::Instant>,
    /// The floating sidebar's shadow, gradient and grain, drawn once per size and theme
    pub side_cache: Option<((u32, u32, [Color; 3], u8, u32, u32), Pixmap)>,
    /// The sidebar shows the Library rail: which section is open, and the tab that
    /// was active before the Library opened.
    pub library: Option<usize>,
    pub lib_prev: Option<TabId>,
    /// The slide between the tabs (0) and the Library (1) in the sidebar.
    pub lib_search: LineEdit,
    pub lib_search_on: bool,
    pub lib_scroll: f32,
    pub lib_max_scroll: f32,
    pub lib_hscroll: f32,
    pub lib_hmax: f32,
    pub lib_filter: usize,
    pub lib_last: usize,
    pub lib_saved_w: Option<f32>,
    pub site_icons: std::cell::RefCell<std::collections::HashMap<String, Option<Arc<Pixmap>>>>,
    pub site_icon_src: std::collections::HashMap<String, Arc<Pixmap>>,
    pub lib_thumbs: std::collections::HashMap<String, Option<Arc<Pixmap>>>,
    pub sidebar_scroll: f32,
    pub next_id: u64,
    pub cmd: Option<CmdBar>,
    pub find: Option<LineEdit>,
    pub menu: Option<Menu>,
    pub peek: Option<Peek>,
    pub rename: Option<Rename>,
    pub theme_picker: bool,
    pub boost_panel: bool,
    pub zap_mode: bool,
    pub zap_hover: Option<R>,
    pub drag: Option<Drag>,
    pub toast: Option<(String, Instant)>,
    pub hits: Vec<(R, Hit)>,
    pub rows: Vec<Row>,
    pub mouse: (f32, f32),
    pub hover: Option<Hit>,
    pub hover_link: Option<String>,
    pub mouse_down: Option<(Btn, f32, f32, Instant)>,
    pub last_click: Option<(f32, f32, Instant)>,
    pub resizing_sidebar: bool,
    pub resizing_split: bool,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub tx: Sender<LoadMsg>,
    pub rx: Receiver<LoadMsg>,
    pub waker: Waker,
    pub requests: Vec<Req>,
    pub little: Vec<Little>,
    pub dirty_state: bool,
    pub last_save: Instant,
    pub cursor: CursorKind,
    pub clipboard: Option<arboard::Clipboard>,
    pub page_pm: Option<Pixmap>,
    pub page_pm2: Option<Pixmap>,
    pub started: Instant,
    pub decorations: bool,
    pub select_popup: Option<(usize, R, Vec<String>)>,
    pub mods: Mods,
    pub theme_drag: Option<ThemeDrag>,
    pub boost_editor: Option<crate::boostedit::BoostEditor>,
    pub user_notes: Vec<crate::notes::Note>,
    pub note_editor: Option<crate::notes::NoteEditor>,
    /// Waiting permission requests; the first one for the visible page is shown.
    pub perm_prompts: Vec<crate::permui::PermPrompt>,
    /// Site Settings popover open (from the address bar).
    pub site_panel: bool,
    /// A site setting that only applies on reload (JavaScript, images, cookies) changed.
    pub site_reload: bool,
    /// Confirmation shown at the top of drift://settings after a change.
    pub settings_note: String,
    /// In-window notifications from sites: (host, title, body, shown at).
    pub notes: Vec<(String, String, String, Instant)>,
    /// A page is fullscreen; remembers whether the sidebar was showing.
    pub page_fullscreen: Option<bool>,
    pub boost_amt_track: (f32, f32),
    pub boost_wheel_geom: (f32, f32, f32),
    pub boost_ed_wheel: (f32, f32, f32),
    pub tint_wheel_cache: Option<(u32, Pixmap)>,
    /// Last painted geometry of each colour picker (theme, boost panel, boost editor).
    pub pick_geoms: [Option<crate::picker::Geom>; 3],
    pub wheel_cache: Option<(u32, bool, f32, Pixmap)>,
    pub grain_tile: Option<Pixmap>,
    /// The window background, rendered once per size and theme.
    pub bg_cache: Option<((u32, u32, [Color; 3], u8, u32), Pixmap)>,
    /// http(s) pages go to the system web engine (off in --headless, or with DRIFT_ENGINE=drift).
    pub web_engine: bool,
    /// Commands for web views, drained by the app.
    pub web_cmds: Vec<(u64, crate::webtab::WebCmd)>,
    /// Where web views go this frame, filled while painting.
    pub web_slots: Vec<crate::webtab::WebSlot>,
    /// The latest picture of each web page (device pixels), from Servo.
    pub web_frames: std::collections::HashMap<u64, std::sync::Arc<Pixmap>>,
    /// The web page that has the keyboard.
    pub web_focus: Option<u64>,
    /// The web page a mouse button went down in (it gets the release too).
    pub web_press: Option<u64>,
    /// What the web page under the mouse asks for: the pointer and the link.
    pub web_cursor: CursorKind,
    pub web_hover: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ThemeDrag {
    Pick(crate::picker::PickTarget, crate::picker::PickDrag),
    Dot(usize),
    Slider(u8),
    /// New Boost editor colour strength.
    BoostAmt,
    /// Boost panel colour strength (track x, width).
    PanelAmt(f32, f32),
    TintWheel(bool),
}

impl Browser {
    pub fn new(waker: Waker, decorations: bool) -> Browser {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut b = Browser {
            fonts: Rc::new(Fonts::load()),
            spaces: vec![],
            active_space: 0,
            favorites: vec![],
            setup: None,
            fishing: None,
            fish_at: None,
            fish_url: String::new(),
            fish_grab: false,
            frame_path: vec![],
            fish_keys: vec![],
            setup_done: true,
            history: vec![],
            archive: vec![],
            downloads: vec![],
            boosts: HashMap::new(),
            routes: vec![],
            archive_hours: 12,
            search: "duckduckgo".into(),
            external_little: true,
            engine_pref: String::new(),
            read_only: false,
            sidebar_w: 248.0,
            sidebar_visible: true,
            sidebar_reveal: 0.0,
            win_btns: crate::platform::button_layout(),
            btn_reveal: 0.0,
            kde_btns: crate::platform::kde(),
            maximized: false,
            dt: 1.0 / 60.0,
            last_paint: None,
            side_cache: None,
            library: None,
            lib_search: LineEdit::new(""),
            lib_search_on: false,
            lib_scroll: 0.0,
            lib_max_scroll: 0.0,
            lib_hscroll: 0.0,
            lib_hmax: 0.0,
            lib_filter: 0,
            lib_last: 0,
            lib_saved_w: None,
            site_icons: Default::default(),
            site_icon_src: Default::default(),
            lib_thumbs: Default::default(),
            lib_prev: None,
            sidebar_scroll: 0.0,
            next_id: 100,
            cmd: None,
            find: None,
            menu: None,
            peek: None,
            rename: None,
            theme_picker: false,
            boost_panel: false,
            zap_mode: false,
            zap_hover: None,
            drag: None,
            toast: None,
            hits: vec![],
            rows: vec![],
            mouse: (0.0, 0.0),
            hover: None,
            hover_link: None,
            mouse_down: None,
            last_click: None,
            resizing_sidebar: false,
            resizing_split: false,
            w: 1280.0,
            h: 800.0,
            scale: 1.0,
            tx,
            rx,
            waker,
            requests: vec![],
            little: vec![],
            dirty_state: false,
            last_save: Instant::now(),
            cursor: CursorKind::Default,
            clipboard: arboard::Clipboard::new().ok(),
            page_pm: None,
            page_pm2: None,
            started: Instant::now(),
            decorations,
            select_popup: None,
            mods: Mods::default(),
            theme_drag: None,
            user_notes: crate::notes::load_notes(),
            note_editor: None,
            boost_editor: None,
            perm_prompts: vec![],
            site_panel: false,
            site_reload: false,
            settings_note: String::new(),
            notes: vec![],
            page_fullscreen: None,
            boost_amt_track: (0.0, 1.0),
            boost_wheel_geom: (0.0, 0.0, 1.0),
            boost_ed_wheel: (0.0, 0.0, 1.0),
            tint_wheel_cache: None,
            pick_geoms: [None; 3],
            wheel_cache: None,
            grain_tile: None,
            bg_cache: None,
            web_engine: false,
            web_cmds: vec![],
            web_slots: vec![],
            web_frames: Default::default(),
            web_focus: None,
            web_press: None,
            web_cursor: CursorKind::Default,
            web_hover: None,
        };
        if !b.load_state() {
            b.first_run();
            b.setup_done = false;
        }
        if !b.setup_done {
            b.start_setup();
        }
        b.auto_archive();
        b
    }

    pub fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn first_run(&mut self) {
        let jar = || Arc::new(Mutex::new(CookieJar::default()));
        let mut personal = Space { id: 1, name: "Personal".into(), hue: 255.0, dark: false, pinned: vec![], today: vec![], active: None, jar: jar(), split: None, colors: vec![], intensity: 0.5, grain: 0.0, harmony: 0 };
        let t1 = Tab { title: "Welcome to Drift".into(), ..Tab::new(self.id(), "drift://welcome") };
        let t2 = Tab { title: "Shortcuts".into(), ..Tab::new(self.id(), "drift://shortcuts") };
        let mut f = Tab::new(self.id(), "https://pypi.org/");
        f.title = "PyPI".into();
        f.home_url = Some(f.url.clone());
        let mut lib = Tab::new(self.id(), "drift://library");
        lib.title = "Library".into();
        lib.home_url = Some(lib.url.clone());
        personal.pinned.push(Entry::Tab(lib));
        let fid = self.id();
        let mut wiki = Tab::new(self.id(), "https://en.wikipedia.org/wiki/Web_browser");
        wiki.title = "Web browser - Wikipedia".into();
        wiki.home_url = Some(wiki.url.clone());
        personal.pinned.push(Entry::Folder(Folder { id: fid, name: "Reading".into(), open: true, tabs: vec![wiki] }));
        personal.active = Some(t1.id);
        personal.today.push(t1);
        personal.today.push(t2);
        let work = Space { id: 2, name: "Work".into(), hue: 150.0, dark: false, pinned: vec![], today: vec![], active: None, jar: jar(), split: None, colors: vec![], intensity: 0.5, grain: 0.0, harmony: 0 };
        let mut about = Tab::new(self.id(), "drift://about");
        about.title = "About Drift".into();
        let fav2 = Tab { title: "Hacker News".into(), home_url: Some("https://news.ycombinator.com/".into()), ..Tab::new(self.id(), "https://news.ycombinator.com/") };
        let fav3 = Tab { title: "DuckDuckGo".into(), home_url: Some("https://html.duckduckgo.com/html/".into()), ..Tab::new(self.id(), "https://html.duckduckgo.com/html/") };
        self.favorites = vec![f, fav2, fav3, about];
        self.spaces = vec![personal, work];
        self.dirty_state = true;
    }

    // ---------- persistence ----------
    fn state_path() -> std::path::PathBuf {
        data_dir().join("state.json")
    }

    fn load_state(&mut self) -> bool {
        let Ok(data) = std::fs::read_to_string(Self::state_path()) else { return false };
        let Ok(s) = serde_json::from_str::<StateS>(&data) else { return false };
        if s.spaces.is_empty() {
            return false;
        }
        self.spaces = s
            .spaces
            .iter()
            .map(|sp| Space {
                id: sp.id,
                name: sp.name.clone(),
                hue: sp.hue,
                dark: sp.dark,
                colors: sp.colors.clone(),
                intensity: sp.intensity,
                grain: sp.grain,
                harmony: sp.harmony,
                pinned: sp
                    .pinned
                    .iter()
                    .map(|e| match e {
                        EntryS::Tab(t) => Entry::Tab(Tab::from_s(t)),
                        EntryS::Folder { id, name, open, tabs } => Entry::Folder(Folder { id: *id, name: name.clone(), open: *open, tabs: tabs.iter().map(Tab::from_s).collect() }),
                    })
                    .collect(),
                today: sp.today.iter().map(Tab::from_s).collect(),
                active: sp.active,
                jar: Arc::new(Mutex::new(CookieJar { cookies: sp.cookies.clone() })),
                split: None,
            })
            .collect();
        self.favorites = s.favorites.iter().map(Tab::from_s).collect();
        self.active_space = s.active_space.min(self.spaces.len() - 1);
        self.history = s.history;
        self.archive = s.archive;
        self.downloads = s.downloads;
        self.boosts = s.boosts;
        self.routes = s.routes;
        self.archive_hours = s.archive_hours;
        self.external_little = s.external_little;
        self.engine_pref = s.engine.clone();
        self.setup_done = s.setup_done;
        if SEARCH_ENGINES.iter().any(|e| e.0 == s.search) {
            self.search = s.search;
        }
        self.sidebar_w = s.sidebar_w.clamp(180.0, 420.0);
        self.sidebar_visible = s.sidebar_visible;
        self.next_id = s.next_id.max(1000);
        true
    }

    pub fn save_state(&mut self) {
        if self.read_only {
            self.dirty_state = false;
            return;
        }
        let ts = |t: &Tab| t.to_s();
        let s = StateS {
            spaces: self
                .spaces
                .iter()
                .map(|sp| SpaceS {
                    id: sp.id,
                    name: sp.name.clone(),
                    hue: sp.hue,
                    dark: sp.dark,
                    pinned: sp
                        .pinned
                        .iter()
                        .map(|e| match e {
                            Entry::Tab(t) => EntryS::Tab(ts(t)),
                            Entry::Folder(f) => EntryS::Folder { id: f.id, name: f.name.clone(), open: f.open, tabs: f.tabs.iter().map(ts).collect() },
                        })
                        .collect(),
                    today: sp.today.iter().map(ts).collect(),
                    active: sp.active,
                    colors: sp.colors.clone(),
                    intensity: sp.intensity,
                    grain: sp.grain,
                    harmony: sp.harmony,
                    cookies: sp.jar.lock().map(|j| j.cookies.clone()).unwrap_or_default(),
                })
                .collect(),
            favorites: self.favorites.iter().map(ts).collect(),
            active_space: self.active_space,
            history: self.history.clone(),
            archive: self.archive.clone(),
            downloads: self.downloads.clone(),
            boosts: self.boosts.clone(),
            routes: self.routes.clone(),
            archive_hours: self.archive_hours,
            sidebar_w: self.lib_saved_w.unwrap_or(self.sidebar_w),
            sidebar_visible: self.sidebar_visible,
            next_id: self.next_id,
            search: self.search.clone(),
            setup_done: self.setup_done,
            external_little: self.external_little,
            engine: self.engine_pref.clone(),
        };
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(j) = serde_json::to_string_pretty(&s) {
            let tmp = Self::state_path().with_extension("tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(tmp, Self::state_path());
            }
        }
        self.dirty_state = false;
        self.last_save = Instant::now();
    }

    pub fn maybe_save(&mut self) {
        if self.dirty_state && self.last_save.elapsed().as_secs_f32() > 2.0 {
            self.save_state();
        }
    }

    // ---------- archive ----------
    pub fn auto_archive(&mut self) {
        if self.archive_hours == 0 {
            return; // "Never"
        }
        let cutoff = now().saturating_sub(self.archive_hours * 3600);
        for si in 0..self.spaces.len() {
            let active = self.spaces[si].active;
            let mut keep = vec![];
            let today = std::mem::take(&mut self.spaces[si].today);
            for t in today {
                if t.last_active < cutoff && Some(t.id) != active {
                    self.archive.insert(0, ArchS { url: t.url.clone(), title: t.display_title(), time: now(), space: self.spaces[si].name.clone() });
                } else {
                    keep.push(t);
                }
            }
            self.spaces[si].today = keep;
        }
        self.archive.truncate(500);
    }

    // ---------- tab lookup ----------
    pub fn space(&self) -> &Space {
        &self.spaces[self.active_space]
    }
    pub fn space_mut(&mut self) -> &mut Space {
        &mut self.spaces[self.active_space]
    }
    pub fn theme(&self) -> Theme {
        self.space().colors()
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        if let Some(t) = self.favorites.iter().find(|t| t.id == id) {
            return Some(t);
        }
        for s in &self.spaces {
            for e in &s.pinned {
                match e {
                    Entry::Tab(t) if t.id == id => return Some(t),
                    Entry::Folder(f) => {
                        if let Some(t) = f.tabs.iter().find(|t| t.id == id) {
                            return Some(t);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(t) = s.today.iter().find(|t| t.id == id) {
                return Some(t);
            }
        }
        None
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        if let Some(t) = self.favorites.iter_mut().find(|t| t.id == id) {
            return Some(t);
        }
        for s in &mut self.spaces {
            for e in &mut s.pinned {
                match e {
                    Entry::Tab(t) if t.id == id => return Some(t),
                    Entry::Folder(f) => {
                        if let Some(t) = f.tabs.iter_mut().find(|t| t.id == id) {
                            return Some(t);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(t) = s.today.iter_mut().find(|t| t.id == id) {
                return Some(t);
            }
        }
        None
    }

    pub fn is_favorite(&self, id: TabId) -> bool {
        self.favorites.iter().any(|t| t.id == id)
    }
    pub fn is_pinned(&self, id: TabId) -> bool {
        self.space().pinned.iter().any(|e| match e {
            Entry::Tab(t) => t.id == id,
            Entry::Folder(f) => f.tabs.iter().any(|t| t.id == id),
        })
    }

    /// Ids of tabs visible in the sidebar, in order.
    pub fn visible_tabs(&self) -> Vec<TabId> {
        let mut v: Vec<TabId> = self.favorites.iter().map(|t| t.id).collect();
        for e in &self.space().pinned {
            match e {
                Entry::Tab(t) => v.push(t.id),
                Entry::Folder(f) => v.extend(f.tabs.iter().map(|t| t.id)),
            }
        }
        v.extend(self.space().today.iter().map(|t| t.id));
        v
    }

    pub fn active_id(&self) -> Option<TabId> {
        let sp = self.space();
        if let Some(s) = sp.split {
            return Some(if s.focus_b { s.b } else { s.a });
        }
        sp.active
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active_id().and_then(|id| self.tab(id))
    }
    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active_id()?;
        self.tab_mut(id)
    }
    pub fn active_page_mut(&mut self) -> Option<&mut Page> {
        if self.peek.is_some() {
            return self.peek.as_mut().map(|p| &mut p.page);
        }
        self.active_tab_mut().and_then(|t| t.page.as_mut())
    }

    /// Remove a tab from wherever it is (active space or favorites).
    pub fn take_tab(&mut self, id: TabId) -> Option<Tab> {
        if let Some(i) = self.favorites.iter().position(|t| t.id == id) {
            return Some(self.favorites.remove(i));
        }
        for s in &mut self.spaces {
            let mut found = None;
            for (i, e) in s.pinned.iter_mut().enumerate() {
                match e {
                    Entry::Tab(t) if t.id == id => {
                        found = Some((i, None));
                        break;
                    }
                    Entry::Folder(f) => {
                        if let Some(j) = f.tabs.iter().position(|t| t.id == id) {
                            found = Some((i, Some(j)));
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match found {
                Some((i, None)) => {
                    if let Entry::Tab(t) = s.pinned.remove(i) {
                        return Some(t);
                    }
                }
                Some((i, Some(j))) => {
                    if let Entry::Folder(f) = &mut s.pinned[i] {
                        return Some(f.tabs.remove(j));
                    }
                }
                None => {}
            }
            if let Some(i) = s.today.iter().position(|t| t.id == id) {
                return Some(s.today.remove(i));
            }
        }
        None
    }

    pub fn insert_tab(&mut self, mut tab: Tab, target: DropTarget) {
        match target {
            DropTarget::Fav(i) => {
                if tab.home_url.is_none() {
                    tab.home_url = Some(tab.url.clone());
                }
                let i = i.min(self.favorites.len());
                self.favorites.insert(i, tab);
            }
            DropTarget::Pinned(i) => {
                if tab.home_url.is_none() {
                    tab.home_url = Some(tab.url.clone());
                }
                let p = &mut self.space_mut().pinned;
                let i = i.min(p.len());
                p.insert(i, Entry::Tab(tab));
            }
            DropTarget::Folder(fid, i) => {
                if tab.home_url.is_none() {
                    tab.home_url = Some(tab.url.clone());
                }
                let sp = self.space_mut();
                for e in &mut sp.pinned {
                    if let Entry::Folder(f) = e {
                        if f.id == fid {
                            let i = i.min(f.tabs.len());
                            f.open = true;
                            f.tabs.insert(i, tab);
                            return;
                        }
                    }
                }
                sp.pinned.push(Entry::Tab(tab));
            }
            DropTarget::Today(i) => {
                tab.home_url = None;
                let t = &mut self.space_mut().today;
                let i = i.min(t.len());
                t.insert(i, tab);
            }
            DropTarget::Space(si) => {
                tab.home_url = None;
                if si < self.spaces.len() {
                    self.spaces[si].today.insert(0, tab);
                }
            }
            // a split leaves the tab where it is; anything else lands at the top of Today
            DropTarget::SplitSide(_) => self.space_mut().today.insert(0, tab),
        }
        self.dirty_state = true;
    }

    // ---------- navigation ----------
    pub fn view_size(&self) -> (f32, f32) {
        let (x0, y0, w, h) = self.content_rect();
        let _ = (x0, y0);
        let sp = self.space();
        if sp.split.is_some() {
            (((w - 8.0) * 0.5).max(100.0), h)
        } else {
            (w, h)
        }
    }

    pub fn content_rect(&self) -> (f32, f32, f32, f32) {
        let x0 = if self.sidebar_visible { self.sidebar_w } else { 8.0 };
        // the window-button strip pushes the page down while it shows
        let top = 8.0 + self.btn_strip() * self.btn_reveal;
        (x0, top, (self.w - x0 - 8.0).max(50.0), (self.h - top - 8.0).max(50.0))
    }

    /// Extra height the top-right window-button strip takes when shown.
    pub fn btn_strip(&self) -> f32 {
        if self.drawn_buttons() && !self.win_btns.right.is_empty() { 28.0 } else { 0.0 }
    }

    /// How far to move toward a target this frame, for an animation that would move
    /// `k` of the way each 1/60 s: the same speed however fast frames come.
    pub fn ease(&self, k: f32) -> f32 {
        1.0 - (1.0 - k).powf(self.dt * 60.0)
    }

    pub fn pane_rects(&self) -> Vec<(R, Option<TabId>, bool)> {
        let (x, y, w, h) = self.content_rect();
        let sp = self.space();
        if let Some(s) = sp.split {
            let lw = ((w - 8.0) * s.ratio).round();
            vec![(R::new(x, y, lw, h), Some(s.a), !s.focus_b), (R::new(x + lw + 8.0, y, w - lw - 8.0, h), Some(s.b), s.focus_b)]
        } else {
            vec![(R::new(x, y, w, h), sp.active, true)]
        }
    }

    pub fn jar(&self) -> Jar {
        self.space().jar.clone()
    }

    fn boost_for(&self, host: &str) -> Boost {
        let b = self.boosts.get(host).cloned().unwrap_or_default();
        let custom = std::fs::read_to_string(data_dir().join("boosts").join(format!("{host}.css"))).unwrap_or_default();
        Boost { night: b.night, font: b.font, zaps: b.zaps, custom_css: custom, zoom: b.zoom, reader: b.reader, tint: b.tint.map(|h| (h, if b.tint_amt > 0.0 { b.tint_amt } else { 0.6 })) }
    }

    pub fn start_load(&mut self, page: &mut Page, url: Url, method: &str, body: Option<Vec<u8>>, jar: Jar) {
        let prev = page.url.to_string();
        page.load_id += 1;
        page.loading = true;
        page.progress = 0.15;
        page.url = url.clone();
        page.boost = self.boost_for(&url.host);
        page.find.clear();
        if self.web_load(page, &url, &prev) {
            return;
        }
        let (vw, _) = self.view_size();
        let reader = self.boosts.get(&url.host).map(|b| b.reader).unwrap_or(false);
        if url.scheme == "drift" {
            self.settings_action(&url);
        }
        let src = if url.scheme == "drift" {
            Source::Html { url: url.clone(), html: crate::internal::page(self, &url) }
        } else {
            Source::Net { url: url.clone(), method: method.into(), body }
        };
        page.js = None;
        page.console.clear();
        let run_js = url.scheme != "drift";
        page.fetcher = Some(page::Fetcher { tx: self.tx.clone(), wake: self.waker.clone(), jar: Some(jar.clone()) });
        page.reset_fetches();
        page::spawn_load(page.id, page.load_id, src, vw / page.zoom(), Some(jar), self.tx.clone(), self.waker.clone(), true, run_js);
        let _ = reader;
    }

    pub fn ensure_page(&mut self, id: TabId) {
        let jar = self.jar();
        let Some(t) = self.tab_mut(id) else { return };
        if t.page.is_some() {
            return;
        }
        let url = Url::parse(&t.url).or_else(|| Url::parse("drift://welcome")).unwrap();
        let mut p = Page::new(url.clone());
        p.title = t.title.clone();
        self.start_load(&mut p, url, "GET", None, jar);
        if let Some(t) = self.tab_mut(id) {
            t.page = Some(p);
        }
    }

    pub fn activate(&mut self, id: TabId) {
        // If tab belongs to another space, switch to it.
        if !self.visible_tabs().contains(&id) {
            if let Some(si) = (0..self.spaces.len()).find(|&si| {
                let s = &self.spaces[si];
                s.today.iter().any(|t| t.id == id) || s.pinned.iter().any(|e| match e { Entry::Tab(t) => t.id == id, Entry::Folder(f) => f.tabs.iter().any(|t| t.id == id) })
            }) {
                self.active_space = si;
            }
        }
        let sp = self.space_mut();
        if let Some(s) = &mut sp.split {
            if s.a == id {
                s.focus_b = false;
            } else if s.b == id {
                s.focus_b = true;
            } else {
                sp.split = None;
            }
        }
        sp.active = Some(id);
        if let Some(t) = self.tab_mut(id) {
            t.last_active = now();
        }
        self.ensure_page(id);
        if let Some(s) = self.space().split {
            self.ensure_page(s.a);
            self.ensure_page(s.b);
        }
        self.find = None;
        let title = self.tab(id).map(|t| t.display_title()).unwrap_or_default();
        self.requests.push(Req::Title(format!("{} — Drift", title)));
        self.dirty_state = true;
    }

    pub fn new_tab(&mut self, url: &str) -> TabId {
        let url = self.route(url);
        let id = self.id();
        let t = Tab::new(id, &url);
        self.space_mut().today.insert(0, t);
        self.activate(id);
        id
    }

    fn route(&mut self, url: &str) -> String {
        if let Some(u) = Url::parse(url) {
            if let Some((_, sid)) = self.routes.iter().find(|(d, _)| u.host == *d || u.host.ends_with(&format!(".{d}"))) {
                if let Some(si) = self.spaces.iter().position(|s| s.id == *sid) {
                    if si != self.active_space {
                        self.active_space = si;
                        self.toast(&format!("Opened in {} (Air Traffic Control)", self.spaces[si].name));
                    }
                }
            }
        }
        url.to_string()
    }

    pub fn navigate(&mut self, id: TabId, url: Url, method: &str, body: Option<Vec<u8>>) {
        // Buttons on Drift's own error pages.
        if url.scheme == "drift" && crate::internal::name(&url) == "notes" {
            match crate::internal::q_param(&url, "do").as_deref() {
                Some("new") => self.new_note(),
                Some("open") => self.open_note(crate::internal::q_param(&url, "id").and_then(|v| v.parse().ok()).unwrap_or(0)),
                _ => {}
            }
            return;
        }
        if url.scheme == "drift" && crate::internal::name(&url) == "back" {
            if self.active_id() == Some(id) {
                self.go_back();
            }
            return;
        }
        if url.scheme == "drift" && crate::internal::name(&url) == "cert-proceed" {
            let Some(target) = crate::internal::q_param(&url, "u").and_then(|u| Url::parse(&u)) else { return };
            if target.scheme != "https" {
                return;
            }
            crate::net::allow_cert(&target.host, target.port);
            if let Some(t) = self.tab_mut(id) {
                // Replace the warning with the site in history.
                if t.back.last().map(|(u, _)| u == &target.to_string()).unwrap_or(false) {
                    t.back.pop();
                }
            }
            return self.navigate(id, target, "GET", None);
        }
        let jar = self.jar();
        let Some(t) = self.tab_mut(id) else { return };
        // same-document fragment navigation
        if let Some(p) = &mut t.page {
            if url.fragment.is_some() && url.without_fragment() == p.url.without_fragment() && method == "GET" && p.doc.is_some() {
                if let Some(f) = &url.fragment {
                    let f = f.clone();
                    t.back.push((t.url.clone(), p.scroll));
                    p.url = url.clone();
                    t.url = url.to_string();
                    p.scroll_to_fragment(&f);
                    return;
                }
            }
        }
        let cur = t.url.clone();
        let scroll = t.page.as_ref().map(|p| p.scroll).unwrap_or(0.0);
        if cur != url.to_string() {
            t.back.push((cur, scroll));
        }
        t.fwd.clear();
        t.url = url.to_string();
        let mut p = t.page.take().unwrap_or_else(|| Page::new(url.clone()));
        self.start_load(&mut p, url, method, body, jar);
        if let Some(t) = self.tab_mut(id) {
            t.page = Some(p);
        }
        self.dirty_state = true;
    }

    /// True when `url` is Drift Fishing.
    pub fn is_fishing(url: &str) -> bool {
        url == "drift://fishing" || url.starts_with("drift://fishing?") || url.starts_with("drift://fishing/")
    }

    /// Carries out what the game asked for (leaving, or going back to the error page).
    pub fn fish_requests(&mut self) {
        let Some(g) = &mut self.fishing else { return };
        let reqs = g.take_requests();
        let Some((id, r)) = self.fish_at else { return };
        for rq in reqs {
            match rq {
                crate::fishing::GameReq::Leave => {
                    let has_back = self.tab(id).map(|t| !t.back.is_empty()).unwrap_or(false);
                    if has_back {
                        self.go_back();
                    } else if let Some(u) = Url::parse("drift://newtab") {
                        self.navigate(id, u, "GET", None);
                    }
                }
                crate::fishing::GameReq::ReturnTo { url, err } => self.show_offline(id, &url, &err, r.w),
            }
        }
    }

    /// Shows the no-connection page for `url` without trying to load it again, as a step
    /// back in history when the previous entry is that URL.
    pub fn show_offline(&mut self, id: TabId, url: &str, err: &str, vw: f32) {
        let Some(u) = Url::parse(url) else { return };
        let Some(t) = self.tab_mut(id) else { return };
        let cur = (t.url.clone(), 0.0);
        if t.back.last().map(|(b, _)| b == url).unwrap_or(false) {
            t.back.pop();
            t.fwd.push(cur);
        } else if cur.0 != url {
            t.back.push(cur);
            t.fwd.clear();
        }
        t.url = url.to_string();
        let mut p = Page::new(u.clone());
        let msg = if err.is_empty() { "Couldn't connect.".to_string() } else { err.to_string() };
        p.accept(LoadKind::Error { url: u, msg }, vw);
        // "No connection", or "Privacy error" for a certificate problem
        t.title = p.title.clone();
        t.page = Some(p);
        self.dirty_state = true;
    }

    pub fn go_back(&mut self) {
        if let Some(pk) = &mut self.peek {
            if let Some(u) = pk.back.pop() {
                if let Some(url) = Url::parse(&u) {
                    let jar = self.jar();
                    let mut p = std::mem::replace(&mut self.peek.as_mut().unwrap().page, Page::new(url.clone()));
                    self.start_load(&mut p, url, "GET", None, jar);
                    self.peek.as_mut().unwrap().page = p;
                }
            }
            return;
        }
        let Some(id) = self.active_id() else { return };
        let jar = self.jar();
        let Some(t) = self.tab_mut(id) else { return };
        let Some((u, sc)) = t.back.pop() else { return };
        let cur_scroll = t.page.as_ref().map(|p| p.scroll).unwrap_or(0.0);
        t.fwd.push((t.url.clone(), cur_scroll));
        t.url = u.clone();
        let mut p = t.page.take().unwrap_or_else(|| Page::new(Url::parse(&u).unwrap()));
        p.restore_scroll = Some(sc);
        if let Some(url) = Url::parse(&u) {
            self.start_load(&mut p, url, "GET", None, jar);
        }
        if let Some(t) = self.tab_mut(id) {
            t.page = Some(p);
        }
    }

    pub fn go_forward(&mut self) {
        let Some(id) = self.active_id() else { return };
        let jar = self.jar();
        let Some(t) = self.tab_mut(id) else { return };
        let Some((u, sc)) = t.fwd.pop() else { return };
        let cur_scroll = t.page.as_ref().map(|p| p.scroll).unwrap_or(0.0);
        t.back.push((t.url.clone(), cur_scroll));
        t.url = u.clone();
        let mut p = t.page.take().unwrap_or_else(|| Page::new(Url::parse(&u).unwrap()));
        p.restore_scroll = Some(sc);
        if let Some(url) = Url::parse(&u) {
            self.start_load(&mut p, url, "GET", None, jar);
        }
        if let Some(t) = self.tab_mut(id) {
            t.page = Some(p);
        }
    }

    pub fn reload(&mut self) {
        if let Some(pk) = &self.peek {
            let url = pk.page.url.clone();
            let jar = self.jar();
            let mut p = std::mem::replace(&mut self.peek.as_mut().unwrap().page, Page::new(url.clone()));
            p.restore_scroll = Some(p.scroll);
            self.start_load(&mut p, url, "GET", None, jar);
            self.peek.as_mut().unwrap().page = p;
            return;
        }
        let Some(id) = self.active_id() else { return };
        let jar = self.jar();
        let Some(t) = self.tab_mut(id) else { return };
        let Some(url) = Url::parse(&t.url) else { return };
        let mut p = t.page.take().unwrap_or_else(|| Page::new(url.clone()));
        p.restore_scroll = Some(p.scroll);
        self.start_load(&mut p, url, "GET", None, jar);
        if let Some(t) = self.tab_mut(id) {
            t.page = Some(p);
        }
    }

    pub fn close_tab(&mut self, id: TabId) {
        // Pinned/favorite tabs: closing just unloads (Arc behavior)
        if self.is_favorite(id) || self.is_pinned(id) {
            if let Some(t) = self.tab_mut(id) {
                t.page = None;
                if let Some(h) = t.home_url.clone() {
                    t.url = h;
                }
            }
            if self.space().active == Some(id) {
                let next = self.space().today.first().map(|t| t.id);
                self.space_mut().active = next;
                if let Some(n) = next {
                    self.activate(n);
                }
            }
            self.space_mut().split = None;
            return;
        }
        let vis = self.space().today.iter().map(|t| t.id).collect::<Vec<_>>();
        let pos = vis.iter().position(|&t| t == id);
        if let Some(t) = self.take_tab(id) {
            self.archive.insert(0, ArchS { url: t.url.clone(), title: t.display_title(), time: now(), space: self.space().name.clone() });
        }
        let sp = self.space_mut();
        if let Some(s) = sp.split {
            if s.a == id || s.b == id {
                sp.split = None;
                sp.active = Some(if s.a == id { s.b } else { s.a });
                self.dirty_state = true;
                return;
            }
        }
        if sp.active == Some(id) {
            let today: Vec<TabId> = sp.today.iter().map(|t| t.id).collect();
            let next = pos.and_then(|p| today.get(p).or(today.get(p.saturating_sub(1))).copied()).or(today.first().copied());
            sp.active = None;
            if let Some(n) = next {
                self.activate(n);
            }
        }
        self.dirty_state = true;
    }

    pub fn toast(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now()));
    }

    pub fn record_history(&mut self, url: &str, title: &str) {
        if url.starts_with("drift://") || url.is_empty() {
            return;
        }
        if let Some(h) = self.history.iter_mut().find(|h| h.url == url) {
            h.time = now();
            h.visits += 1;
            if !title.is_empty() {
                h.title = title.to_string();
            }
            let i = self.history.iter().position(|h| h.url == url).unwrap();
            let h = self.history.remove(i);
            self.history.insert(0, h);
        } else {
            self.history.insert(0, HistS { url: url.into(), title: title.into(), time: now(), visits: 1 });
        }
        self.history.truncate(3000);
        self.dirty_state = true;
    }

    /// Drain loader messages.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        let (vw, _) = self.view_size();
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            let pid = msg.page;
            // Find page
            let mut handled = false;
            if let Some(pk) = &mut self.peek {
                if pk.page.id == pid {
                    if pk.page.load_id == msg.load {
                        pk.page.accept(msg.kind, vw);
                    }
                    continue;
                }
            }
            if let Some(l) = self.little.iter_mut().find(|l| l.page.id == pid) {
                if l.page.load_id == msg.load {
                    l.page.accept(msg.kind, l.w);
                }
                continue;
            }
            let _ = &mut handled;
            // a frame's message: the page that holds the frame takes it
            let mut msg = msg;
            if let Some(kind) = self.route_to_frame(msg.page, msg.load, msg.kind, vw) {
                msg.kind = kind;
            } else {
                continue;
            }
            let ids: Vec<TabId> = self.all_tab_ids();
            for id in ids {
                let Some(t) = self.tab_mut(id) else { continue };
                let Some(p) = &mut t.page else { continue };
                if p.id != pid {
                    continue;
                }
                if p.load_id != msg.load {
                    break;
                }
                let is_doc = matches!(msg.kind, LoadKind::Doc { .. } | LoadKind::Error { .. });
                let is_dom = matches!(msg.kind, LoadKind::Dom { title: Some(_), .. });
                let dl = if let LoadKind::Download { path, url, bytes } = &msg.kind { Some((path.clone(), url.clone(), *bytes)) } else { None };
                let fav = matches!(msg.kind, LoadKind::Favicon(_));
                p.accept(msg.kind, vw);
                if fav {
                    t.favicon = p.favicon.clone();
                }
                if is_dom && !t.title.eq(&p.title) {
                    t.title = p.title.clone();
                }
                if is_doc {
                    t.url = p.url.to_string();
                    t.title = p.title.clone();
                    let (u, ti) = (t.url.clone(), t.title.clone());
                    self.record_history(&u, &ti);
                    if self.active_id() == Some(id) {
                        self.requests.push(Req::Title(format!("{} — Drift", ti)));
                    }
                }
                if let Some((path, url, bytes)) = dl {
                    // revert url to previous page
                    if let Some(t) = self.tab_mut(id) {
                        if let Some((prev, _)) = t.back.pop() {
                            t.url = prev.clone();
                            if let Some(p) = &mut t.page {
                                if let Some(u) = Url::parse(&prev) {
                                    p.url = u;
                                }
                            }
                        }
                        let empty = t.page.as_ref().map(|p| p.doc.is_none()).unwrap_or(true);
                        let _ = empty;
                    }
                    self.downloads.insert(0, DownloadS { path: path.clone(), url, time: now(), bytes });
                    self.toast(&format!("Downloaded {}", std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
                    self.dirty_state = true;
                }
                break;
            }
        }
        if changed {
            self.save_site_icons();
            self.run_js_actions();
        }
        changed
    }

    /// Gives a loader message to the frame it's for, in any open page; hands it
    /// back when no frame wants it.
    fn route_to_frame(&mut self, pid: u64, load: u64, kind: LoadKind, vw: f32) -> Option<LoadKind> {
        let mut kind = kind;
        if let Some(pk) = &mut self.peek {
            if pk.page.id != pid && !pk.page.frames.is_empty() {
                kind = pk.page.route(pid, load, kind, vw)?;
            }
        }
        for l in self.little.iter_mut() {
            if l.page.id != pid && !l.page.frames.is_empty() {
                let w = l.w;
                kind = l.page.route(pid, load, kind, w)?;
            }
        }
        for id in self.all_tab_ids() {
            let Some(p) = self.tab_mut(id).and_then(|t| t.page.as_mut()) else { continue };
            if p.id != pid && !p.frames.is_empty() {
                kind = p.route(pid, load, kind, vw)?;
            }
        }
        Some(kind)
    }

    pub fn all_tab_ids(&self) -> Vec<TabId> {
        let mut v: Vec<TabId> = self.favorites.iter().map(|t| t.id).collect();
        for s in &self.spaces {
            for e in &s.pinned {
                match e {
                    Entry::Tab(t) => v.push(t.id),
                    Entry::Folder(f) => v.extend(f.tabs.iter().map(|t| t.id)),
                }
            }
            v.extend(s.today.iter().map(|t| t.id));
        }
        v
    }

    pub fn input_to_url(&self, q: &str) -> String {
        let q = q.trim();
        if q.is_empty() {
            return "drift://welcome".into();
        }
        if q.starts_with("drift://") || q.starts_with("file://") || q.starts_with("data:") || q.starts_with("http://") || q.starts_with("https://") || q.starts_with("about:") {
            return q.to_string();
        }
        if q.starts_with('/') && std::path::Path::new(q).exists() {
            return format!("file://{q}");
        }
        let looks_host = !q.contains(' ') && (q.contains('.') || q.starts_with("localhost")) && !q.ends_with('.');
        if looks_host {
            if q.starts_with("localhost") || q.split(['/', ':']).next().map(|h| h.chars().all(|c| c.is_ascii_digit() || c == '.')).unwrap_or(false) {
                return format!("http://{q}");
            }
            return format!("https://{q}");
        }
        format!("{}{}", self.search_prefix(), crate::net::url_encode(q))
    }

    pub fn search_prefix(&self) -> &'static str {
        SEARCH_ENGINES.iter().find(|e| e.0 == self.search).unwrap_or(&SEARCH_ENGINES[0]).2
    }

    pub fn current_host(&self) -> String {
        if let Some(p) = &self.peek {
            return p.page.url.host.clone();
        }
        self.active_tab().and_then(|t| Url::parse(&t.url)).map(|u| u.host).unwrap_or_default()
    }

    pub fn boost_mut(&mut self) -> Option<(String, &mut BoostS)> {
        let host = self.current_host();
        if host.is_empty() {
            return None;
        }
        Some((host.clone(), self.boosts.entry(host).or_default()))
    }

    pub fn apply_boost(&mut self) {
        let host = self.current_host();
        self.apply_boost_host(&host);
    }

    pub fn apply_boost_host(&mut self, host: &str) {
        let host = host.to_string();
        let b = self.boost_for(&host);
        let (vw, _) = self.view_size();
        let ids = self.all_tab_ids();
        for id in ids {
            if let Some(t) = self.tab_mut(id) {
                if let Some(p) = &mut t.page {
                    if p.url.host == host {
                        p.boost = b.clone();
                        p.restyle(vw / p.zoom());
                    }
                }
            }
        }
        if let Some(pk) = &mut self.peek {
            if pk.page.url.host == host {
                pk.page.boost = b.clone();
                pk.page.restyle(vw);
            }
        }
        self.web_reboost(&host);
        self.dirty_state = true;
    }

    pub fn build_results(&mut self) {
        let Some(cb) = &self.cmd else { return };
        let q = cb.edit.text.trim().to_string();
        let ql = q.to_lowercase();
        let mode = cb.mode;
        let mut res: Vec<CmdResult> = vec![];
        if !q.is_empty() {
            let url = self.input_to_url(&q);
            let is_search = url.starts_with(self.search_prefix()) && !q.contains("://");
            let action = match mode {
                CmdMode::NewTab => Action::OpenNewTab(url.clone()),
                CmdMode::EditUrl => Action::Open(url.clone()),
                CmdMode::Split => Action::OpenSplit(url.clone()),
            };
            res.push(CmdResult {
                icon: if is_search { Icon::Search } else { Icon::Globe },
                title: q.clone(),
                sub: if is_search { format!("Search with {}", SEARCH_ENGINES.iter().find(|e| e.0 == self.search).map(|e| e.1).unwrap_or("DuckDuckGo")) } else { url.clone() },
                hint: "Enter".into(),
                action,
                favicon: None,
            });
        }
        // Tabs
        if mode != CmdMode::EditUrl || !q.is_empty() {
            let mut n = 0;
            for si in 0..self.spaces.len() {
                let s = &self.spaces[si];
                let mut tabs: Vec<&Tab> = s.today.iter().collect();
                for e in &s.pinned {
                    match e {
                        Entry::Tab(t) => tabs.push(t),
                        Entry::Folder(f) => tabs.extend(f.tabs.iter()),
                    }
                }
                if si == self.active_space {
                    tabs.extend(self.favorites.iter());
                }
                for t in tabs {
                    if n >= 4 {
                        break;
                    }
                    let title = t.display_title();
                    if !ql.is_empty() && !title.to_lowercase().contains(&ql) && !t.url.to_lowercase().contains(&ql) {
                        continue;
                    }
                    if ql.is_empty() && si != self.active_space {
                        continue;
                    }
                    if Some(t.id) == self.active_id() && mode != CmdMode::Split {
                        continue;
                    }
                    let action = if mode == CmdMode::Split { Action::SplitWith(t.id) } else { Action::Switch(t.id) };
                    res.push(CmdResult { icon: Icon::Globe, title, sub: format!("{} · {}", if mode == CmdMode::Split { "Split with tab" } else { "Switch to Tab" }, s.name), hint: String::new(), action, favicon: t.favicon.clone() });
                    n += 1;
                }
            }
        }
        // Commands
        if !ql.is_empty() && mode != CmdMode::Split {
            let mut n = 0;
            for &c in ALL_CMDS {
                let (name, key, icon) = cmd_info(c);
                let nl = name.to_lowercase();
                if nl.contains(&ql) || nl.split_whitespace().any(|w| w.starts_with(&ql)) || (ql.len() >= 2 && acronym(&nl).starts_with(&ql)) {
                    res.push(CmdResult { icon, title: name.into(), sub: "Command".into(), hint: key.into(), action: Action::Cmd(c), favicon: None });
                    n += 1;
                    if n >= 4 {
                        break;
                    }
                }
            }
        }
        // History
        if !ql.is_empty() {
            let mut n = 0;
            let open: Vec<String> = res.iter().filter_map(|r| if let Action::Switch(id) = r.action { self.tab(id).map(|t| t.url.clone()) } else { None }).collect();
            for h in &self.history {
                if n >= 4 {
                    break;
                }
                if (h.title.to_lowercase().contains(&ql) || h.url.to_lowercase().contains(&ql)) && !open.contains(&h.url) {
                    let action = match mode {
                        CmdMode::NewTab => Action::OpenNewTab(h.url.clone()),
                        CmdMode::EditUrl => Action::Open(h.url.clone()),
                        CmdMode::Split => Action::OpenSplit(h.url.clone()),
                    };
                    res.push(CmdResult { icon: Icon::Clock, title: if h.title.is_empty() { h.url.clone() } else { h.title.clone() }, sub: h.url.clone(), hint: String::new(), action, favicon: self.site_icon(&h.url) });
                    n += 1;
                }
            }
        } else if mode == CmdMode::NewTab {
            for c in [Cmd::NewBoost, Cmd::LittleArc] {
                let (name, key, icon) = cmd_info(c);
                res.push(CmdResult { icon, title: name.into(), sub: "Create".into(), hint: key.into(), action: Action::Cmd(c), favicon: None });
            }
            for h in self.history.iter().take(4) {
                res.push(CmdResult { icon: Icon::Clock, title: if h.title.is_empty() { h.url.clone() } else { h.title.clone() }, sub: h.url.clone(), hint: String::new(), action: Action::OpenNewTab(h.url.clone()), favicon: self.site_icon(&h.url) });
            }
        }
        res.truncate(9);
        let cb = self.cmd.as_mut().unwrap();
        cb.sel = cb.sel.min(res.len().saturating_sub(1));
        cb.results = res;
    }

    pub fn open_cmd(&mut self, mode: CmdMode) {
        let text = if mode == CmdMode::EditUrl {
            if let Some(p) = &self.peek { p.page.url.to_string() } else { self.active_tab().map(|t| t.url.clone()).unwrap_or_default() }
        } else {
            String::new()
        };
        self.menu = None;
        self.cmd = Some(CmdBar { edit: LineEdit::new(&text), mode, sel: 0, results: vec![], opened: Instant::now() });
        self.build_results();
    }

    pub fn new_space(&mut self) {
        let id = self.id();
        let hue = HUES[self.spaces.len() % HUES.len()];
        let n = self.spaces.len() + 1;
        self.spaces.push(Space { id, name: format!("Space {n}"), hue, dark: false, pinned: vec![], today: vec![], active: None, jar: Arc::new(Mutex::new(CookieJar::default())), split: None, colors: vec![], intensity: 0.5, grain: 0.0, harmony: 0 });
        self.active_space = self.spaces.len() - 1;
        let si = self.active_space;
        self.rename = Some(Rename { target: RenameTarget::Space(si), edit: LineEdit::new(&format!("Space {n}")) });
        self.toast("New Space created — each Space has its own profile (cookies)");
        self.dirty_state = true;
    }

    pub fn switch_space(&mut self, i: usize) {
        if i >= self.spaces.len() {
            return;
        }
        self.active_space = i;
        self.find = None;
        self.peek = None;
        if let Some(a) = self.space().active {
            self.activate(a);
        } else if let Some(t) = self.space().today.first().map(|t| t.id) {
            self.activate(t);
        }
        self.dirty_state = true;
    }

    pub fn capture(&mut self, full: bool) {
        let fonts = self.fonts.clone();
        let (vw, vh) = self.view_size();
        let Some(p) = self.active_page_mut() else { return };
        p.ensure_layout(vw, vh, &fonts);
        let h = if full { p.content_height().min(16000.0).max(1.0) } else { vh };
        let s = 2.0;
        let Some(mut pm) = Pixmap::new((vw * s) as u32, (h * s) as u32) else { return };
        let saved = p.scroll;
        if full {
            p.scroll = 0.0;
        }
        {
            let mut cv = crate::gfx::Canvas::new(&mut pm, &fonts, s);
            cv.clear(p.bg());
            p.paint(&mut cv, h, None);
        }
        p.scroll = saved;
        let dir = crate::platform::pictures_dir().join("Drift Captures");
        let _ = std::fs::create_dir_all(&dir);
        let name = format!("Capture {}.png", now());
        let path = dir.join(&name);
        match pm.save_png(&path) {
            Ok(_) => {
                if let Some(c) = &mut self.clipboard {
                    let _ = c.set_text(path.to_string_lossy().to_string());
                }
                self.downloads.insert(0, DownloadS { path: path.to_string_lossy().to_string(), url: "capture".into(), time: now(), bytes: 0 });
                self.toast(&format!("Capture saved to Pictures/Drift Captures/{name}"));
            }
            Err(e) => self.toast(&format!("Capture failed: {e}")),
        }
    }

    /// Open a Little Drift window. An empty url opens it with the address bar focused,
    /// like Little Arc's quick-lookup prompt.
    pub fn open_little(&mut self, url: &str) {
        let wid = self.id();
        let blank = url.trim().is_empty();
        let target = if blank { "drift://little".to_string() } else { self.input_to_url(url) };
        let u = Url::parse(&target).unwrap_or_else(|| Url::parse("drift://little").unwrap());
        let mut p = Page::new(u.clone());
        let jar = self.jar();
        self.start_load(&mut p, u, "GET", None, jar);
        self.little.push(Little {
            wid,
            page: p,
            w: 560.0,
            h: 640.0,
            scale: self.scale,
            hits: vec![],
            mouse: (0.0, 0.0),
            hover_link: None,
            back: vec![],
            fwd: vec![],
            edit: if blank { Some(LineEdit::new("")) } else { None },
            on_top: false,
            flash: None,
        });
        self.requests.push(Req::OpenLittle(wid));
    }

    /// Navigate a Little Drift window.
    pub fn little_go(&mut self, idx: usize, u: Url, record: bool) {
        if idx >= self.little.len() {
            return;
        }
        let jar = self.jar();
        if record {
            let cur = self.little[idx].page.url.to_string();
            if !cur.starts_with("drift://little") {
                self.little[idx].back.push(cur);
            }
            self.little[idx].fwd.clear();
        }
        let mut p = std::mem::replace(&mut self.little[idx].page, Page::new(u.clone()));
        self.start_load(&mut p, u, "GET", None, jar);
        self.little[idx].page = p;
        self.little[idx].edit = None;
    }

    /// Promote a Little Drift window into the main window as a tab in the current Space.
    pub fn promote_little(&mut self, idx: usize) {
        let l = self.little.remove(idx);
        let wid = l.wid;
        let id = self.id();
        let mut t = Tab::new(id, &l.page.url.to_string());
        t.title = l.page.title.clone();
        t.favicon = l.page.favicon.clone();
        if !l.page.url.to_string().starts_with("drift://little") {
            t.page = Some(l.page);
        }
        t.back = l.back.iter().map(|u| (u.clone(), 0.0)).collect();
        self.space_mut().today.insert(0, t);
        self.activate(id);
        self.requests.push(Req::CloseLittle(wid));
        self.requests.push(Req::ShowMain);
        self.toast("Moved from Little Drift");
        self.dirty_state = true;
    }

    pub fn wants_animation(&self) -> bool {
        if self.setup_animating() || self.fish_at.is_some() {
            return true;
        }
        let anim_page = |p: &Page| (p.target_scroll - p.scroll).abs() > 0.5;
        if let Some(t) = self.active_tab() {
            if let Some(p) = &t.page {
                if anim_page(p) || p.loading {
                    return true;
                }
            }
        }
        if let Some(s) = self.space().split {
            for id in [s.a, s.b] {
                if let Some(p) = self.tab(id).and_then(|t| t.page.as_ref()) {
                    if anim_page(p) {
                        return true;
                    }
                }
            }
        }
        if let Some(pk) = &self.peek {
            if anim_page(&pk.page) || pk.opened.elapsed().as_secs_f32() < 0.25 || pk.page.loading {
                return true;
            }
        }
        if let Some(c) = &self.cmd {
            if c.opened.elapsed().as_secs_f32() < 0.2 {
                return true;
            }
        }
        if let Some((_, t)) = &self.toast {
            if t.elapsed().as_secs_f32() < 3.2 {
                return true;
            }
        }
        if self.perm_animating() {
            return true;
        }
        let target = if !self.sidebar_visible && self.mouse.0 >= 0.0 && self.mouse.0 < 12.0 { 1.0 } else { 0.0 };
        if (self.sidebar_reveal - target).abs() > 0.01 && !self.sidebar_visible {
            return true;
        }
        if (self.btn_reveal - self.btn_target()).abs() > 0.01 {
            return true;
        }
        self.little.iter().any(|l| anim_page(&l.page) || l.page.loading)
    }

    /// Whether Drift draws window buttons itself (macOS shows its own traffic lights).
    pub fn drawn_buttons(&self) -> bool {
        !self.decorations && !crate::platform::MAC
    }

    /// Width of the top-right window button strip.
    pub fn right_btns_w(&self) -> f32 {
        self.win_btns.right.len() as f32 * self.btn_w()
    }

    /// Width of one drawn window button.
    pub fn btn_w(&self) -> f32 {
        if crate::platform::WINDOWS { 46.0 } else if self.kde_btns { 26.0 } else { 28.0 }
    }

    /// 1 when the mouse is in the window's top-right corner, where the buttons hide.
    pub fn btn_target(&self) -> f32 {
        if !self.drawn_buttons() || self.win_btns.right.is_empty() {
            return 0.0;
        }
        // the top edge over the page wakes the strip; it stays while the mouse is in it
        let (mx, my) = self.mouse;
        let x0 = if self.sidebar_visible { self.sidebar_w } else { 12.0 };
        let deep = if self.btn_reveal > 0.5 { 8.0 + self.btn_strip() } else { 6.0 };
        if mx >= x0 && mx >= 0.0 && my >= 0.0 && my < deep && self.drag.is_none() { 1.0 } else { 0.0 }
    }
}

fn acronym(s: &str) -> String {
    s.split_whitespace().filter_map(|w| w.chars().next()).collect()
}
