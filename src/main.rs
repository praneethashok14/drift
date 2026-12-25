// No console window behind Drift on Windows (debug builds keep it, for logs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Drift — an Arc-inspired browser. Web pages are drawn by Servo.
mod app;
mod boostedit;
mod notes;
mod library;
mod favicons;
mod errpages;
mod js;
mod jsglue;
mod browser;
mod engine;
mod fishing;
mod gfx;
mod gpu;
mod icons;
mod internal;
mod net;
mod page;
mod perms;
mod permui;
mod settings;
mod setup;
mod picker;
mod platform;
#[cfg(target_os = "macos")]
mod macos;
mod instance;
mod state;
mod ui;
mod webtab;
mod webhost;

use browser::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HELP: &str = "Drift — an Arc-inspired browser (web pages by Servo)

USAGE:
  drift [URL]                 Open Drift (optionally with a URL in a new tab)
  drift --little [URL]        Open just a Little Drift window (set as your default browser for links from other apps)
  drift --register            Windows: register Drift as a browser (for Default apps)
  drift --unregister          Windows: remove that registration
  drift --decorations [URL]   Use the system title bar instead of Drift's frameless window
  drift --headless [--size WxH] [--scale S] --script \"STEPS\"
      Drive the UI without a window and save screenshots. Steps separated by ';':
        open:URL  key:ctrl+t  type:text  press:enter  click:X,Y  rclick:X,Y
        move:X,Y  wheel:DY  wait:MS  idle  shot:FILE.png  cmd:NAME  js:CODE  jsfile:PATH
";

fn parse_key(s: &str) -> Option<(K, Mods)> {
    let mut m = Mods::default();
    let mut key = None;
    for part in s.split('+') {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => m.ctrl = true,
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            "meta" | "cmd" => m.meta = true,
            "enter" => key = Some(K::Enter),
            "esc" | "escape" => key = Some(K::Esc),
            "tab" => key = Some(K::Tab),
            "backspace" => key = Some(K::Back),
            "up" => key = Some(K::Up),
            "down" => key = Some(K::Down),
            "left" => key = Some(K::Left),
            "right" => key = Some(K::Right),
            "pgdn" | "pagedown" => key = Some(K::PgDn),
            "pgup" | "pageup" => key = Some(K::PgUp),
            "space" => key = Some(K::Space),
            "home" => key = Some(K::Home),
            "end" => key = Some(K::End),
            "plus" => key = Some(K::Char('=')),
            "minus" => key = Some(K::Char('-')),
            other => key = other.chars().next().map(K::Char),
        }
    }
    key.map(|k| (k, m))
}

