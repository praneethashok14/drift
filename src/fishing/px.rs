//! A tiny pixel canvas for Drift Fishing: an RGB buffer at game resolution, drawn with
//! integer-pixel primitives and a 5×7 bitmap font, then scaled up with hard edges.

pub type C = u32;

pub const fn rgb(r: u8, g: u8, b: u8) -> C {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub fn parts(c: C) -> (f32, f32, f32) {
    (((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32)
}

pub fn mix(a: C, b: C, t: f32) -> C {
    let t = t.clamp(0.0, 1.0);
    let (ar, ag, ab) = parts(a);
    let (br, bg, bb) = parts(b);
    rgb((ar + (br - ar) * t) as u8, (ag + (bg - ag) * t) as u8, (ab + (bb - ab) * t) as u8)
}

pub fn shade(c: C, f: f32) -> C {
    if f >= 1.0 {
        mix(c, 0xffffff, f - 1.0)
    } else {
        mix(0x000000, c, f)
    }
}

pub fn hsv(h: f32, s: f32, v: f32) -> C {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    rgb(((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

/// Deterministic hash noise in 0..1.
pub fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ s.wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

pub struct Buf {
    pub w: i32,
    pub h: i32,
    pub px: Vec<C>,
    /// Ordered-dither threshold, for soft alpha in pixel art.
    pub dither: bool,
}

const BAYER: [[f32; 4]; 4] = [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];

impl Buf {
    pub fn new(w: i32, h: i32) -> Buf {
        Buf { w: w.max(1), h: h.max(1), px: vec![0; (w.max(1) * h.max(1)) as usize], dither: false }
    }
    pub fn resize(&mut self, w: i32, h: i32) {
        if w != self.w || h != self.h {
            *self = Buf::new(w, h);
        }
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> C {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return 0;
        }
        self.px[(y * self.w + x) as usize]
    }
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: C) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c;
        }
    }
    /// Blend `c` over the pixel. With `dither` on, partial alpha becomes a pattern.
    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: C, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let i = (y * self.w + x) as usize;
        if self.dither {
            let t = (BAYER[(y & 3) as usize][(x & 3) as usize] + 0.5) / 16.0;
            if a > t {
                self.px[i] = c;
            }
        } else if a >= 1.0 {
            self.px[i] = c;
        } else {
            self.px[i] = mix(self.px[i], c, a);
        }
    }
    pub fn fill(&mut self, c: C) {
        self.px.iter_mut().for_each(|p| *p = c);
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: C) {
        for yy in y.max(0)..(y + h).min(self.h) {
            for xx in x.max(0)..(x + w).min(self.w) {
                self.px[(yy * self.w + xx) as usize] = c;
            }
        }
    }
    pub fn rect_a(&mut self, x: i32, y: i32, w: i32, h: i32, c: C, a: f32) {
        for yy in y.max(0)..(y + h).min(self.h) {
            for xx in x.max(0)..(x + w).min(self.w) {
                self.blend(xx, yy, c, a);
            }
        }
    }
    pub fn hline(&mut self, x0: i32, x1: i32, y: i32, c: C) {
        for x in x0.min(x1)..=x0.max(x1) {
            self.set(x, y, c);
        }
    }
    pub fn vline(&mut self, x: i32, y0: i32, y1: i32, c: C) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.set(x, y, c);
        }
    }
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, c: C) {
        self.hline(x, x + w - 1, y, c);
        self.hline(x, x + w - 1, y + h - 1, c);
        self.vline(x, y, y + h - 1, c);
        self.vline(x + w - 1, y, y + h - 1, c);
    }
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: C) {
        let (mut x, mut y) = (x0, y0);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, c: C) {
        self.ellipse(cx, cy, r, r, c, 1.0);
    }
    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: C, a: f32) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let (y0, y1) = ((cy - ry).floor() as i32, (cy + ry).ceil() as i32);
        let (x0, x1) = ((cx - rx).floor() as i32, (cx + rx).ceil() as i32);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.blend(x, y, c, a);
                }
            }
        }
    }
    /// Outline of an ellipse (for ripples).
    pub fn ring(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: C, a: f32) {
        let n = ((rx + ry) * 3.0).max(8.0) as i32;
        let mut last = (i32::MIN, i32::MIN);
        for i in 0..n {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            let p = ((cx + t.cos() * rx).round() as i32, (cy + t.sin() * ry).round() as i32);
            if p != last {
                self.blend(p.0, p.1, c, a);
                last = p;
            }
        }
    }
    /// A panel with cut corners, a dark border and a light top edge.
    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, fill: C, border: C) {
        self.rect(x + 1, y + 1, w - 2, h - 2, fill);
        self.hline(x + 2, x + w - 3, y, border);
        self.hline(x + 2, x + w - 3, y + h - 1, border);
        self.vline(x, y + 2, y + h - 3, border);
        self.vline(x + w - 1, y + 2, y + h - 3, border);
        self.set(x + 1, y + 1, border);
        self.set(x + w - 2, y + 1, border);
        self.set(x + 1, y + h - 2, border);
        self.set(x + w - 2, y + h - 2, border);
        self.hline(x + 2, x + w - 3, y + 1, shade(fill, 1.18));
        self.hline(x + 2, x + w - 3, y + h - 2, shade(fill, 0.82));
    }

    // ---------- text ----------

    pub fn text_w(s: &str) -> i32 {
        let n = s.chars().count() as i32;
        if n == 0 {
            0
        } else {
            n * 6 - 1
        }
    }
    /// Draws text with its top-left at (x, y); returns the width.
    pub fn text(&mut self, x: i32, y: i32, s: &str, c: C) -> i32 {
        self.text_s(x, y, s, c, 1)
    }
    pub fn text_s(&mut self, x: i32, y: i32, s: &str, c: C, k: i32) -> i32 {
        let mut pen = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (col, bits) in g.iter().enumerate() {
                for row in 0..8 {
                    if bits & (1 << row) != 0 {
                        self.rect(pen + col as i32 * k, y + row * k, k, k, c);
                    }
                }
            }
            pen += 6 * k;
        }
        pen - x - k
    }
    /// Text with a 1-px dark outline, for legibility over scenery.
    pub fn text_o(&mut self, x: i32, y: i32, s: &str, c: C, o: C) -> i32 {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (1, 1)] {
            self.text(x + dx, y + dy, s, o);
        }
        self.text(x, y, s, c)
    }
    pub fn text_c(&mut self, cx: i32, y: i32, s: &str, c: C) {
        let w = Buf::text_w(s);
        self.text(cx - w / 2, y, s, c);
    }
    pub fn text_co(&mut self, cx: i32, y: i32, s: &str, c: C, o: C) {
        let w = Buf::text_w(s);
        self.text_o(cx - w / 2, y, s, c, o);
    }

    /// Copies the buffer into a device pixmap, each game pixel becoming a `p`×`p` block.
    pub fn present(&self, pm: &mut tiny_skia::Pixmap, p: i32) {
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let data = pm.data_mut();
        let mut row = vec![0u8; (pw * 4) as usize];
        let mut last_sy = -1;
        for dy in 0..ph {
            let sy = (dy / p).min(self.h - 1);
            if sy != last_sy {
                for dx in 0..pw {
                    let sx = (dx / p).min(self.w - 1);
                    let c = self.px[(sy * self.w + sx) as usize];
                    let o = (dx * 4) as usize;
                    row[o] = (c >> 16) as u8;
                    row[o + 1] = (c >> 8) as u8;
                    row[o + 2] = c as u8;
                    row[o + 3] = 255;
                }
                last_sy = sy;
            }
            let o = (dy * pw * 4) as usize;
            data[o..o + (pw * 4) as usize].copy_from_slice(&row);
        }
    }
}

