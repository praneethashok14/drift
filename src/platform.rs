//! Where things live, and how things are named, on Linux, Windows and macOS.

use std::path::PathBuf;

pub const MAC: bool = cfg!(target_os = "macos");
pub const WINDOWS: bool = cfg!(target_os = "windows");

/// The user's home folder.
/// The engine that shows web pages.
pub fn web_engine_name() -> &'static str {
    "Servo"
}

pub fn home() -> PathBuf {
    let var = if WINDOWS { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Where Drift keeps its profile (state, permissions, boosts, fishing saves).
/// `DRIFT_PROFILE` overrides it, for tests and portable installs.
///
/// - Linux: `$XDG_DATA_HOME/drift`, else `~/.local/share/drift`
/// - Windows: `%APPDATA%\Drift`
/// - macOS: `~/Library/Application Support/Drift`
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("DRIFT_PROFILE") {
        return p.into();
    }
    if WINDOWS {
        return std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming")).join("Drift");
    }
    if MAC {
        return home().join("Library").join("Application Support").join("Drift");
    }
    std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".local").join("share")).join("drift")
}

/// A folder from `~/.config/user-dirs.dirs` on Linux (e.g. XDG_DOWNLOAD_DIR), if set.
fn xdg_user_dir(key: &str) -> Option<PathBuf> {
    if WINDOWS || MAC {
        return None;
    }
    let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    let text = std::fs::read_to_string(cfg.join("user-dirs.dirs")).ok()?;
    for line in text.lines() {
        let Some(v) = line.trim().strip_prefix(key).and_then(|r| r.strip_prefix('=')) else { continue };
        let v = v.trim().trim_matches('"');
        let p = if let Some(rest) = v.strip_prefix("$HOME") { home().join(rest.trim_start_matches('/')) } else { PathBuf::from(v) };
        if p.is_absolute() && p != home() {
            return Some(p);
        }
    }
    None
}

/// Where downloads go.
pub fn downloads_dir() -> PathBuf {
    xdg_user_dir("XDG_DOWNLOAD_DIR").unwrap_or_else(|| home().join("Downloads"))
}

/// Where page captures go.
pub fn pictures_dir() -> PathBuf {
    xdg_user_dir("XDG_PICTURES_DIR").unwrap_or_else(|| home().join("Pictures"))
}

/// A shortcut written the Windows/Linux way ("Ctrl+Shift+T", "Alt+←"), as this
/// platform names it: on a Mac, "⌘⇧T" style is hard to read in small type, so
/// it becomes "Cmd+Shift+T" and "Option+←". Also works on `<kbd>Ctrl</kbd>` markup.
pub fn keys(s: &str) -> String {
    if !MAC {
        return s.to_string();
    }
    s.replace("Ctrl", "Cmd").replace("Alt+", "Option+").replace("Alt ", "Option ").replace(">Alt<", ">Option<")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        use WinBtn::*;
        assert_eq!(parse_gnome_layout("'appmenu:minimize,maximize,close'\n"), Some(ButtonLayout { left: vec![], right: vec![Min, Max, Close] }));
        assert_eq!(parse_gnome_layout("close,minimize,maximize:appmenu"), Some(ButtonLayout { left: vec![Close, Min, Max], right: vec![] }));
        assert_eq!(parse_gnome_layout("appmenu:close"), Some(ButtonLayout { left: vec![], right: vec![Close] }));
        assert_eq!(parse_kde_buttons("HIAX"), vec![Min, Max, Close]);
    }

    #[test]
    fn key_labels() {
        let k = keys("Ctrl+Shift+T");
        if MAC {
            assert_eq!(k, "Cmd+Shift+T");
        } else {
            assert_eq!(k, "Ctrl+Shift+T");
        }
    }
}

