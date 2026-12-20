//! One Drift per profile. The running Drift listens on a loopback port written to
//! `<profile>/instance` together with a random token; a second launch (an app opening a
//! link, the user starting Drift again) hands its URL over and exits.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::time::Duration;

fn file() -> std::path::PathBuf {
    crate::state::data_dir().join("instance")
}

fn token() -> String {
    // RandomState is seeded from the OS's random source on every platform.
    use std::hash::{BuildHasher, Hasher};
    (0..2)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// What a launch asks the running Drift to do.
pub enum Msg {
    /// A link from another app (sign-in pages, "open in browser"...).
    External(String),
    /// Drift was started again without a URL: bring it forward.
    Show,
}

fn encode(m: &Msg) -> String {
    match m {
        Msg::External(u) => format!("external {}", u.replace(['\n', '\r'], "")),
        Msg::Show => "show".into(),
    }
}

/// Hand `m` to a running Drift. False when none is running.
pub fn forward(m: &Msg) -> bool {
    let Ok(s) = std::fs::read_to_string(file()) else { return false };
    let mut it = s.split_whitespace();
    let (Some(port), Some(tok)) = (it.next().and_then(|p| p.parse::<u16>().ok()), it.next()) else { return false };
    let Ok(mut c) = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(400)) else { return false };
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    if writeln!(c, "{tok} {}", encode(m)).is_err() {
        return false;
    }
    let mut ok = String::new();
    BufReader::new(c).read_line(&mut ok).is_ok() && ok.trim() == "ok"
}

/// Become the running Drift: accept hand-overs and pass them to the event loop.
pub fn listen(tx: Sender<Msg>, wake: crate::page::Waker) {
    let Ok(l) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(addr) = l.local_addr() else { return };
    let tok = token();
    let _ = std::fs::create_dir_all(crate::state::data_dir());
    if std::fs::write(file(), format!("{} {}\n", addr.port(), tok)).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(file(), std::fs::Permissions::from_mode(0o600));
    }
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let mut r = BufReader::new(&c);
            if r.read_line(&mut line).is_err() {
                continue;
            }
            let line = line.trim_end();
            let Some(rest) = line.strip_prefix(&tok).and_then(|r| r.strip_prefix(' ')) else { continue };
            let m = if rest == "show" {
                Msg::Show
            } else if let Some(u) = rest.strip_prefix("external ") {
                Msg::External(u.to_string())
            } else {
                continue;
            };
            let _ = (&c).write_all(b"ok\n");
            if tx.send(m).is_err() {
                break;
            }
            wake();
        }
    });
}

/// Called on exit so a stale file doesn't point at someone else's port.
pub fn release() {
    let _ = std::fs::remove_file(file());
}
