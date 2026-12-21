//! Vector icons drawn with strokes, so the chrome needs no image assets.
use crate::engine::style::Color;
use crate::gfx::Canvas;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Back, Forward, Reload, Stop, Sidebar, Plus, Close, Folder, FolderOpen, ChevronRight, ChevronDown, Library, Split,
    Star, Pin, Archive, Zap, Boost, Moon, Search, Globe, Link, Copy, Camera, Little, Expand, Command, Palette, Trash,
    Text, Reader, ZoomIn, ZoomOut, Clock, Download, Keyboard, Info, Route, Edit, Duplicate, Space, ArrowDown,
    Bell, Cog, Sliders, Clipboard, Network, Popup, Lock, Unlock, Download2, Image, Dots,
}

pub fn draw(cv: &mut Canvas, icon: Icon, cx: f32, cy: f32, s: f32, c: Color) {
    let h = s / 2.0;
    let w = (s / 11.0).max(1.4);
    let p = |dx: f32, dy: f32| (cx + dx * h, cy + dy * h);
    match icon {
        Icon::Back => cv.polyline(&[p(0.35, -0.7), p(-0.35, 0.0), p(0.35, 0.7)], w, c),
        Icon::Forward => cv.polyline(&[p(-0.35, -0.7), p(0.35, 0.0), p(-0.35, 0.7)], w, c),
        Icon::Reload => {
            // Open circle swept clockwise from 3 o'clock round to 12, with a filled
            // arrowhead at 12 pointing into the gap.
            let r = h * 0.68;
            let (a0, a1) = (-0.25f32, 4.62f32);
            let pts: Vec<(f32, f32)> = (0..=28).map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / 28.0;
                (cx + a.cos() * r, cy + a.sin() * r)
            }).collect();
            cv.polyline(&pts, w, c);
            let (ex, ey) = (cx + a1.cos() * r, cy + a1.sin() * r);
            let (tx, ty) = (-a1.sin(), a1.cos()); // clockwise tangent
            let (nx, ny) = (a1.cos(), a1.sin()); // radial normal
            let hl = h * 0.42;
            cv.polygon(&[
                (ex + tx * hl * 0.85, ey + ty * hl * 0.85),
                (ex - tx * hl * 0.25 + nx * hl * 0.62, ey - ty * hl * 0.25 + ny * hl * 0.62),
                (ex - tx * hl * 0.25 - nx * hl * 0.62, ey - ty * hl * 0.25 - ny * hl * 0.62),
            ], c);
        }
        Icon::Stop | Icon::Close => {
            cv.line(p(-0.55, -0.55).0, p(-0.55, -0.55).1, p(0.55, 0.55).0, p(0.55, 0.55).1, w, c);
            cv.line(p(0.55, -0.55).0, p(0.55, -0.55).1, p(-0.55, 0.55).0, p(-0.55, 0.55).1, w, c);
        }
        Icon::Sidebar => {
            cv.stroke_rrect(cx - h * 0.9, cy - h * 0.75, h * 1.8, h * 1.5, h * 0.3, w, c);
            cv.line(cx - h * 0.25, cy - h * 0.75, cx - h * 0.25, cy + h * 0.75, w, c);
        }
        Icon::Plus => {
            cv.line(cx - h * 0.7, cy, cx + h * 0.7, cy, w, c);
            cv.line(cx, cy - h * 0.7, cx, cy + h * 0.7, w, c);
        }
        Icon::Folder | Icon::FolderOpen => {
            cv.polyline(&[p(-0.85, -0.55), p(-0.3, -0.55), p(-0.1, -0.3), p(0.85, -0.3), p(0.85, 0.65), p(-0.85, 0.65), p(-0.85, -0.55)], w, c);
            if icon == Icon::FolderOpen {
                cv.line(p(-0.85, 0.0).0, p(-0.85, 0.0).1, p(0.85, 0.0).0, p(0.85, 0.0).1, w, c);
            }
        }
        Icon::ChevronRight => cv.polyline(&[p(-0.2, -0.45), p(0.25, 0.0), p(-0.2, 0.45)], w, c),
        Icon::ChevronDown => cv.polyline(&[p(-0.45, -0.2), p(0.0, 0.25), p(0.45, -0.2)], w, c),
        Icon::ArrowDown => {
            cv.line(cx, cy - h * 0.6, cx, cy + h * 0.6, w, c);
            cv.polyline(&[p(-0.45, 0.15), p(0.0, 0.6), p(0.45, 0.15)], w, c);
        }
        Icon::Library => {
            // a tray with a star tipping out of it
            let (sn, cs) = (-0.3f32).sin_cos();
            let (scx, scy) = (cx + h * 0.05, cy - h * 0.3);
            let mut star = vec![];
            for i in 0..=10 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { h * 0.56 } else { h * 0.24 };
                let (x, y) = (a.cos() * r, a.sin() * r);
                star.push((scx + x * cs - y * sn, scy + x * sn + y * cs));
            }
            cv.polyline(&star, w, c);
            cv.polyline(&[p(-0.85, 0.05), p(-0.85, 0.75), p(0.85, 0.75), p(0.85, 0.05)], w, c);
            cv.polyline(&[p(-0.85, 0.05), p(-0.42, 0.05), p(-0.24, 0.28), p(0.24, 0.28), p(0.42, 0.05), p(0.85, 0.05)], w, c);
        }
        Icon::Dots => {
            for dx in [-0.7, 0.0, 0.7] {
                cv.circle(cx + h * dx, cy, (w * 0.95).max(h * 0.13), c);
            }
        }
        Icon::Image => {
            cv.stroke_rrect(cx - h * 0.85, cy - h * 0.7, h * 1.7, h * 1.4, h * 0.25, w, c);
            cv.stroke_circle(cx + h * 0.35, cy - h * 0.25, h * 0.16, w, c);
            cv.polyline(&[p(-0.85, 0.55), p(-0.3, 0.0), p(0.15, 0.4), p(0.4, 0.2), p(0.85, 0.6)], w, c);
        }
        Icon::Split => {
            cv.stroke_rrect(cx - h * 0.9, cy - h * 0.7, h * 1.8, h * 1.4, h * 0.25, w, c);
            cv.line(cx, cy - h * 0.7, cx, cy + h * 0.7, w, c);
        }
        Icon::Star => {
            let mut pts = vec![];
            for i in 0..11 {
                let r = if i % 2 == 0 { h * 0.85 } else { h * 0.38 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                pts.push((cx + a.cos() * r, cy + a.sin() * r));
            }
            cv.polyline(&pts, w, c);
        }
        Icon::Pin => {
            cv.polyline(&[p(-0.4, -0.8), p(0.4, -0.8), p(0.25, -0.1), p(0.55, 0.15), p(-0.55, 0.15), p(-0.25, -0.1), p(-0.4, -0.8)], w, c);
            cv.line(cx, cy + h * 0.15, cx, cy + h * 0.85, w, c);
        }
        Icon::Archive | Icon::Clock => {
            cv.stroke_circle(cx, cy, h * 0.75, w, c);
            cv.polyline(&[p(0.0, -0.45), p(0.0, 0.0), p(0.35, 0.2)], w, c);
        }
        Icon::Zap => cv.polyline(&[p(0.15, -0.85), p(-0.45, 0.1), p(0.05, 0.1), p(-0.15, 0.85), p(0.45, -0.15), p(-0.05, -0.15), p(0.15, -0.85)], w, c),
        Icon::Boost => {
            // paint bucket-ish droplet
            let mut pts = vec![p(0.0, -0.85)];
            for i in 0..=12 {
                let a = -0.35 + i as f32 / 12.0 * (std::f32::consts::PI + 0.7);
                pts.push((cx + a.cos() * h * 0.55, cy + h * 0.2 + a.sin() * h * 0.55));
            }
            pts.push(p(0.0, -0.85));
            cv.polyline(&pts, w, c);
        }
        Icon::Moon => {
            let mut pts = vec![];
            for i in 0..=16 {
                let a = 0.9 + i as f32 / 16.0 * 4.5;
                pts.push((cx + a.cos() * h * 0.75, cy + a.sin() * h * 0.75));
            }
            for i in 0..=16 {
                let a = 5.4 - i as f32 / 16.0 * 4.5;
                pts.push((cx + h * 0.35 + a.cos() * h * 0.55, cy - h * 0.2 + a.sin() * h * 0.55));
            }
            cv.polyline(&pts, w, c);
        }
        Icon::Search => {
            cv.stroke_circle(cx - h * 0.15, cy - h * 0.15, h * 0.5, w, c);
            cv.line(cx + h * 0.22, cy + h * 0.22, cx + h * 0.75, cy + h * 0.75, w, c);
        }
        Icon::Globe | Icon::Space => {
            cv.stroke_circle(cx, cy, h * 0.8, w, c);
            cv.line(cx - h * 0.8, cy, cx + h * 0.8, cy, w * 0.8, c);
            let mut pts = vec![];
            for i in 0..=16 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 16.0 * std::f32::consts::PI;
                pts.push((cx + a.cos() * h * 0.38, cy + a.sin() * h * 0.8));
            }
            cv.polyline(&pts, w * 0.8, c);
            let mut pts = vec![];
            for i in 0..=16 {
                let a = std::f32::consts::FRAC_PI_2 + i as f32 / 16.0 * std::f32::consts::PI;
                pts.push((cx + a.cos() * h * 0.38, cy + a.sin() * h * 0.8));
            }
            cv.polyline(&pts, w * 0.8, c);
        }
        Icon::Link => {
            cv.stroke_rrect(cx - h * 0.9, cy - h * 0.35, h * 1.0, h * 0.7, h * 0.35, w, c);
            cv.stroke_rrect(cx - h * 0.1, cy - h * 0.35, h * 1.0, h * 0.7, h * 0.35, w, c);
        }
        Icon::Copy | Icon::Duplicate => {
            cv.stroke_rrect(cx - h * 0.75, cy - h * 0.75, h * 1.0, h * 1.1, 2.0, w, c);
            cv.stroke_rrect(cx - h * 0.25, cy - h * 0.35, h * 1.0, h * 1.1, 2.0, w, c);
        }
        Icon::Camera => {
            cv.stroke_rrect(cx - h * 0.85, cy - h * 0.45, h * 1.7, h * 1.2, 3.0, w, c);
            cv.stroke_circle(cx, cy + h * 0.15, h * 0.35, w, c);
            cv.polyline(&[p(-0.35, -0.45), p(-0.2, -0.7), p(0.2, -0.7), p(0.35, -0.45)], w, c);
        }
        Icon::Little => {
            cv.stroke_rrect(cx - h * 0.85, cy - h * 0.75, h * 1.7, h * 1.5, 3.0, w, c);
            cv.fill_rrect(cx + h * 0.05, cy - h * 0.55, h * 0.6, h * 0.5, 1.5, c);
        }
        Icon::Expand => {
            cv.polyline(&[p(0.2, -0.75), p(0.75, -0.75), p(0.75, -0.2)], w, c);
            cv.polyline(&[p(-0.2, 0.75), p(-0.75, 0.75), p(-0.75, 0.2)], w, c);
            cv.line(p(0.75, -0.75).0, p(0.75, -0.75).1, p(0.15, -0.15).0, p(0.15, -0.15).1, w, c);
            cv.line(p(-0.75, 0.75).0, p(-0.75, 0.75).1, p(-0.15, 0.15).0, p(-0.15, 0.15).1, w, c);
        }
        Icon::Command => {
            for (dx, dy) in [(-0.45, -0.45), (0.45, -0.45), (-0.45, 0.45), (0.45, 0.45)] {
                cv.stroke_circle(cx + dx * h, cy + dy * h, h * 0.25, w, c);
            }
            cv.stroke_rrect(cx - h * 0.45, cy - h * 0.45, h * 0.9, h * 0.9, 0.0, w, c);
        }
        Icon::Palette => {
            cv.stroke_circle(cx, cy, h * 0.8, w, c);
            cv.circle(cx - h * 0.3, cy - h * 0.25, h * 0.14, c);
            cv.circle(cx + h * 0.25, cy - h * 0.35, h * 0.14, c);
            cv.circle(cx + h * 0.35, cy + h * 0.2, h * 0.14, c);
        }
        Icon::Trash => {
            cv.polyline(&[p(-0.6, -0.4), p(-0.45, 0.8), p(0.45, 0.8), p(0.6, -0.4)], w, c);
            cv.line(p(-0.8, -0.45).0, p(-0.8, -0.45).1, p(0.8, -0.45).0, p(0.8, -0.45).1, w, c);
            cv.polyline(&[p(-0.25, -0.45), p(-0.2, -0.75), p(0.2, -0.75), p(0.25, -0.45)], w, c);
        }
        Icon::Text | Icon::Reader => {
            for (i, len) in [0.9f32, 0.7, 0.9, 0.5].iter().enumerate() {
                let yy = cy - h * 0.6 + i as f32 * h * 0.4;
                cv.line(cx - h * 0.8, yy, cx - h * 0.8 + h * 1.6 * len, yy, w, c);
            }
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            cv.stroke_circle(cx - h * 0.15, cy - h * 0.15, h * 0.55, w, c);
            cv.line(cx + h * 0.25, cy + h * 0.25, cx + h * 0.75, cy + h * 0.75, w, c);
            cv.line(cx - h * 0.4, cy - h * 0.15, cx + h * 0.1, cy - h * 0.15, w, c);
            if icon == Icon::ZoomIn {
                cv.line(cx - h * 0.15, cy - h * 0.4, cx - h * 0.15, cy + h * 0.1, w, c);
            }
        }
        Icon::Download => {
            cv.line(cx, cy - h * 0.75, cx, cy + h * 0.3, w, c);
            cv.polyline(&[p(-0.4, -0.05), p(0.0, 0.35), p(0.4, -0.05)], w, c);
            cv.line(cx - h * 0.75, cy + h * 0.75, cx + h * 0.75, cy + h * 0.75, w, c);
        }
        Icon::Keyboard => {
            cv.stroke_rrect(cx - h * 0.9, cy - h * 0.55, h * 1.8, h * 1.1, 2.0, w, c);
            for i in 0..4 {
                cv.circle(cx - h * 0.55 + i as f32 * h * 0.37, cy - h * 0.15, w * 0.6, c);
            }
            cv.line(cx - h * 0.45, cy + h * 0.25, cx + h * 0.45, cy + h * 0.25, w, c);
        }
        Icon::Cog => {
            // square teeth (as polygons, so the corners stay sharp) around a thick ring
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let (ux, uy) = (a.cos(), a.sin());
                let (vx, vy) = (-uy, ux);
                let (r0, r1, tw) = (h * 0.45, h * 0.86, h * 0.17);
                cv.polygon(&[
                    (cx + ux * r0 + vx * tw, cy + uy * r0 + vy * tw),
                    (cx + ux * r1 + vx * tw * 0.8, cy + uy * r1 + vy * tw * 0.8),
                    (cx + ux * r1 - vx * tw * 0.8, cy + uy * r1 - vy * tw * 0.8),
                    (cx + ux * r0 - vx * tw, cy + uy * r0 - vy * tw),
                ], c);
            }
            cv.stroke_circle(cx, cy, h * 0.44, h * 0.3, c);
        }
        Icon::Bell => {
            cv.polyline(&[p(-0.6, 0.45), p(-0.45, 0.25), p(-0.45, -0.2), p(-0.3, -0.5), p(0.0, -0.65), p(0.3, -0.5), p(0.45, -0.2), p(0.45, 0.25), p(0.6, 0.45), p(-0.6, 0.45)], w, c);
            cv.polyline(&[p(-0.18, 0.62), p(0.0, 0.72), p(0.18, 0.62)], w, c);
        }
        Icon::Sliders => {
            cv.line(p(-0.7, -0.4).0, p(-0.7, -0.4).1, p(0.7, -0.4).0, p(0.7, -0.4).1, w, c);
            cv.line(p(-0.7, 0.4).0, p(-0.7, 0.4).1, p(0.7, 0.4).0, p(0.7, 0.4).1, w, c);
            cv.circle(p(0.25, -0.4).0, p(0.25, -0.4).1, h * 0.22, c);
            cv.circle(p(-0.25, 0.4).0, p(-0.25, 0.4).1, h * 0.22, c);
        }
        Icon::Clipboard => {
            cv.polyline(&[p(-0.25, -0.6), p(-0.55, -0.6), p(-0.55, 0.75), p(0.55, 0.75), p(0.55, -0.6), p(0.25, -0.6)], w, c);
            cv.stroke_rrect(p(-0.28, -0.78).0, p(-0.28, -0.78).1, h * 0.56, h * 0.3, h * 0.08, w, c);
        }
        Icon::Network => {
            cv.stroke_rrect(p(-0.7, -0.7).0, p(-0.7, -0.7).1, h * 1.4, h * 0.9, h * 0.12, w, c);
            cv.line(cx, p(0.0, 0.2).1, cx, p(0.0, 0.55).1, w, c);
            cv.line(p(-0.5, 0.65).0, p(0.0, 0.65).1, p(0.5, 0.65).0, p(0.0, 0.65).1, w, c);
        }
        Icon::Popup => {
            cv.stroke_rrect(p(-0.75, -0.55).0, p(-0.75, -0.55).1, h * 1.1, h * 1.2, h * 0.12, w, c);
            cv.stroke_rrect(p(-0.2, -0.85).0, p(-0.2, -0.85).1, h * 0.95, h * 0.8, h * 0.1, w, c);
        }
        Icon::Lock | Icon::Unlock => {
            cv.stroke_rrect(p(-0.55, -0.1).0, p(-0.55, -0.1).1, h * 1.1, h * 0.85, h * 0.15, w, c);
            let top = if icon == Icon::Unlock { 0.0 } else { -0.1 };
            let pts: Vec<(f32, f32)> = (0..=16).map(|i| {
                let a = std::f32::consts::PI + std::f32::consts::PI * i as f32 / 16.0;
                p(0.32 * a.cos(), -0.42 + 0.32 * a.sin() + top)
            }).collect();
            cv.polyline(&pts, w, c);
            cv.line(p(-0.32, -0.42).0, p(0.0, -0.42 + top).1, p(-0.32, 0.0).0, p(0.0, -0.1).1, w, c);
            if icon == Icon::Lock {
                cv.line(p(0.32, -0.42).0, p(0.0, -0.42).1, p(0.32, 0.0).0, p(0.0, -0.1).1, w, c);
            }
        }
        Icon::Download2 => {
            cv.line(cx, p(0.0, -0.7).1, cx, p(0.0, 0.3).1, w, c);
            cv.polyline(&[p(-0.35, -0.05), p(0.0, 0.3), p(0.35, -0.05)], w, c);
            cv.line(p(-0.6, 0.7).0, p(0.0, 0.7).1, p(0.6, 0.7).0, p(0.0, 0.7).1, w, c);
        }
        Icon::Info => {
            cv.stroke_circle(cx, cy, h * 0.8, w, c);
            cv.line(cx, cy - h * 0.05, cx, cy + h * 0.45, w, c);
            cv.circle(cx, cy - h * 0.35, w * 0.7, c);
        }
        Icon::Route => {
            cv.polyline(&[p(-0.7, 0.7), p(-0.7, 0.0), p(0.6, 0.0)], w, c);
            cv.polyline(&[p(0.25, -0.35), p(0.6, 0.0), p(0.25, 0.35)], w, c);
        }
        Icon::Edit => {
            cv.polyline(&[p(-0.7, 0.7), p(-0.6, 0.3), p(0.4, -0.7), p(0.7, -0.4), p(-0.3, 0.6), p(-0.7, 0.7)], w, c);
        }
    }
}
