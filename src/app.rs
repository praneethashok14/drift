//! Native window glue (winit + softbuffer). Multi-window: the main Drift window plus Little Drift windows.

use crate::browser::*;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId, WindowLevel};

fn dir_of(d: u8) -> ResizeDirection {
    match d {
        0 => ResizeDirection::East,
        1 => ResizeDirection::West,
        2 => ResizeDirection::North,
        3 => ResizeDirection::South,
        4 => ResizeDirection::NorthEast,
        5 => ResizeDirection::NorthWest,
        6 => ResizeDirection::SouthEast,
        _ => ResizeDirection::SouthWest,
    }
}

pub struct Wake;

struct Win {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pm: Option<Pixmap>,
    little: Option<u64>,
}

struct App {
    browser: Option<Browser>,
    proxy: EventLoopProxy<Wake>,
    wins: HashMap<WindowId, Win>,
    main: Option<WindowId>,
    /// Started with --little: only a Little Drift window (for links from other apps).
    little_only: bool,
    start_little: Option<String>,
    mods: ModifiersState,
    decorations: bool,
    start_url: Option<String>,
    last_tick: Instant,
    /// when the next animation frame is due (frames keep a steady beat)
    next_frame: Instant,
    /// Hand-overs from later launches (see instance.rs).
    handoff: Option<std::sync::mpsc::Receiver<crate::instance::Msg>>,
    handoff_tx: Option<std::sync::mpsc::Sender<crate::instance::Msg>>,
    /// Native web views for http(s) pages (None when DRIFT_ENGINE=drift).
    web: Option<crate::webhost::WebHost>,
}

/// http(s) pages use Servo unless Settings (or DRIFT_ENGINE=drift, which wins) pick
/// Drift's own engine.
fn system_engine() -> bool {
    match std::env::var("DRIFT_ENGINE") {
        Ok(v) => v != "drift",
        Err(_) => crate::state::saved_engine() != "drift",
    }
}

fn map_key(k: &Key) -> Option<K> {
    Some(match k {
        Key::Named(n) => match n {
            NamedKey::Enter => K::Enter,
            NamedKey::Escape => K::Esc,
            NamedKey::Backspace => K::Back,
            NamedKey::Delete => K::Del,
            NamedKey::Tab => K::Tab,
            NamedKey::ArrowLeft => K::Left,
            NamedKey::ArrowRight => K::Right,
            NamedKey::ArrowUp => K::Up,
            NamedKey::ArrowDown => K::Down,
            NamedKey::Home => K::Home,
            NamedKey::End => K::End,
            NamedKey::PageUp => K::PgUp,
            NamedKey::PageDown => K::PgDn,
            NamedKey::Space => K::Space,
            NamedKey::F5 => K::F5,
            NamedKey::F6 => K::F6,
            _ => return None,
        },
        Key::Character(s) => K::Char(s.chars().next()?.to_ascii_lowercase()),
        _ => return None,
    })
}

