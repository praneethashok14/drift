//! Drift's own status pages: a bright yellow card with a big emoticon, a short line of
//! copy and a "Try again" pill. The 404 burst and the 418 teapot are drawn here with
//! tiny-skia and embedded as data: PNGs (the engine has no SVG or emoji fonts).

use std::sync::OnceLock;
use tiny_skia::{Color, FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform};

const INK: &str = "#18140a";
const YELLOW: &str = "#fdd60a";

/// What went wrong. `Status` carries an HTTP code; 200 means an empty response.
pub enum Problem<'a> {
    /// An HTTP status, with what the response itself said ("HTTP 200 OK (nginx)") when
    /// there was a real response.
    Status(u16, Option<&'a str>),
    /// No network; carries the loader's error message for the fishing invitation.
    NoConnection(&'a str),
    Other(&'a str),
    /// A certificate error, e.g. `ERR_CERT_AUTHORITY_INVALID`.
    Cert(&'a str),
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const CERT_CSS: &str = r#"
html, body { margin: 0; background: #fdd60a; color: #18140a; font-family: Inter, sans-serif; }
.wrap { text-align: center; padding: 11vh 4vh 0; }
.face { font-size: 37.9vh; font-weight: 700; line-height: 40vh; height: 40vh; margin: 0 0 4.7vh; letter-spacing: -0.02em; }
h1 { font-size: 6.67vh; font-weight: 700; line-height: 1.15; letter-spacing: -0.01em; margin: 0 0 1.0vh; }
p { font-size: 2.57vh; line-height: 3.86vh; margin: 0 auto 1.6vh; max-width: 76vh; }
p.meta { font-size: 2.1vh; line-height: 3.14vh; margin: 0 auto 3.8vh; }
.btns { white-space: nowrap; }
a.btn { display: inline-block; border-radius: 999px; padding: 0 3.9vh; height: 6.1vh; line-height: 6.1vh; font-size: 2.4vh; font-weight: 600; text-decoration: none; margin: 0 0.8vh; border: 0.3vh solid #18140a; }
a.fill { background: #18140a; color: #fdd60a; }
a.line { background: #fdd60a; color: #18140a; }
"#;

/// The ":O" page shown when a site's certificate can't be trusted.
pub fn cert_page(url: &str, code: &str) -> String {
    let full = format!("drift://cert?e={}&u={}", enc(code), enc(url));
    format!(
        r#"<!doctype html><html><head><title>Privacy error</title><style>{CERT_CSS}</style></head><body><div class="wrap"><div class="face">:O</div><h1>This connection isn&#8217;t private</h1><p>This site couldn&#8217;t prove who it is, so someone could be<br>listening in. Don&#8217;t enter passwords or card details.</p><p class="meta">{u} &#183;<br>{c}</p><div class="btns"><a class="btn fill" href="drift://back">Go back</a><a class="btn line" href="{full}">See the full warning</a></div></div></body></html>"#,
        u = esc(url),
        c = esc(code),
        full = esc(&full),
    )
}

/// drift://cert: what the error means, and the way through for people who know the risk.
pub fn cert_details(url: &str, code: &str) -> String {
    let host = crate::net::Url::parse(url).map(|u| u.host).unwrap_or_default();
    let why = match code {
        "ERR_CERT_DATE_INVALID" => "The site&#8217;s certificate has expired or isn&#8217;t valid yet. Check that your computer&#8217;s clock is right.",
        "ERR_CERT_COMMON_NAME_INVALID" => "The certificate belongs to a different site than the one you asked for.",
        "ERR_CERT_REVOKED" => "The certificate was revoked by whoever issued it. Don&#8217;t continue.",
        "ERR_CERT_AUTHORITY_INVALID" => "The certificate wasn&#8217;t issued by anyone Drift trusts. It may be self-signed, or someone may be intercepting the connection.",
        _ => "The certificate couldn&#8217;t be checked.",
    };
    let go = format!("drift://cert-proceed?u={}", enc(url));
    format!(
        r#"<!doctype html><html><head><title>Privacy error</title><style>{CERT_CSS}</style></head><body><div class="wrap"><div class="face">:O</div><h1>Proceed with care</h1><p>{why} Drift stopped before sending anything to {h}.</p><p class="meta">{u} &#183;<br>{c}</p><div class="btns"><a class="btn fill" href="drift://back">Go back</a><a class="btn line" href="{go}">Continue to {h} (unsafe)</a></div></div></body></html>"#,
        h = esc(&host),
        u = esc(url),
        c = esc(code),
        go = esc(&go),
    )
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn page(p: Problem, url: &str) -> String {
    if let Problem::Cert(code) = p {
        return cert_page(url, code);
    }
    const CHECK: &str = "Check the address, or go back and try another way.";
    const THEM: &str = "It’s them, not you. Try again in a little while.";
    let (face, title, sub): (&str, String, String) = match p {
        Problem::NoConnection(_) => (":|", "No connection".into(), "The site can’t be reached from here.".into()),
        Problem::Other(m) => (":(", "Couldn’t open this".into(), m.to_string()),
        Problem::Cert(_) => unreachable!(),
        Problem::Status(code, _) => {
            let (f, t, s) = match code {
                200..=299 => (":D", "Everything went fine", "The server just had nothing to show you."),
                400 => (":(", "Bad request", CHECK),
                401 => (":(", "You need to sign in", CHECK),
                403 => (":(", "You can’t come in here", CHECK),
                404 => ("burst", "Nothing here", CHECK),
                405 => (":(", "Method not allowed", CHECK),
                408 => (":(", "That took too long", CHECK),
                410 => (":(", "Gone for good", CHECK),
                418 => ("teapot", "I’m a teapot", "It refuses to brew coffee."),
                429 => (":(", "Too many requests", CHECK),
                451 => (":(", "Blocked for legal reasons", CHECK),
                500 => (";)", "The server broke", THEM),
                502 => (";)", "Bad gateway", THEM),
                503 => (";)", "Down for a moment", THEM),
                504 => (";)", "The server took too long", THEM),
                500..=599 => (";)", "The server broke", THEM),
                _ => (":(", "Something’s off", CHECK),
            };
            (f, t.into(), s.into())
        }
    };
    let code_label = match p {
        Problem::Status(c, _) if c >= 300 => format!("{c} · "),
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
.wrap {{ text-align: center; padding: 12.3vh 4vh 0; }}
.box {{ height: 42vh; padding-top: 2.7vh; margin: 0 0 3.8vh; }}
.box.tb {{ height: 43.1vh; padding-top: 0; }}
.face {{ font-size: 38vh; font-weight: 700; line-height: 42vh; height: 42vh; letter-spacing: -0.02em; }}
.art {{ width: 46.5vh; height: 46.5vh; }}
.tea {{ width: 58vh; height: 44vh; }}
h1 {{ font-size: 7.3vh; font-weight: 700; line-height: 1.15; letter-spacing: -0.01em; margin: 0 0 1.2vh; }}
p {{ font-size: 2.8vh; line-height: 1.3; margin: 0 0 4.4vh; }}
a.btn {{ display: inline-block; background: {INK}; color: {YELLOW}; border-radius: 999px; padding: 0 4.5vh; height: 7.1vh; line-height: 7.1vh; font-size: 2.5vh; font-weight: 600; text-decoration: none; }}
p.says {{ font-size: 2.1vh; margin: -2.4vh 0 4.4vh; opacity: 0.72; }}
p.fish {{ font-size: 2.1vh; margin: 3.4vh 0 0; }}
p.fish a {{ color: {INK}; font-weight: 700; }}
</style></head><body><div class="wrap"><div class="box{tb}">{art}</div><h1>{title}</h1><p>{sub}</p>{says}<a class="btn" href="{href}">Try again</a>{extra}</div></body></html>"#,
        title = esc(&title),
        sub = esc(&sub),
        href = esc(url),
        tb = if face == "teapot" { " tb" } else { "" },
        extra = match p {
            Problem::NoConnection(err) => format!(
                r#"<p class="fish">Looks like you&#8217;ve drifted away from the internet. Fancy a little fishing? <a href="{}">Play Drift Fishing</a></p>"#,
                esc(&format!("drift://fishing?from={}&err={}", enc(url), enc(err)))
            ),
            _ => String::new(),
        },
        says = match p {
            Problem::Status(_, Some(s)) => format!(r#"<p class="says">What the website says: {}</p>"#, esc(s)),
            Problem::NoConnection(err) => format!(r#"<p class="says">What went wrong: {}</p>"#, esc(&net_error_code(err))),
            _ => String::new(),
        },
    )
}

/// The standard reason phrase for a status code, for responses that didn't send one
/// (HTTP/2 has none at all).
/// A network failure as the familiar browser error code (with the details after it).
pub fn net_error_code(err: &str) -> String {
    let e = err.to_ascii_lowercase();
    let code = if e.contains("dns") || e.contains("lookup") || e.contains("resolve") || e.contains("name or service") {
        "ERR_NAME_NOT_RESOLVED"
    } else if e.contains("refused") {
        "ERR_CONNECTION_REFUSED"
    } else if e.contains("timed out") || e.contains("timeout") {
        "ERR_CONNECTION_TIMED_OUT"
    } else if e.contains("reset") {
        "ERR_CONNECTION_RESET"
    } else if e.contains("unreachable") {
        "ERR_ADDRESS_UNREACHABLE"
    } else if e.contains("proxy") {
        "ERR_PROXY_CONNECTION_FAILED"
    } else if e.contains("closed") || e.contains("eof") {
        "ERR_CONNECTION_CLOSED"
    } else if e.contains("ssl") || e.contains("tls") || e.contains("handshake") {
        "ERR_SSL_PROTOCOL_ERROR"
    } else {
        "ERR_CONNECTION_FAILED"
    };
    let detail = err.trim();
    if detail.is_empty() { code.to_string() } else { format!("{code} ({})", detail.chars().take(120).collect::<String>()) }
}

pub fn reason_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK", 201 => "Created", 202 => "Accepted", 204 => "No Content", 205 => "Reset Content", 206 => "Partial Content",
        300 => "Multiple Choices", 301 => "Moved Permanently", 302 => "Found", 303 => "See Other", 304 => "Not Modified",
        307 => "Temporary Redirect", 308 => "Permanent Redirect",
        400 => "Bad Request", 401 => "Unauthorized", 402 => "Payment Required", 403 => "Forbidden", 404 => "Not Found",
        405 => "Method Not Allowed", 406 => "Not Acceptable", 407 => "Proxy Authentication Required", 408 => "Request Timeout",
        409 => "Conflict", 410 => "Gone", 411 => "Length Required", 412 => "Precondition Failed", 413 => "Content Too Large",
        414 => "URI Too Long", 415 => "Unsupported Media Type", 416 => "Range Not Satisfiable", 417 => "Expectation Failed",
        418 => "I'm a teapot", 421 => "Misdirected Request", 422 => "Unprocessable Content", 423 => "Locked", 425 => "Too Early",
        426 => "Upgrade Required", 428 => "Precondition Required", 429 => "Too Many Requests", 431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error", 501 => "Not Implemented", 502 => "Bad Gateway", 503 => "Service Unavailable",
        504 => "Gateway Timeout", 505 => "HTTP Version Not Supported", 507 => "Insufficient Storage", 508 => "Loop Detected",
        511 => "Network Authentication Required",
        _ => "",
    }
}

/// "HTTP 404 Not Found (nginx)": the status line as the site sent it, and its Server header.
pub fn website_says(code: u16, reason: &str, server: Option<&str>) -> String {
    let reason = if reason.is_empty() { reason_phrase(code) } else { reason };
    let mut s = format!("HTTP {code}");
    if !reason.is_empty() {
        s.push(' ');
        s.push_str(reason);
    }
    if let Some(sv) = server.map(str::trim).filter(|v| !v.is_empty()) {
        s.push_str(&format!(" ({sv})"));
    }
    s
}

// ---------------- art ----------------

pub(crate) fn b64(data: &[u8]) -> String {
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
