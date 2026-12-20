//! Website permissions.
//!
//! Three different things live here and are kept apart on purpose:
//!
//! * **Permissions**: capabilities a site must ask the user for (Ask / Allow / Block, plus
//!   "Allow this time" for the session). Queried with `navigator.permissions.query`.
//! * **Site settings**: ordinary browser behaviour the user can switch per site or
//!   globally (JavaScript, images, pop-ups, third-party cookies). No prompts.
//! * **Permissions Policy features**: controlled by the *site* through the
//!   `Permissions-Policy` response header, not by the user. Shown read-only.
//!
//! Everything else in Chromium's list is an API Drift's engine does not implement; those
//! are listed honestly as unsupported, the API is absent (feature detection fails) and
//! `navigator.permissions.query` rejects their names.
//!
//! Decisions are stored per origin (`scheme://host[:port]`) in `permissions.json` in the
//! profile; "Allow this time" grants are kept in memory only.

use crate::net::{Jar, Url};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Setting {
    Ask,
    Allow,
    Block,
}

impl Setting {
    pub fn label(self) -> &'static str {
        match self {
            Setting::Ask => "Ask",
            Setting::Allow => "Allow",
            Setting::Block => "Block",
        }
    }
    pub fn parse(s: &str) -> Option<Setting> {
        match s.to_ascii_lowercase().as_str() {
            "ask" => Some(Setting::Ask),
            "allow" => Some(Setting::Allow),
            "block" => Some(Setting::Block),
            _ => None,
        }
    }
}

/// What a script sees: the Permissions API states.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Granted,
    Denied,
    Prompt,
}