impl App {
    fn create_window(&mut self, el: &ActiveEventLoop, title: &str, w: f64, h: f64, little: Option<u64>) -> Option<WindowId> {
        let mut attrs = Window::default_attributes().with_title(title).with_inner_size(LogicalSize::new(w, h)).with_min_inner_size(LogicalSize::new(420.0, 320.0));
        attrs = attrs.with_window_icon(app_icon());
        if little.is_some() {
            // Little Drift: frameless floating card with its own chrome
            attrs = attrs.with_decorations(false).with_min_inner_size(LogicalSize::new(360.0, 260.0));
            // Centre it on the screen (each further Little Drift a little lower-right), as
            // Little Arc does, rather than wherever the window manager drops new windows.
            if let Some(m) = el.primary_monitor().or_else(|| el.available_monitors().next()) {
                let (ms, mp, sf) = (m.size(), m.position(), m.scale_factor());
                let (pw, ph) = ((w * sf) as i32, (h * sf) as i32);
                let n = self.wins.values().filter(|x| x.little.is_some()).count() as i32 % 6;
                let off = (28.0 * sf) as i32 * n;
                let x = mp.x + (ms.width as i32 - pw).max(0) / 2 + off;
                let y = mp.y + (ms.height as i32 - ph).max(0) / 2 + off;
                attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(x, y));
            }
        } else if !self.decorations {
            // No system title bar, only the system's own window buttons. macOS keeps its real
            // traffic lights over a see-through title bar; elsewhere Drift draws them where the
            // system puts them (see platform::button_layout).
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::WindowAttributesExtMacOS;
                attrs = attrs.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true);
            }
            #[cfg(not(target_os = "macos"))]
            {
                attrs = attrs.with_decorations(false);
            }
        }
        let window = Rc::new(el.create_window(attrs).ok()?);
        let ctx = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&ctx, window.clone()).ok()?;
        let id = window.id();
        self.wins.insert(id, Win { window, surface, pm: None, little });
        Some(id)
    }

    fn open_main(&mut self, el: &ActiveEventLoop) {
        let id = self.create_window(el, "Drift", 1320.0, 860.0, None);
        self.main = id;
        if let (Some(id), Some(b)) = (id, self.browser.as_mut()) {
            let w = &self.wins[&id];
            b.scale = w.window.scale_factor() as f32;
            let sz = w.window.inner_size();
            b.w = sz.width as f32 / b.scale;
            b.h = sz.height as f32 / b.scale;
            w.window.request_redraw();
        }
    }

    fn process_requests(&mut self, el: &ActiveEventLoop) {
        let Some(b) = self.browser.as_mut() else { return };
        let reqs: Vec<Req> = b.requests.drain(..).collect();
        for r in reqs {
            let main = self.main.and_then(|m| self.wins.get(&m)).map(|w| w.window.clone());
            match r {
                Req::Close => {
                    if let Some(b) = self.browser.as_mut() {
                        b.save_state();
                    }
                    el.exit();
                }
                Req::Minimize => {
                    if let Some(w) = main {
                        w.set_minimized(true)
                    }
                }
                Req::Maximize => {
                    if let Some(w) = main {
                        w.set_maximized(!w.is_maximized())
                    }
                }
                Req::Drag => {
                    if let Some(w) = main {
                        let _ = w.drag_window();
                    }
                }
                Req::Resize(d) => {
                    if let Some(w) = main {
                        let dir = match d {
                            0 => ResizeDirection::East,
                            1 => ResizeDirection::West,
                            2 => ResizeDirection::North,
                            3 => ResizeDirection::South,
                            4 => ResizeDirection::NorthEast,
                            5 => ResizeDirection::NorthWest,
                            6 => ResizeDirection::SouthEast,
                            _ => ResizeDirection::SouthWest,
                        };
                        let _ = w.drag_resize_window(dir);
                    }
                }
                Req::Fullscreen(on) => {
                    if let Some(w) = main {
                        w.set_fullscreen(if on { Some(winit::window::Fullscreen::Borderless(None)) } else { None });
                    }
                }
                Req::Title(t) => {
                    if let Some(w) = main {
                        w.set_title(&t)
                    }
                }
                Req::OpenLittle(wid) => {
                    if let Some(id) = self.create_window(el, "Little Drift", 560.0, 640.0, Some(wid)) {
                        let win = &self.wins[&id];
                        let s = win.window.scale_factor() as f32;
                        let sz = win.window.inner_size();
                        if let Some(b) = self.browser.as_mut() {
                            if let Some(l) = b.little.iter_mut().find(|l| l.wid == wid) {
                                // lay out for the window's real size, not the default
                                l.scale = s;
                                l.w = sz.width as f32 / s;
                                l.h = sz.height as f32 / s;
                            }
                        }
                        win.window.request_redraw();
                    }
                }
                Req::CloseLittle(wid) => {
                    self.wins.retain(|_, w| w.little != Some(wid));
                    if self.main.is_none() && self.wins.is_empty() {
                        // launched as Little Drift only: last window closed
                        if let Some(b) = self.browser.as_mut() {
                            b.save_state();
                        }
                        el.exit();
                    }
                }
                Req::LittleDrag(wid) | Req::LittleResize(wid, _) | Req::LittleOnTop(wid, _) | Req::LittleTitle(wid, _) => {
                    if let Some(w) = self.wins.values().find(|w| w.little == Some(wid)) {
                        match r {
                            Req::LittleDrag(_) => {
                                let _ = w.window.drag_window();
                            }
                            Req::LittleResize(_, d) => {
                                let _ = w.window.drag_resize_window(dir_of(d));
                            }
                            Req::LittleOnTop(_, on) => w.window.set_window_level(if on { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }),
                            Req::LittleTitle(_, t) => w.window.set_title(&t),
                            _ => {}
                        }
                    }
                }
                Req::ShowMain => {
                    if self.main.is_none() {
                        self.open_main(el);
                    } else if let Some(w) = main {
                        w.focus_window();
                    }
                }
            }
        }
    }

    /// Sends queued commands to the web views and drops views of closed pages.
    fn web_tick(&mut self) {
        let (Some(b), Some(h)) = (self.browser.as_mut(), self.web.as_mut()) else { return };
        if !b.web_cmds.is_empty() {
            h.apply(b.web_cmds.drain(..).collect());
        }
        let live = b.live_pages();
        h.retain(&live);
        b.web_frames.retain(|p, _| live.contains(p));
    }

    /// Lets Servo work, and redraws the windows that have new page frames.
    fn web_pump(&mut self) {
        let Some(h) = self.web.as_mut() else { return };
        for win in h.pump() {
            let w = match win {
                None => self.main.and_then(|m| self.wins.get(&m)),
                Some(wid) => self.wins.values().find(|w| w.little == Some(wid)),
            };
            if let Some(w) = w {
                w.window.request_redraw();
            }
        }
    }

    /// Applies what the web views reported.
    fn web_events(&mut self) -> bool {
        let (Some(b), Some(h)) = (self.browser.as_mut(), self.web.as_mut()) else { return false };
        let evs: Vec<_> = h.rx.try_iter().collect();
        for (pid, e) in &evs {
            b.web_event(*pid, e.clone());
        }
        !evs.is_empty()
    }

    /// One frame at the main window's monitor refresh rate (60 Hz if unknown).
    fn frame_period(&self) -> Duration {
        let mhz = self
            .main
            .and_then(|m| self.wins.get(&m))
            .and_then(|w| w.window.current_monitor())
            .and_then(|m| m.refresh_rate_millihertz())
            .filter(|&r| (30_000..=360_000).contains(&r))
            .unwrap_or(60_000);
        Duration::from_secs_f64(1000.0 / mhz as f64)
    }

    fn redraw_all(&self) {
        for w in self.wins.values() {
            w.window.request_redraw();
        }
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.main.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        let waker: crate::page::Waker = Arc::new(move || {
            let _ = proxy.send_event(Wake);
        });
        let htx = match self.handoff_tx.take() {
            Some(tx) => tx,
            None => {
                let (tx, rx) = std::sync::mpsc::channel();
                self.handoff = Some(rx);
                tx
            }
        };
        crate::instance::listen(htx, waker.clone());
        if system_engine() {
            self.web = Some(crate::webhost::WebHost::new(waker.clone()));
        }
        let mut b = Browser::new(waker, self.decorations);
        b.web_engine = self.web.is_some();
        let lo = self.little_only;
        if let Some(u) = self.start_url.take().filter(|_| !lo) {
            let url = b.input_to_url(&u);
            b.new_tab(&url);
        } else if let Some(a) = b.space().active.or(b.space().today.first().map(|t| t.id)) {
            b.activate(a);
        }
        self.browser = Some(b);
        if self.little_only {
            let u = self.start_little.take().unwrap_or_default();
            self.browser.as_mut().unwrap().open_little(&u);
        } else {
            self.open_main(el);
        }
        let b = self.browser.take().unwrap();
        self.browser = Some(b);
        self.process_requests(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, _e: Wake) {
        let msgs: Vec<crate::instance::Msg> = self.handoff.as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        if !msgs.is_empty() {
            if let Some(b) = self.browser.as_mut() {
                for m in msgs {
                    match m {
                        crate::instance::Msg::External(u) => {
                            if b.external_little || u.is_empty() {
                                b.open_little(&u);
                            } else {
                                let url = b.input_to_url(&u);
                                b.new_tab(&url);
                                b.requests.push(Req::ShowMain);
                            }
                        }
                        crate::instance::Msg::Show => b.requests.push(Req::ShowMain),
                    }
                }
            }
            self.process_requests(el);
            self.redraw_all();
        }
        if let Some(b) = self.browser.as_mut() {
            if b.pump() {
                self.redraw_all();
            }
        }
        self.web_pump();
        if self.web_events() {
            self.process_requests(el);
            self.redraw_all();
        }
        self.web_tick();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(win) = self.wins.get(&id) else { return };
        let little = win.little;
        let window = win.window.clone();
        let Some(b) = self.browser.as_mut() else { return };
        let scale = window.scale_factor() as f32;
        let mut ev: Option<Ev> = None;
        let mut want_all = false;
        match event {
            WindowEvent::CloseRequested => {
                if let Some(wid) = little {
                    b.little.retain(|l| l.wid != wid);
                    if let Some(h) = self.web.as_mut() {
                        h.close_window(Some(wid));
                    }
                    self.wins.remove(&id);
                    if self.main.is_none() && self.wins.is_empty() {
                        b.save_state();
                        el.exit();
                    }
                } else {
                    b.save_state();
                    el.exit();
                }
                return;
            }
            WindowEvent::Resized(sz) => {
                if let Some(wid) = little {
                    if let Some(l) = b.little.iter_mut().find(|l| l.wid == wid) {
                        l.scale = scale;
                        l.w = sz.width as f32 / scale;
                        l.h = sz.height as f32 / scale;
                    }
                } else {
                    b.maximized = window.is_maximized();
                    b.scale = scale;
                    b.w = sz.width as f32 / scale;
                    b.h = sz.height as f32 / scale;
                }
                window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if little.is_none() {
                    b.scale = scale_factor as f32;
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                b.mods = Mods { ctrl: self.mods.control_key(), shift: self.mods.shift_key(), alt: self.mods.alt_key(), meta: self.mods.super_key() };
            }
            WindowEvent::CursorMoved { position, .. } => ev = Some(Ev::Move(position.x as f32 / scale, position.y as f32 / scale)),
            WindowEvent::CursorLeft { .. } => ev = Some(Ev::Leave),
            WindowEvent::MouseInput { state, button, .. } => {
                let btn = match button {
                    MouseButton::Left => Btn::Left,
                    MouseButton::Right => Btn::Right,
                    MouseButton::Middle => Btn::Middle,
                    MouseButton::Back => {
                        if state == ElementState::Pressed {
                            b.go_back();
                        }
                        return;
                    }
                    MouseButton::Forward => {
                        if state == ElementState::Pressed {
                            b.go_forward();
                        }
                        return;
                    }
                    _ => return,
                };
                let (x, y) = if little.is_some() { b.little.iter().find(|l| Some(l.wid) == little).map(|l| l.mouse).unwrap_or((0.0, 0.0)) } else { b.mouse };
                ev = Some(if state == ElementState::Pressed { Ev::Down(btn, x, y) } else { Ev::Up(btn, x, y) });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 48.0, y * 48.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
                };
                ev = Some(Ev::Wheel(dx, dy));
            }
            WindowEvent::Touch(t) => {
                // a finger acts as the left mouse button
                let (x, y) = (t.location.x as f32 / scale, t.location.y as f32 / scale);
                let e = match t.phase {
                    winit::event::TouchPhase::Started => Ev::Down(Btn::Left, x, y),
                    winit::event::TouchPhase::Moved => Ev::Move(x, y),
                    _ => Ev::Up(Btn::Left, x, y),
                };
                if little.is_none() {
                    b.mouse = (x, y);
                    if matches!(e, Ev::Down(..)) {
                        b.handle(Ev::Move(x, y));
                    }
                }
                ev = Some(e);
            }
            // keys still held when the window gets the keyboard back (e.g. the F of a Ctrl+F
            // pressed inside a web page) arrive again as synthetic presses: not new typing
            WindowEvent::KeyboardInput { is_synthetic: true, .. } => {}
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Released && little.is_none() {
                    if let Some(k @ (K::Space | K::Enter)) = map_key(&event.logical_key) {
                        b.handle(Ev::KeyUp(k));
                        window.request_redraw();
                    }
                }
                if event.state == ElementState::Pressed {
                    let m = Mods { ctrl: self.mods.control_key(), shift: self.mods.shift_key(), alt: self.mods.alt_key(), meta: self.mods.super_key() };
                    if let Some(k) = map_key(&event.logical_key) {
                        let is_text_char = matches!(k, K::Char(_)) || k == K::Space;
                        let consumed_by_key = !(is_text_char && !m.ctrl && !m.meta && !m.alt);
                        if let Some(wid) = little {
                            b.handle_little(wid, Ev::Key(k, m));
                            if !consumed_by_key {
                                if let Some(t) = &event.text {
                                    b.handle_little(wid, Ev::Text(t.to_string()));
                                }
                            }
                        } else if consumed_by_key {
                            b.handle(Ev::Key(k, m));
                        } else if k == K::Space && b.cmd.is_none() && b.find.is_none() && b.rename.is_none() && b.active_tab().and_then(|t| t.page.as_ref()).and_then(|p| p.form.focused).is_none() {
                            b.handle(Ev::Key(K::Space, m));
                            if !m.shift {
                                b.handle(Ev::Text(" ".into()));
                            }
                        } else if let Some(t) = &event.text {
                            b.handle(Ev::Text(t.to_string()));
                        }
                    } else if let Some(t) = &event.text {
                        if !self.mods.control_key() && !self.mods.super_key() {
                            match little {
                                Some(wid) => b.handle_little(wid, Ev::Text(t.to_string())),
                                None => {
                                    b.handle(Ev::Text(t.to_string()));
                                }
                            }
                        }
                    }
                    window.request_redraw();
                    want_all = true;
                }
            }
            WindowEvent::RedrawRequested => {
                let size = window.inner_size();
                let (pw, ph) = (size.width.max(1), size.height.max(1));
                let win = self.wins.get_mut(&id).unwrap();
                if win.pm.as_ref().map(|p| p.width() != pw || p.height() != ph).unwrap_or(true) {
                    win.pm = Pixmap::new(pw, ph);
                    let _ = win.surface.resize(NonZeroU32::new(pw).unwrap(), NonZeroU32::new(ph).unwrap());
                }
                let pm = win.pm.as_mut().unwrap();
                let t0 = Instant::now();
                b.web_slots.retain(|s| s.win != little);
                if let Some(h) = self.web.as_mut() {
                    h.frames(little, &mut b.web_frames);
                }
                if let Some(wid) = little {
                    b.paint_little(wid, pm);
                } else {
                    b.scale = scale;
                    b.w = pw as f32 / scale;
                    b.h = ph as f32 / scale;
                    b.paint(pm);
                }
                let t2 = Instant::now();
                if let Some(h) = self.web.as_mut() {
                    h.sync(little, scale, &b.web_slots);
                }
                let t3 = Instant::now();
                if let Ok(mut buf) = win.surface.buffer_mut() {
                    let data = pm.data();
                    for (i, px) in buf.iter_mut().enumerate() {
                        let j = i * 4;
                        if j + 2 < data.len() {
                            *px = (data[j] as u32) << 16 | (data[j + 1] as u32) << 8 | data[j + 2] as u32;
                        }
                    }
                    window.pre_present_notify();
                    let _ = buf.present();
                }
                if frame_timing() {
                    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
                    let t4 = Instant::now();
                    eprintln!("[frame] {pw}x{ph} paint {:5.1}  sync {:5.1}  present {:5.1}  total {:5.1} ms", ms(t0, t2), ms(t2, t3), ms(t3, t4), ms(t0, t4));
                }
                return;
            }
            _ => {}
        }
        if let Some(e) = ev {
            if let Some(wid) = little {
                if let Ev::Move(..) = e {}
                b.handle_little(wid, e);
            } else {
                b.handle(e);
            }
            window.request_redraw();
            if let Some(m) = self.main {
                if let Some(w) = self.wins.get(&m) {
                    let icon = match b.cursor {
                        CursorKind::Default => CursorIcon::Default,
                        CursorKind::Pointer => CursorIcon::Pointer,
                        CursorKind::Text => CursorIcon::Text,
                        CursorKind::ResizeH => CursorIcon::EwResize,
                        CursorKind::Grab => CursorIcon::Grabbing,
                    };
                    w.window.set_cursor(icon);
                }
            }
        }
        self.process_requests(el);
        self.web_tick();
        if want_all {
            self.redraw_all();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(b) = self.browser.as_mut() else { return };
        b.maybe_save();
        if self.last_tick.elapsed() > Duration::from_secs(60) {
            b.auto_archive();
            self.last_tick = Instant::now();
        }
        let anim = b.wants_animation();
        if anim {
            if on_wayland(el) {
                // vsync: winit holds a redraw until the compositor's frame callback
                // (we call pre_present_notify before each present), so frames land
                // exactly on the display's refresh.
                self.redraw_all();
                el.set_control_flow(ControlFlow::Wait);
                if self.web.is_some() {
                    self.web_pump();
                    self.web_tick();
                }
                return;
            }
            // Elsewhere: frames on a fixed beat at the display's refresh rate, counted
            // from when the last one was due rather than from when painting finished
            // (that kept animations well under the refresh rate).
            let now = Instant::now();
            let period = self.frame_period();
            if now >= self.next_frame {
                self.redraw_all();
                self.next_frame += period;
                if self.next_frame <= now {
                    self.next_frame = now + period;
                }
            }
            el.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        } else {
            el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(1000)));
        }
        if self.web.is_some() {
            self.web_pump();
            self.web_tick();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let Some(b) = self.browser.as_mut() {
            b.save_state();
        }
        // Shut Servo down cleanly so it writes cookies and site storage to the profile.
        self.web = None;
    }
}

