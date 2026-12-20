//! Everything drawn: skies, five places, water with reflections, the boat, weather and
//! the fish themselves. All procedural pixel art; nothing is loaded from disk.

use super::data::{Pattern, Scene, Shape, Species, LOCATIONS};
use super::px::*;
use std::f32::consts::{PI, TAU};

/// What the world looks like this frame.
#[derive(Clone, Copy)]
pub struct Env {
    pub loc: usize,
    /// Seconds since the game started (animation clock).
    pub t: f32,
    /// Time of day, 0 midnight .. 0.5 noon.
    pub day: f32,
    pub rain: f32,
    pub cloud: f32,
    pub fog: f32,
    /// Lighthouse, fireflies, etc. can be turned off for menus.
    pub detail: bool,
}

pub struct Light {
    /// Sun height, -1 midnight .. 1 noon.
    pub sunh: f32,
    pub night: f32,
    pub dusk: f32,
    pub lit: f32,
}

pub fn light(e: &Env) -> Light {
    let mut sunh = -(e.day * TAU).cos();
    if LOCATIONS[e.loc].scene == Scene::Bay {
        // Moonlight Bay is always somewhere between sunset and night.
        sunh = sunh.min(0.0) * 0.8 - 0.12;
    }
    let night = smooth(0.12, -0.32, sunh);
    let dusk = (-(sunh / 0.28).powi(2)).exp();
    let lit = (1.0 - night * 0.62) * (1.0 - e.rain * 0.22);
    Light { sunh, night, dusk, lit }
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Darkens and blues a colour for night, rain and dusk.
pub fn tint(c: C, l: &Light) -> C {
    let c = shade(c, l.lit);
    let c = mix(c, rgb(30, 40, 96), l.night * 0.28);
    mix(c, rgb(250, 150, 110), l.dusk * 0.12 * (1.0 - l.night))
}

pub fn horizon_y(e: &Env, h: i32) -> i32 {
    (h as f32 * LOCATIONS[e.loc].horizon) as i32
}

// ---------------- sky ----------------

fn sky_colors(e: &Env, l: &Light) -> (C, C) {
    let day = (rgb(70, 146, 232), rgb(178, 218, 248));
    let dusk = (rgb(76, 78, 160), rgb(252, 160, 110));
    let night = (rgb(8, 10, 34), rgb(32, 38, 86));
    let mut top = mix(day.0, night.0, l.night);
    let mut bot = mix(day.1, night.1, l.night);
    top = mix(top, dusk.0, l.dusk * 0.7 * (1.0 - l.night * 0.6));
    bot = mix(bot, dusk.1, l.dusk * 0.85 * (1.0 - l.night * 0.5));
    let grey = (mix(rgb(96, 106, 124), rgb(20, 24, 40), l.night), mix(rgb(150, 158, 170), rgb(40, 44, 64), l.night));
    let g = (e.rain * 0.8 + e.cloud * 0.25).min(0.85);
    if LOCATIONS[e.loc].scene == Scene::Cove {
        top = mix(top, rgb(40, 150, 240), 0.25 * (1.0 - l.night));
    }
    (mix(top, grey.0, g), mix(bot, grey.1, g))
}

/// Dithered gradient, in bands: reads as pixel art rather than a smooth blend.
fn gradient(b: &mut Buf, y0: i32, y1: i32, top: C, bot: C, steps: f32) {
    const BAYER: [[f32; 4]; 4] = [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];
    let h = (y1 - y0).max(1) as f32;
    for y in y0.max(0)..y1.min(b.h) {
        let t = (y - y0) as f32 / h;
        for x in 0..b.w {
            let d = (BAYER[(y & 3) as usize][(x & 3) as usize] + 0.5) / 16.0 - 0.5;
            let q = ((t * steps + d).round() / steps).clamp(0.0, 1.0);
            b.set(x, y, mix(top, bot, q));
        }
    }
}

pub fn draw_sky(b: &mut Buf, e: &Env, l: &Light, hz: i32) {
    let (top, bot) = sky_colors(e, l);
    gradient(b, 0, hz, top, bot, 7.0);
    let w = b.w as f32;
    // stars
    if l.night > 0.05 {
        for y in 0..hz - 6 {
            for x in 0..b.w {
                let hh = hash(x, y, 7);
                if hh > 0.994 {
                    let tw = 0.6 + 0.4 * (e.t * 2.0 + hh * 900.0).sin();
                    let a = l.night * (1.0 - e.rain) * (1.0 - e.cloud * 0.5) * tw * (1.0 - y as f32 / hz as f32 * 0.6);
                    b.blend(x, y, rgb(240, 240, 255), a);
                }
            }
        }
        // the occasional shooting star
        let cyc = e.t % 23.0;
        if cyc < 0.7 && l.night > 0.6 && e.rain < 0.3 {
            let k = cyc / 0.7;
            let sx = w * (0.3 + 0.4 * hash(0, (e.t / 23.0) as i32, 3)) + k * 40.0;
            let sy = 8.0 + k * 14.0;
            for i in 0..8 {
                b.blend((sx - i as f32 * 1.6) as i32, (sy - i as f32 * 0.55) as i32, 0xffffff, (1.0 - i as f32 / 8.0) * (1.0 - k));
            }
        }
    }
    // sun
    let sx = w * (0.12 + 0.76 * ((e.day - 0.25) / 0.5).clamp(0.0, 1.0));
    let sy = hz as f32 - l.sunh * hz as f32 * 0.82 - 4.0;
    if l.sunh > -0.15 && LOCATIONS[e.loc].scene != Scene::Bay {
        let a = (1.0 - e.rain * 0.85) * (1.0 - e.cloud * 0.3);
        b.ellipse(sx, sy, 10.0, 10.0, rgb(255, 236, 170), 0.18 * a);
        b.ellipse(sx, sy, 7.0, 7.0, rgb(255, 230, 150), 0.35 * a);
        b.ellipse(sx, sy, 5.0, 5.0, mix(rgb(255, 244, 196), rgb(255, 150, 80), l.dusk), a);
    }
    // moon
    let (mx, my, mr) = if LOCATIONS[e.loc].scene == Scene::Bay {
        (w * 0.7, hz as f32 * 0.34, 11.0)
    } else {
        let md = (e.day + 0.5) % 1.0;
        let mh = -(md * TAU).cos();
        (w * (0.12 + 0.76 * ((md - 0.25) / 0.5).clamp(0.0, 1.0)), hz as f32 - mh * hz as f32 * 0.8 - 4.0, 5.0)
    };
    if l.night > 0.1 {
        let a = l.night * (1.0 - e.rain * 0.8);
        b.ellipse(mx, my, mr * 2.0, mr * 2.0, rgb(200, 210, 255), 0.07 * a);
        b.ellipse(mx, my, mr * 1.4, mr * 1.4, rgb(210, 220, 255), 0.12 * a);
        b.ellipse(mx, my, mr, mr, rgb(236, 238, 222), a);
        for (dx, dy, r) in [(-0.3, -0.2, 0.22), (0.25, 0.3, 0.16), (0.35, -0.35, 0.12)] {
            b.ellipse(mx + dx * mr, my + dy * mr, r * mr, r * mr, rgb(206, 208, 196), a);
        }
    }
    // clouds
    let n = (2.0 + e.cloud * 5.0 + e.rain * 3.0) as i32;
    for i in 0..n {
        let speed = 1.5 + hash(i, 1, 9) * 2.5;
        let span = w + 80.0;
        let x = (hash(i, 2, 9) * span + e.t * speed) % span - 40.0;
        let y = 6.0 + hash(i, 3, 9) * (hz as f32 * 0.45);
        let s = 0.7 + hash(i, 4, 9) * 0.9;
        cloud(b, x, y, s, e, l);
    }
}

fn cloud(b: &mut Buf, x: f32, y: f32, s: f32, e: &Env, l: &Light) {
    let base = mix(rgb(252, 252, 255), rgb(70, 76, 100), l.night * 0.85);
    let base = mix(base, rgb(255, 196, 170), l.dusk * 0.6 * (1.0 - l.night));
    let base = mix(base, rgb(140, 146, 160), e.rain * 0.7);
    let under = shade(base, 0.84);
    let blobs = [(0.0, 0.0, 7.0), (8.0, -3.0, 8.0), (17.0, 0.0, 6.5), (-7.0, 1.5, 5.0), (25.0, 1.5, 4.5)];
    // a flat underside: nothing below `bottom`
    let bottom = y + 3.5 * s;
    let mut blob = |cx: f32, cy: f32, rx: f32, ry: f32, c: C| {
        let (y0, y1) = ((cy - ry).floor() as i32, ((cy + ry).ceil()).min(bottom) as i32);
        for py in y0..y1 {
            for px in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (px as f32 + 0.5 - cx) / rx;
                let dy = (py as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    b.set(px, py, c);
                }
            }
        }
    };
    for (dx, dy, r) in blobs {
        blob(x + dx * s, y + dy * s, r * s, r * s * 0.8, under);
    }
    for (dx, dy, r) in blobs {
        blob(x + dx * s, y + dy * s - 1.2, r * s * 0.92, r * s * 0.7, base);
    }
}

