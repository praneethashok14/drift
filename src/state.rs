//! Persisted browser state (JSON on disk).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct TabS {
    pub id: u64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub last_active: u64,
    #[serde(default)]
    pub home_url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub enum EntryS {
    Tab(TabS),
    Folder { id: u64, name: String, open: bool, tabs: Vec<TabS> },
}

#[derive(Serialize, Deserialize, Clone)]
pub struct SpaceS {
    pub id: u64,
    pub name: String,
    pub hue: f32,
    #[serde(default)]
    pub dark: bool,
    pub pinned: Vec<EntryS>,
    pub today: Vec<TabS>,
    #[serde(default)]
    pub active: Option<u64>,
    #[serde(default)]
    pub colors: Vec<(f32, f32)>,
    #[serde(default = "half")]
    pub intensity: f32,
    #[serde(default)]
    pub grain: f32,
    #[serde(default)]
    pub harmony: u8,
    #[serde(default)]
    pub cookies: HashMap<String, Vec<(String, String)>>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct HistS {
    pub url: String,
    pub title: String,
    pub time: u64,
    #[serde(default)]
    pub visits: u32,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ArchS {
    pub url: String,
    pub title: String,
    pub time: u64,
    #[serde(default)]
    pub space: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DownloadS {
    pub path: String,
    pub url: String,
    pub time: u64,
    pub bytes: usize,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct BoostS {
    #[serde(default)]
    pub night: bool,
    #[serde(default)]
    pub font: u8,
    #[serde(default)]
    pub zaps: Vec<String>,
    #[serde(default)]
    pub zoom: f32,
    #[serde(default)]
    pub reader: bool,
    /// Colour boost hue (degrees); None = off.
    #[serde(default)]
    pub tint: Option<f32>,
    #[serde(default)]
    pub tint_amt: f32,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct StateS {
    pub spaces: Vec<SpaceS>,
    pub favorites: Vec<TabS>,
    pub active_space: usize,
    #[serde(default)]
    pub history: Vec<HistS>,
    #[serde(default)]
    pub archive: Vec<ArchS>,
    #[serde(default)]
    pub downloads: Vec<DownloadS>,
    #[serde(default)]
    pub boosts: HashMap<String, BoostS>,
    #[serde(default)]
    pub routes: Vec<(String, u64)>,
    #[serde(default = "default_archive")]
    pub archive_hours: u64,
    #[serde(default = "default_sidebar")]
    pub sidebar_w: f32,
    #[serde(default = "yes")]
    pub sidebar_visible: bool,
    #[serde(default)]
    pub next_id: u64,
    /// Search engine key (see browser::SEARCH_ENGINES).
    #[serde(default)]
    pub search: String,
    /// Links from other apps open in Little Drift (else a new tab in the main window).
    #[serde(default = "yes")]
    pub external_little: bool,
    /// Engine for http(s) pages: "servo" or "drift" (empty: the default, Servo).
    #[serde(default)]
    pub engine: String,
    /// The first-run walkthrough has been finished (older profiles count as done).
    #[serde(default = "yes")]
    pub setup_done: bool,
}

/// Read one setting before the browser starts (for deciding how to launch).
/// The saved choice of engine for web pages ("drift" for Drift's own; else Servo).
pub fn saved_engine() -> String {
    std::fs::read_to_string(data_dir().join("state.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("engine").and_then(|b| b.as_str()).map(str::to_string))
        .unwrap_or_default()
}

pub fn saved_external_little() -> bool {
    std::fs::read_to_string(data_dir().join("state.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("external_little").and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

fn default_archive() -> u64 {
    12
}
fn default_sidebar() -> f32 {
    248.0
}
fn half() -> f32 {
    0.5
}
fn yes() -> bool {
    true
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn data_dir() -> std::path::PathBuf {
    crate::platform::data_dir()
}