pub fn run(start_url: Option<String>, decorations: bool, little_only: bool) {
    if system_engine() {
        crate::webhost::WebHost::init_platform();
    }
    let el = EventLoop::<Wake>::with_user_event().build().expect("event loop");
    let proxy = el.create_proxy();
    let mut app = App { browser: None, proxy, wins: HashMap::new(), main: None, little_only, start_little: if little_only { start_url.clone() } else { None }, mods: ModifiersState::empty(), decorations, start_url, last_tick: Instant::now(), next_frame: Instant::now(), handoff: None, handoff_tx: None, web: None };
    // Hand-overs (a second launch, or on a Mac a link from another app) queue here
    // until the browser is up.
    let (htx, hrx) = std::sync::mpsc::channel();
    #[cfg(target_os = "macos")]
    {
        let tx = std::sync::Mutex::new(htx.clone());
        let proxy = app.proxy.clone();
        crate::macos::listen_for_urls(move |u| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(crate::instance::Msg::External(u));
            }
            let _ = proxy.send_event(Wake);
        });
    }
    app.handoff = Some(hrx);
    app.handoff_tx = Some(htx);
    let _ = el.run_app(&mut app);
    crate::instance::release();
}

/// Drift's logo (hand-drawn pixel art) as the window and taskbar icon.
fn app_icon() -> Option<winit::window::Icon> {
    static PNG: &[u8] = include_bytes!("../assets/logo/drift-256.png");
    let img = image::load_from_memory(PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

/// With DRIFT_TIMING set, prints how long each window frame took.
fn frame_timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DRIFT_TIMING").is_some())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn on_wayland(el: &ActiveEventLoop) -> bool {
    use winit::platform::wayland::ActiveEventLoopExtWayland;
    el.is_wayland()
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn on_wayland(_el: &ActiveEventLoop) -> bool {
    false
}