// ---------------- scenery ----------------

fn ridge(x: f32, seed: f32) -> f32 {
    let a = (x * 0.031 + seed).sin() * 0.5 + (x * 0.073 + seed * 2.0).sin() * 0.3 + (x * 0.17 + seed * 3.0).sin() * 0.12;
    (a + 1.0) / 2.0
}

pub fn draw_scenery(b: &mut Buf, e: &Env, l: &Light, hz: i32) {
    let scene = LOCATIONS[e.loc].scene;
    let w = b.w;
    let haze = |c: C, k: f32| -> C { mix(tint(c, l), sky_colors(e, l).1, k) };
    match scene {
        Scene::Lake => {
            // far mountains with snow
            for x in 0..w {
                let r = ridge(x as f32, 1.3);
                let top = hz - 10 - (r * hz as f32 * 0.45) as i32;
                for y in top..hz {
                    let c = if y < top + 3 && r > 0.62 { haze(rgb(240, 244, 250), 0.35) } else { haze(rgb(96, 120, 168), 0.42 + 0.2 * ((y - top) as f32 / 20.0).min(1.0)) };
                    b.set(x, y, c);
                }
            }
            for x in 0..w {
                let r = ridge(x as f32 + 400.0, 4.1);
                let top = hz - 4 - (r * hz as f32 * 0.22) as i32;
                for y in top..hz {
                    b.set(x, y, haze(rgb(60, 104, 96), 0.26));
                }
            }
            pines(b, e, l, hz, 0.0, rgb(28, 72, 52));
        }
        Scene::Pond => {
            // a wall of round trees close by
            for layer in 0..3 {
                let k = layer as f32;
                let col = [rgb(64, 110, 70), rgb(46, 90, 56), rgb(32, 70, 44)][layer];
                let mut x = -10.0 + hash(layer as i32, 0, 5) * 10.0;
                let mut i = 0;
                while x < w as f32 + 12.0 {
                    let r = 9.0 + hash(i, layer as i32, 6) * 9.0 - k * 1.5;
                    let y = hz as f32 - 8.0 - k * -3.0 - hash(i, layer as i32, 8) * 14.0 + (1.0 - k) * -8.0;
                    b.ellipse(x, y, r, r * 0.9, haze(col, 0.18 - k * 0.06), 1.0);
                    b.ellipse(x - r * 0.3, y - r * 0.35, r * 0.45, r * 0.35, haze(shade(col, 1.12), 0.18 - k * 0.06), 1.0);
                    x += r * 1.3;
                    i += 1;
                }
                let _ = k;
            }
            b.rect(0, hz - 7, w, 7, haze(rgb(26, 56, 36), 0.05));
        }
        Scene::River => {
            for x in 0..w {
                let r = ridge(x as f32 + 90.0, 2.2);
                let top = hz - 6 - (r * hz as f32 * 0.3) as i32;
                for y in top..hz {
                    b.set(x, y, haze(rgb(94, 120, 110), 0.5));
                }
            }
            for x in 0..w {
                let r = ridge(x as f32 + 900.0, 5.7);
                let top = hz - 3 - (r * hz as f32 * 0.14) as i32;
                for y in top..hz {
                    b.set(x, y, haze(rgb(70, 100, 76), 0.3));
                }
            }
            // birches
            let mut i = 0;
            let mut x = 6;
            while x < w {
                let ht = 14 + (hash(i, 0, 11) * 12.0) as i32;
                let base = hz - 1;
                for y in base - ht..base {
                    b.set(x, y, tint(rgb(226, 222, 210), l));
                    if hash(x, y, 4) > 0.75 {
                        b.set(x, y, tint(rgb(40, 40, 40), l));
                    }
                }
                b.ellipse(x as f32 + 0.5, (base - ht) as f32, 4.0, 5.0, tint(rgb(150, 180, 70), l), 1.0);
                b.ellipse(x as f32 - 1.0, (base - ht) as f32 - 1.5, 2.5, 2.5, tint(rgb(186, 206, 96), l), 1.0);
                x += 11 + (hash(i, 1, 11) * 30.0) as i32;
                i += 1;
            }
        }
        Scene::Bay => {
            for x in 0..w {
                let r = ridge(x as f32 + 40.0, 7.1);
                let top = hz - 2 - (r * hz as f32 * 0.12) as i32;
                for y in top..hz {
                    b.set(x, y, haze(rgb(40, 50, 80), 0.3));
                }
            }
            // far town lights
            for i in 0..14 {
                let x = (hash(i, 0, 12) * w as f32 * 0.55) as i32;
                let y = hz - 2 - (hash(i, 1, 12) * 4.0) as i32;
                let on = (e.t * 0.5 + hash(i, 2, 12) * 10.0).sin() > -0.8;
                if on {
                    b.blend(x, y, rgb(255, 214, 140), 0.5 + 0.5 * l.night);
                }
            }
            // cliff and lighthouse on the right
            let cx = w - (w as f32 * 0.22) as i32;
            for x in cx..w {
                let k = (x - cx) as f32 / (w - cx) as f32;
                let top = hz - 10 - (k.sqrt() * hz as f32 * 0.34) as i32 + (hash(x, 0, 13) * 2.0) as i32;
                for y in top..hz {
                    let c = if y < top + 2 { rgb(70, 90, 70) } else { rgb(70, 66, 74) };
                    b.set(x, y, tint(c, l));
                }
            }
            let lx = cx + (w - cx) * 3 / 5;
            let ltop = hz - 10 - (0.775f32.sqrt() * hz as f32 * 0.34) as i32;
            let lh = 22;
            for y in 0..lh {
                let wv = 4 - y / 9;
                let c = if (y / 4) % 2 == 0 { rgb(240, 240, 236) } else { rgb(210, 60, 60) };
                b.rect(lx - wv, ltop - lh + y, wv * 2 + 1, 1, tint(c, l));
            }
            b.rect(lx - 3, ltop - lh - 5, 7, 5, tint(rgb(40, 40, 50), l));
            b.rect(lx - 2, ltop - lh - 4, 5, 3, rgb(255, 236, 150));
            b.rect(lx - 3, ltop - lh - 7, 7, 2, tint(rgb(180, 50, 50), l));
            // rotating beam
            if e.detail {
                let ang = e.t * 0.9;
                let (ox, oy) = (lx as f32, (ltop - lh - 3) as f32);
                let dir = ang.cos();
                if dir.abs() > 0.15 {
                    let len = 90.0 * dir.abs();
                    for i in 0..(len as i32) {
                        let k = i as f32 / len;
                        let spread = 1.0 + k * 9.0;
                        let px = ox - dir.signum() * i as f32;
                        for s in -(spread as i32)..=(spread as i32) {
                            b.blend(px as i32, (oy + s as f32 * 0.5) as i32, rgb(255, 240, 190), 0.16 * (1.0 - k) * l.night.max(0.3));
                        }
                    }
                }
            }
        }
        Scene::Cove => {
            // cliffs both sides, with an arch on the left
            for x in 0..w {
                let left = (w as f32 * 0.3) as i32;
                let right = w - (w as f32 * 0.18) as i32;
                let mut top = hz;
                if x < left {
                    let k = 1.0 - x as f32 / left as f32;
                    top = hz - (k.powf(0.6) * hz as f32 * 0.55) as i32 - (hash(x, 0, 14) * 2.0) as i32;
                } else if x > right {
                    let k = (x - right) as f32 / (w - right) as f32;
                    top = hz - (k.powf(0.7) * hz as f32 * 0.45) as i32;
                }
                for y in top..hz {
                    let band = ((y - top) / 3) % 3;
                    let c = [rgb(200, 150, 100), rgb(184, 132, 88), rgb(170, 120, 80)][band as usize];
                    let c = if y < top + 2 { rgb(110, 170, 80) } else { c };
                    b.set(x, y, tint(c, l));
                }
            }
            // the arch: cut a hole
            let (ax, ay, ar) = (w as f32 * 0.13, hz as f32 - 5.0, (hz as f32 * 0.13).max(6.0));
            let (top, bot) = sky_colors(e, l);
            for y in (ay - ar) as i32..hz {
                for x in (ax - ar) as i32..=(ax + ar) as i32 {
                    let dx = (x as f32 - ax) / ar;
                    let dy = (y as f32 - ay) / ar;
                    if dx * dx + dy.min(0.0).powi(2) < 1.0 && y < hz - 1 {
                        b.set(x, y, mix(top, bot, y as f32 / hz as f32));
                    }
                }
            }
            // palms on a sand spit
            let sx = (w as f32 * 0.55) as i32;
            b.ellipse(sx as f32, hz as f32 - 1.0, 22.0, 3.0, tint(rgb(240, 214, 150), l), 1.0);
            for (i, px) in [sx - 10, sx + 6].iter().enumerate() {
                palm(b, *px, hz - 2, 18 + i as i32 * 4, e, l, i as f32);
            }
        }
    }
}

