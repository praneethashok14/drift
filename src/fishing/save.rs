//! Progress, kept in `fishing.json` in the profile folder next to state.json.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Record {
    pub count: u32,
    pub best_cm: f32,
    /// Unix seconds of the first catch.
    pub first: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub muted: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { master: 0.8, music: 0.5, sfx: 0.8, muted: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Stats {
    pub casts: u32,
    pub catches: u32,
    pub escapes: u32,
    pub biggest_cm: f32,
    pub biggest_id: String,
    pub seconds: f64,
    pub perfect: u32,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Save {
    #[serde(default)]
    pub caught: HashMap<String, Record>,
    #[serde(default)]
    pub achievements: Vec<String>,
    #[serde(default)]
    pub stats: Stats,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub location: usize,
    /// Journal lines, newest last.
    #[serde(default)]
    pub journal: Vec<String>,
    /// In-game day counter, for the journal.
    #[serde(default)]
    pub day: u32,
}

fn path() -> std::path::PathBuf {
    crate::state::data_dir().join("fishing.json")
}

impl Save {
    pub fn load() -> Save {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn store(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let p = path();
            let tmp = p.with_extension("json.tmp");
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }
    pub fn species_found(&self) -> usize {
        self.caught.len()
    }
    pub fn has(&self, a: &str) -> bool {
        self.achievements.iter().any(|x| x == a)
    }
}
