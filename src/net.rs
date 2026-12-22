//! Networking: URL parsing/resolution and a small HTTP/1.1 client (TLS via rustls).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String, // includes query
    pub fragment: Option<String>,
    pub raw: Option<String>, // for opaque schemes (data:, about:, drift:)
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (scheme, rest) = s.split_once(':')?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return None;
        }
        match scheme.as_str() {
            "http" | "https" => {
                let rest = rest.strip_prefix("//")?;
                let (rest, fragment) = match rest.split_once('#') {
                    Some((a, f)) => (a, Some(f.to_string())),
                    None => (rest, None),
                };
                let split = rest.find(|c| c == '/' || c == '?').unwrap_or(rest.len());
                let authority = &rest[..split];
                let authority = authority.rsplit('@').next().unwrap_or(authority);
                let mut path = rest[split..].to_string();
                if path.is_empty() || path.starts_with('?') {
                    path.insert(0, '/');
                }
                let default_port = if scheme == "https" { 443 } else { 80 };
                let (host, port) = match authority.rsplit_once(':') {
                    Some((h, p)) if !h.ends_with(']') || true => match p.parse::<u16>() {
                        Ok(port) => (h.to_string(), port),
                        Err(_) => (authority.to_string(), default_port),
                    },
                    _ => (authority.to_string(), default_port),
                };
                if host.is_empty() {
                    return None;
                }
                Some(Url { scheme, host: host.to_ascii_lowercase(), port, path: encode_path(&path), fragment, raw: None })
            }
            "file" => {
                let p = rest.trim_start_matches("//");
                let p = if p.starts_with('/') { p.to_string() } else { format!("/{}", p) };
                let (p, fragment) = match p.split_once('#') {
                    Some((a, f)) => (a.to_string(), Some(f.to_string())),
                    None => (p, None),
                };
                Some(Url { scheme, host: String::new(), port: 0, path: p, fragment, raw: None })
            }
            _ => Some(Url { scheme, host: String::new(), port: 0, path: String::new(), fragment: None, raw: Some(s.to_string()) }),
        }
    }

    pub fn to_string(&self) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        let mut s = match self.scheme.as_str() {
            "file" => format!("file://{}", self.path),
            _ => {
                let default = (self.scheme == "https" && self.port == 443) || (self.scheme == "http" && self.port == 80);
                if default {
                    format!("{}://{}{}", self.scheme, self.host, self.path)
                } else {
                    format!("{}://{}:{}{}", self.scheme, self.host, self.port, self.path)
                }
            }
        };
        if let Some(f) = &self.fragment {
            s.push('#');
            s.push_str(f);
        }
        s
    }

    pub fn without_fragment(&self) -> String {
        let mut u = self.clone();
        u.fragment = None;
        u.to_string()
    }

    pub fn resolve(&self, href: &str) -> Option<Url> {
        let href = href.trim();
        if href.is_empty() {
            let mut u = self.clone();
            u.fragment = None;
            return Some(u);
        }
        if let Some(colon) = href.find(':') {
            let sch = &href[..colon];
            if !sch.is_empty() && sch.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') && !sch.chars().next().unwrap().is_ascii_digit() {
                return Url::parse(href);
            }
        }
        if self.raw.is_some() {
            return None;
        }
        if let Some(rest) = href.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", self.scheme, rest));
        }
        let mut u = self.clone();
        u.fragment = None;
        if let Some(f) = href.strip_prefix('#') {
            u.fragment = Some(f.to_string());
            return Some(u);
        }
        let (href, frag) = match href.split_once('#') {
            Some((a, f)) => (a, Some(f.to_string())),
            None => (href, None),
        };
        u.fragment = frag;
        if href.starts_with('?') {
            let base = u.path.split('?').next().unwrap_or("/").to_string();
            u.path = format!("{}{}", base, href);
        } else if href.starts_with('/') {
            u.path = normalize(href);
        } else {
            let base = u.path.split('?').next().unwrap_or("/");
            let dir = &base[..base.rfind('/').map(|i| i + 1).unwrap_or(0)];
            u.path = normalize(&format!("{}{}", dir, href));
        }
        u.path = encode_path(&u.path);
        Some(u)
    }

    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host)
    }
}

