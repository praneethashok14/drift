//! Site icons, kept with the profile (favicons/<host>.png) so history, the Library,
//! the command bar and restored tabs show them without loading the page.

use crate::browser::Browser;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// The key a site's icon is filed under: its host, without "www.".
pub fn site_key(url: &str) -> Option<String> {
    let u = crate::net::Url::parse(url)?;
    if u.scheme != "http" && u.scheme != "https" {
        return None;
    }
    let h = u.host.trim_start_matches("www.").to_ascii_lowercase();
    if h.is_empty() {
        return None;
    }
    Some(h.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect())
}

fn dir() -> std::path::PathBuf {
    crate::state::data_dir().join("favicons")
}

/// Icons are stored small: big enough for any place Drift draws one.
fn shrink(img: &Pixmap) -> Option<Pixmap> {
    const MAX: u32 = 64;
    let (w, h) = (img.width(), img.height());
    if w <= MAX && h <= MAX {
        return Some(img.clone());
    }
    let s = MAX as f32 / w.max(h) as f32;
    let (tw, th) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    let mut pm = Pixmap::new(tw, th)?;
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    pm.draw_pixmap(0, 0, img.as_ref(), &paint, tiny_skia::Transform::from_scale(s, s), None);
    Some(pm)
}

impl Browser {
    /// The saved icon for `url`'s site, if Drift has seen one.
    pub fn site_icon(&self, url: &str) -> Option<Arc<Pixmap>> {
        let key = site_key(url)?;
        if let Some(v) = self.site_icons.borrow().get(&key) {
            return v.clone();
        }
        let img = Pixmap::load_png(dir().join(format!("{key}.png"))).ok().map(Arc::new);
        self.site_icons.borrow_mut().insert(key, img.clone());
        img
    }

    /// Files away any icon a tab has that isn't saved yet.
    pub fn save_site_icons(&mut self) {
        let mut found: Vec<(String, Arc<Pixmap>)> = vec![];
        let mut look = |url: &str, fav: &Option<Arc<Pixmap>>| {
            if let (Some(f), Some(k)) = (fav, site_key(url)) {
                found.push((k, f.clone()));
            }
        };
        for sp in &self.spaces {
            for t in &sp.today {
                look(&t.url, &t.favicon);
            }
            for e in &sp.pinned {
                match e {
                    crate::browser::Entry::Tab(t) => look(&t.url, &t.favicon),
                    crate::browser::Entry::Folder(f) => f.tabs.iter().for_each(|t| look(&t.url, &t.favicon)),
                }
            }
        }
        for t in &self.favorites {
            look(&t.url, &t.favicon);
        }
        for (key, fav) in found {
            // the same picture as last time: nothing to do
            if self.site_icon_src.get(&key).is_some_and(|p| Arc::ptr_eq(p, &fav)) {
                continue;
            }
            self.site_icon_src.insert(key.clone(), fav.clone());
            let Some(small) = shrink(&fav) else { continue };
            if !self.read_only {
                let _ = std::fs::create_dir_all(dir());
                let _ = small.save_png(dir().join(format!("{key}.png")));
            }
            self.site_icons.borrow_mut().insert(key, Some(Arc::new(small)));
        }
    }
}