fn pines(b: &mut Buf, e: &Env, l: &Light, hz: i32, seed: f32, col: C) {
    let mut x = -2.0f32;
    let mut i = 0;
    while x < b.w as f32 + 4.0 {
        let ht = 6.0 + hash(i, 0, 21 + seed as u32) * 9.0;
        let base = hz as f32 - 1.0;
        for r in 0..ht as i32 {
            let half = ((r as f32 / ht) * ht * 0.32).round() as i32;
            let y = (base - ht) as i32 + r;
            for dx in -half..=half {
                let c = if dx < 0 { shade(col, 1.15) } else { col };
                b.set(x as i32 + dx, y, tint(c, l));
            }
        }
        x += 3.0 + hash(i, 1, 21) * 5.0;
        i += 1;
    }
    let _ = e;
}

fn palm(b: &mut Buf, x: i32, base: i32, ht: i32, e: &Env, l: &Light, seed: f32) {
    let sway = (e.t * 0.8 + seed).sin() * 1.5;
    for i in 0..ht {
        let k = i as f32 / ht as f32;
        let px = x as f32 + k * k * 5.0 + sway * k;
        let c = if i % 3 == 0 { rgb(120, 86, 56) } else { rgb(150, 110, 70) };
        b.rect(px as i32, base - i, 2, 1, tint(c, l));
    }
    let tx = x as f32 + 5.0 + sway;
    let ty = (base - ht) as f32;
    for f in 0..6 {
        let ang = -PI / 2.0 + (f as f32 - 2.5) * 0.62 + (e.t * 1.1 + seed + f as f32).sin() * 0.05;
        for s in 0..11 {
            let d = s as f32;
            let px = tx + ang.cos() * d * 1.1;
            let py = ty + ang.sin() * d * 0.6 + d * d * 0.045 + 1.0;
            b.set(px as i32, py as i32, tint(rgb(60, 150, 70), l));
            b.set(px as i32, py as i32 + 1, tint(rgb(40, 110, 54), l));
        }
    }
}