fn encode_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for c in p.chars() {
        if c == ' ' {
            out.push_str("%20");
        } else if (c as u32) < 0x20 || (c as u32) > 0x7e {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{:02X}", b));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn normalize(path: &str) -> String {
    let (p, q) = match path.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (path, None),
    };
    let mut segs: Vec<&str> = vec![];
    let parts: Vec<&str> = p.split('/').collect();
    for (i, s) in parts.iter().enumerate() {
        match *s {
            "." => {
                if i == parts.len() - 1 {
                    segs.push("");
                }
            }
            ".." => {
                if segs.len() > 1 {
                    segs.pop();
                }
                if i == parts.len() - 1 {
                    segs.push("");
                }
            }
            _ => segs.push(s),
        }
    }
    let mut out = segs.join("/");
    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    if let Some(q) = q {
        out.push('?');
        out.push_str(q);
    }
    out
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 + 1 {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..(i + 3).min(b.len())]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = vec![];
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    /// The status line's reason phrase ("OK", "Not Found"); empty if the server sent none.
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub url: Url,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn content_type(&self) -> String {
        self.header("content-type").unwrap_or("").to_ascii_lowercase()
    }
}

// ---------- cookies (one jar per Space = profile) ----------
#[derive(Default, Debug)]
pub struct CookieJar {
    pub cookies: HashMap<String, Vec<(String, String)>>, // domain → (name, value)
}

pub type Jar = Arc<Mutex<CookieJar>>;

impl CookieJar {
    /// document.cookie (all cookies visible to this host).
    pub fn cookie_string(&self, host: &str) -> Option<String> {
        self.header_for(host)
    }
    pub fn set_cookie_string(&mut self, host: &str, c: &str) {
        self.store(host, c)
    }
    fn header_for(&self, host: &str) -> Option<String> {
        let mut parts = vec![];
        for (dom, list) in &self.cookies {
            if host == dom || host.ends_with(&format!(".{}", dom)) {
                for (k, v) in list {
                    parts.push(format!("{}={}", k, v));
                }
            }
        }
        if parts.is_empty() { None } else { Some(parts.join("; ")) }
    }
    fn store(&mut self, host: &str, set_cookie: &str) {
        let mut segs = set_cookie.split(';');
        let Some(kv) = segs.next() else { return };
        let Some((k, v)) = kv.split_once('=') else { return };
        let mut domain = host.to_string();
        for s in segs {
            if let Some((a, b)) = s.split_once('=') {
                if a.trim().eq_ignore_ascii_case("domain") {
                    let d = b.trim().trim_start_matches('.').to_ascii_lowercase();
                    if host == d || host.ends_with(&format!(".{}", d)) {
                        domain = d;
                    }
                }
            }
        }
        let list = self.cookies.entry(domain).or_default();
        let k = k.trim().to_string();
        list.retain(|(n, _)| *n != k);
        list.push((k, v.trim().to_string()));
    }
}

// ---------- certificate errors ----------

/// Hosts (`host:port`) the user chose to visit despite a certificate error, this session only.
fn cert_exceptions() -> &'static Mutex<std::collections::HashSet<String>> {
    static S: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn allow_cert(host: &str, port: u16) {
    cert_exceptions().lock().unwrap().insert(format!("{host}:{port}"));
}

pub fn cert_allowed(host: &str, port: u16) -> bool {
    cert_exceptions().lock().unwrap().contains(&format!("{host}:{port}"))
}

/// Maps a TLS failure message to a Chromium-style error code, if it was a certificate problem.
pub fn cert_error_code(msg: &str) -> Option<&'static str> {
    let m = msg.to_ascii_lowercase();
    if !(m.contains("certificate") || m.contains("unknownissuer")) {
        return None;
    }
    Some(if m.contains("revoked") {
        "ERR_CERT_REVOKED"
    } else if m.contains("expired") || m.contains("notvalidyet") || m.contains("not valid yet") || m.contains("not valid before") || m.contains("not valid after") {
        "ERR_CERT_DATE_INVALID"
    } else if m.contains("notvalidforname") || m.contains("not valid for name") {
        "ERR_CERT_COMMON_NAME_INVALID"
    } else if m.contains("unknownissuer") || m.contains("issuer") || m.contains("badsignature") || m.contains("self-signed") || m.contains("causedasendentity") {
        "ERR_CERT_AUTHORITY_INVALID"
    } else {
        "ERR_CERT_INVALID"
    })
}