/// Registers Drift with Windows as a browser for the current user (no admin rights
/// needed), so it shows up under Settings → Default apps. Run by the installer as
/// `drift --register`, and by "Make Drift your default browser".
/// `undo` removes the entries again (`drift --unregister`, used by the uninstaller).
pub fn register_windows(undo: bool) -> Result<(), String> {
    if !WINDOWS {
        return Err("only needed on Windows".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().to_string();
    let open = format!("\"{exe}\" \"%1\"");
    let client = r"HKCU\Software\Clients\StartMenuInternet\Drift";
    let caps = format!(r"{client}\Capabilities");
    let reg = |args: &[&str]| -> Result<(), String> {
        let out = std::process::Command::new("reg").args(args).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    };
    if undo {
        let _ = reg(&["delete", r"HKCU\Software\RegisteredApplications", "/v", "Drift", "/f"]);
        let _ = reg(&["delete", client, "/f"]);
        let _ = reg(&["delete", r"HKCU\Software\Classes\DriftHTML", "/f"]);
        return Ok(());
    }
    let set = |key: &str, name: Option<&str>, val: &str| -> Result<(), String> {
        match name {
            Some(n) => reg(&["add", key, "/v", n, "/t", "REG_SZ", "/d", val, "/f"]),
            None => reg(&["add", key, "/ve", "/t", "REG_SZ", "/d", val, "/f"]),
        }
    };
    // what opens links and pages
    set(r"HKCU\Software\Classes\DriftHTML", None, "Drift HTML Document")?;
    set(r"HKCU\Software\Classes\DriftHTML", Some("URL Protocol"), "")?;
    set(r"HKCU\Software\Classes\DriftHTML\DefaultIcon", None, &format!("{exe},0"))?;
    set(r"HKCU\Software\Classes\DriftHTML\shell\open\command", None, &open)?;
    // the browser itself
    set(client, None, "Drift")?;
    set(&format!(r"{client}\DefaultIcon"), None, &format!("{exe},0"))?;
    set(&format!(r"{client}\shell\open\command"), None, &format!("\"{exe}\""))?;
    set(&caps, Some("ApplicationName"), "Drift")?;
    set(&caps, Some("ApplicationDescription"), "An Arc-inspired browser")?;
    set(&caps, Some("ApplicationIcon"), &format!("{exe},0"))?;
    for scheme in ["http", "https"] {
        set(&format!(r"{caps}\URLAssociations"), Some(scheme), "DriftHTML")?;
    }
    for ext in [".htm", ".html", ".xhtml"] {
        set(&format!(r"{caps}\FileAssociations"), Some(ext), "DriftHTML")?;
    }
    set(&format!(r"{caps}\StartMenu"), Some("StartMenuInternet"), "Drift")?;
    set(r"HKCU\Software\RegisteredApplications", Some("Drift"), r"Software\Clients\StartMenuInternet\Drift\Capabilities")?;
    Ok(())
}

/// A window button: minimise, maximise (fullscreen on macOS) or close.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WinBtn {
    Min,
    Max,
    Close,
}

/// Which window buttons the system puts on which side of the title bar, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonLayout {
    pub left: Vec<WinBtn>,
    pub right: Vec<WinBtn>,
}

impl ButtonLayout {
    fn right(v: Vec<WinBtn>) -> Self {
        ButtonLayout { left: vec![], right: v }
    }
}

/// Parses a GNOME `button-layout` value such as `appmenu:minimize,maximize,close`.
pub fn parse_gnome_layout(s: &str) -> Option<ButtonLayout> {
    let s = s.trim().trim_matches('\'').trim_matches('"');
    let (l, r) = s.split_once(':')?;
    let side = |p: &str| {
        p.split(',')
            .filter_map(|t| match t.trim() {
                "minimize" => Some(WinBtn::Min),
                "maximize" => Some(WinBtn::Max),
                "close" => Some(WinBtn::Close),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    Some(ButtonLayout { left: side(l), right: side(r) })
}

/// Parses KDE's `ButtonsOnLeft` / `ButtonsOnRight` letters (I minimise, A maximise, X close).
pub fn parse_kde_buttons(s: &str) -> Vec<WinBtn> {
    s.chars()
        .filter_map(|c| match c {
            'I' => Some(WinBtn::Min),
            'A' => Some(WinBtn::Max),
            'X' => Some(WinBtn::Close),
            _ => None,
        })
        .collect()
}

/// Whether the desktop is KDE Plasma (its Breeze window buttons look different).
pub fn kde() -> bool {
    !WINDOWS && !MAC && std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase().contains("kde")
}

/// Where this system puts its window buttons.
///
/// - macOS: the real traffic lights, top left.
/// - Windows: minimise, maximise, close, top right.
/// - Linux: KDE's kwinrc, or GNOME's (and most GTK desktops') `button-layout` setting.
///
/// `DRIFT_BUTTONS` (in GNOME's format) overrides it.
pub fn button_layout() -> ButtonLayout {
    use WinBtn::*;
    if let Some(l) = std::env::var("DRIFT_BUTTONS").ok().and_then(|v| parse_gnome_layout(&v)) {
        return l;
    }
    if MAC {
        return ButtonLayout { left: vec![Close, Min, Max], right: vec![] };
    }
    if WINDOWS {
        return ButtonLayout::right(vec![Min, Max, Close]);
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    if desktop.contains("kde") {
        let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
        let text = std::fs::read_to_string(cfg.join("kwinrc")).unwrap_or_default();
        let (mut left, mut right) = (String::from("MS"), String::from("HIAX"));
        let mut in_deco = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_deco = line == "[org.kde.kdecoration2]";
            } else if in_deco {
                if let Some(v) = line.strip_prefix("ButtonsOnLeft=") {
                    left = v.to_string();
                } else if let Some(v) = line.strip_prefix("ButtonsOnRight=") {
                    right = v.to_string();
                }
            }
        }
        return ButtonLayout { left: parse_kde_buttons(&left), right: parse_kde_buttons(&right) };
    }
    let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.wm.preferences", "button-layout"]).stderr(std::process::Stdio::null()).output();
    if let Some(l) = out.ok().filter(|o| o.status.success()).and_then(|o| parse_gnome_layout(&String::from_utf8_lossy(&o.stdout))) {
        if !l.left.is_empty() || !l.right.is_empty() {
            return l;
        }
    }
    ButtonLayout::right(vec![Min, Max, Close])
}