// ---------------- water ----------------

pub fn draw_water(b: &mut Buf, e: &Env, l: &Light, hz: i32) {
    let loc = &LOCATIONS[e.loc];
    let (_, skyb) = sky_colors(e, l);
    let near = mix(tint(loc.water, l), skyb, 0.35);
    let deep = tint(loc.deep, l);
    let hgt = (b.h - hz).max(1) as f32;
    // reflection reads the rows above the horizon, so copy them first
    let src: Vec<C> = b.px[..(hz.max(0) * b.w) as usize].to_vec();
    let flow = if loc.scene == Scene::River { e.t * 9.0 } else { 0.0 };
    for y in hz..b.h {
        let d = (y - hz) as f32 / hgt;
        let base = mix(near, deep, d.powf(0.7));
        let wob = ((y as f32 * 0.9 + e.t * 2.1).sin() + (y as f32 * 0.37 - e.t * 1.3).sin() * 0.6) * (0.4 + d * 2.6);
        let sy = hz - 1 - ((y - hz) as f32 * 1.15) as i32;
        let refl = 0.5 * (1.0 - d).powf(1.4);
        for x in 0..b.w {
            let mut c = base;
            if sy >= 0 && refl > 0.02 {
                let sx = (x as f32 + wob).round() as i32;
                let sx = sx.clamp(0, b.w - 1);
                c = mix(base, src[(sy * b.w + sx) as usize], refl);
            }
            b.set(x, y, c);
        }
        // glints and ripple lines, moving with depth for parallax
        let sp = 2.0 + d * 10.0;
        let row_seed = y * 13;
        let step = (6.0 + d * 10.0) as i32;
        let off = ((e.t * sp + flow * (0.4 + d)) as i32).rem_euclid(1 << 20);
        let mut x = -step;
        while x < b.w + step {
            let cell = (x + off).div_euclid(step);
            let hv = hash(cell, row_seed, 31);
            if hv > 0.84 - d * 0.1 {
                let len = 1 + (hv * 4.0 * (1.0 + d)) as i32;
                let gx = cell * step - off + (hash(cell, row_seed, 32) * step as f32) as i32;
                let pulse = ((e.t * 1.7 + hv * 40.0).sin() * 0.5 + 0.5).powf(2.0);
                let hi = mix(base, mix(skyb, 0xffffff, 0.35), 0.55 * pulse * (1.0 - l.night * 0.5));
                let lo = shade(base, 0.86);
                b.hline(gx, gx + len, y, if hv > 0.93 { hi } else { lo });
            }
            x += step;
        }
    }
    // sun or moon glitter column
    let (gx, ga) = if l.night > 0.5 {
        (if loc.scene == Scene::Bay { b.w as f32 * 0.7 } else { b.w as f32 * (0.12 + 0.76 * ((((e.day + 0.5) % 1.0) - 0.25) / 0.5).clamp(0.0, 1.0)) }, 0.8 * l.night)
    } else {
        (b.w as f32 * (0.12 + 0.76 * ((e.day - 0.25) / 0.5).clamp(0.0, 1.0)), 0.7 * (1.0 - l.night) * (l.sunh > -0.1) as i32 as f32)
    };
    let ga = ga * (1.0 - e.rain * 0.8) * (1.0 - e.cloud * 0.4);
    if ga > 0.02 {
        for y in hz..b.h {
            let d = (y - hz) as f32 / hgt;
            let spread = 2.0 + d * 16.0;
            for i in 0..3 {
                let hv = hash(i, y, (e.t * 6.0) as u32);
                if hv > 0.45 {
                    let x = gx + (hash(i, y, 40 + (e.t * 4.0) as u32) - 0.5) * 2.0 * spread;
                    let c = if l.night > 0.5 { rgb(230, 236, 255) } else { mix(rgb(255, 244, 200), rgb(255, 170, 110), l.dusk) };
                    b.blend(x as i32, y, c, ga * (1.0 - d * 0.7));
                    b.blend(x as i32 + 1, y, c, ga * 0.6 * (1.0 - d));
                }
            }
        }
    }
    // things on the water
    match loc.scene {
        Scene::Pond => {
            for i in 0..9 {
                let x = hash(i, 0, 50) * b.w as f32;
                let d = 0.1 + hash(i, 1, 50) * 0.8;
                let y = hz as f32 + d * hgt;
                if (x - b.w as f32 * 0.22).abs() < 22.0 && d > 0.25 && d < 0.65 {
                    continue; // keep clear of the boat
                }
                let r = 3.0 + d * 5.0;
                b.ellipse(x, y, r, r * 0.42, tint(rgb(54, 120, 60), l), 1.0);
                b.ellipse(x - r * 0.2, y - r * 0.08, r * 0.6, r * 0.22, tint(rgb(80, 150, 76), l), 1.0);
                b.rect(x as i32, (y - r * 0.42) as i32, (r * 0.6) as i32, 1, tint(loc.water, l));
                if hash(i, 2, 50) > 0.6 {
                    b.ellipse(x + r * 0.3, y - r * 0.2, 1.6, 1.2, tint(rgb(250, 190, 220), l), 1.0);
                    b.set((x + r * 0.3) as i32, (y - r * 0.25) as i32, tint(rgb(255, 236, 120), l));
                }
            }
            // fireflies
            if l.night > 0.3 && e.detail {
                for i in 0..16 {
                    let fx = (hash(i, 0, 60) * b.w as f32 + (e.t * 0.6 + i as f32).sin() * 8.0).rem_euclid(b.w as f32);
                    let fy = hz as f32 - 14.0 + hash(i, 1, 60) * 24.0 + (e.t * 0.9 + i as f32 * 2.0).cos() * 4.0;
                    let a = ((e.t * 1.5 + i as f32 * 1.7).sin() * 0.5 + 0.5) * l.night;
                    b.blend(fx as i32, fy as i32, rgb(240, 255, 140), a);
                    b.ellipse(fx, fy, 2.0, 2.0, rgb(240, 255, 140), a * 0.18);
                }
            }
        }
        Scene::River => {
            for i in 0..5 {
                let x = b.w as f32 * (0.4 + hash(i, 0, 70) * 0.58);
                let d = 0.15 + hash(i, 1, 70) * 0.7;
                let y = hz as f32 + d * hgt;
                let r = 2.0 + d * 6.0;
                b.ellipse(x, y, r, r * 0.6, tint(rgb(110, 110, 116), l), 1.0);
                b.ellipse(x - r * 0.3, y - r * 0.25, r * 0.5, r * 0.25, tint(rgb(150, 150, 156), l), 1.0);
                let foam = (e.t * 4.0 + i as f32).sin() * 0.5 + 0.5;
                b.hline((x - r - 2.0 - foam) as i32, (x - r + 1.0) as i32, (y + r * 0.4) as i32, tint(rgb(220, 236, 240), l));
            }
        }
        _ => {}
    }
}