/// Used only for hosts in `cert_exceptions`: still checks the handshake signatures, but
/// accepts a certificate chain the user was warned about and chose to trust anyway.
#[derive(Debug)]
struct ExceptionVerifier(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for ExceptionVerifier {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, msg: &[u8], cert: &rustls::pki_types::CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(msg, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, msg: &[u8], cert: &rustls::pki_types::CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(msg, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_exception_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(ExceptionVerifier(provider)))
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let native = rustls_native_certs::load_native_certs();
        for c in native.certs {
            let _ = roots.add(c);
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

fn no_proxy(host: &str) -> bool {
    let list = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).unwrap_or_default();
    list.split(',').map(|s| s.trim().trim_start_matches("*.").trim_start_matches('.')).filter(|s| !s.is_empty()).any(|d| host == d || host.ends_with(&format!(".{}", d)))
}

fn connect(url: &Url) -> Result<Box<dyn Stream + Send>, String> {
    let timeout = Duration::from_secs(20);
    let proxy = if url.scheme == "https" && !no_proxy(&url.host) {
        std::env::var("HTTPS_PROXY").or_else(|_| std::env::var("https_proxy")).ok().filter(|p| !p.is_empty())
    } else {
        None
    };
    let tcp = if let Some(p) = proxy {
        let pu = Url::parse(&p).ok_or("bad proxy url")?;
        let mut s = TcpStream::connect((pu.host.as_str(), pu.port)).map_err(|e| format!("proxy connect: {e}"))?;
        s.set_read_timeout(Some(timeout)).ok();
        write!(s, "CONNECT {h}:{p} HTTP/1.1\r\nHost: {h}:{p}\r\nUser-Agent: Drift/0.1\r\n\r\n", h = url.host, p = url.port).map_err(|e| e.to_string())?;
        let mut resp = vec![];
        let mut b = [0u8; 1];
        while !resp.ends_with(b"\r\n\r\n") {
            if s.read(&mut b).map_err(|e| e.to_string())? == 0 {
                break;
            }
            resp.push(b[0]);
            if resp.len() > 16384 {
                break;
            }
        }
        let line = String::from_utf8_lossy(&resp);
        let code = line.split_whitespace().nth(1).unwrap_or("0");
        if code != "200" {
            return Err(format!("Proxy refused connection to {} ({})", url.host, line.lines().next().unwrap_or("")));
        }
        s
    } else {
        use std::net::ToSocketAddrs;
        let addrs: Vec<_> = (url.host.as_str(), url.port).to_socket_addrs().map_err(|e| format!("Couldn't resolve {}: {e}", url.host))?.collect();
        let mut last = String::from("no address");
        let mut sock = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, Duration::from_secs(10)) {
                Ok(s) => {
                    sock = Some(s);
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        sock.ok_or_else(|| format!("Couldn't connect to {}: {last}", url.host))?
    };
    tcp.set_read_timeout(Some(timeout)).ok();
    tcp.set_write_timeout(Some(timeout)).ok();
    if url.scheme == "https" {
        let name = rustls::pki_types::ServerName::try_from(url.host.clone()).map_err(|e| e.to_string())?;
        let cfg = if cert_allowed(&url.host, url.port) { tls_exception_config() } else { tls_config() };
        let conn = rustls::ClientConnection::new(cfg, name).map_err(|e| e.to_string())?;
        Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
    } else {
        Ok(Box::new(tcp))
    }
}

fn read_all(s: &mut dyn Stream) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut chunk = vec![0u8; 64 * 1024];
    // what the headers say about where the body ends, worked out once they're in
    enum End {
        Unknown,
        Length(usize),
        Chunked(usize),
        Close,
    }
    let mut end = End::Unknown;
    loop {
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let before = buf.len();
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 64 * 1024 * 1024 {
                    break;
                }
                if let End::Unknown = end {
                    // only the new bytes (and 3 before them) can complete the header end
                    if let Some(p) = find(&buf[before.saturating_sub(3)..], b"\r\n\r\n") {
                        let hend = before.saturating_sub(3) + p;
                        let head = String::from_utf8_lossy(&buf[..hend]).to_ascii_lowercase();
                        end = if let Some(cl) = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()) {
                            End::Length(hend + 4 + cl)
                        } else if head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
                            End::Chunked(hend + 4)
                        } else {
                            End::Close
                        };
                    }
                }
                match end {
                    End::Length(total) if buf.len() >= total => break,
                    // the last chunk ("0" CRLF CRLF) ends the body; look in the body only,
                    // since the headers can end the same way (GitHub's last one is
                    // "X-XSS-Protection: 0")
                    End::Chunked(body) => {
                        let b = &buf[body..];
                        if b == b"0\r\n\r\n" || b.ends_with(b"\r\n0\r\n\r\n") {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                if buf.is_empty() {
                    return Err(e.to_string());
                }
                break;
            }
        }
    }
    Ok(buf)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let Some(nl) = find(b, b"\r\n") else { break };
        let size_s = String::from_utf8_lossy(&b[..nl]);
        let size = usize::from_str_radix(size_s.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = nl + 2;
        let end = (start + size).min(b.len());
        out.extend_from_slice(&b[start..end]);
        if end + 2 > b.len() {
            break;
        }
        b = &b[end + 2..];
    }
    out
}

pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) Drift/0.1 (own engine; like Gecko)";

pub fn fetch(url: &Url, method: &str, body: Option<&[u8]>, jar: Option<&Jar>) -> Result<Response, String> {
    fetch_with(url, method, body, &[], jar)
}

/// Request headers a page may not set (the browser owns them).
fn forbidden_header(k: &str) -> bool {
    matches!(
        k,
        "host" | "connection" | "content-length" | "cookie" | "cookie2" | "user-agent" | "accept-encoding" | "accept-charset" | "transfer-encoding" | "te" | "trailer" | "upgrade" | "keep-alive" | "expect" | "date" | "dnt" | "via" | "referer" | "origin"
    ) || k.starts_with("proxy-")
        || k.starts_with("sec-")
}

/// `fetch` with extra request headers (as a page's `fetch()` or XHR sets them).
pub fn fetch_with(url: &Url, method: &str, body: Option<&[u8]>, headers: &[(String, String)], jar: Option<&Jar>) -> Result<Response, String> {
    fetch_as(url, method, body, headers, &[], jar)
}

/// The `Sec-Fetch-Site` a request from `page` to `url` carries.
pub fn fetch_site(page: &Url, url: &Url) -> &'static str {
    if page.host.is_empty() {
        "none"
    } else if page.scheme == url.scheme && page.host == url.host && page.port == url.port {
        "same-origin"
    } else if crate::perms::site_of(&page.host) == crate::perms::site_of(&url.host) {
        "same-site"
    } else {
        "cross-site"
    }
}