fn headless(w: f32, h: f32, scale: f32, script: &str) {
    let mut b = Browser::new(Arc::new(|| {}), false);
    // Headless runs skip the walkthrough unless a script asks for it with `setup`.
    b.setup = None;
    // Scripted runs open tabs as they go: keep them out of your real profile. They
    // only save when DRIFT_PROFILE names a profile of their own.
    b.read_only = std::env::var_os("DRIFT_PROFILE").is_none();
    b.w = w;
    b.h = h;
    b.scale = scale;
    if let Some(a) = b.space().active.or(b.space().today.first().map(|t| t.id)) {
        b.activate(a);
    }
    let mut pm = tiny_skia::Pixmap::new((w * scale) as u32, (h * scale) as u32).unwrap();
    let settle = |b: &mut Browser, pm: &mut tiny_skia::Pixmap, max_ms: u64| {
        let t0 = Instant::now();
        loop {
            b.pump();
            b.paint(pm);
            let busy = b.wants_animation();
            if !busy || t0.elapsed() > Duration::from_millis(max_ms) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        // let images arrive
        let t1 = Instant::now();
        while t1.elapsed() < Duration::from_millis(300) {
            if b.pump() {
                b.paint(pm);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        b.paint(pm);
    };
    settle(&mut b, &mut pm, 15000);
    for step in script.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
        let xy = |a: &str| {
            let (x, y) = a.split_once(',').unwrap_or(("0", "0"));
            (x.trim().parse::<f32>().unwrap_or(0.0), y.trim().parse::<f32>().unwrap_or(0.0))
        };
        match cmd {
            "open" => {
                let u = b.input_to_url(arg);
                b.new_tab(&u);
            }
            "key" => {
                if let Some((k, m)) = parse_key(arg) {
                    b.handle(Ev::Key(k.clone(), m));
                    b.handle(Ev::KeyUp(k));
                }
            }
            "press" => {
                if let Some((k, m)) = parse_key(arg) {
                    b.handle(Ev::Key(k, m));
                }
            }
            "down" | "up" => {
                // press or release the left button without the other half (to hold)
                let (x, y) = xy(arg);
                b.handle(Ev::Move(x, y));
                b.handle(if cmd == "down" { Ev::Down(Btn::Left, x, y) } else { Ev::Up(Btn::Left, x, y) });
            }
            "keyup" => {
                if let Some((k, _)) = parse_key(arg) {
                    b.handle(Ev::KeyUp(k));
                }
            }
            "touch" => {
                // touch:X,Y>HOLD_MS — a finger press held for a while
                let (at, ms) = arg.split_once('>').unwrap_or((arg, "60"));
                let (x, y) = xy(at);
                b.mouse = (x, y);
                b.handle(Ev::Move(x, y));
                b.handle(Ev::Down(Btn::Left, x, y));
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(ms.parse().unwrap_or(60)) {
                    b.pump();
                    b.paint(&mut pm);
                    std::thread::sleep(Duration::from_millis(16));
                }
                b.handle(Ev::Up(Btn::Left, x, y));
            }
            "type" => {
                b.handle(Ev::Text(arg.to_string()));
            }
            "jsfile" => {
                if let (Some(p), Ok(code)) = (b.active_page_mut(), std::fs::read_to_string(arg)) {
                    p.js_eval(&code);
                }
            }
            "js" => {
                // js:CODE — run code in the active page (Drift's engine); console output
                // shows with DRIFT_JSDEBUG=1
                if let Some(p) = b.active_page_mut() {
                    p.js_eval(arg);
                }
            }
            "click" | "rclick" | "dblclick" | "drag" => {
                let (x, y) = xy(arg);
                let btn = if cmd == "rclick" { Btn::Right } else { Btn::Left };
                b.handle(Ev::Move(x, y));
                b.paint(&mut pm);
                if cmd == "drag" {
                    // drag:X1,Y1>X2,Y2
                    let (from, to) = arg.split_once('>').unwrap_or((arg, arg));
                    let (x1, y1) = xy(from);
                    let (x2, y2) = xy(to);
                    b.handle(Ev::Move(x1, y1));
                    b.paint(&mut pm);
                    b.handle(Ev::Down(Btn::Left, x1, y1));
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        b.handle(Ev::Move(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t));
                        b.paint(&mut pm);
                    }
                    b.handle(Ev::Up(Btn::Left, x2, y2));
                } else {
                    b.handle(Ev::Down(btn, x, y));
                    b.handle(Ev::Up(btn, x, y));
                    if cmd == "dblclick" {
                        b.handle(Ev::Down(btn, x, y));
                        b.handle(Ev::Up(btn, x, y));
                    }
                }
            }
            "mods" => {
                b.mods = Mods { ctrl: arg.contains("ctrl"), shift: arg.contains("shift"), alt: arg.contains("alt"), meta: false };
            }
            "move" => {
                let (x, y) = xy(arg);
                b.handle(Ev::Move(x, y));
            }
            "wheel" => {
                b.handle(Ev::Wheel(0.0, arg.parse().unwrap_or(-300.0)));
            }
            "wait" => {
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(arg.parse().unwrap_or(500)) {
                    b.pump();
                    b.paint(&mut pm);
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
            "idle" => settle(&mut b, &mut pm, 20000),
            "shot" => {
                b.paint(&mut pm);
                b.paint(&mut pm);
                pm.save_png(arg).expect("save");
                eprintln!("saved {arg}");
            }
            "lclick" | "lmove" | "ltype" | "lkey" => {
                if let Some(wid) = b.little.first().map(|l| l.wid) {
                    let (x, y) = xy(arg);
                    match cmd {
                        "lclick" => {
                            b.handle_little(wid, Ev::Move(x, y));
                            b.handle_little(wid, Ev::Down(Btn::Left, x, y));
                            b.handle_little(wid, Ev::Up(Btn::Left, x, y));
                        }
                        "lmove" => b.handle_little(wid, Ev::Move(x, y)),
                        "ltype" => b.handle_little(wid, Ev::Text(arg.to_string())),
                        _ => {
                            if let Some((k, m)) = parse_key(arg) {
                                b.handle_little(wid, Ev::Key(k, m));
                            }
                        }
                    }
                }
            }
            "setup" => b.start_setup(),
            "little" => {
                // render the first Little Drift window
                if let Some(l) = b.little.first_mut() {
                    l.scale = scale;
                }
                let wid = b.little.first().map(|l| l.wid);
                if let Some(wid) = wid {
                    let (lw, lh) = { let l = b.little.first().unwrap(); (l.w, l.h) };
                    let mut lpm = tiny_skia::Pixmap::new((lw * scale) as u32, (lh * scale) as u32).unwrap();
                    b.paint_little(wid, &mut lpm);
                    lpm.save_png(arg).expect("save");
                    eprintln!("saved {arg}");
                }
            }
            _ => eprintln!("unknown step {cmd}"),
        }
        b.pump();
        b.paint(&mut pm);
        b.requests.clear();
    }
    b.save_state();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return;
    }
    if let Some(flag) = args.iter().find(|a| *a == "--register" || *a == "--unregister") {
        // used by the Windows installer and uninstaller
        match platform::register_windows(flag == "--unregister") {
            Ok(()) => println!("done"),
            Err(e) => {
                eprintln!("drift {flag}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    gfx::prewarm_fonts();
    if args.iter().any(|a| a == "--headless") {
        let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        let (w, h) = get("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1280.0), b.parse().unwrap_or(800.0)))).unwrap_or((1280.0, 800.0));
        let scale = get("--scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
        headless(w, h, scale, &get("--script").unwrap_or_default());
        return;
    }
    let decorations = args.iter().any(|a| a == "--decorations");
    let url = args.iter().find(|a| !a.starts_with("--")).cloned();
    let little = args.iter().any(|a| a == "--little");
    // A Drift is already running: hand the link (or "come forward") to it.
    let msg = match &url {
        Some(u) => instance::Msg::External(u.clone()),
        None if little => instance::Msg::External(String::new()),
        None => instance::Msg::Show,
    };
    if instance::forward(&msg) {
        return;
    }
    // A link from another app (an OAuth sign-in, "open in browser") gets a Little Drift
    // window, like Arc, unless the user turned that off in Settings.
    let little = little || (url.is_some() && state::saved_external_little());
    app::run(url, decorations, little);
}