pub fn draw_weather(b: &mut Buf, e: &Env, l: &Light, hz: i32) {
    let fog = (e.fog + if LOCATIONS[e.loc].scene == Scene::River { 0.55 } else { 0.0 }).min(1.0);
    if fog > 0.02 {
        let fc = mix(rgb(220, 226, 230), rgb(60, 66, 90), l.night);
        for y in (hz - 26).max(0)..(hz + 30).min(b.h) {
            let d = 1.0 - ((y - hz) as f32 / 28.0).abs();
            for x in 0..b.w {
                let n = ((x as f32 * 0.05 + e.t * 0.12 + y as f32 * 0.3).sin() * 0.5 + 0.5) * ((x as f32 * 0.013 - e.t * 0.05).sin() * 0.5 + 0.5);
                b.blend(x, y, fc, fog * d.max(0.0) * (0.25 + 0.5 * n));
            }
        }
    }
    if e.rain > 0.02 {
        b.rect_a(0, 0, b.w, b.h, rgb(40, 50, 70), e.rain * 0.12);
        let n = (e.rain * 220.0) as i32;
        let rc = mix(rgb(190, 206, 230), rgb(110, 124, 160), l.night);
        for i in 0..n {
            let sp = 150.0 + hash(i, 0, 80) * 60.0;
            let x = (hash(i, 1, 80) * (b.w + 40) as f32 + e.t * 40.0).rem_euclid((b.w + 40) as f32) - 20.0;
            let y = (hash(i, 2, 80) * b.h as f32 + e.t * sp).rem_euclid(b.h as f32);
            for k in 0..3 {
                b.blend((x - k as f32 * 0.4) as i32, (y - k as f32) as i32, rc, 0.55 - k as f32 * 0.15);
            }
            if y > hz as f32 && hash(i, (e.t * 3.0) as i32, 81) > 0.9 {
                b.ring(x, y, 1.5, 0.6, rc, 0.5);
            }
        }
    }
}

// ---------------- boat ----------------

pub struct BoatPose {
    pub x: f32,
    pub y: f32,
    /// Rod angle in radians from horizontal (positive = up).
    pub rod: f32,
    /// Bend toward the line, 0..1.
    pub bend: f32,
}

