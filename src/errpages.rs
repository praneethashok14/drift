//! Drift's own status pages: a bright yellow card with a big emoticon, a short line of
//! copy and a "Try again" pill. The 404 burst and the 418 teapot are drawn here with
//! tiny-skia and embedded as data: PNGs (the engine has no SVG or emoji fonts).

use std::sync::OnceLock;
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform};

const INK: &str = "#18140a";
const YELLOW: &str = "#fdd60a";

/// What went wrong. `Status` carries an HTTP code; 200 means an empty response.
pub enum Problem<'a> {
    Status(u16),
    NoConnection,
    Other(&'a str),
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn page(p: Problem, url: &str) -> String {
    const CHECK: &str = "Check the address, or go back and try another way.";
    const THEM: &str = "It's them, not you. Try again in a little while.";
    let (face, title, sub): (&str, String, String) = match p {
        Problem::NoConnection => (":|", "No connection".into(), "The site can't be reached from here.".into()),
        Problem::Other(m) => (":(", "Couldn't open this".into(), m.to_string()),
        Problem::Status(code) => {
            let (f, t, s) = match code {
                200..=299 => (":D", "Everything went fine", "The server just had nothing to show you."),
                400 => (":(", "Bad request", CHECK),
                401 => (":(", "You need to sign in", CHECK),
                403 => (":(", "You can't come in here", CHECK),
                404 => ("burst", "Nothing here", CHECK),
                405 => (":(", "Method not allowed", CHECK),
                408 => (":(", "That took too long", CHECK),
                410 => (":(", "Gone for good", CHECK),
                418 => ("teapot", "I'm a teapot", "It refuses to brew coffee."),
                429 => (":(", "Too many requests", CHECK),
                451 => (":(", "Blocked for legal reasons", CHECK),
                500 => (";)", "The server broke", THEM),
                502 => (";)", "Bad gateway", THEM),
                503 => (";)", "Down for a moment", THEM),
                504 => (";)", "The server took too long", THEM),
                500..=599 => (";)", "The server broke", THEM),
                _ => (":(", "Something's off", CHECK),
            };
            (f, t.into(), s.into())
        }
    };
    let code_label = match p {
        Problem::Status(c) if c >= 300 => format!("{c} · "),
        _ => String::new(),
    };
    let art = match face {
        "burst" => format!(r#"<img class="art" src="{}" alt="">"#, burst_uri()),
        "teapot" => format!(r#"<img class="art tea" src="{}" alt="">"#, teapot_uri()),
        f => format!(r#"<div class="face">{}</div>"#, esc(f)),
    };
    format!(
        r#"<!doctype html><html><head><title>{code_label}{title}</title><style>
html, body {{ margin: 0; background: {YELLOW}; color: {INK}; font-family: Inter, sans-serif; }}
.wrap {{ text-align: center; padding: 110px 24px 80px; }}
.face {{ font-size: 168px; font-weight: 700; line-height: 1; letter-spacing: -6px; margin: 0 0 18px; }}
.art {{ width: 176px; height: 176px; margin: 0 0 14px; }}
.tea {{ width: 220px; height: 150px; }}
h1 {{ font-size: 36px; font-weight: 700; margin: 0 0 8px; }}
p {{ font-size: 14px; margin: 0 0 24px; }}
a.btn {{ display: inline-block; background: {INK}; color: {YELLOW}; border-radius: 999px; padding: 9px 20px; font-size: 13px; font-weight: 600; text-decoration: none; }}
</style></head><body><div class="wrap">{art}<h1>{title}</h1><p>{sub}</p><a class="btn" href="{href}">Try again</a></div></body></html>"#,
        title = esc(&title),
        sub = esc(&sub),
        href = esc(url),
    )
}

// ---------------- art ----------------

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn uri(pm: Pixmap) -> String {
    format!("data:image/png;base64,{}", b64(&pm.encode_png().unwrap_or_default()))
}

fn solid(r: u8, g: u8, b: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, 255);
    p.anti_alias = true;
    p
}

fn star(cx: f32, cy: f32, outer: f32, inner: f32, n: usize, jitter: &[f32]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for i in 0..n * 2 {
        let a = i as f32 / (n * 2) as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let r = if i % 2 == 0 { outer * jitter[(i / 2) % jitter.len()] } else { inner };
        let (x, y) = (cx + a.cos() * r, cy + a.sin() * r);
        if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
    }
    pb.close();
    pb.finish()
}

/// 💥-style collision burst.
pub fn burst_uri() -> &'static str {
    static U: OnceLock<String> = OnceLock::new();
    U.get_or_init(|| {
        let s = 352u32;
        let mut pm = Pixmap::new(s, s).unwrap();
        let c = s as f32 / 2.0;
        let jit = [1.0, 0.82, 0.95, 0.78, 1.0, 0.86, 0.92, 0.8, 0.98, 0.84, 0.9, 0.79];
        let id = Transform::identity();
        if let Some(p) = star(c, c, 170.0, 74.0, 12, &jit) {
            pm.fill_path(&p, &solid(240, 72, 60), FillRule::Winding, id, None);
        }
        if let Some(p) = star(c, c, 150.0, 64.0, 12, &jit) {
            pm.fill_path(&p, &solid(255, 150, 30), FillRule::Winding, id, None);
        }
        if let Some(p) = star(c, c, 112.0, 50.0, 12, &jit) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.shader = RadialGradient::new(
                Point::from_xy(c, c),
                Point::from_xy(c, c),
                110.0,
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(255, 255, 250, 255)),
                    GradientStop::new(0.35, Color::from_rgba8(255, 246, 170, 255)),
                    GradientStop::new(1.0, Color::from_rgba8(255, 196, 40, 255)),
                ],
                SpreadMode::Pad,
                id,
            )
            .unwrap();
            pm.fill_path(&p, &paint, FillRule::Winding, id, None);
        }
        uri(pm)
    })
}

