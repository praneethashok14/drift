//! Drift Fishing: a small pixel-art fishing game hidden at drift://fishing, and offered
//! on the no-connection page. Drawn natively into the tab (see `Browser::paint_panes`),
//! saved to `fishing.json` in the profile, and entirely offline.

mod art;
mod audio;
pub mod data;
mod px;
mod save;

use art::{BoatPose, Env, Light};
use audio::{Audio, Sfx};
use data::{Rarity, Shape, Species, When, ACHIEVEMENTS, LOCATIONS, SPECIES};
use px::*;
use save::Save;
use std::collections::HashMap;
use std::time::Instant;

// ---------------- palette ----------------

const INK: C = rgb(14, 16, 30);
const PANEL: C = rgb(30, 36, 62);
const PANEL2: C = rgb(44, 54, 90);
const CREAM: C = rgb(246, 238, 214);
const DIM: C = rgb(150, 156, 186);
const YELLOW: C = rgb(253, 214, 10);
const RED: C = rgb(232, 84, 80);
const GREEN: C = rgb(120, 214, 120);

// ---------------- public interface ----------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ptr {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Esc,
    Char(char),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GameReq {
    /// Leave the game, back to where the tab was before.
    Leave,
    /// Back to the no-connection page for this URL and error.
    ReturnTo { url: String, err: String },
}

// ---------------- state ----------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Screen {
    Loading,
    Title,
    Fish,
    Journal,
    Places,
    Records,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Start,
    Resume,
    Journal,
    Places,
    Records,
    Settings,
    Title,
    Leave,
    Pause,
    Back,
    Sel(usize),
    Page(i32),
    Travel(usize),
    Tab(u8),
    VolDown(u8),
    VolUp(u8),
    VolSet(u8),
    Mute,
    Reset,
    ResetYes,
    ResetNo,
    CatchOk,
}

struct Reel {
    zone: f32,
    zv: f32,
    fish: f32,
    target: f32,
    retarget: f32,
    progress: f32,
    perfect: bool,
    tick: f32,
}

struct Catch {
    sp: &'static Species,
    cm: f32,
    new_species: bool,
    record: bool,
    perfect: bool,
}