/// Draws the rowboat and angler; returns the rod tip.
pub fn draw_boat(b: &mut Buf, e: &Env, l: &Light, pose: &BoatPose) -> (f32, f32) {
    let (x, y) = (pose.x.round() as i32, pose.y.round() as i32);
    let wood = tint(rgb(150, 92, 52), l);
    let wood_d = tint(rgb(108, 64, 36), l);
    let rim = tint(rgb(196, 138, 84), l);
    // reflection first, so the boat sits in it
    for i in 0..6 {
        let w2 = 17 - i * 2;
        let wob = ((e.t * 2.0 + i as f32).sin() * 1.2) as i32;
        b.rect_a(x - w2 + wob, y + 2 + i, w2 * 2, 1, shade(wood_d, 0.6), 0.35 - i as f32 * 0.05);
    }
    // hull
    for r in 0..7 {
        let half = 18 - r * r / 5;
        let c = if r == 0 { rim } else if r % 3 == 0 { wood_d } else { wood };
        b.rect(x - half, y - 6 + r, half * 2, 1, c);
    }
    // bow and stern posts
    b.rect(x + 17, y - 8, 2, 3, rim);
    b.rect(x - 19, y - 7, 2, 2, rim);
    // waterline foam
    let f = (e.t * 3.0).sin();
    b.hline(x - 15, x + 15, y + 1, tint(rgb(220, 236, 246), l));
    b.set(x - 17 + f as i32, y, tint(rgb(220, 236, 246), l));
    b.set(x + 17 - f as i32, y, tint(rgb(220, 236, 246), l));
    // lantern on a pole at the stern
    let (lx, ly) = (x - 14, y - 19);
    b.vline(lx, ly, y - 7, tint(rgb(70, 50, 36), l));
    b.rect(lx - 2, ly + 1, 4, 4, tint(rgb(50, 50, 56), l));
    let glow = l.night.max(e.rain * 0.6);
    b.rect(lx - 1, ly + 2, 2, 2, mix(tint(rgb(120, 110, 80), l), rgb(255, 214, 120), glow));
    if glow > 0.1 {
        b.ellipse(lx as f32, ly as f32 + 3.0, 10.0, 9.0, rgb(255, 200, 110), 0.09 * glow);
        b.ellipse(lx as f32, ly as f32 + 3.0, 5.0, 5.0, rgb(255, 210, 130), 0.14 * glow);
    }
    // angler, sitting midships
    let (ax, ay) = (x + 2, y - 7);
    let coat = tint(if e.rain > 0.4 { rgb(238, 196, 52) } else { rgb(56, 132, 150) }, l);
    b.rect(ax - 3, ay - 8, 7, 8, coat);
    b.rect(ax - 3, ay - 8, 2, 8, shade(coat, 0.85));
    b.rect(ax - 2, ay - 13, 5, 5, tint(rgb(236, 196, 150), l));
    b.set(ax + 2, ay - 11, tint(rgb(40, 30, 30), l));
    // hat
    let hat = tint(rgb(110, 120, 60), l);
    b.rect(ax - 4, ay - 14, 9, 1, hat);
    b.rect(ax - 2, ay - 16, 5, 2, hat);
    // arm toward the rod
    let hand = (ax as f32 + 5.0, ay as f32 - 5.0);
    b.line(ax + 3, ay - 6, hand.0 as i32, hand.1 as i32, shade(coat, 0.9));
    // rod: a slightly bending line
    let len = 30.0;
    let mut px = hand.0;
    let mut py = hand.1;
    let segs = 10;
    let mut ang = pose.rod;
    let rodc = tint(rgb(84, 56, 40), l);
    let tipc = tint(rgb(200, 190, 170), l);
    for s in 0..segs {
        let k = s as f32 / segs as f32;
        let nx = px + ang.cos() * len / segs as f32;
        let ny = py - ang.sin() * len / segs as f32;
        b.line(px.round() as i32, py.round() as i32, nx.round() as i32, ny.round() as i32, if k > 0.7 { tipc } else { rodc });
        ang -= pose.bend * 0.09 * (1.0 + k);
        px = nx;
        py = ny;
    }
    b.set(hand.0 as i32, hand.1 as i32 + 1, tint(rgb(236, 196, 150), l));
    (px, py)
}

/// Fishing line from the rod tip to (bx, by), sagging in the middle.
pub fn draw_line(b: &mut Buf, l: &Light, tip: (f32, f32), end: (f32, f32), slack: f32) {
    let c = mix(rgb(236, 236, 230), rgb(150, 160, 190), l.night);
    let n = ((end.0 - tip.0).abs() + (end.1 - tip.1).abs()).max(4.0) as i32;
    let mut last = (i32::MIN, 0);
    for i in 0..=n {
        let k = i as f32 / n as f32;
        let x = tip.0 + (end.0 - tip.0) * k;
        let y = tip.1 + (end.1 - tip.1) * k + (k * (1.0 - k) * 4.0) * slack;
        let p = (x.round() as i32, y.round() as i32);
        if p != last {
            b.blend(p.0, p.1, c, 0.85);
            last = p;
        }
    }
}

pub fn draw_bobber(b: &mut Buf, x: f32, y: f32, dip: f32, l: &Light) {
    let (x, y) = (x.round() as i32, (y + dip).round() as i32);
    b.rect(x - 1, y - 3, 3, 2, tint(rgb(230, 50, 50), l));
    b.rect(x - 1, y - 1, 3, 2, tint(rgb(246, 246, 240), l));
    b.set(x, y - 4, tint(rgb(40, 40, 40), l));
    b.set(x - 1, y - 3, tint(rgb(255, 120, 110), l));
}

// ---------------- fish ----------------

pub struct Sprite {
    pub w: i32,
    pub h: i32,
    pub px: Vec<Option<C>>,
}

impl Sprite {
    fn new(w: i32, h: i32) -> Sprite {
        Sprite { w, h, px: vec![None; (w * h) as usize] }
    }
    fn put(&mut self, x: i32, y: i32, c: C) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = Some(c);
        }
    }
    fn get(&self, x: i32, y: i32) -> Option<C> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        self.px[(y * self.w + x) as usize]
    }
    fn ell(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: C) {
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.put(x, y, c);
                }
            }
        }
    }
    /// Adds a 1-px dark outline around everything drawn.
    fn outline(&mut self, c: C) {
        let old = self.px.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                if old[(y * self.w + x) as usize].is_none() {
                    let n = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                        let (nx, ny) = (x + dx, y + dy);
                        nx >= 0 && ny >= 0 && nx < self.w && ny < self.h && old[(ny * self.w + nx) as usize].is_some()
                    });
                    if n {
                        self.px[(y * self.w + x) as usize] = Some(c);
                    }
                }
            }
        }
    }
}