impl State {
    pub fn js(self) -> &'static str {
        match self {
            State::Granted => "granted",
            State::Denied => "denied",
            State::Prompt => "prompt",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Prompted user permission.
    Permission,
    /// Plain per-site browser setting (Allow / Block).
    SiteSetting,
    /// Controlled by the site's Permissions-Policy header.
    Policy,
    /// Not implemented by Drift's engine.
    Unsupported,
}

pub struct Cap {
    /// Chromium's name for it (permission name, policy feature or content setting).
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// Default when the user hasn't chosen one.
    pub default: Setting,
    /// Valid choices (empty for policy / unsupported entries).
    pub choices: &'static [Setting],
    /// "Allow this time" is offered.
    pub once: bool,
    /// Only available in secure contexts.
    pub secure: bool,
    /// Also a Permissions-Policy feature (the site can switch it off for itself).
    pub policy: bool,
    pub about: &'static str,
}

const AAB: &[Setting] = &[Setting::Ask, Setting::Allow, Setting::Block];
const AB: &[Setting] = &[Setting::Allow, Setting::Block];

const fn perm(key: &'static str, label: &'static str, default: Setting, choices: &'static [Setting], once: bool, secure: bool, policy: bool, about: &'static str) -> Cap {
    Cap { key, label, kind: Kind::Permission, default, choices, once, secure, policy, about }
}
const fn site_set(key: &'static str, label: &'static str, default: Setting, about: &'static str) -> Cap {
    Cap { key, label, kind: Kind::SiteSetting, default, choices: AB, once: false, secure: false, policy: false, about }
}
const fn policy(key: &'static str, label: &'static str, about: &'static str) -> Cap {
    Cap { key, label, kind: Kind::Policy, default: Setting::Allow, choices: &[], once: false, secure: false, policy: true, about }
}
const fn none(key: &'static str, label: &'static str, about: &'static str) -> Cap {
    Cap { key, label, kind: Kind::Unsupported, default: Setting::Block, choices: &[], once: false, secure: false, policy: false, about }
}

const NO_DEVICE: &str = "Drift has no access to this kind of hardware, so the API isn't exposed to sites.";
const NO_SENSOR: &str = "Drift reads no device sensors, so the Generic Sensor API isn't exposed.";

pub const CAPS: &[Cap] = &[
    // ----- real, prompted permissions -----
    perm("notifications", "Notifications", Setting::Ask, AAB, true, true, false, "Sites can show notifications inside Drift with the Notification API."),
    perm("clipboard-read", "Clipboard read", Setting::Ask, AAB, true, true, true, "navigator.clipboard.readText() can read what you copied."),
    perm("clipboard-write", "Clipboard write", Setting::Allow, AB, false, true, true, "navigator.clipboard.writeText() after you click or type on the page."),
    perm("local-network-access", "Local network access", Setting::Ask, AAB, true, false, true, "Public sites contacting devices on your local network or this computer."),
    perm("automatic-downloads", "Automatic downloads", Setting::Ask, AAB, true, false, false, "Downloads a page starts by itself, without you clicking a link."),
    // ----- site settings -----
    site_set("javascript", "JavaScript", Setting::Allow, "Run the site's scripts."),
    site_set("images", "Images", Setting::Allow, "Load and show images."),
    site_set("popups", "Pop-ups and redirects", Setting::Block, "Windows opened by scripts without a click. Pop-ups you click for are always allowed."),
    site_set("third-party-cookies", "Third-party cookies", Setting::Allow, "Cookies sent with images, styles, scripts and requests to other sites."),
    // ----- Permissions Policy features Drift enforces -----
    Cap { key: "fullscreen", label: "Fullscreen", kind: Kind::Policy, default: Setting::Allow, choices: &[], once: false, secure: false, policy: true, about: "Element.requestFullscreen() after a click. Press Esc to leave. The site can disable it with Permissions-Policy." },
    policy("sync-xhr", "Synchronous XHR", "Synchronous XMLHttpRequest. Allowed unless the site's Permissions-Policy turns it off."),
    policy("document-domain", "Document domain", "Setting document.domain. Drift keeps origins isolated, so the setter has no effect."),
    // ----- not implemented by Drift's engine -----
    none("accelerometer", "Accelerometer", NO_SENSOR),
    none("ambient-light-sensor", "Ambient light sensor", NO_SENSOR),
    none("attribution-reporting", "Attribution Reporting", "The Attribution Reporting API isn't implemented."),
    none("autoplay", "Autoplay", "Drift doesn't play audio or video, so there is nothing to autoplay."),
    none("background-sync", "Background Sync", "Needs service workers, which Drift doesn't run."),
    none("background-fetch", "Background Fetch", "Needs service workers, which Drift doesn't run."),
    none("battery", "Battery status", "navigator.getBattery() isn't exposed."),
    none("bluetooth", "Bluetooth", NO_DEVICE),
    none("camera", "Camera", NO_DEVICE),
    none("compute-pressure", "Compute Pressure", "The Compute Pressure API isn't implemented."),
    none("direct-sockets", "Direct Sockets", "Raw TCP/UDP sockets aren't available to pages."),
    none("display-capture", "Display capture", "Screen sharing (getDisplayMedia) isn't implemented."),
    none("encrypted-media", "Encrypted media", "Drift has no media playback or DRM."),
    none("file-system-access", "File System Access", "showOpenFilePicker() and friends aren't implemented."),
    none("gamepad", "Gamepad", NO_DEVICE),
    none("geolocation", "Location", "Drift has no location source, so navigator.geolocation isn't exposed."),
    none("gyroscope", "Gyroscope", NO_SENSOR),
    none("hid", "HID devices", NO_DEVICE),
    none("idle-detection", "Idle detection", "The Idle Detection API isn't implemented."),
    none("keyboard-lock", "Keyboard lock", "navigator.keyboard.lock() isn't implemented."),
    none("keyboard-map", "Keyboard map", "navigator.keyboard.getLayoutMap() isn't implemented."),
    none("local-fonts", "Local fonts", "queryLocalFonts() isn't implemented."),
    none("magnetometer", "Magnetometer", NO_SENSOR),
    none("microphone", "Microphone", NO_DEVICE),
    none("midi", "MIDI", NO_DEVICE),
    none("midi-sysex", "MIDI SysEx", NO_DEVICE),
    none("nfc", "NFC", NO_DEVICE),
    none("payment-handler", "Payment handler", "The Payment Request / Handler APIs aren't implemented."),
    none("picture-in-picture", "Picture-in-Picture", "Drift doesn't play video."),
    none("pointer-lock", "Pointer lock", "requestPointerLock() isn't implemented."),
    none("run-ad-auction", "Protected Audience", "The Protected Audience (FLEDGE) API isn't implemented."),
    none("publickey-credentials-create", "Passkeys (create)", "WebAuthn isn't implemented."),
    none("publickey-credentials-get", "Passkeys (sign in)", "WebAuthn isn't implemented."),
    none("push", "Push notifications", "Needs service workers and a push service; Drift has neither."),
    none("screen-wake-lock", "Screen wake lock", "navigator.wakeLock isn't implemented."),
    none("serial", "Serial ports", NO_DEVICE),
    none("storage-access", "Storage access", "Drift doesn't load cross-site iframes, so there is no embedded storage to unlock."),
    none("persistent-storage", "Storage persistence", "Site storage is never evicted by Drift; navigator.storage.persist() isn't exposed."),
    none("usb", "USB devices", NO_DEVICE),
    none("xr-spatial-tracking", "VR / XR", "WebXR isn't implemented."),
    none("web-share", "Web Share", "navigator.share() isn't implemented."),
    none("window-management", "Window management", "getScreenDetails() isn't implemented."),
    none("sensors", "Motion sensors", NO_SENSOR),
    none("deviceorientation", "Device orientation", NO_SENSOR),
    none("devicemotion", "Device motion", NO_SENSOR),
    none("private-network-access", "Private Network Access (preflights)", "Superseded by Local network access above, which Drift enforces."),
    none("webtransport", "WebTransport", "WebTransport isn't implemented."),
    none("websocket", "WebSocket connections", "WebSockets aren't implemented: new WebSocket() fails with an error event."),
    none("webrtc", "WebRTC", "RTCPeerConnection isn't implemented."),
    none("sound", "Sound", "Drift doesn't play audio."),
    none("cross-origin-isolated", "Cross-origin isolation", "Drift doesn't support COOP/COEP isolation; crossOriginIsolated is always false."),
    none("execution-while-not-rendered", "Execution while not rendered", "Drift doesn't load iframes, so this policy has nothing to apply to."),
    none("execution-while-out-of-viewport", "Execution while outside viewport", "Drift doesn't load iframes, so this policy has nothing to apply to."),
    none("navigation-override", "Navigation override", "CSS spatial navigation isn't implemented."),
    none("browsing-topics", "Topics API", "document.browsingTopics() isn't implemented; no interests are tracked."),
    none("client-hints", "Client Hints", "Drift sends no UA Client Hints headers."),
    none("camera-pan-tilt-zoom", "Camera pan/tilt/zoom", NO_DEVICE),
];

pub fn cap(key: &str) -> Option<&'static Cap> {
    CAPS.iter().find(|c| c.key == key)
}