/// `fetch_with` plus headers the browser itself sets (`browser`: Sec-Fetch-*, Referer,
/// Origin), which aren't filtered like the page's own.
pub fn fetch_as(url: &Url, method: &str, body: Option<&[u8]>, headers: &[(String, String)], browser: &[(String, String)], jar: Option<&Jar>) -> Result<Response, String> {
    let extra: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.replace(['\r', '\n'], " ")))
        .filter(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && !forbidden_header(k))
        .chain(browser.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.replace(['\r', '\n'], " "))))
        .collect();
    let mut url = url.clone();
    let mut method = method.to_string();
    let mut body = body.map(|b| b.to_vec());
    for _ in 0..10 {
        match url.scheme.as_str() {
            "data" => {
                let raw = url.raw.clone().unwrap_or_default();
                let rest = raw.splitn(2, ':').nth(1).unwrap_or("");
                let (meta, data) = rest.split_once(',').unwrap_or(("", rest));
                let bytes = if meta.ends_with(";base64") { base64_decode(&String::from_utf8_lossy(&percent_decode(data))) } else { percent_decode(data) };
                let ct = meta.trim_end_matches(";base64");
                let ct = if ct.is_empty() { "text/plain" } else { ct };
                return Ok(Response { status: 200, reason: "OK".into(), headers: vec![("content-type".into(), ct.into())], body: bytes, url });
            }
            "file" => {
                let p = String::from_utf8_lossy(&percent_decode(url.path.split('?').next().unwrap_or(""))).to_string();
                let meta = std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p))?;
                if meta.is_dir() {
                    let mut entries: Vec<String> = std::fs::read_dir(&p).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        if e.path().is_dir() { format!("{n}/") } else { n }
                    }).collect();
                    entries.sort();
                    let base = if p.ends_with('/') { p.clone() } else { format!("{p}/") };
                    let mut html = format!("<html><head><title>Index of {p}</title></head><body><h1>Index of {p}</h1><ul>");
                    html.push_str(&format!("<li><a href=\"file://{}\">../</a></li>", std::path::Path::new(&p).parent().map(|x| x.to_string_lossy().to_string()).unwrap_or("/".into())));
                    for e in entries {
                        html.push_str(&format!("<li><a href=\"file://{base}{e}\">{e}</a></li>"));
                    }
                    html.push_str("</ul></body></html>");
                    return Ok(Response { status: 200, reason: "OK".into(), headers: vec![("content-type".into(), "text/html".into())], body: html.into_bytes(), url });
                }
                let data = std::fs::read(&p).map_err(|e| format!("{}: {e}", p))?;
                let ct = guess_type(&p);
                return Ok(Response { status: 200, reason: "OK".into(), headers: vec![("content-type".into(), ct.into())], body: data, url });
            }
            "http" | "https" => {}
            s => return Err(format!("Drift doesn't know how to open {s}: links")),
        }
        let mut s = connect(&url)?;
        let has = |k: &str| extra.iter().any(|(n, _)| n == k);
        let mut req = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {USER_AGENT}\r\nAccept-Encoding: gzip, deflate\r\nConnection: close\r\n",
            url.path, if url.port == 443 || url.port == 80 { url.host.clone() } else { format!("{}:{}", url.host, url.port) }
        );
        if !has("accept") {
            req.push_str("Accept: text/html,application/xhtml+xml,text/css,image/*,*/*;q=0.8\r\n");
        }
        if !has("accept-language") {
            req.push_str("Accept-Language: en-US,en;q=0.9\r\n");
        }
        for (k, v) in &extra {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(j) = jar {
            if let Some(c) = j.lock().unwrap().header_for(&url.host) {
                req.push_str(&format!("Cookie: {c}\r\n"));
            }
        }
        if let Some(b) = &body {
            if !has("content-type") {
                req.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
            }
            req.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        if let Some(b) = &body {
            s.write_all(b).map_err(|e| e.to_string())?;
        }
        s.flush().ok();
        let raw = read_all(&mut *s)?;
        let hend = find(&raw, b"\r\n\r\n").ok_or("Malformed HTTP response")?;
        let head = String::from_utf8_lossy(&raw[..hend]).to_string();
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let status: u16 = status_line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let reason = status_line.splitn(3, ' ').nth(2).unwrap_or("").trim().to_string();
        let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        if let Some(j) = jar {
            let mut jar = j.lock().unwrap();
            for (k, v) in &headers {
                if k == "set-cookie" {
                    jar.store(&url.host, v);
                }
            }
        }
        let mut bodyb = raw[hend + 4..].to_vec();
        let get = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.to_ascii_lowercase());
        if get("transfer-encoding").map(|v| v.contains("chunked")).unwrap_or(false) {
            bodyb = dechunk(&bodyb);
        } else if let Some(cl) = get("content-length").and_then(|v| v.parse::<usize>().ok()) {
            bodyb.truncate(cl);
        }
        match get("content-encoding").as_deref() {
            Some("gzip") | Some("x-gzip") => {
                let mut d = flate2::read::GzDecoder::new(&bodyb[..]);
                let mut out = vec![];
                if d.read_to_end(&mut out).is_ok() || !out.is_empty() {
                    bodyb = out;
                }
            }
            Some("deflate") => {
                let mut d = flate2::read::ZlibDecoder::new(&bodyb[..]);
                let mut out = vec![];
                if d.read_to_end(&mut out).is_ok() {
                    bodyb = out;
                } else {
                    let mut d = flate2::read::DeflateDecoder::new(&bodyb[..]);
                    let mut out = vec![];
                    if d.read_to_end(&mut out).is_ok() {
                        bodyb = out;
                    }
                }
            }
            _ => {}
        }
        if (300..400).contains(&status) {
            if let Some(loc) = get("location").and(headers.iter().find(|(k, _)| k == "location").map(|(_, v)| v.clone())) {
                url = url.resolve(&loc).ok_or("bad redirect")?;
                if status != 307 && status != 308 {
                    method = "GET".into();
                    body = None;
                }
                continue;
            }
        }
        return Ok(Response { status, reason, headers, body: bodyb, url });
    }
    Err("Too many redirects".into())
}