enum Fishing {
    Idle,
    Charge { power: f32, up: bool },
    Cast { t: f32, dur: f32, power: f32, to: (f32, f32) },
    Wait { t: f32, bite_at: f32, power: f32, at: (f32, f32), sp: &'static Species, nibble: f32 },
    Bite { t: f32, window: f32, at: (f32, f32), sp: &'static Species, power: f32 },
    Reeling { at: (f32, f32), sp: &'static Species, r: Reel, power: f32 },
    Landing { t: f32, from: (f32, f32), c: Catch },
    Caught { t: f32, c: Catch },
    Lost { t: f32, msg: &'static str },
}

struct Shadow {
    x: f32,
    d: f32,
    len: f32,
    dir: f32,
    speed: f32,
}

struct Ripple {
    x: f32,
    y: f32,
    t: f32,
    size: f32,
}

struct Jump {
    x: f32,
    y: f32,
    t: f32,
    sp: &'static Species,
    dir: f32,
}

struct Toast {
    text: String,
    sub: String,
    t: f32,
    color: C,
}

pub struct Game {
    save: Save,
    audio: Audio,
    buf: Buf,
    p: i32,
    t: f32,
    last: Option<Instant>,
    screen: Screen,
    paused: bool,
    confirm: bool,
    focus: usize,
    focus_n: usize,
    focus_acts: Vec<Act>,
    hits: Vec<(i32, i32, i32, i32, Act)>,
    day: f32,
    rain: f32,
    cloud: f32,
    fog: f32,
    target: (f32, f32, f32),
    weather_in: f32,
    fishing: Fishing,
    shadows: Vec<Shadow>,
    ripples: Vec<Ripple>,
    jump: Option<Jump>,
    next_jump: f32,
    duck_t: f32,
    birds_t: f32,
    toasts: Vec<Toast>,
    holding: bool,
    pointer: (f32, f32),
    pointer_down: bool,
    from: Option<String>,
    err: Option<String>,
    reqs: Vec<GameReq>,
    rng: u64,
    sel: usize,
    tab: u8,
    sprites: HashMap<(&'static str, i32), art::Sprite>,
    dirty_save: f32,
    visible: bool,
    /// Test autopilot (DRIFT_FISH_AUTO=1): hooks and reels by itself.
    auto: bool,
    /// Where Back leads from a menu screen.
    back_to: Screen,
}

impl Game {
    pub fn new() -> Game {
        let save = Save::load();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) | 1;
        let mut g = Game {
            audio: Audio::default(),
            buf: Buf::new(320, 200),
            p: 3,
            t: 0.0,
            last: None,
            screen: Screen::Loading,
            paused: false,
            confirm: false,
            focus: 0,
            focus_n: 0,
            focus_acts: vec![],
            hits: vec![],
            day: 0.36,
            rain: 0.0,
            cloud: 0.2,
            fog: 0.0,
            target: (0.0, 0.2, 0.0),
            weather_in: 90.0,
            fishing: Fishing::Idle,
            shadows: vec![],
            ripples: vec![],
            jump: None,
            next_jump: 6.0,
            duck_t: 30.0,
            birds_t: 12.0,
            toasts: vec![],
            holding: false,
            pointer: (0.0, 0.0),
            pointer_down: false,
            from: None,
            err: None,
            reqs: vec![],
            rng: seed,
            sel: 0,
            tab: 0,
            sprites: HashMap::new(),
            dirty_save: 0.0,
            visible: true,
            back_to: Screen::Title,
            auto: std::env::var("DRIFT_FISH_AUTO").is_ok(),
            save,
        };
        if g.save.location >= LOCATIONS.len() || !g.unlocked(g.save.location) {
            g.save.location = 0;
        }
        g.spawn_shadows();
        g
    }

    /// Where the player came from, when opened from the no-connection page.
    pub fn set_context(&mut self, from: Option<String>, err: Option<String>) {
        self.from = from.filter(|s| !s.is_empty());
        self.err = err.filter(|s| !s.is_empty());
    }

    pub fn offline(&self) -> bool {
        self.from.is_some()
    }

    pub fn take_requests(&mut self) -> Vec<GameReq> {
        std::mem::take(&mut self.reqs)
    }

    /// The tab stopped showing the game: quiet the audio and pause mid-fish.
    pub fn hidden(&mut self) {
        if self.visible {
            self.visible = false;
            self.audio.active(false);
            if self.screen == Screen::Fish && !matches!(self.fishing, Fishing::Idle) {
                self.paused = true;
            }
            self.holding = false;
            self.save.store();
        }
        self.last = None;
    }

    fn shown(&mut self) {
        if !self.visible {
            self.visible = true;
            self.audio.active(true);
        }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn unlocked(&self, i: usize) -> bool {
        self.save.species_found() >= LOCATIONS[i].needs
    }

    fn sfx(&mut self, s: Sfx) {
        self.audio.play(s);
    }

    fn wake_audio(&mut self) {
        if !self.audio.started() {
            let st = &self.save.settings;
            let (m, mu, sf) = if st.muted { (0.0, st.music, st.sfx) } else { (st.master, st.music, st.sfx) };
            self.audio.start(m, mu, sf);
        }
    }

    fn push_volumes(&self) {
        let st = &self.save.settings;
        self.audio.volumes(if st.muted { 0.0 } else { st.master }, st.music, st.sfx);
    }

    fn env(&self) -> Env {
        Env { loc: self.save.location, t: self.t, day: self.day, rain: self.rain, cloud: self.cloud, fog: self.fog, detail: true }
    }

    fn go(&mut self, s: Screen) {
        if matches!(s, Screen::Journal | Screen::Places | Screen::Records | Screen::Settings) && matches!(self.screen, Screen::Fish | Screen::Title) {
            self.back_to = self.screen;
        }
        self.screen = s;
        self.focus = 0;
        self.confirm = false;
        if s != Screen::Fish {
            self.holding = false;
        }
    }

    fn spawn_shadows(&mut self) {
        self.shadows.clear();
        for _ in 0..5 {
            let s = Shadow { x: self.rand(), d: 0.15 + self.rand() * 0.8, len: 6.0 + self.rand() * 10.0, dir: if self.rand() > 0.5 { 1.0 } else { -1.0 }, speed: 0.01 + self.rand() * 0.02 };
            self.shadows.push(s);
        }
    }


    fn phase(&self) -> &'static str {
        let l = art::light(&self.env());
        if l.night > 0.6 {
            "Night"
        } else if l.dusk > 0.5 {
            if self.day < 0.5 { "Dawn" } else { "Dusk" }
        } else if (self.day - 0.5).abs() < 0.07 {
            "Noon"
        } else if self.day < 0.5 {
            "Morning"
        } else {
            "Afternoon"
        }
    }

    fn weather_word(&self) -> &'static str {
        if self.rain > 0.45 {
            "Rain"
        } else if self.fog > 0.35 {
            "Fog"
        } else if self.cloud > 0.55 {
            "Cloudy"
        } else {
            "Clear"
        }
    }

    // ---------------- frame ----------------

    /// Advances and draws one frame into `pm` (the tab's pixmap, in device pixels).
    pub fn frame(&mut self, pm: &mut tiny_skia::Pixmap) {
        self.shown();
        let now = Instant::now();
        let dt = self.last.map(|l| now.duration_since(l).as_secs_f32()).unwrap_or(0.016).min(0.05);
        self.last = Some(now);
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        self.p = (h / 240).max(2);
        let (gw, gh) = ((w + self.p - 1) / self.p, (h + self.p - 1) / self.p);
        self.buf.resize(gw, gh);
        self.update(dt);
        self.hits.clear();
        self.focus_acts.clear();
        let mut b = std::mem::replace(&mut self.buf, Buf::new(1, 1));
        self.render(&mut b);
        b.present(pm, self.p);
        self.buf = b;
        self.focus_n = self.focus_acts.len();
        if self.focus_n > 0 && self.focus >= self.focus_n {
            self.focus = self.focus_n - 1;
        }
    }

    fn update(&mut self, dt: f32) {
        self.t += dt;
        self.save.stats.seconds += dt as f64;
        if self.screen == Screen::Loading && self.t > 1.6 {
            self.go(Screen::Title);
        }
        let running = !(self.screen == Screen::Fish && self.paused);
        if running {
            // clock: six minutes a day
            let before = self.day;
            self.day = (self.day + dt / 360.0) % 1.0;
            if self.day < before {
                self.save.day += 1;
            }
            // weather drifts toward a target, which changes now and then
            self.weather_in -= dt;
            if self.weather_in <= 0.0 {
                let r = self.rand();
                let cove = LOCATIONS[self.save.location].scene == data::Scene::Cove;
                self.target = if r < 0.55 {
                    (0.0, 0.15, 0.0)
                } else if r < 0.75 {
                    (0.0, 0.8, 0.0)
                } else if r < 0.92 && !cove {
                    (0.9, 1.0, 0.0)
                } else if !cove {
                    (0.0, 0.5, 0.7)
                } else {
                    (0.0, 0.4, 0.0)
                };
                self.weather_in = 70.0 + self.rand() * 90.0;
            }
            let k = (dt * 0.08).min(1.0);
            self.rain += (self.target.0 - self.rain) * k;
            self.cloud += (self.target.1 - self.cloud) * k;
            self.fog += (self.target.2 - self.fog) * k;
            for s in &mut self.shadows {
                s.x += s.dir * s.speed * dt;
                if s.x < -0.1 || s.x > 1.1 {
                    s.dir = -s.dir;
                }
            }
            self.ripples.retain_mut(|r| {
                r.t += dt;
                r.t < 1.4
            });
            // the occasional jumping fish
            self.next_jump -= dt;
            if self.next_jump <= 0.0 && self.jump.is_none() {
                let local: Vec<&'static Species> = SPECIES.iter().filter(|s| s.at & (1 << self.save.location) != 0 && s.rarity <= Rarity::Uncommon && matches!(s.shape, Shape::Fish | Shape::Long | Shape::Round)).collect();
                if !local.is_empty() {
                    let i = (self.rand() * local.len() as f32) as usize % local.len();
                    let (x, y, dir) = (0.35 + self.rand() * 0.6, 0.15 + self.rand() * 0.6, if self.rand() > 0.5 { 1.0 } else { -1.0 });
                    self.jump = Some(Jump { x, y, t: 0.0, sp: local[i], dir });
                }
                self.next_jump = 7.0 + self.rand() * 14.0;
            }
            if let Some(j) = &mut self.jump {
                j.t += dt;
                if j.t > 1.4 {
                    self.jump = None;
                }
            }
            self.duck_t -= dt;
            if self.duck_t < -26.0 {
                self.duck_t = 40.0 + self.rand() * 60.0;
            }
            self.birds_t -= dt;
            if self.birds_t < -14.0 {
                self.birds_t = 20.0 + self.rand() * 30.0;
            }
            if self.screen == Screen::Fish {
                self.update_fishing(dt);
            }
        }
        self.toasts.retain_mut(|t| {
            t.t += dt;
            t.t < 4.0
        });
        self.dirty_save -= dt;
        if self.dirty_save < -30.0 {
            self.save.store();
            self.dirty_save = 0.0;
        }
    }

    fn water_point(&self, gw: i32, gh: i32, d: f32, x: f32) -> (f32, f32) {
        let hz = art::horizon_y(&self.env(), gh);
        (x * gw as f32, hz as f32 + d * (gh - hz) as f32)
    }

    fn boat(&self, gw: i32, gh: i32) -> (f32, f32) {
        let hz = art::horizon_y(&self.env(), gh) as f32;
        let x = (gw as f32 * 0.2).max(34.0);
        let y = hz + (gh as f32 - hz) * 0.45 + (self.t * 1.6).sin() * 0.8;
        (x, y)
    }

    fn rod_tip(&self, gw: i32, gh: i32) -> (f32, f32) {
        // matches art::draw_boat with the idle rod; close enough for aiming
        let (bx, by) = self.boat(gw, gh);
        (bx + 7.0 + 30.0 * 0.4f32.cos(), by - 12.0 - 30.0 * 0.4f32.sin())
    }

    fn pick_species(&mut self, power: f32) -> &'static Species {
        let l = art::light(&self.env());
        let loc = self.save.location;
        let mut pool: Vec<(&'static Species, f32)> = vec![];
        for s in SPECIES {
            if s.at & (1 << loc) == 0 {
                continue;
            }
            let ok = match s.when {
                When::Any => true,
                When::Night => l.night > 0.5,
                When::Day => l.night < 0.3,
                When::Rain => self.rain > 0.4,
                When::NightRain => l.night > 0.5 || self.rain > 0.5,
                When::Offline => self.offline(),
                When::Repeat(id) => self.save.caught.contains_key(id),
            };
            if !ok {
                continue;
            }
            let inside = power >= s.dist.0 - 0.05 && power <= s.dist.1 + 0.05;
            if s.rarity == Rarity::Secret && !inside {
                continue;
            }
            let mut w = s.rarity.weight() * if inside { 1.0 } else { 0.2 };
            // far casts favour the rarer things
            if s.rarity >= Rarity::Rare {
                w *= 0.6 + power;
            }
            if s.when == When::Offline {
                w *= 4.0;
            }
            pool.push((s, w));
        }
        let total: f32 = pool.iter().map(|p| p.1).sum();
        let mut r = self.rand() * total;
        for (s, w) in &pool {
            if r < *w {
                return s;
            }
            r -= w;
        }
        pool.first().map(|p| p.0).unwrap_or(&SPECIES[0])
    }

    fn update_fishing(&mut self, dt: f32) {
        let (gw, gh) = (self.buf.w, self.buf.h);
        if self.auto && !self.paused {
            match &self.fishing {
                Fishing::Bite { t, .. } if *t > 0.15 => self.press(),
                Fishing::Reeling { r, sp, .. } => {
                    let zw = 0.36 - 0.17 * sp.fight;
                    self.holding = r.fish - (r.zone + zw * 0.5) > r.zv * 0.35;
                }
                _ => {}
            }
        }
        let st = std::mem::replace(&mut self.fishing, Fishing::Idle);
        self.fishing = match st {
            Fishing::Idle => Fishing::Idle,
            Fishing::Charge { mut power, mut up } => {
                power += if up { dt * 1.05 } else { -dt * 1.05 };
                if power >= 1.0 {
                    power = 1.0;
                    up = false;
                } else if power <= 0.0 {
                    power = 0.0;
                    up = true;
                }
                Fishing::Charge { power, up }
            }
            Fishing::Cast { t, dur, power, to } => {
                let t = t + dt;
                if t >= dur {
                    self.sfx(Sfx::Plop);
                    self.ripples.push(Ripple { x: to.0, y: to.1, t: 0.0, size: 3.0 });
                    let sp = self.pick_species(power);
                    let wait = (2.2 + self.rand() * 5.5) * (1.0 - self.rain * 0.3);
                    Fishing::Wait { t: 0.0, bite_at: wait, power, at: to, sp, nibble: 1.0 + self.rand() * 1.5 }
                } else {
                    Fishing::Cast { t, dur, power, to }
                }
            }
            Fishing::Wait { t, bite_at, power, at, sp, mut nibble } => {
                let t = t + dt;
                nibble -= dt;
                if nibble <= 0.0 && t < bite_at - 0.8 {
                    self.ripples.push(Ripple { x: at.0, y: at.1, t: 0.0, size: 2.0 });
                    nibble = 1.2 + self.rand() * 2.0;
                }
                if t >= bite_at {
                    self.sfx(Sfx::Bite);
                    self.ripples.push(Ripple { x: at.0, y: at.1, t: 0.0, size: 5.0 });
                    Fishing::Bite { t: 0.0, window: 1.15 - sp.fight * 0.45, at, sp, power }
                } else {
                    Fishing::Wait { t, bite_at, power, at, sp, nibble }
                }
            }
            Fishing::Bite { t, window, at, sp, power } => {
                let t = t + dt;
                if t > window {
                    self.save.stats.escapes += 1;
                    self.sfx(Sfx::Escape);
                    Fishing::Lost { t: 0.0, msg: "It nibbled the bait and swam off." }
                } else {
                    Fishing::Bite { t, window, at, sp, power }
                }
            }
            Fishing::Reeling { at, sp, mut r, power } => {
                let f = sp.fight;
                let zw = 0.36 - 0.17 * f;
                r.zv += if self.holding { 2.7 } else { -2.3 } * dt;
                r.zv = r.zv.clamp(-1.6, 1.6);
                r.zone += r.zv * dt;
                if r.zone < 0.0 {
                    r.zone = 0.0;
                    r.zv = -r.zv * 0.3;
                }
                if r.zone > 1.0 - zw {
                    r.zone = 1.0 - zw;
                    r.zv = -r.zv * 0.3;
                }
                r.retarget -= dt;
                if r.retarget <= 0.0 {
                    let dart = self.rand() < f * 0.5;
                    r.target = if dart { if r.fish > 0.5 { self.rand() * 0.3 } else { 0.7 + self.rand() * 0.3 } } else { (r.fish + (self.rand() - 0.5) * (0.3 + f * 0.6)).clamp(0.02, 0.98) };
                    r.retarget = (1.3 - f) * (0.4 + self.rand() * 0.9);
                }
                let speed = 0.25 + f * 0.9;
                let d = r.target - r.fish;
                r.fish += d.signum() * (d.abs().min(speed * dt));
                let inside = r.fish >= r.zone && r.fish <= r.zone + zw;
                if inside {
                    r.progress += (0.30 - 0.1 * f) * dt;
                } else {
                    r.progress -= (0.14 + 0.2 * f) * dt;
                    r.perfect = false;
                }
                if self.holding {
                    r.tick -= dt;
                    if r.tick <= 0.0 {
                        self.sfx(Sfx::Reel);
                        r.tick = 0.085;
                    }
                }
                if self.rand() < dt * 3.0 {
                    let rx = at.0 + (self.rand() - 0.5) * 6.0;
                    self.ripples.push(Ripple { x: rx, y: at.1, t: 0.0, size: 2.5 + f * 3.0 });
                }
                if r.progress >= 1.0 {
                    let c = self.land(sp, r.perfect, power);
                    self.sfx(Sfx::Splash);
                    Fishing::Landing { t: 0.0, from: at, c }
                } else if r.progress <= 0.0 {
                    self.save.stats.escapes += 1;
                    self.sfx(Sfx::Escape);
                    Fishing::Lost { t: 0.0, msg: if f > 0.6 { "It snapped the line. Next time!" } else { "The line went slack. It got away." } }
                } else {
                    Fishing::Reeling { at, sp, r, power }
                }
            }
            Fishing::Landing { t, from, c } => {
                let t = t + dt;
                if t > 0.75 {
                    self.sfx(if c.sp.rarity >= Rarity::Rare || c.new_species { Sfx::Rare } else { Sfx::Catch });
                    Fishing::Caught { t: 0.0, c }
                } else {
                    Fishing::Landing { t, from, c }
                }
            }
            Fishing::Caught { t, c } => Fishing::Caught { t: t + dt, c },
            Fishing::Lost { t, msg } => {
                let t = t + dt;
                if t > 2.0 {
                    Fishing::Idle
                } else {
                    Fishing::Lost { t, msg }
                }
            }
        };
        let _ = (gw, gh);
    }

    /// Records a catch and returns what to show.
    fn land(&mut self, sp: &'static Species, perfect: bool, _power: f32) -> Catch {
        let r = self.rand().powf(1.7);
        let cm = ((sp.cm.0 + (sp.cm.1 - sp.cm.0) * r) * 10.0).round() / 10.0;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let before_found = self.save.species_found();
        let rec = self.save.caught.entry(sp.id.to_string()).or_insert(save::Record { count: 0, best_cm: 0.0, first: now });
        let new_species = rec.count == 0;
        let record = !new_species && cm > rec.best_cm;
        rec.count += 1;
        rec.best_cm = rec.best_cm.max(cm);
        let st = &mut self.save.stats;
        st.catches += 1;
        if perfect {
            st.perfect += 1;
        }
        if cm > st.biggest_cm && sp.shape != Shape::Boot {
            st.biggest_cm = cm;
            st.biggest_id = sp.id.to_string();
        }
        let phase = self.phase().to_lowercase();
        let line = format!("Day {}, {}: {} {} cm at {}.", self.save.day + 1, phase, sp.name, fmt_cm(cm), LOCATIONS[self.save.location].name);
        self.save.journal.push(line);
        if self.save.journal.len() > 60 {
            self.save.journal.remove(0);
        }
        // achievements
        let l = art::light(&self.env());
        let s = &self.save;
        let boots = s.caught.get("boot").map(|r| r.count).unwrap_or(0);
        let checks: [(&str, bool); 13] = [
            ("first", s.stats.catches >= 1),
            ("ten", s.stats.catches >= 10),
            ("fifty", s.stats.catches >= 50),
            ("species10", s.species_found() >= 10),
            ("allplaces", s.species_found() >= LOCATIONS[4].needs),
            ("perfect", perfect),
            ("night", l.night > 0.5),
            ("rain", self.rain > 0.45),
            ("giant", cm >= 150.0),
            ("secret", sp.rarity == Rarity::Secret),
            ("offline", sp.id == "offline"),
            ("boots2", boots >= 2),
            ("duckfriend", sp.id == "duck"),
        ];
        let mut new_ach = vec![];
        for (id, ok) in checks {
            if ok && !self.save.has(id) {
                new_ach.push(id);
            }
        }
        for id in new_ach {
            self.save.achievements.push(id.to_string());
            if let Some(a) = ACHIEVEMENTS.iter().find(|a| a.id == id) {
                self.toasts.push(Toast { text: format!("\u{2605} {}", a.name), sub: a.how.to_string(), t: -0.9, color: YELLOW });
            }
            self.sfx(Sfx::Achieve);
        }
        // new places
        let after = self.save.species_found();
        for (i, loc) in LOCATIONS.iter().enumerate() {
            if loc.needs > before_found && loc.needs <= after && i > 0 {
                self.toasts.push(Toast { text: format!("New spot: {}", loc.name), sub: "Open Spots from the pause menu to travel.".into(), t: -1.2, color: GREEN });
            }
        }
        self.save.store();
        Catch { sp, cm, new_species, record, perfect }
    }

    // ---------------- input ----------------

    /// Pointer input in device pixels relative to the game's area.
    pub fn pointer(&mut self, ev: Ptr, x: f32, y: f32) {
        let (gx, gy) = (x / self.p as f32, y / self.p as f32);
        self.pointer = (gx, gy);
        match ev {
            Ptr::Down => {
                self.wake_audio();
                self.pointer_down = true;
                if let Some(a) = self.hit(gx, gy) {
                    self.act(a);
                    return;
                }
                if self.screen == Screen::Fish && !self.paused {
                    self.press();
                } else if self.screen == Screen::Loading {
                    self.go(Screen::Title);
                }
            }
            Ptr::Move => {
                if self.pointer_down && self.screen == Screen::Settings {
                    // dragging a volume bar
                    if let Some(Act::VolSet(i)) = self.hit(gx, gy) {
                        self.act(Act::VolSet(i));
                    }
                }
            }
            Ptr::Up => {
                self.pointer_down = false;
                if self.screen == Screen::Fish {
                    self.release();
                }
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<Act> {
        let (x, y) = (x as i32, y as i32);
        self.hits.iter().rev().find(|(hx, hy, hw, hh, _)| x >= *hx && y >= *hy && x < hx + hw && y < hy + hh).map(|h| h.4)
    }

    /// Keyboard input; returns true when the game used the key.
    pub fn key(&mut self, k: GKey, down: bool) -> bool {
        if !down {
            if matches!(k, GKey::Space | GKey::Enter) && self.screen == Screen::Fish {
                self.release();
                return true;
            }
            return false;
        }
        self.wake_audio();
        let menu = self.screen != Screen::Fish || self.paused || matches!(self.fishing, Fishing::Caught { .. });
        match k {
            GKey::Esc => {
                if self.confirm {
                    self.confirm = false;
                } else {
                    match self.screen {
                        Screen::Fish => {
                            self.paused = !self.paused;
                            self.focus = 0;
                            self.holding = false;
                            self.sfx(if self.paused { Sfx::Menu } else { Sfx::Back });
                        }
                        Screen::Title | Screen::Loading => self.reqs.push(self.leave_req()),
                        _ => self.act(Act::Back),
                    }
                }
                true
            }
            GKey::Char('m') | GKey::Char('M') => {
                self.save.settings.muted = !self.save.settings.muted;
                self.push_volumes();
                true
            }
            GKey::Char('j') | GKey::Char('J') if self.screen == Screen::Fish && !self.paused => {
                self.act(Act::Journal);
                true
            }
            GKey::Up | GKey::Down | GKey::Left | GKey::Right if self.screen == Screen::Journal => {
                let cols = self.journal_cols();
                let n = SPECIES.len() as i32;
                let d = match k {
                    GKey::Up => -cols,
                    GKey::Down => cols,
                    GKey::Left => -1,
                    _ => 1,
                };
                self.sel = (self.sel as i32 + d).rem_euclid(n) as usize;
                self.sfx(Sfx::Menu);
                true
            }
            GKey::Left | GKey::Right if self.screen == Screen::Settings && !self.confirm => {
                let row = self.focus as u8;
                if row < 3 {
                    self.act(if k == GKey::Left { Act::VolDown(row) } else { Act::VolUp(row) });
                }
                true
            }
            GKey::Up | GKey::Left if menu && self.focus_n > 0 => {
                self.focus = (self.focus + self.focus_n - 1) % self.focus_n;
                self.sfx(Sfx::Menu);
                true
            }
            GKey::Down | GKey::Right if menu && self.focus_n > 0 => {
                self.focus = (self.focus + 1) % self.focus_n;
                self.sfx(Sfx::Menu);
                true
            }
            GKey::Enter | GKey::Space => {
                if menu {
                    if let Some(a) = self.focus_acts.get(self.focus).copied() {
                        self.act(a);
                    }
                } else {
                    self.press();
                }
                true
            }
            GKey::Up | GKey::Down | GKey::Left | GKey::Right => true,
            _ => false,
        }
    }

    fn leave_req(&self) -> GameReq {
        match &self.from {
            Some(u) => GameReq::ReturnTo { url: u.clone(), err: self.err.clone().unwrap_or_default() },
            None => GameReq::Leave,
        }
    }

    fn press(&mut self) {
        self.holding = true;
        let (gw, gh) = (self.buf.w, self.buf.h);
        match &self.fishing {
            Fishing::Idle => {
                self.fishing = Fishing::Charge { power: 0.0, up: true };
            }
            Fishing::Wait { .. } => {
                // reel back in early
                self.fishing = Fishing::Lost { t: 1.2, msg: "Reeled in. Try another spot on the water." };
                self.holding = false;
            }
            Fishing::Bite { at, sp, power, .. } => {
                let (at, sp, power) = (*at, *sp, *power);
                let zw = 0.36 - 0.17 * sp.fight;
                self.fishing = Fishing::Reeling { at, sp, power, r: Reel { zone: 0.5 - zw / 2.0, zv: 0.0, fish: 0.5, target: 0.5, retarget: 0.3, progress: 0.32, perfect: true, tick: 0.0 } };
                self.sfx(Sfx::Splash);
            }
            Fishing::Caught { t, .. } if *t > 0.4 => {
                self.fishing = Fishing::Idle;
                self.holding = false;
                self.sfx(Sfx::Back);
            }
            _ => {}
        }
        let _ = (gw, gh);
    }

    fn release(&mut self) {
        self.holding = false;
        if let Fishing::Charge { power, .. } = self.fishing {
            let (gw, gh) = (self.buf.w, self.buf.h);
            let tip = self.rod_tip(gw, gh);
            let power = power.clamp(0.04, 1.0);
            let hz = art::horizon_y(&self.env(), gh) as f32;
            let tx = (tip.0 + 14.0 + power * (gw as f32 - tip.0 - 26.0)).min(gw as f32 - 8.0);
            let ty = hz + (gh as f32 - hz) * (0.62 - power * 0.5);
            self.save.stats.casts += 1;
            self.sfx(Sfx::Cast);
            self.fishing = Fishing::Cast { t: 0.0, dur: 0.45 + power * 0.45, power, to: (tx, ty) };
        }
    }

    fn act(&mut self, a: Act) {
        let back = matches!(a, Act::Back | Act::Resume | Act::ResetNo | Act::Title);
        self.sfx(if back { Sfx::Back } else { Sfx::Menu });
        match a {
            Act::Start => {
                self.go(Screen::Fish);
                self.paused = false;
            }
            Act::Resume => self.paused = false,
            Act::Pause => {
                self.paused = true;
                self.focus = 0;
                self.holding = false;
            }
            Act::Journal => self.go(Screen::Journal),
            Act::Places => {
                self.go(Screen::Places);
                self.sel = self.save.location;
            }
            Act::Records => {
                self.go(Screen::Records);
                self.tab = 0;
            }
            Act::Settings => self.go(Screen::Settings),
            Act::Title => {
                self.paused = false;
                self.fishing = Fishing::Idle;
                self.go(Screen::Title);
            }
            Act::Leave => {
                self.save.store();
                self.reqs.push(self.leave_req());
            }
            Act::Back => {
                // back to the lake (keeping the pause menu if it was open) or the title
                let to = self.back_to;
                self.go(to);
            }
            Act::Sel(i) => self.sel = i,
            Act::Page(d) => {
                let n = SPECIES.len() as i32;
                self.sel = (self.sel as i32 + d).rem_euclid(n) as usize;
            }
            Act::Travel(i) => {
                if self.unlocked(i) {
                    self.save.location = i;
                    self.fishing = Fishing::Idle;
                    self.ripples.clear();
                    self.jump = None;
                    self.spawn_shadows();
                    self.save.store();
                    self.go(Screen::Fish);
                    self.paused = false;
                    self.toasts.push(Toast { text: LOCATIONS[i].name.to_string(), sub: LOCATIONS[i].blurb.to_string(), t: 0.0, color: CREAM });
                }
            }
            Act::Tab(t) => self.tab = t,
            Act::VolDown(i) | Act::VolUp(i) => {
                let d = if matches!(a, Act::VolUp(_)) { 0.1 } else { -0.1 };
                let st = &mut self.save.settings;
                let v = match i {
                    0 => &mut st.master,
                    1 => &mut st.music,
                    _ => &mut st.sfx,
                };
                *v = ((*v + d) * 10.0).round().clamp(0.0, 10.0) / 10.0;
                self.push_volumes();
                self.dirty_save = 1.0;
            }
            Act::VolSet(i) => {
                if let Some((x, _, w, _, _)) = self.hits.iter().find(|h| h.4 == Act::VolSet(i)).copied() {
                    let k = ((self.pointer.0 - x as f32) / (w - 1) as f32).clamp(0.0, 1.0);
                    let st = &mut self.save.settings;
                    let v = match i {
                        0 => &mut st.master,
                        1 => &mut st.music,
                        _ => &mut st.sfx,
                    };
                    *v = (k * 10.0).round() / 10.0;
                    self.push_volumes();
                }
            }
            Act::Mute => {
                self.save.settings.muted = !self.save.settings.muted;
                self.push_volumes();
            }
            Act::Reset => {
                self.confirm = true;
                self.focus = 0;
            }
            Act::ResetYes => {
                let settings = self.save.settings.clone();
                self.save = Save { settings, ..Save::default() };
                self.save.store();
                self.save.location = 0;
                self.confirm = false;
                self.fishing = Fishing::Idle;
                self.spawn_shadows();
                self.toasts.push(Toast { text: "Progress reset".into(), sub: "A fresh start on Peaceful Lake.".into(), t: 0.0, color: CREAM });
            }
            Act::ResetNo => self.confirm = false,
            Act::CatchOk => {
                self.fishing = Fishing::Idle;
                self.holding = false;
            }
        }
        if !matches!(a, Act::VolSet(_) | Act::VolDown(_) | Act::VolUp(_)) {
            self.save.store();
        }
    }

    // ---------------- drawing ----------------

    fn render(&mut self, b: &mut Buf) {
        let e = self.env();
        let l = art::light(&e);
        let hz = art::horizon_y(&e, b.h);
        if self.screen == Screen::Loading {
            self.draw_loading(b);
            return;
        }
        art::draw_sky(b, &e, &l, hz);
        self.draw_birds(b, &l, hz);
        art::draw_scenery(b, &e, &l, hz);
        art::draw_water(b, &e, &l, hz);
        self.draw_life(b, &e, &l, hz);
        let in_game = self.screen == Screen::Fish;
        self.draw_boat_and_line(b, &e, &l, in_game);
        art::draw_weather(b, &e, &l, hz);
        match self.screen {
            Screen::Title => self.draw_title(b),
            Screen::Fish => {
                self.draw_hud(b);
                if self.paused {
                    self.draw_pause(b);
                }
            }
            Screen::Journal => self.draw_journal(b),
            Screen::Places => self.draw_places(b),
            Screen::Records => self.draw_records(b),
            Screen::Settings => self.draw_settings(b),
            Screen::Loading => {}
        }
        self.draw_toasts(b);
    }

    fn draw_loading(&mut self, b: &mut Buf) {
        b.fill(rgb(12, 18, 40));
        let (cx, cy) = (b.w / 2, b.h / 2);
        // a bobber dipping in a little ring of water
        let dip = ((self.t * 4.0).sin() * 1.5).round();
        for i in 0..3 {
            let k = ((self.t * 0.8 + i as f32 / 3.0) % 1.0) as f32;
            b.ring(cx as f32, cy as f32 + 4.0, 4.0 + k * 18.0, 1.5 + k * 5.0, rgb(90, 140, 220), 1.0 - k);
        }
        let l = Light { sunh: 1.0, night: 0.0, dusk: 0.0, lit: 1.0 };
        art::draw_bobber(b, cx as f32, cy as f32 + 4.0, dip, &l);
        let tips = ["Baiting hooks", "Untangling line", "Waking the fish", "Polishing the boat"];
        let tip = tips[((self.t * 1.3) as usize) % tips.len()];
        let dots = ".".repeat(1 + (self.t * 3.0) as usize % 3);
        b.text_c(cx, cy + 20, &format!("{tip}{dots}"), DIM);
        b.text_c(cx, cy - 26, "DRIFT FISHING", YELLOW);
    }

    fn draw_birds(&self, b: &mut Buf, l: &Light, hz: i32) {
        if self.birds_t < 0.0 && l.night < 0.5 && self.rain < 0.5 {
            let k = -self.birds_t / 14.0;
            let x = -20.0 + k * (b.w as f32 + 40.0);
            for i in 0..4 {
                let bx = x - i as f32 * 7.0;
                let by = hz as f32 * 0.3 + (i % 2) as f32 * 4.0 + i as f32 * 2.0;
                let flap = ((self.t * 7.0 + i as f32).sin() * 1.5).round() as i32;
                let c = art::tint(rgb(40, 40, 50), l);
                b.set(bx as i32, by as i32, c);
                b.set(bx as i32 - 1, by as i32 - 1 - flap.max(0), c);
                b.set(bx as i32 + 1, by as i32 - 1 - flap.max(0), c);
                b.set(bx as i32 - 2, by as i32 - 1 + flap.min(0), c);
                b.set(bx as i32 + 2, by as i32 - 1 + flap.min(0), c);
            }
        }
    }

    fn draw_life(&mut self, b: &mut Buf, e: &Env, l: &Light, hz: i32) {
        let hgt = (b.h - hz) as f32;
        let (gw, gh) = (b.w, b.h);
        // fish beneath the surface
        let shadows: Vec<(f32, f32, f32, f32)> = self.shadows.iter().map(|s| (s.x, s.d, s.len, s.dir)).collect();
        for (i, (x, d, len, dir)) in shadows.iter().enumerate() {
            let y = hz as f32 + d * hgt + 3.0;
            art::shadow_fish(b, x * gw as f32, y, len * (0.6 + d * 0.6), *dir, (self.t * 5.0 + i as f32).sin(), 0.22, l);
        }
        // the one coming for the bait
        if let Fishing::Wait { t, bite_at, at, sp, .. } = &self.fishing {
            let left = bite_at - t;
            if left < 2.2 {
                let k = 1.0 - left / 2.2;
                let len = (8.0 + sp.cm.1 / 12.0).min(22.0);
                let sx = at.0 + (1.0 - k) * 26.0;
                art::shadow_fish(b, sx, at.1 + 3.0, len, -1.0, (self.t * 9.0).sin(), 0.32 * k, l);
            }
        }
        // ripples
        for r in &self.ripples {
            let k = r.t / 1.4;
            b.ring(r.x, r.y, r.size * (0.5 + k * 2.5), r.size * (0.2 + k * 0.8), art::tint(rgb(220, 236, 250), l), 0.7 * (1.0 - k));
        }
        // a fish leaping
        if let Some((jt, jx, jy, jsp, jdir)) = self.jump.as_ref().map(|j| (j.t, j.x, j.y, j.sp, j.dir)) {
            let j = Jump { t: jt, x: jx, y: jy, sp: jsp, dir: jdir };
            let k = j.t / 1.1;
            let (x0, y0) = self.water_point(gw, gh, j.y, j.x);
            if k < 1.0 {
                let x = x0 + j.dir * k * 16.0;
                let y = y0 - (k * (1.0 - k) * 4.0) * 16.0;
                let sp = j.sp;
                let spr = sprite_in(&mut self.sprites, sp, 12);
                let (sw, sh) = (spr.w, spr.h);
                let spr = self.sprites.get(&(sp.id, 12)).unwrap();
                art::blit(b, spr, x as i32 - sw / 2, y as i32 - sh / 2, j.dir < 0.0, None, 1);
                if k < 0.15 || k > 0.85 {
                    art::splash(b, x0 + if k > 0.5 { j.dir * 16.0 } else { 0.0 }, y0, ((k - 0.85).max(0.0) / 0.15).min(1.0), 3.0, l);
                }
            } else {
                art::splash(b, x0 + j.dir * 16.0, y0, ((j.t - 1.1) / 0.3).min(1.0), 4.0, l);
            }
        }
        // a duck paddling by, on the gentler waters
        let scene = data::LOCATIONS[e.loc].scene;
        if self.duck_t < 0.0 && matches!(scene, data::Scene::Lake | data::Scene::Pond) {
            let k = -self.duck_t / 26.0;
            let x = gw as f32 + 10.0 - k * (gw as f32 + 20.0);
            let (_, y) = self.water_point(gw, gh, 0.12, 0.0);
            let c = art::tint(rgb(130, 96, 60), l);
            b.ellipse(x, y, 3.5, 1.8, c, 1.0);
            b.ellipse(x - 3.0, y - 2.5, 1.6, 1.6, art::tint(rgb(40, 110, 60), l), 1.0);
            b.set(x as i32 - 5, y as i32 - 2, art::tint(rgb(240, 170, 40), l));
            b.hline(x as i32 + 4, x as i32 + 8 + (self.t.sin() * 1.5) as i32, y as i32 + 1, art::tint(rgb(200, 220, 240), l));
        }
    }

    fn draw_boat_and_line(&mut self, b: &mut Buf, e: &Env, l: &Light, in_game: bool) {
        let (gw, gh) = (b.w, b.h);
        let (bx, by) = self.boat(gw, gh);
        let (rod, bend) = match &self.fishing {
            _ if !in_game => (0.5, 0.0),
            Fishing::Idle | Fishing::Lost { .. } | Fishing::Caught { .. } => (0.5 + (self.t * 0.8).sin() * 0.03, 0.0),
            Fishing::Charge { power, .. } => (0.5 + power * 1.1, 0.0),
            Fishing::Cast { t, dur, .. } => (1.6 - (t / dur).min(1.0) * 1.2, 0.0),
            Fishing::Wait { .. } => (0.4, 0.15),
            Fishing::Bite { t, .. } => (0.4 - (t * 30.0).sin().abs() * 0.15, 0.6),
            Fishing::Reeling { r, .. } => (0.55 + (self.t * 20.0).sin() * 0.03, 0.4 + (1.0 - r.progress) * 0.5 + if self.holding { 0.3 } else { 0.0 }),
            Fishing::Landing { .. } => (1.2, 0.0),
        };
        let tip = art::draw_boat(b, e, l, &BoatPose { x: bx, y: by, rod, bend });
        if !in_game {
            return;
        }
        match &self.fishing {
            Fishing::Charge { power, .. } => {
                // power gauge above the angler
                let (x, y) = (bx as i32 - 12, by as i32 - 32);
                b.panel(x, y, 26, 6, PANEL, INK);
                let fill = (22.0 * power) as i32;
                let c = mix(GREEN, RED, *power);
                b.rect(x + 2, y + 2, fill, 2, c);
                b.text_co(bx as i32 + 1, y - 9, "power", CREAM, INK);
            }
            Fishing::Cast { t, dur, to, .. } => {
                let k = (t / dur).min(1.0);
                let x = tip.0 + (to.0 - tip.0) * k;
                let y = tip.1 + (to.1 - tip.1) * k - (k * (1.0 - k) * 4.0) * 22.0;
                art::draw_line(b, l, tip, (x, y), 0.0);
                art::draw_bobber(b, x, y, 0.0, l);
            }
            Fishing::Wait { at, t, bite_at, nibble, .. } => {
                let bob = (self.t * 2.4).sin() * 0.6 + if *nibble > 1.0 && *nibble < 1.15 { 1.0 } else { 0.0 };
                let _ = (t, bite_at);
                art::draw_line(b, l, tip, (at.0, at.1 - 3.0), 2.0);
                art::draw_bobber(b, at.0, at.1, bob, l);
            }
            Fishing::Bite { at, t, .. } => {
                let dip = 2.0 + (t * 25.0).sin().abs() * 2.0;
                art::draw_line(b, l, tip, (at.0, at.1 - 1.0), 0.3);
                art::draw_bobber(b, at.0, at.1, dip, l);
                let jump = ((t * 10.0).sin() * 1.5) as i32;
                b.panel(at.0 as i32 - 4, at.1 as i32 - 20 - jump, 9, 11, YELLOW, INK);
                b.text(at.0 as i32 - 2, at.1 as i32 - 18 - jump, "!", INK);
            }
            Fishing::Reeling { at, r, .. } => {
                let wob = (self.t * 18.0).sin() * 1.5;
                art::draw_line(b, l, tip, (at.0 + wob, at.1), -0.2);
                art::splash(b, at.0 + wob, at.1, (self.t * 2.0) % 1.0, 2.0 + r.progress * 2.0, l);
            }
            Fishing::Landing { t, from, c } => {
                let k = (t / 0.75).min(1.0);
                let to = (bx + 4.0, by - 20.0);
                let x = from.0 + (to.0 - from.0) * k;
                let y = from.1 + (to.1 - from.1) * k - (k * (1.0 - k) * 4.0) * 26.0;
                art::draw_line(b, l, tip, (x, y), 0.0);
                let sp = c.sp;
                let len = if sp.cm.1 > 100.0 { 22 } else { 16 };
                let (sw, sh) = {
                    let s = sprite_in(&mut self.sprites, sp, len);
                    (s.w, s.h)
                };
                let spr = self.sprites.get(&(sp.id, len)).unwrap();
                art::blit(b, spr, x as i32 - sw / 2, y as i32 - sh / 2, true, None, 1);
                if k < 0.3 {
                    art::splash(b, from.0, from.1, k / 0.3, 5.0, l);
                }
            }
            _ => {}
        }
    }

    // ---------------- UI pieces ----------------

    fn button(&mut self, b: &mut Buf, x: i32, y: i32, w: i32, h: i32, label: &str, act: Act) {
        let idx = self.focus_acts.len();
        let focused = idx == self.focus;
        self.focus_acts.push(act);
        self.hits.push((x, y, w, h, act));
        let (fill, txt) = if focused { (YELLOW, INK) } else { (PANEL2, CREAM) };
        b.panel(x, y, w, h, fill, INK);
        let tw = Buf::text_w(label);
        b.text(x + (w - tw) / 2, y + (h - 7) / 2, label, txt);
        if focused {
            b.text(x - 7, y + (h - 7) / 2, "\u{25b6}", YELLOW);
        }
    }

    fn small_button(&mut self, b: &mut Buf, x: i32, y: i32, w: i32, h: i32, label: &str, act: Act) {
        self.hits.push((x, y, w, h, act));
        b.panel(x, y, w, h, PANEL2, INK);
        let tw = Buf::text_w(label);
        b.text(x + (w - tw) / 2, y + (h - 7) / 2, label, CREAM);
    }

    fn window(&mut self, b: &mut Buf, title: &str) -> (i32, i32, i32, i32) {
        b.rect_a(0, 0, b.w, b.h, INK, 0.45);
        let w = (b.w - 16).min(340);
        let h = b.h - 16;
        let (x, y) = ((b.w - w) / 2, 8);
        b.panel(x, y, w, h, PANEL, INK);
        b.rect(x + 2, y + 2, w - 4, 13, PANEL2);
        b.text_o(x + 8, y + 5, title, YELLOW, INK);
        // back button, top right
        self.small_button(b, x + w - 34, y + 3, 30, 11, "Back", Act::Back);
        (x, y + 16, w, h - 16)
    }

    fn logo(&self, b: &mut Buf, cx: i32, y: i32, k: i32) {
        let word1 = "DRIFT";
        let word2 = "FISHING";
        for (wi, (word, kk)) in [(word1, k + 1), (word2, k)].iter().enumerate() {
            let w = Buf::text_w(word) * kk;
            let mut x = cx - w / 2;
            let yy = y + wi as i32 * (9 * (k + 1)) + 2;
            for (i, ch) in word.chars().enumerate() {
                let s = ch.to_string();
                let wave = ((self.t * 2.4 + i as f32 * 0.6 + wi as f32).sin() * 1.6).round() as i32;
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (1, 1), (2, 2), (1, 2), (2, 1)] {
                    b.text_s(x + dx, yy + wave + dy, &s, INK, *kk);
                }
                let c = if wi == 0 { YELLOW } else { CREAM };
                b.text_s(x, yy + wave, &s, c, *kk);
                // a little shine on the yellow letters
                if wi == 0 {
                    b.rect(x, yy + wave, *kk, *kk, shade(c, 1.4));
                }
                x += 6 * kk;
            }
        }
    }

    fn draw_title(&mut self, b: &mut Buf) {
        let cx = b.w / 2;
        let k = if b.h >= 220 { 2 } else { 1 };
        self.logo(b, cx, 10, k);
        let sub_y = 12 + 9 * (k + 1) + 9 * k + 6;
        b.text_co(cx, sub_y, "a little lake inside your browser", CREAM, INK);
        let mut y = sub_y + 14;
        if self.offline() {
            let msg = "Looks like you've drifted away from the internet.";
            for line in wrap(msg, b.w - 20) {
                b.text_co(cx, y, &line, YELLOW, INK);
                y += 9;
            }
            y += 3;
        }
        let bw = 110;
        let bh = 13;
        let items: [(&str, Act); 6] = [("Start fishing", Act::Start), ("Journal", Act::Journal), ("Spots", Act::Places), ("Records", Act::Records), ("Settings", Act::Settings), (if self.offline() { "Back to error page" } else { "Back to browsing" }, Act::Leave)];
        let avail = b.h - y - 12;
        let step = (avail / items.len() as i32).clamp(bh + 1, bh + 4);
        for (label, act) in items {
            self.button(b, cx - bw / 2, y, bw, bh, label, act);
            y += step;
        }
        b.text_co(cx, b.h - 10, "Enter/Space or click  \u{b7}  Esc to leave", DIM, INK);
    }

    fn draw_hud(&mut self, b: &mut Buf) {
        let loc = &LOCATIONS[self.save.location];
        let label = format!("{}  {}  {}", loc.name, self.phase(), self.weather_word());
        let w = Buf::text_w(&label) + 10;
        b.panel(4, 4, w, 12, PANEL, INK);
        b.text(9, 7, &label, CREAM);
        let found = format!("{}/{}", self.save.species_found(), SPECIES.len());
        let fw = Buf::text_w(&found) + 18;
        let px = b.w - 20;
        self.small_button(b, px, 4, 16, 12, "II", Act::Pause);
        self.small_button(b, px - fw - 3, 4, fw, 12, "", Act::Journal);
        b.text(px - fw + 2, 7, "\u{2605}", YELLOW);
        b.text(px - fw + 10, 7, &found, CREAM);
        // context hint
        let hint = match &self.fishing {
            Fishing::Idle => "Hold to aim, let go to cast",
            Fishing::Charge { .. } => "Let go to cast",
            Fishing::Cast { .. } => "",
            Fishing::Wait { .. } => "Waiting for a bite...  (click to reel in)",
            Fishing::Bite { .. } => "NOW! Click or press Space!",
            Fishing::Reeling { .. } => "Hold to reel - keep the fish in the green",
            Fishing::Landing { .. } => "",
            Fishing::Caught { .. } => "",
            Fishing::Lost { msg, .. } => msg,
        };
        if !hint.is_empty() {
            let c = if matches!(self.fishing, Fishing::Bite { .. }) { YELLOW } else { CREAM };
            b.text_co(b.w / 2, b.h - 11, hint, c, INK);
        }
        if let Fishing::Reeling { r, sp, .. } = &self.fishing {
            let bw = (b.w - 40).min(160);
            let (x, y) = ((b.w - bw) / 2, b.h - 34);
            b.panel(x - 3, y - 3, bw + 6, 18, PANEL, INK);
            b.rect(x, y, bw, 6, rgb(20, 40, 70));
            let zw = 0.36 - 0.17 * sp.fight;
            let zx = x + (r.zone * bw as f32) as i32;
            let zwp = (zw * bw as f32) as i32;
            let inside = r.fish >= r.zone && r.fish <= r.zone + zw;
            b.rect(zx, y, zwp, 6, if inside { GREEN } else { rgb(80, 150, 90) });
            b.hline(zx, zx + zwp - 1, y, shade(GREEN, 1.3));
            // the fish marker
            let fx = x + (r.fish * bw as f32) as i32;
            b.rect(fx - 2, y - 1, 5, 8, INK);
            b.rect(fx - 1, y, 3, 6, if inside { CREAM } else { RED });
            // progress
            b.rect(x, y + 8, bw, 3, rgb(20, 30, 50));
            b.rect(x, y + 8, (r.progress.clamp(0.0, 1.0) * bw as f32) as i32, 3, YELLOW);
            let diff = ["Easy", "Steady", "Feisty", "Strong", "Monster"][((sp.fight * 4.99) as usize).min(4)];
            b.text_co(b.w / 2, y - 12, diff, if sp.fight > 0.7 { RED } else { CREAM }, INK);
        }
        if let Fishing::Caught { t, c } = &self.fishing {
            let (t, sp, cm, new_species, record, perfect) = (*t, c.sp, c.cm, c.new_species, c.record, c.perfect);
            self.draw_catch_card(b, t, sp, cm, new_species, record, perfect);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_catch_card(&mut self, b: &mut Buf, t: f32, sp: &'static Species, cm: f32, new_species: bool, record: bool, perfect: bool) {
        let pop = (t / 0.25).min(1.0);
        let w = ((b.w - 30).min(220) as f32 * (0.8 + 0.2 * pop)) as i32;
        let h = ((b.h - 40).min(150) as f32 * (0.8 + 0.2 * pop)) as i32;
        let (x, y) = ((b.w - w) / 2, (b.h - h) / 2 - 4);
        let secret = sp.rarity == Rarity::Secret;
        // glow / rainbow border for the special ones
        if secret || sp.rarity >= Rarity::VeryRare {
            for i in 0..3 {
                let hue = self.t * 120.0 + i as f32 * 40.0;
                b.frame(x - 2 - i, y - 2 - i, w + 4 + i * 2, h + 4 + i * 2, if secret { hsv(hue, 0.7, 1.0) } else { sp.rarity.color() });
            }
            for i in 0..14 {
                let a = i as f32 / 14.0 * std::f32::consts::TAU + self.t * 0.6;
                let r = (w as f32 * 0.55) + (self.t * 3.0 + i as f32).sin() * 6.0;
                let px = b.w as f32 / 2.0 + a.cos() * r;
                let py = (y + h / 2) as f32 + a.sin() * r * 0.6;
                b.set(px as i32, py as i32, if secret { hsv(self.t * 200.0 + i as f32 * 25.0, 0.6, 1.0) } else { YELLOW });
            }
        }
        b.panel(x, y, w, h, PANEL, INK);
        let banner = if secret { "SECRET CATCH!" } else if new_species { "NEW SPECIES!" } else if record { "NEW RECORD!" } else { "Nice catch!" };
        b.text_co(b.w / 2, y + 6, banner, if secret { hsv(self.t * 160.0, 0.6, 1.0) } else if new_species || record { YELLOW } else { CREAM }, INK);
        // the fish, big, with a little wiggle
        let len = ((w as f32 * 0.42) as i32).min(64);
        let (sw, sh) = {
            let s = sprite_in(&mut self.sprites, sp, len);
            (s.w, s.h)
        };
        let k = if sw * 2 <= w - 20 && sh * 2 <= h / 2 - 4 { 2 } else { 1 };
        let wig = ((self.t * 6.0).sin() * 1.2).round() as i32;
        let spr = self.sprites.get(&(sp.id, len)).unwrap();
        let fy = y + 18 + ((h / 2 - 8) - sh * k) / 2 + wig;
        art::blit(b, spr, b.w / 2 - sw * k / 2, fy, false, None, k);
        let mut ty = y + h / 2 + 12;
        b.text_co(b.w / 2, ty, sp.name, CREAM, INK);
        ty += 10;
        let stars = "\u{2605}".repeat(sp.rarity.stars());
        let rl = format!("{}  {}  {} cm", stars, sp.rarity.label(), fmt_cm(cm));
        b.text_co(b.w / 2, ty, &rl, sp.rarity.color(), INK);
        ty += 11;
        let line = if !sp.quip.is_empty() { format!("\"{}\"", sp.quip) } else { sp.desc.to_string() };
        for l in wrap(&line, w - 14).into_iter().take(3) {
            b.text_c(b.w / 2, ty, &l, DIM);
            ty += 9;
        }
        if perfect {
            b.text_co(b.w / 2, y + h - 22, "Perfect reel!", GREEN, INK);
        }
        if t > 0.4 {
            let bw = Buf::text_w("Keep fishing") + 14;
            self.focus = 0;
            self.button(b, (b.w - bw) / 2, y + h - 13, bw, 11, "Keep fishing", Act::CatchOk);
        }
    }

    fn draw_pause(&mut self, b: &mut Buf) {
        b.rect_a(0, 0, b.w, b.h, INK, 0.55);
        let cx = b.w / 2;
        b.text_co(cx, 22, "Paused", YELLOW, INK);
        let items: [(&str, Act); 7] = [("Resume", Act::Resume), ("Journal", Act::Journal), ("Spots", Act::Places), ("Records", Act::Records), ("Settings", Act::Settings), ("Title screen", Act::Title), (if self.offline() { "Back to error page" } else { "Back to browsing" }, Act::Leave)];
        let bw = 110;
        let step = ((b.h - 50) / items.len() as i32).clamp(14, 18);
        let mut y = 36;
        for (label, act) in items {
            self.button(b, cx - bw / 2, y, bw, 13, label, act);
            y += step;
        }
    }

    fn journal_cols(&self) -> i32 {
        let (_, _, w, _) = self.journal_rect();
        let grid_w = (w as f32 * 0.5) as i32;
        (grid_w / 25).max(3)
    }

    fn journal_rect(&self) -> (i32, i32, i32, i32) {
        let w = (self.buf.w - 16).min(340);
        ((self.buf.w - w) / 2, 24, w, self.buf.h - 24)
    }

    fn draw_journal(&mut self, b: &mut Buf) {
        let title = format!("Journal  {}/{}", self.save.species_found(), SPECIES.len());
        let (x, y, w, h) = self.window(b, &title);
        let cols = self.journal_cols();
        let cell = 25;
        let ch = 19;
        let rows_vis = ((h - 8) / ch).max(1);
        let n = SPECIES.len() as i32;
        let sel_row = self.sel as i32 / cols;
        let first_row = (sel_row - rows_vis + 1).max(0);
        let gx = x + 6;
        for i in 0..n {
            let row = i / cols - first_row;
            if row < 0 || row >= rows_vis {
                continue;
            }
            let cx = gx + (i % cols) * cell;
            let cy = y + 4 + row * ch;
            let sp = &SPECIES[i as usize];
            let found = self.save.caught.contains_key(sp.id);
            let on = i as usize == self.sel;
            b.panel(cx, cy, cell - 2, ch - 2, if on { PANEL2 } else { rgb(24, 30, 52) }, if on { YELLOW } else { INK });
            self.hits.push((cx, cy, cell - 2, ch - 2, Act::Sel(i as usize)));
            let (sw, sh) = {
                let s = sprite_in(&mut self.sprites, sp, 16);
                (s.w, s.h)
            };
            let spr = self.sprites.get(&(sp.id, 16)).unwrap();
            let (sx, sy) = (cx + (cell - 2 - sw) / 2, cy + (ch - 2 - sh) / 2);
            if found {
                art::blit(b, spr, sx, sy, false, None, 1);
            } else {
                art::blit(b, spr, sx, sy, false, Some(rgb(14, 18, 34)), 1);
                b.text(cx + (cell - 2) / 2 - 2, cy + 5, "?", if sp.rarity == Rarity::Secret { YELLOW } else { DIM });
            }
        }
        // detail
        let dx = gx + cols * cell + 4;
        let dw = x + w - dx - 6;
        let sp = &SPECIES[self.sel.min(SPECIES.len() - 1)];
        let rec = self.save.caught.get(sp.id).cloned();
        b.panel(dx, y + 4, dw, h - 10, rgb(24, 30, 52), INK);
        let mut ty = y + 9;
        let len = ((dw - 16) as i32).min(56);
        let (sw, sh) = {
            let s = sprite_in(&mut self.sprites, sp, len);
            (s.w, s.h)
        };
        let spr = self.sprites.get(&(sp.id, len)).unwrap();
        let wig = if rec.is_some() { ((self.t * 3.0).sin() * 1.0).round() as i32 } else { 0 };
        art::blit(b, spr, dx + (dw - sw) / 2, ty + wig, false, if rec.is_some() { None } else { Some(rgb(14, 18, 34)) }, 1);
        ty += sh + 5;
        let name = if rec.is_some() || sp.rarity != Rarity::Secret { if rec.is_some() { sp.name.to_string() } else { "???".to_string() } } else { "??? (secret)".to_string() };
        for l in wrap(&name, dw - 8) {
            b.text(dx + 4, ty, &l, CREAM);
            ty += 9;
        }
        b.text(dx + 4, ty, &format!("{} {}", "\u{2605}".repeat(sp.rarity.stars()), sp.rarity.label()), sp.rarity.color());
        ty += 11;
        let body = match &rec {
            Some(r) => format!("{}\nBest: {} cm   Caught: {}\nFound: {}", sp.desc, fmt_cm(r.best_cm), r.count, places(sp)),
            None if sp.rarity == Rarity::Secret => secret_hint(sp).to_string(),
            None => format!("Not caught yet.\nTry: {}\n{}", places(sp), habit(sp)),
        };
        for l in wrap(&body, dw - 8) {
            if ty > y + h - 14 {
                break;
            }
            b.text(dx + 4, ty, &l, DIM);
            ty += 9;
        }
    }

    fn draw_places(&mut self, b: &mut Buf) {
        let (x, y, w, h) = self.window(b, "Spots");
        let n = LOCATIONS.len() as i32;
        let rh = ((h - 8) / n).min(30);
        for (i, loc) in LOCATIONS.iter().enumerate() {
            let ry = y + 4 + i as i32 * rh;
            let open = self.unlocked(i);
            let here = i == self.save.location;
            let idx = self.focus_acts.len();
            let focused = idx == self.focus;
            self.focus_acts.push(Act::Travel(i));
            self.hits.push((x + 6, ry, w - 12, rh - 3, Act::Travel(i)));
            b.panel(x + 6, ry, w - 12, rh - 3, if focused { PANEL2 } else { rgb(24, 30, 52) }, if focused { YELLOW } else { INK });
            // little swatch: sky over water
            let sw = (rh - 7) * 3 / 2;
            let (sx, sy) = (x + 10, ry + 2);
            b.rect(sx, sy, sw, (rh - 7) / 2, mix(rgb(90, 160, 236), loc.water, 0.2));
            b.rect(sx, sy + (rh - 7) / 2, sw, (rh - 7) - (rh - 7) / 2, loc.water);
            if !open {
                b.rect_a(sx, sy, sw, rh - 7, INK, 0.6);
                b.text(sx + sw / 2 - 2, sy + (rh - 7) / 2 - 3, "\u{1f512}", DIM);
            }
            let tx = sx + sw + 6;
            b.text(tx, ry + 3, loc.name, if open { CREAM } else { DIM });
            if here {
                b.text(tx + Buf::text_w(loc.name) + 6, ry + 3, "(you are here)", YELLOW);
            }
            let line = if open { loc.blurb.to_string() } else { format!("Discover {} species to unlock.", loc.needs) };
            if let Some(l) = wrap(&line, x + w - tx - 10).first() {
                b.text(tx, ry + 13, l, DIM);
            }
        }
    }

    fn draw_records(&mut self, b: &mut Buf) {
        let (x, y, w, h) = self.window(b, "Records");
        let tabs = ["Stats", "Awards", "Log"];
        let mut tx = x + 6;
        for (i, t) in tabs.iter().enumerate() {
            let tw = Buf::text_w(t) + 12;
            let on = self.tab == i as u8;
            self.hits.push((tx, y + 3, tw, 11, Act::Tab(i as u8)));
            let idx = self.focus_acts.len();
            self.focus_acts.push(Act::Tab(i as u8));
            let focused = idx == self.focus;
            b.panel(tx, y + 3, tw, 11, if on { YELLOW } else { PANEL2 }, if focused { CREAM } else { INK });
            b.text(tx + 6, y + 5, t, if on { INK } else { CREAM });
            tx += tw + 3;
        }
        let mut ty = y + 20;
        let lx = x + 10;
        match self.tab {
            0 => {
                let s = &self.save.stats;
                let mins = (s.seconds / 60.0) as u64;
                let biggest = data::species(&s.biggest_id).map(|sp| format!("{} cm {}", fmt_cm(s.biggest_cm), sp.name)).unwrap_or_else(|| "-".into());
                let rarest = self.save.caught.keys().filter_map(|k| data::species(k)).max_by_key(|sp| sp.rarity).map(|sp| sp.name).unwrap_or("-");
                let lines = [
                    ("Casts", s.casts.to_string()),
                    ("Fish landed", s.catches.to_string()),
                    ("Got away", s.escapes.to_string()),
                    ("Perfect reels", s.perfect.to_string()),
                    ("Species found", format!("{}/{}", self.save.species_found(), SPECIES.len())),
                    ("Spots open", format!("{}/{}", (0..LOCATIONS.len()).filter(|i| self.unlocked(*i)).count(), LOCATIONS.len())),
                    ("Biggest catch", biggest),
                    ("Rarest catch", rarest.to_string()),
                    ("Time on the water", format!("{}h {}m", mins / 60, mins % 60)),
                    ("Days fished", (self.save.day + 1).to_string()),
                ];
                for (k, v) in lines {
                    if ty > y + h - 12 {
                        break;
                    }
                    b.text(lx, ty, k, DIM);
                    let vw = Buf::text_w(&v);
                    b.text(x + w - 10 - vw, ty, &v, CREAM);
                    ty += 10;
                }
            }
            1 => {
                let col_w = (w - 20) / 2;
                for (i, a) in ACHIEVEMENTS.iter().enumerate() {
                    let cx = lx + (i as i32 % 2) * col_w;
                    let cy = ty + (i as i32 / 2) * 19;
                    if cy > y + h - 18 {
                        break;
                    }
                    let got = self.save.has(a.id);
                    let name = if got || !a.secret { a.name } else { "??? (secret)" };
                    let how = if got || !a.secret { a.how } else { "Keep fishing." };
                    b.text(cx, cy, if got { "\u{2605}" } else { "\u{2665}" }, if got { YELLOW } else { rgb(70, 76, 110) });
                    let name = wrap(name, col_w - 12).into_iter().next().unwrap_or_default();
                    b.text(cx + 8, cy, &name, if got { CREAM } else { DIM });
                    if let Some(l) = wrap(how, col_w - 12).first() {
                        b.text(cx + 8, cy + 8, l, rgb(110, 116, 150));
                    }
                }
            }
            _ => {
                if self.save.journal.is_empty() {
                    b.text(lx, ty, "Nothing yet. Every catch gets written here.", DIM);
                }
                let max = ((y + h - ty - 6) / 9).max(1) as usize;
                let mut lines: Vec<String> = vec![];
                for entry in self.save.journal.iter().rev() {
                    for l in wrap(entry, w - 22) {
                        lines.push(l);
                    }
                    if lines.len() >= max {
                        break;
                    }
                }
                for l in lines.iter().take(max) {
                    b.text(lx, ty, l, CREAM);
                    ty += 9;
                }
            }
        }
    }

    fn draw_settings(&mut self, b: &mut Buf) {
        let (x, y, w, h) = self.window(b, "Settings");
        let st = self.save.settings.clone();
        let rows = [("Master", st.master), ("Music", st.music), ("Effects", st.sfx)];
        let mut ry = y + 8;
        let bar_x = x + 70;
        let bar_w = (w - 70 - 40).max(40);
        for (i, (name, v)) in rows.iter().enumerate() {
            let idx = self.focus_acts.len();
            let focused = idx == self.focus;
            self.focus_acts.push(Act::VolSet(i as u8));
            if focused {
                b.text(x + 4, ry + 2, "\u{25b6}", YELLOW);
            }
            b.text(x + 12, ry + 2, name, if focused { YELLOW } else { CREAM });
            self.small_button(b, bar_x - 14, ry, 11, 11, "-", Act::VolDown(i as u8));
            self.hits.push((bar_x, ry, bar_w, 11, Act::VolSet(i as u8)));
            b.panel(bar_x, ry + 2, bar_w, 7, rgb(20, 26, 46), INK);
            let fill = ((bar_w - 4) as f32 * v) as i32;
            b.rect(bar_x + 2, ry + 4, fill, 3, if st.muted { DIM } else { YELLOW });
            self.small_button(b, bar_x + bar_w + 3, ry, 11, 11, "+", Act::VolUp(i as u8));
            let pct = format!("{}", (v * 100.0).round() as i32);
            b.text(bar_x + bar_w + 17, ry + 2, &pct, DIM);
            ry += 16;
        }
        ry += 2;
        let mute_label = if st.muted { "Sound: off" } else { "Sound: on" };
        self.button(b, x + 12, ry, 80, 12, mute_label, Act::Mute);
        b.text(x + 98, ry + 3, "(M toggles)", DIM);
        ry += 20;
        b.text(x + 12, ry, "Saved on this computer only.", DIM);
        ry += 12;
        if !self.confirm {
            let idx = self.focus_acts.len();
            let focused = idx == self.focus;
            self.focus_acts.push(Act::Reset);
            self.hits.push((x + 12, ry, 96, 12, Act::Reset));
            b.panel(x + 12, ry, 96, 12, if focused { RED } else { rgb(110, 40, 46) }, INK);
            b.text_c(x + 60, ry + 3, "Reset progress", CREAM);
        }
        let _ = h;
        if self.confirm {
            // the confirmation dialog takes over the keyboard focus
            self.focus_acts.clear();
            self.hits.retain(|h| matches!(h.4, Act::Back));
            let (dw, dh) = (190, 62);
            let (dx, dy) = ((b.w - dw) / 2, (b.h - dh) / 2);
            b.rect_a(0, 0, b.w, b.h, INK, 0.5);
            b.panel(dx, dy, dw, dh, PANEL, RED);
            b.text_co(b.w / 2, dy + 7, "Reset all progress?", YELLOW, INK);
            b.text_c(b.w / 2, dy + 19, "Every fish, record and award", DIM);
            b.text_c(b.w / 2, dy + 28, "will be forgotten.", DIM);
            self.button(b, dx + 14, dy + 43, 72, 12, "Cancel", Act::ResetNo);
            self.button(b, dx + dw - 86, dy + 43, 72, 12, "Reset", Act::ResetYes);
        }
    }

    fn draw_toasts(&mut self, b: &mut Buf) {
        // over the lake they sit at the top; over menus, at the bottom out of the way
        let menu = self.screen != Screen::Fish || self.paused;
        let n = self.toasts.iter().filter(|t| t.t >= 0.0).count() as i32;
        let mut y = if menu { b.h - 6 - n * 26 } else { 20 };
        for t in &self.toasts {
            if t.t < 0.0 {
                continue;
            }
            let a = (t.t / 0.25).min(1.0).min((4.0 - t.t) / 0.4);
            if a <= 0.0 {
                continue;
            }
            let w = (Buf::text_w(&t.text).max(Buf::text_w(&t.sub)) + 14).min(b.w - 8);
            let x = (b.w - w) / 2;
            let yy = y - ((1.0 - a) * 10.0) as i32;
            b.panel(x, yy, w, 22, PANEL, t.color);
            b.text_c(b.w / 2, yy + 4, &t.text, t.color);
            let sub = wrap(&t.sub, w - 8).into_iter().next().unwrap_or_default();
            b.text_c(b.w / 2, yy + 13, &sub, DIM);
            y += 26;
        }
    }
}

fn fmt_cm(cm: f32) -> String {
    format!("{:.1}", cm)
}

fn places(sp: &Species) -> String {
    LOCATIONS.iter().enumerate().filter(|(i, _)| sp.at & (1 << i) != 0).map(|(_, l)| l.name).collect::<Vec<_>>().join(", ")
}

fn habit(sp: &Species) -> String {
    let dist = if sp.dist.0 >= 0.6 {
        "far casts"
    } else if sp.dist.1 <= 0.45 {
        "short casts"
    } else {
        "any distance"
    };
    let when = match sp.when {
        When::Night => ", after dark",
        When::Day => ", in daylight",
        When::Rain => ", in the rain",
        _ => "",
    };
    format!("Bites on {dist}{when}.")
}

fn secret_hint(sp: &Species) -> &'static str {
    match sp.id {
        "cod404" => "A secret. Something lurks at the very end of your longest casts.",
        "bsod" => "A secret. It surfaces when things go dark or stormy.",
        "cachecarp" => "A secret. You may have seen it before, at the lake. Gold helps.",
        "offline" => "A secret. It only bites when the internet is gone.",
        _ => "A secret. Keep fishing.",
    }
}

fn sprite_in<'a>(m: &'a mut HashMap<(&'static str, i32), art::Sprite>, sp: &'static Species, len: i32) -> &'a art::Sprite {
    m.entry((sp.id, len)).or_insert_with(|| art::fish_sprite(sp, len))
}