/// Controllable entries (permissions and site settings).
pub fn controllable() -> impl Iterator<Item = &'static Cap> {
    CAPS.iter().filter(|c| matches!(c.kind, Kind::Permission | Kind::SiteSetting))
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    defaults: BTreeMap<String, Setting>,
    #[serde(default)]
    sites: BTreeMap<String, BTreeMap<String, Setting>>,
}

struct Store {
    saved: Saved,
    session: HashSet<(String, String)>,
    loaded_from: std::path::PathBuf,
}

fn path() -> std::path::PathBuf {
    crate::state::data_dir().join("permissions.json")
}

fn store() -> std::sync::MutexGuard<'static, Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    let m = S.get_or_init(|| Mutex::new(Store { saved: Saved::default(), session: HashSet::new(), loaded_from: std::path::PathBuf::new() }));
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    if g.loaded_from != p {
        g.saved = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        g.session.clear();
        g.loaded_from = p;
    }
    g
}

fn save(s: &Store) {
    if let Some(d) = s.loaded_from.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&s.loaded_from, serde_json::to_string_pretty(&s.saved).unwrap_or_default());
}

/// `scheme://host[:port]` (default ports omitted).
pub fn origin_of(u: &Url) -> String {
    if u.host.is_empty() {
        return format!("{}:", u.scheme);
    }
    let def = (u.scheme == "https" && u.port == 443) || (u.scheme == "http" && u.port == 80) || u.port == 0;
    if def { format!("{}://{}", u.scheme, u.host) } else { format!("{}://{}:{}", u.scheme, u.host, u.port) }
}

/// Secure context per the spec's "potentially trustworthy origin" rules.
pub fn is_secure(u: &Url) -> bool {
    matches!(u.scheme.as_str(), "https" | "file" | "drift" | "wss") || is_loopback(&u.host)
}

fn is_loopback(h: &str) -> bool {
    h == "localhost" || h.ends_with(".localhost") || h == "127.0.0.1" || h.starts_with("127.") || h == "[::1]" || h == "::1"
}

/// Is a host on the local network or this machine (RFC 1918, link-local, loopback, .local)?
pub fn is_local_host(h: &str) -> bool {
    if is_loopback(h) || h.ends_with(".local") || h.ends_with(".internal") || h.ends_with(".lan") {
        return true;
    }
    let p: Vec<u8> = h.split('.').filter_map(|x| x.parse().ok()).collect();
    if p.len() == 4 && h.split('.').count() == 4 {
        return p[0] == 10 || (p[0] == 172 && (16..32).contains(&p[1])) || (p[0] == 192 && p[1] == 168) || (p[0] == 169 && p[1] == 254) || p[0] == 127;
    }
    h.starts_with("[fd") || h.starts_with("[fe80")
}

