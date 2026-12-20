//! Where things live, and how things are named, on Linux, Windows and macOS.

use std::path::PathBuf;

pub const MAC: bool = cfg!(target_os = "macos");
pub const WINDOWS: bool = cfg!(target_os = "windows");

/// The user's home folder.
/// The system web view that shows web pages on this platform.
pub fn web_engine_name() -> &'static str {
    if MAC {
        "WebKit (WKWebView)"
    } else if WINDOWS {
        "WebView2 (Microsoft Edge)"
    } else {
        "WebKitGTK"
    }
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