pub fn guess_type(p: &str) -> &'static str {
    let l = p.to_ascii_lowercase();
    if l.ends_with(".html") || l.ends_with(".htm") || l.ends_with(".xhtml") {
        "text/html"
    } else if l.ends_with(".css") {
        "text/css"
    } else if l.ends_with(".png") {
        "image/png"
    } else if l.ends_with(".jpg") || l.ends_with(".jpeg") {
        "image/jpeg"
    } else if l.ends_with(".gif") {
        "image/gif"
    } else if l.ends_with(".webp") {
        "image/webp"
    } else if l.ends_with(".svg") {
        "image/svg+xml"
    } else if l.ends_with(".txt") || l.ends_with(".md") || l.ends_with(".rs") || l.ends_with(".toml") || l.ends_with(".json") || l.ends_with(".py") || l.ends_with(".js") {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}

/// Decode bytes to string honoring a charset hint (UTF-8 default, Latin-1 fallback).
pub fn decode_text(body: &[u8], content_type: &str) -> String {
    let latin = content_type.contains("iso-8859-1") || content_type.contains("windows-1252") || content_type.contains("latin1");
    if !latin {
        if let Ok(s) = std::str::from_utf8(body) {
            return s.trim_start_matches('\u{feff}').to_string();
        }
        // meta charset sniff
        let head = String::from_utf8_lossy(&body[..body.len().min(2048)]).to_ascii_lowercase();
        if !(head.contains("charset=iso-8859") || head.contains("charset=windows-125")) {
            return String::from_utf8_lossy(body).to_string();
        }
    }
    body.iter().map(|&b| b as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve() {
        let b = Url::parse("https://example.com/a/b/c.html?x=1#f").unwrap();
        assert_eq!(b.resolve("d.html").unwrap().to_string(), "https://example.com/a/b/d.html");
        assert_eq!(b.resolve("../d").unwrap().to_string(), "https://example.com/a/d");
        assert_eq!(b.resolve("/z").unwrap().to_string(), "https://example.com/z");
        assert_eq!(b.resolve("?q=2").unwrap().to_string(), "https://example.com/a/b/c.html?q=2");
        assert_eq!(b.resolve("//other.org/p").unwrap().to_string(), "https://other.org/p");
        assert_eq!(b.resolve("#top").unwrap().to_string(), "https://example.com/a/b/c.html?x=1#top");
        assert_eq!(Url::parse("http://h:8080").unwrap().to_string(), "http://h:8080/");
    }
}

#[cfg(test)]
mod chunk_end_tests {
    use super::*;
    struct Feed(Vec<Vec<u8>>);
    impl std::io::Read for Feed {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let c = self.0.remove(0);
            b[..c.len()].copy_from_slice(&c);
            Ok(c.len())
        }
    }
    impl std::io::Write for Feed {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn headers_ending_in_zero_are_not_the_last_chunk() {
        let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-XSS-Protection: 0\r\n\r\n".to_vec();
        let body = b"5\r\nhello\r\n0\r\n\r\n".to_vec();
        let mut f = Feed(vec![head, body]);
        let raw = read_all(&mut f).unwrap();
        assert!(raw.ends_with(b"hello\r\n0\r\n\r\n"));
    }
}