/// The user's stored choice for a site (site exception, else global default).
pub fn setting(origin: &str, key: &str) -> Setting {
    let Some(c) = cap(key) else { return Setting::Block };
    let s = store();
    s.saved.sites.get(origin).and_then(|m| m.get(key)).copied().or_else(|| s.saved.defaults.get(key).copied()).unwrap_or(c.default)
}

/// A site-specific exception, if any.
pub fn site_setting(origin: &str, key: &str) -> Option<Setting> {
    store().saved.sites.get(origin).and_then(|m| m.get(key)).copied()
}

pub fn default_setting(key: &str) -> Setting {
    let c = cap(key).map(|c| c.default).unwrap_or(Setting::Block);
    store().saved.defaults.get(key).copied().unwrap_or(c)
}

pub fn has_session_grant(origin: &str, key: &str) -> bool {
    store().session.contains(&(origin.to_string(), key.to_string()))
}

/// What a script on `url` gets for `key`, before any Permissions-Policy restrictions.
pub fn state(url: &Url, key: &str) -> Option<State> {
    let c = cap(key)?;
    if c.kind == Kind::Unsupported || c.kind == Kind::Policy {
        return None;
    }
    if c.secure && !is_secure(url) {
        return Some(State::Denied);
    }
    let o = origin_of(url);
    if has_session_grant(&o, key) {
        return Some(State::Granted);
    }
    Some(match setting(&o, key) {
        Setting::Allow => State::Granted,
        Setting::Block => State::Denied,
        Setting::Ask => State::Prompt,
    })
}

pub fn allowed(url: &Url, key: &str) -> bool {
    state(url, key) == Some(State::Granted)
}

pub fn set_site(origin: &str, key: &str, v: Option<Setting>) {
    let mut s = store();
    s.session.remove(&(origin.to_string(), key.to_string()));
    match v {
        Some(v) => {
            s.saved.sites.entry(origin.to_string()).or_default().insert(key.to_string(), v);
        }
        None => {
            if let Some(m) = s.saved.sites.get_mut(origin) {
                m.remove(key);
                if m.is_empty() {
                    s.saved.sites.remove(origin);
                }
            }
        }
    }
    save(&s);
}

pub fn grant_once(origin: &str, key: &str) {
    store().session.insert((origin.to_string(), key.to_string()));
}

pub fn set_default(key: &str, v: Setting) {
    let mut s = store();
    s.saved.defaults.insert(key.to_string(), v);
    save(&s);
}

/// Forget every choice for one site (including session grants).
pub fn clear_site(origin: &str) {
    let mut s = store();
    s.saved.sites.remove(origin);
    s.session.retain(|(o, _)| o != origin);
    save(&s);
}

/// Back to factory defaults for everything.
pub fn reset_all() {
    let mut s = store();
    s.saved = Saved::default();
    s.session.clear();
    save(&s);
}

/// Sites with exceptions or session grants: (origin, [(key, setting, session_only)]).
pub fn sites() -> Vec<(String, Vec<(String, Setting, bool)>)> {
    let s = store();
    let mut out: BTreeMap<String, Vec<(String, Setting, bool)>> = BTreeMap::new();
    for (o, m) in &s.saved.sites {
        out.entry(o.clone()).or_default().extend(m.iter().map(|(k, v)| (k.clone(), *v, false)));
    }
    for (o, k) in &s.session {
        out.entry(o.clone()).or_default().push((k.clone(), Setting::Allow, true));
    }
    out.into_iter().collect()
}

// ---------------- Permissions-Policy ----------------

/// Parsed `Permissions-Policy` header: feature -> allowlist ("*", "self", origins). An
/// empty list `()` disables the feature for the document.
#[derive(Clone, Default, Debug)]
pub struct Policy(pub BTreeMap<String, Vec<String>>);

impl Policy {
    pub fn parse(h: &str) -> Policy {
        let mut m = BTreeMap::new();
        for item in h.split(',') {
            let Some((k, v)) = item.split_once('=') else { continue };
            let v = v.trim();
            let list: Vec<String> = if v == "*" {
                vec!["*".into()]
            } else {
                v.trim_start_matches('(').trim_end_matches(')').split_whitespace().map(|t| t.trim_matches('"').to_string()).collect()
            };
            m.insert(k.trim().to_ascii_lowercase(), list);
        }
        Policy(m)
    }
    /// Does the top-level document at `origin` have `feature`? (Default allowlist is
    /// "self" for every feature Drift enforces, so unlisted means allowed.)
    pub fn allows(&self, feature: &str, origin: &str) -> bool {
        match self.0.get(feature) {
            None => true,
            Some(l) => l.iter().any(|x| x == "*" || x == "self" || x == origin),
        }
    }
}