/// Word-wraps to a width in pixels of the 5×7 font.
pub fn wrap(s: &str, w: i32) -> Vec<String> {
    let max = ((w + 1) / 6).max(1) as usize;
    let mut out = vec![];
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let n = line.chars().count() + word.chars().count() + usize::from(!line.is_empty());
            if !line.is_empty() && n > max {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}

/// Column-major 5×8 glyphs (bit 0 at the top), the classic 5×7 LCD font.
fn glyph(c: char) -> [u8; 5] {
    let c = match c {
        '\u{2019}' | '\u{2018}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        '\u{2014}' | '\u{2013}' => '-',
        '\u{b7}' => '.',
        '\u{d7}' => 'x',
        c => c,
    };
    let i = c as usize;
    if !(0x20..=0x7e).contains(&i) {
        return match c {
            // small icons on unused code points
            '\u{2665}' => [0x0c, 0x1e, 0x3c, 0x1e, 0x0c], // heart
            '\u{2605}' => [0x24, 0x1c, 0x1f, 0x1c, 0x24], // star
            '\u{25b6}' => [0x7f, 0x3e, 0x1c, 0x08, 0x00], // play
            '\u{25c0}' => [0x00, 0x08, 0x1c, 0x3e, 0x7f],
            '\u{266a}' => [0x40, 0x60, 0x3f, 0x02, 0x04], // note
            '\u{2713}' => [0x10, 0x20, 0x10, 0x08, 0x04], // check
            '\u{1f512}' => [0x78, 0x4e, 0x49, 0x4e, 0x78], // lock
            _ => [0x7f, 0x41, 0x41, 0x41, 0x7f],
        };
    }
    FONT[i - 0x20]
}

const FONT: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], [0x00, 0x00, 0x5f, 0x00, 0x00], [0x00, 0x07, 0x00, 0x07, 0x00], [0x14, 0x7f, 0x14, 0x7f, 0x14],
    [0x24, 0x2a, 0x7f, 0x2a, 0x12], [0x23, 0x13, 0x08, 0x64, 0x62], [0x36, 0x49, 0x56, 0x20, 0x50], [0x00, 0x00, 0x07, 0x00, 0x00],
    [0x00, 0x1c, 0x22, 0x41, 0x00], [0x00, 0x41, 0x22, 0x1c, 0x00], [0x2a, 0x1c, 0x7f, 0x1c, 0x2a], [0x08, 0x08, 0x3e, 0x08, 0x08],
    [0x00, 0x80, 0x70, 0x30, 0x00], [0x08, 0x08, 0x08, 0x08, 0x08], [0x00, 0x00, 0x60, 0x60, 0x00], [0x20, 0x10, 0x08, 0x04, 0x02],
    [0x3e, 0x51, 0x49, 0x45, 0x3e], [0x00, 0x42, 0x7f, 0x40, 0x00], [0x72, 0x49, 0x49, 0x49, 0x46], [0x21, 0x41, 0x49, 0x4d, 0x33],
    [0x18, 0x14, 0x12, 0x7f, 0x10], [0x27, 0x45, 0x45, 0x45, 0x39], [0x3c, 0x4a, 0x49, 0x49, 0x31], [0x41, 0x21, 0x11, 0x09, 0x07],
    [0x36, 0x49, 0x49, 0x49, 0x36], [0x46, 0x49, 0x49, 0x29, 0x1e], [0x00, 0x00, 0x14, 0x00, 0x00], [0x00, 0x40, 0x34, 0x00, 0x00],
    [0x00, 0x08, 0x14, 0x22, 0x41], [0x14, 0x14, 0x14, 0x14, 0x14], [0x00, 0x41, 0x22, 0x14, 0x08], [0x02, 0x01, 0x59, 0x09, 0x06],
    [0x3e, 0x41, 0x5d, 0x59, 0x4e], [0x7c, 0x12, 0x11, 0x12, 0x7c], [0x7f, 0x49, 0x49, 0x49, 0x36], [0x3e, 0x41, 0x41, 0x41, 0x22],
    [0x7f, 0x41, 0x41, 0x41, 0x3e], [0x7f, 0x49, 0x49, 0x49, 0x41], [0x7f, 0x09, 0x09, 0x09, 0x01], [0x3e, 0x41, 0x41, 0x51, 0x73],
    [0x7f, 0x08, 0x08, 0x08, 0x7f], [0x00, 0x41, 0x7f, 0x41, 0x00], [0x20, 0x40, 0x41, 0x3f, 0x01], [0x7f, 0x08, 0x14, 0x22, 0x41],
    [0x7f, 0x40, 0x40, 0x40, 0x40], [0x7f, 0x02, 0x1c, 0x02, 0x7f], [0x7f, 0x04, 0x08, 0x10, 0x7f], [0x3e, 0x41, 0x41, 0x41, 0x3e],
    [0x7f, 0x09, 0x09, 0x09, 0x06], [0x3e, 0x41, 0x51, 0x21, 0x5e], [0x7f, 0x09, 0x19, 0x29, 0x46], [0x26, 0x49, 0x49, 0x49, 0x32],
    [0x03, 0x01, 0x7f, 0x01, 0x03], [0x3f, 0x40, 0x40, 0x40, 0x3f], [0x1f, 0x20, 0x40, 0x20, 0x1f], [0x3f, 0x40, 0x38, 0x40, 0x3f],
    [0x63, 0x14, 0x08, 0x14, 0x63], [0x03, 0x04, 0x78, 0x04, 0x03], [0x61, 0x59, 0x49, 0x4d, 0x43], [0x00, 0x7f, 0x41, 0x41, 0x41],
    [0x02, 0x04, 0x08, 0x10, 0x20], [0x00, 0x41, 0x41, 0x41, 0x7f], [0x04, 0x02, 0x01, 0x02, 0x04], [0x40, 0x40, 0x40, 0x40, 0x40],
    [0x00, 0x03, 0x07, 0x08, 0x00], [0x20, 0x54, 0x54, 0x78, 0x40], [0x7f, 0x28, 0x44, 0x44, 0x38], [0x38, 0x44, 0x44, 0x44, 0x28],
    [0x38, 0x44, 0x44, 0x28, 0x7f], [0x38, 0x54, 0x54, 0x54, 0x18], [0x00, 0x08, 0x7e, 0x09, 0x02], [0x18, 0xa4, 0xa4, 0x9c, 0x78],
    [0x7f, 0x08, 0x04, 0x04, 0x78], [0x00, 0x44, 0x7d, 0x40, 0x00], [0x20, 0x40, 0x40, 0x3d, 0x00], [0x7f, 0x10, 0x28, 0x44, 0x00],
    [0x00, 0x41, 0x7f, 0x40, 0x00], [0x7c, 0x04, 0x78, 0x04, 0x78], [0x7c, 0x08, 0x04, 0x04, 0x78], [0x38, 0x44, 0x44, 0x44, 0x38],
    [0xfc, 0x18, 0x24, 0x24, 0x18], [0x18, 0x24, 0x24, 0x18, 0xfc], [0x7c, 0x08, 0x04, 0x04, 0x08], [0x48, 0x54, 0x54, 0x54, 0x24],
    [0x04, 0x04, 0x3f, 0x44, 0x24], [0x3c, 0x40, 0x40, 0x20, 0x7c], [0x1c, 0x20, 0x40, 0x20, 0x1c], [0x3c, 0x40, 0x30, 0x40, 0x3c],
    [0x44, 0x28, 0x10, 0x28, 0x44], [0x4c, 0x90, 0x90, 0x90, 0x7c], [0x44, 0x64, 0x54, 0x4c, 0x44], [0x00, 0x08, 0x36, 0x41, 0x00],
    [0x00, 0x00, 0x77, 0x00, 0x00], [0x00, 0x41, 0x36, 0x08, 0x00], [0x02, 0x01, 0x02, 0x04, 0x02],
];