/// A fish (or boot, or duck...) about `len` pixels long, facing right.
pub fn fish_sprite(s: &Species, len: i32) -> Sprite {
    let len = len.max(12);
    let l = len as f32;
    let hfac = match s.shape {
        Shape::Fish | Shape::Cod404 => 0.42,
        Shape::Long | Shape::Sword => 0.26,
        Shape::Round | Shape::Puffer | Shape::Angler => 0.62,
        Shape::Flat => 0.3,
        Shape::Boot => 0.9,
        Shape::Duck => 0.85,
        Shape::Jelly => 0.9,
        Shape::Frog => 0.6,
        Shape::Screen => 0.62,
    };
    let h = (l * hfac).round().max(6.0) as i32 + 4;
    let w = len + if s.shape == Shape::Sword { len / 3 } else { 0 } + 2;
    let mut sp = Sprite::new(w, h);
    let out = shade(s.body, 0.45);
    match s.shape {
        Shape::Boot => {
            let (bw, sh) = (l * 0.38, l * 0.55);
            for y in 1..(sh as i32) {
                for x in 1..(bw as i32 + 1) {
                    sp.put(x, y, if x < 3 { shade(s.body, 0.85) } else { s.body });
                }
            }
            for y in (sh as i32)..(h - 3) {
                for x in 1..(len - 2) {
                    let toe = (x as f32 - bw) / (l - bw);
                    if toe < 0.0 || (y as f32 - sh) > toe * toe * (h as f32 - sh) * 0.9 {
                        sp.put(x, y, s.body);
                    }
                }
            }
            for x in 1..(len - 2) {
                sp.put(x, h - 3, s.fin);
                sp.put(x, h - 2, s.fin);
            }
            for i in 0..4 {
                let y = 3 + i * 3;
                if (y as f32) < sh {
                    sp.put(bw as i32 - 1, y, rgb(230, 220, 200));
                    sp.put(bw as i32 - 3, y + 1, rgb(230, 220, 200));
                }
            }
            sp.outline(out);
            return sp;
        }
        Shape::Duck => {
            sp.ell(l * 0.42, h as f32 * 0.66, l * 0.38, h as f32 * 0.28, s.body);
            sp.ell(l * 0.42, h as f32 * 0.6, l * 0.3, h as f32 * 0.14, s.belly);
            sp.ell(l * 0.7, h as f32 * 0.32, l * 0.2, l * 0.2, s.body);
            sp.ell(l * 0.86, h as f32 * 0.38, l * 0.12, l * 0.06, s.fin);
            sp.put((l * 0.74) as i32, (h as f32 * 0.28) as i32, rgb(20, 20, 20));
            sp.ell(l * 0.08, h as f32 * 0.5, l * 0.08, l * 0.06, s.body);
            sp.outline(out);
            return sp;
        }
        Shape::Jelly => {
            let cx = l / 2.0;
            for y in 0..(h / 2) {
                for x in 0..len {
                    let dx = (x as f32 - cx) / (l * 0.45);
                    let dy = (h as f32 / 2.0 - y as f32) / (h as f32 * 0.45);
                    if dx * dx + dy * dy < 1.0 {
                        sp.put(x, y + 1, if dy > 0.7 { s.belly } else { s.body });
                    }
                }
            }
            for k in 0..5 {
                let tx = l * (0.2 + k as f32 * 0.15);
                for y in (h / 2)..h - 1 {
                    let wv = ((y as f32) * 0.8 + k as f32).sin() * 1.2;
                    sp.put((tx + wv) as i32, y, s.fin);
                }
            }
            sp.ell(cx, h as f32 * 0.3, l * 0.12, l * 0.06, rgb(250, 200, 230));
            return sp;
        }
        Shape::Frog => {
            let hf = h as f32;
            sp.ell(l * 0.5, hf * 0.58, l * 0.38, hf * 0.32, s.body);
            sp.ell(l * 0.5, hf * 0.68, l * 0.26, hf * 0.18, s.belly);
            for ex in [0.32, 0.68] {
                sp.ell(l * ex, hf * 0.28, l * 0.1, l * 0.1, s.body);
                sp.put((l * ex) as i32, (hf * 0.26) as i32, rgb(20, 20, 20));
                sp.put((l * ex) as i32 - 1, (hf * 0.24) as i32, rgb(250, 250, 240));
            }
            sp.ell(l * 0.1, hf * 0.85, l * 0.14, hf * 0.1, s.fin);
            sp.ell(l * 0.9, hf * 0.85, l * 0.14, hf * 0.1, s.fin);
            for x in (l * 0.4) as i32..(l * 0.6) as i32 {
                sp.put(x, (hf * 0.52) as i32, out);
            }
            sp.outline(out);
            return sp;
        }
        Shape::Screen => {
            let (x0, x1) = ((l * 0.22) as i32, (l * 0.98) as i32);
            let (y0, y1) = (2, h - 3);
            for y in y0..y1 {
                for x in x0..x1 {
                    sp.put(x, y, if y == y0 || x == x0 { shade(s.body, 1.3) } else { s.body });
                }
            }
            // ":(" in white pixels
            let cx = x0 + 3;
            let cy = y0 + 2;
            let px = |sp: &mut Sprite, x: i32, y: i32| sp.put(x, y, s.fin);
            px(&mut sp, cx, cy);
            px(&mut sp, cx, cy + 3);
            for i in 0..5 {
                px(&mut sp, cx + 3 + (i == 0 || i == 4) as i32 * 0, cy - 1 + i);
            }
            px(&mut sp, cx + 4, cy - 2);
            px(&mut sp, cx + 4, cy + 4);
            for x in (cx + 2)..(x1 - 2) {
                if (x - cx) % 3 == 0 {
                    sp.put(x, y1 - 3, shade(s.fin, 0.7));
                }
            }
            // tail and fins, it's still a fish
            for t in 0..x0 {
                let half = (x0 - t) * (h / 2 - 1) / x0.max(1);
                let half = (h / 2 - 1) - half;
                for yy in (h / 2 - half)..=(h / 2 + half) {
                    sp.put(t, yy, s.belly);
                }
            }
            sp.outline(rgb(8, 30, 90));
            return sp;
        }
        _ => {}
    }

    let body_l = l * if s.shape == Shape::Long || s.shape == Shape::Sword { 0.84 } else { 0.78 };
    let tail_l = l - body_l;
    let cy = h as f32 / 2.0;
    let half_max = (h as f32 - 4.0) / 2.0;
    let round = matches!(s.shape, Shape::Round | Shape::Puffer | Shape::Angler);
    for xi in 0..(body_l as i32) {
        let u = xi as f32 / body_l;
        let prof = if round { (1.0 - (2.0 * u - 1.1).powi(2)).max(0.0).sqrt() } else { (PI * u.powf(0.75)).sin().max(0.0).powf(0.65) };
        let hh = half_max * prof;
        let x = xi + tail_l as i32 + 1;
        let top = (cy - hh).round() as i32;
        let bot = (cy + hh * if s.shape == Shape::Flat { 0.7 } else { 1.0 }).round() as i32;
        for y in top..=bot {
            let v = (y - top) as f32 / ((bot - top).max(1)) as f32;
            let mut c = if v > 0.62 { s.belly } else { shade(s.body, 0.84 + v * 0.35) };
            match s.pattern {
                Pattern::Stripes(pc) if v < 0.75 && (xi % 6) < 2 && u > 0.12 && u < 0.85 => c = pc,
                Pattern::Band(pc) if (0.42..0.58).contains(&v) && u > 0.08 && u < 0.88 => c = pc,
                Pattern::Spots(pc) if v < 0.7 && hash(xi, y, 3) > 0.84 => c = pc,
                Pattern::Shine if (0.18..0.32).contains(&v) && u > 0.15 && u < 0.85 => c = shade(c, 1.25),
                _ => {}
            }
            sp.put(x, y, c);
        }
    }
    // tail
    let tx1 = tail_l as i32 + 2;
    for xi in 0..=tx1 {
        let k = 1.0 - xi as f32 / tx1 as f32;
        let spread = (half_max * (0.25 + k * 0.85)).round() as i32;
        for y in (cy as i32 - spread)..=(cy as i32 + spread) {
            let fork = (y - cy as i32).abs() < (spread as f32 * 0.45 * k) as i32 && k > 0.5 && !round;
            if !fork {
                sp.put(xi, y, s.fin);
            }
        }
    }
    // dorsal fin
    let d0 = tail_l + body_l * 0.32;
    let d1 = tail_l + body_l * if s.id == "grayling" { 0.75 } else { 0.58 };
    let dh = half_max * if s.id == "grayling" { 0.9 } else if s.shape == Shape::Sword { 0.9 } else { 0.45 };
    for x in (d0 as i32)..(d1 as i32) {
        let k = (x as f32 - d0) / (d1 - d0);
        let top_body = (0..h).find(|yy| sp.get(x, *yy).is_some()).unwrap_or(cy as i32);
        let fh = (dh * (1.0 - k).powf(0.6)) as i32;
        for y in (top_body - fh)..top_body {
            sp.put(x, y, s.fin);
        }
    }
    // pectoral fin and gill line
    let px = (tail_l + body_l * 0.68) as i32;
    for i in 0..3 {
        sp.put(px - i, cy as i32 + 1 + i / 2, shade(s.fin, 0.9));
    }
    let gx = (tail_l + body_l * 0.76) as i32;
    for y in (cy - half_max * 0.4) as i32..(cy + half_max * 0.4) as i32 {
        if sp.get(gx, y).is_some() {
            sp.put(gx, y, shade(s.body, 0.7));
        }
    }
    // eye
    let ex = (tail_l + body_l * 0.88) as i32;
    let ey = (cy - half_max * 0.28) as i32;
    sp.put(ex, ey, rgb(250, 250, 250));
    sp.put(ex + 1, ey, rgb(16, 16, 20));
    if len >= 30 {
        sp.put(ex, ey + 1, rgb(250, 250, 250));
        sp.put(ex + 1, ey + 1, rgb(16, 16, 20));
    }
    match s.shape {
        Shape::Sword => {
            let nx = (tail_l + body_l) as i32;
            for x in nx..w - 1 {
                sp.put(x, cy as i32 - 1, shade(s.belly, 0.9));
            }
        }
        Shape::Angler => {
            // teeth and lure
            let mx = (tail_l + body_l * 0.9) as i32;
            for y in (cy as i32)..(cy as i32 + 3) {
                sp.put(mx + 1, y, rgb(20, 10, 14));
            }
            sp.put(mx, cy as i32 + 1, rgb(250, 250, 240));
            sp.put(mx + 2, cy as i32 + 2, rgb(250, 250, 240));
            let lx = (tail_l + body_l * 0.75) as i32;
            for i in 0..4 {
                sp.put(lx + i, 1 + (i == 0) as i32, shade(s.fin, 1.2));
            }
            sp.put(lx + 4, 2, rgb(160, 250, 255));
            sp.put(lx + 4, 1, rgb(220, 255, 255));
        }
        Shape::Puffer => {
            for i in 0..12 {
                let a = i as f32 / 12.0 * TAU;
                let r = half_max + 1.0;
                let (sx, sy) = (tail_l + body_l * 0.5 + a.cos() * r * 1.1, cy + a.sin() * r);
                sp.put(sx as i32, sy as i32, s.fin);
            }
        }
        Shape::Cod404 => {
            // "404" on the flank
            let digits = [[0x7u8, 0x5, 0x7, 0x1, 0x1], [0x7, 0x5, 0x5, 0x5, 0x7], [0x7, 0x5, 0x7, 0x1, 0x1]];
            let x0 = (tail_l + body_l * 0.25) as i32;
            let y0 = cy as i32 - 2;
            for (di, d) in digits.iter().enumerate() {
                let d = if di == 0 || di == 2 { [0x5u8, 0x5, 0x7, 0x4, 0x4] } else { *d };
                for (r, bits) in d.iter().enumerate() {
                    for c in 0..3 {
                        if bits & (1 << (2 - c)) != 0 {
                            sp.put(x0 + di as i32 * 4 + c, y0 + r as i32, s.fin);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    sp.outline(out);
    sp
}

/// Draws a sprite; `flip` mirrors it, `sil` paints it as a dark silhouette.
pub fn blit(b: &mut Buf, sp: &Sprite, x: i32, y: i32, flip: bool, sil: Option<C>, k: i32) {
    for yy in 0..sp.h {
        for xx in 0..sp.w {
            if let Some(c) = sp.px[(yy * sp.w + xx) as usize] {
                let sx = if flip { sp.w - 1 - xx } else { xx };
                b.rect(x + sx * k, y + yy * k, k, k, sil.unwrap_or(c));
            }
        }
    }
}

/// A shadowy fish shape under the surface.
pub fn shadow_fish(b: &mut Buf, x: f32, y: f32, len: f32, dir: f32, wiggle: f32, a: f32, l: &Light) {
    let c = tint(rgb(10, 24, 44), l);
    b.ellipse(x, y, len * 0.5, len * 0.16, c, a);
    let tx = x - dir * len * 0.55;
    b.ellipse(tx, y + wiggle, len * 0.14, len * 0.14, c, a);
}

/// Splash droplets around (x, y), `k` running 0..1.
pub fn splash(b: &mut Buf, x: f32, y: f32, k: f32, size: f32, l: &Light) {
    let c = tint(rgb(230, 244, 255), l);
    for i in 0..10 {
        let a = PI * (0.1 + 0.8 * hash(i, 0, 90));
        let v = size * (0.5 + hash(i, 1, 90));
        let px = x + a.cos() * v * k * 1.4;
        let py = y - a.sin() * v * k * 2.2 + k * k * v * 2.0;
        b.blend(px as i32, py as i32, c, 1.0 - k);
    }
    b.ring(x, y, size * (0.4 + k * 1.6), size * (0.15 + k * 0.5), c, 0.6 * (1.0 - k));
}