// ---------------- third-party cookies ----------------

/// Rough registrable domain ("eTLD+1"): last two labels, or three for common two-part TLDs.
pub fn site_of(host: &str) -> String {
    let parts: Vec<&str> = host.trim_start_matches("www.").split('.').collect();
    if parts.len() <= 2 || parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        return host.to_string();
    }
    let n = parts.len();
    let two = ["co", "com", "org", "net", "ac", "gov", "edu"].contains(&parts[n - 2]) && parts[n - 1].len() == 2;
    parts[n - if two { 3 } else { 2 }..].join(".")
}

/// The cookie jar to use for a subresource of `top`, honouring the third-party cookie
/// setting of the top-level site.
pub fn jar_for(top: &Url, req: &Url, jar: Option<&Jar>) -> Option<Jar> {
    let jar = jar?.clone();
    if top.host.is_empty() || site_of(&top.host) == site_of(&req.host) {
        return Some(jar);
    }
    if setting(&origin_of(top), "third-party-cookies") == Setting::Block {
        None
    } else {
        Some(jar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_profile<T>(f: impl FnOnce() -> T) -> T {
        static L: Mutex<()> = Mutex::new(());
        let _g = L.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("drift-perm-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("DRIFT_PROFILE", &dir);
        let r = f();
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    #[test]
    fn defaults_and_exceptions() {
        with_profile(|| {
            let u = Url::parse("https://example.com/a").unwrap();
            assert_eq!(state(&u, "notifications"), Some(State::Prompt));
            set_site("https://example.com", "notifications", Some(Setting::Allow));
            assert_eq!(state(&u, "notifications"), Some(State::Granted));
            // other origins are unaffected
            assert_eq!(state(&Url::parse("https://other.com/").unwrap(), "notifications"), Some(State::Prompt));
            // revoke
            set_site("https://example.com", "notifications", Some(Setting::Block));
            assert_eq!(state(&u, "notifications"), Some(State::Denied));
            clear_site("https://example.com");
            assert_eq!(state(&u, "notifications"), Some(State::Prompt));
            // global default
            set_default("notifications", Setting::Block);
            assert_eq!(state(&u, "notifications"), Some(State::Denied));
            reset_all();
            assert_eq!(state(&u, "notifications"), Some(State::Prompt));
        });
    }

    #[test]
    fn session_grant_is_not_persisted() {
        with_profile(|| {
            let u = Url::parse("https://a.test/").unwrap();
            grant_once("https://a.test", "clipboard-read");
            assert!(allowed(&u, "clipboard-read"));
            let saved = std::fs::read_to_string(path()).unwrap_or_default();
            assert!(!saved.contains("clipboard-read"));
        });
    }

    #[test]
    fn secure_context_required() {
        with_profile(|| {
            let u = Url::parse("http://example.com/").unwrap();
            set_site("http://example.com", "notifications", Some(Setting::Allow));
            assert_eq!(state(&u, "notifications"), Some(State::Denied));
            assert!(is_secure(&Url::parse("http://localhost:8000/").unwrap()));
        });
    }

    #[test]
    fn unsupported_and_policy_have_no_state() {
        assert_eq!(state(&Url::parse("https://x.com/").unwrap(), "camera"), None);
        assert_eq!(state(&Url::parse("https://x.com/").unwrap(), "made-up"), None);
        let p = Policy::parse("fullscreen=(), sync-xhr=(self), clipboard-read=*");
        assert!(!p.allows("fullscreen", "https://x.com"));
        assert!(p.allows("sync-xhr", "https://x.com"));
        assert!(p.allows("geolocation", "https://x.com"));
    }

    #[test]
    fn catalogue_covers_every_requested_capability() {
        assert_eq!(CAPS.len(), 69);
        let mut keys = HashSet::new();
        for c in CAPS {
            assert!(keys.insert(c.key), "duplicate {}", c.key);
        }
    }

    #[test]
    fn third_party_detection() {
        assert_eq!(site_of("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(site_of("cdn.example.com"), "example.com");
        assert!(is_local_host("192.168.1.4"));
        assert!(!is_local_host("8.8.8.8"));
    }
}