/// A teapot silhouette with a :D on its belly.
pub fn teapot_uri() -> &'static str {
    static U: OnceLock<String> = OnceLock::new();
    U.get_or_init(|| {
        let (w, h) = (440u32, 300u32);
        let mut pm = Pixmap::new(w, h).unwrap();
        let id = Transform::identity();
        let ink = solid(0x18, 0x14, 0x0a);
        let yellow = solid(0xfd, 0xd6, 0x0a);
        // body: a squat rounded pot
        let mut pb = PathBuilder::new();
        pb.move_to(130.0, 120.0);
        pb.cubic_to(150.0, 92.0, 290.0, 92.0, 310.0, 120.0);
        pb.cubic_to(340.0, 160.0, 330.0, 250.0, 290.0, 276.0);
        pb.line_to(150.0, 276.0);
        pb.cubic_to(110.0, 250.0, 100.0, 160.0, 130.0, 120.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pm.fill_path(&p, &ink, FillRule::Winding, id, None);
        }
        // lid + knob
        let mut pb = PathBuilder::new();
        pb.move_to(150.0, 104.0);
        pb.cubic_to(160.0, 70.0, 280.0, 70.0, 290.0, 104.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pm.fill_path(&p, &ink, FillRule::Winding, id, None);
        }
        if let Some(p) = PathBuilder::from_circle(220.0, 48.0, 14.0) {
            pm.fill_path(&p, &ink, FillRule::Winding, id, None);
        }
        pm.fill_rect(tiny_skia::Rect::from_xywh(214.0, 56.0, 12.0, 20.0).unwrap(), &ink, id, None);
        // spout
        let mut pb = PathBuilder::new();
        pb.move_to(312.0, 170.0);
        pb.cubic_to(350.0, 170.0, 360.0, 120.0, 382.0, 104.0);
        pb.line_to(420.0, 116.0);
        pb.cubic_to(396.0, 150.0, 390.0, 230.0, 320.0, 250.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pm.fill_path(&p, &ink, FillRule::Winding, id, None);
        }
        // handle (thick ring on the left)
        let mut pb = PathBuilder::new();
        pb.move_to(128.0, 140.0);
        pb.cubic_to(40.0, 110.0, 10.0, 210.0, 70.0, 230.0);
        pb.cubic_to(95.0, 238.0, 120.0, 236.0, 136.0, 230.0);
        let mut st = Stroke::default();
        st.width = 26.0;
        st.line_cap = tiny_skia::LineCap::Round;
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &ink, &st, id, None);
        }
        // :D face in yellow
        for cy in [168.0, 214.0] {
            if let Some(p) = PathBuilder::from_circle(178.0, cy, 11.0) {
                pm.fill_path(&p, &yellow, FillRule::Winding, id, None);
            }
        }
        let mut pb = PathBuilder::new();
        // outer D
        pb.move_to(204.0, 150.0);
        pb.line_to(236.0, 150.0);
        pb.cubic_to(286.0, 150.0, 286.0, 232.0, 236.0, 232.0);
        pb.line_to(204.0, 232.0);
        pb.close();
        // inner counter
        pb.move_to(224.0, 168.0);
        pb.line_to(234.0, 168.0);
        pb.cubic_to(262.0, 168.0, 262.0, 214.0, 234.0, 214.0);
        pb.line_to(224.0, 214.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pm.fill_path(&p, &yellow, FillRule::EvenOdd, id, None);
        }
        uri(pm)
    })
}
