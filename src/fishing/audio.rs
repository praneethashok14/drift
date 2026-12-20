//! Sound for Drift Fishing, all synthesised here (no sample files): lapping water, a
//! gentle music loop and the effects. A thread owns the output device; nothing starts
//! until `start` is called, which the game does on the player's first click or key.

use std::sync::mpsc::{channel, Sender};

const SR: u32 = 32000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sfx {
    Cast,
    Splash,
    Plop,
    Bite,
    Reel,
    Catch,
    Rare,
    Escape,
    Menu,
    Back,
    Achieve,
}

enum Cmd {
    Sfx(Sfx),
    Vol { master: f32, music: f32, sfx: f32 },
    Active(bool),
}

#[derive(Default)]
pub struct Audio {
    tx: Option<Sender<Cmd>>,
}

impl Audio {
    /// Opens the output device on first call. Silent (and harmless) when there is none.
    pub fn start(&mut self, master: f32, music: f32, sfx: f32) {
        if self.tx.is_some() {
            return;
        }
        let (tx, rx) = channel::<Cmd>();
        let _ = std::thread::Builder::new().name("drift-fishing-audio".into()).spawn(move || {
            use rodio::{buffer::SamplesBuffer, OutputStream, Sink, Source};
            let Ok((_stream, handle)) = OutputStream::try_default() else {
                // No device: drain commands so senders never block.
                while rx.recv().is_ok() {}
                return;
            };
            let (Ok(music_sink), Ok(amb_sink)) = (Sink::try_new(&handle), Sink::try_new(&handle)) else { return };
            amb_sink.append(SamplesBuffer::new(1, SR, ambience()).repeat_infinite());
            music_sink.append(SamplesBuffer::new(1, SR, music_loop()).repeat_infinite());
            let fx: Vec<(Sfx, Vec<f32>)> = [Sfx::Cast, Sfx::Splash, Sfx::Plop, Sfx::Bite, Sfx::Reel, Sfx::Catch, Sfx::Rare, Sfx::Escape, Sfx::Menu, Sfx::Back, Sfx::Achieve].iter().map(|s| (*s, effect(*s))).collect();
            let (mut m, mut mu, mut sf, mut active) = (master, music, sfx, true);
            let apply = |m: f32, mu: f32, sf: f32, active: bool| {
                let k = if active { 1.0 } else { 0.0 };
                music_sink.set_volume(m * mu * 0.55 * k);
                amb_sink.set_volume(m * sf * 0.35 * k);
            };
            apply(m, mu, sf, active);
            while let Ok(c) = rx.recv() {
                match c {
                    Cmd::Sfx(s) => {
                        if active && m * sf > 0.0 {
                            if let Some((_, buf)) = fx.iter().find(|(k, _)| *k == s) {
                                let _ = handle.play_raw(SamplesBuffer::new(1, SR, buf.clone()).amplify(m * sf).convert_samples());
                            }
                        }
                    }
                    Cmd::Vol { master, music, sfx } => {
                        m = master;
                        mu = music;
                        sf = sfx;
                        apply(m, mu, sf, active);
                    }
                    Cmd::Active(a) => {
                        active = a;
                        apply(m, mu, sf, active);
                    }
                }
            }
        });
        self.tx = Some(tx);
    }
    pub fn started(&self) -> bool {
        self.tx.is_some()
    }
    pub fn play(&self, s: Sfx) {
        if let Some(t) = &self.tx {
            let _ = t.send(Cmd::Sfx(s));
        }
    }
    pub fn volumes(&self, master: f32, music: f32, sfx: f32) {
        if let Some(t) = &self.tx {
            let _ = t.send(Cmd::Vol { master, music, sfx });
        }
    }
    /// Pauses ambience and music while the game isn't on screen.
    pub fn active(&self, on: bool) {
        if let Some(t) = &self.tx {
            let _ = t.send(Cmd::Active(on));
        }
    }
}

// ---------------- synthesis ----------------

struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn n(secs: f32) -> usize {
    (secs * SR as f32) as usize
}

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

fn tau() -> f32 {
    std::f32::consts::TAU
}

/// A soft plucked tone: a few harmonics with an exponential decay.
fn pluck(out: &mut [f32], at: usize, freq: f32, dur: f32, amp: f32, bright: f32) {
    let len = n(dur);
    for i in 0..len {
        let j = at + i;
        if j >= out.len() {
            break;
        }
        let t = i as f32 / SR as f32;
        let env = (t * 300.0).min(1.0) * (-t * (3.0 / dur)).exp();
        let ph = tau() * freq * t;
        let v = ph.sin() + bright * 0.35 * (2.0 * ph).sin() + bright * 0.12 * (3.0 * ph).sin();
        out[j] += v * env * amp;
    }
}

fn normalize(v: &mut [f32], peak: f32) {
    let m = v.iter().fold(0.0f32, |a, x| a.max(x.abs())).max(1e-6);
    v.iter_mut().for_each(|x| *x *= peak / m);
}

fn effect(s: Sfx) -> Vec<f32> {
    let mut r = Noise(0x9e3779b9 ^ s as u32);
    match s {
        Sfx::Cast => {
            // a swish of filtered noise, falling
            let len = n(0.42);
            let (mut lp, mut out) = (0.0f32, vec![0.0; len]);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / len as f32;
                let cut = 0.05 + 0.4 * (1.0 - t);
                lp += (r.next() - lp) * cut;
                *o = lp * (t * 12.0).min(1.0) * (1.0 - t).powf(1.6);
            }
            normalize(&mut out, 0.45);
            out
        }
        Sfx::Splash | Sfx::Plop => {
            let big = s == Sfx::Splash;
            let len = n(if big { 0.6 } else { 0.25 });
            let (mut lp, mut out) = (0.0f32, vec![0.0; len]);
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / SR as f32;
                lp += (r.next() - lp) * if big { 0.25 } else { 0.12 };
                *o = lp * (-t * if big { 9.0 } else { 22.0 }).exp();
            }
            // a couple of bubbles
            for k in 0..if big { 4 } else { 1 } {
                let at = n(0.04 + k as f32 * 0.07);
                let f0 = 500.0 + k as f32 * 170.0;
                for i in 0..n(0.07) {
                    if at + i < len {
                        let t = i as f32 / SR as f32;
                        out[at + i] += (tau() * (f0 + t * 4000.0) * t).sin() * (-t * 50.0).exp() * 0.5;
                    }
                }
            }
            normalize(&mut out, if big { 0.6 } else { 0.4 });
            out
        }
        Sfx::Bite => {
            let mut out = vec![0.0; n(0.34)];
            for (k, at) in [0.0f32, 0.15].iter().enumerate() {
                let start = n(*at);
                for i in 0..n(0.12) {
                    let t = i as f32 / SR as f32;
                    let f = 900.0 - t * 2600.0 + k as f32 * 120.0;
                    if start + i < out.len() {
                        out[start + i] += (tau() * f * t).sin() * (-t * 30.0).exp();
                    }
                }
            }
            normalize(&mut out, 0.5);
            out
        }
        Sfx::Reel => {
            let mut out = vec![0.0; n(0.035)];
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / SR as f32;
                *o = (r.next() * 0.6 + (tau() * 2400.0 * t).sin() * 0.4) * (-t * 160.0).exp();
            }
            normalize(&mut out, 0.22);
            out
        }
        Sfx::Catch | Sfx::Rare | Sfx::Achieve => {
            let notes: &[f32] = match s {
                Sfx::Catch => &[72.0, 76.0, 79.0, 84.0],
                Sfx::Rare => &[72.0, 76.0, 79.0, 84.0, 88.0, 91.0, 96.0],
                _ => &[79.0, 84.0, 88.0],
            };
            let step = if s == Sfx::Achieve { 0.09 } else { 0.075 };
            let mut out = vec![0.0; n(step * notes.len() as f32 + 0.9)];
            for (i, m) in notes.iter().enumerate() {
                pluck(&mut out, n(step * i as f32), hz(*m), 0.8, 0.5, 0.8);
                pluck(&mut out, n(step * i as f32 + 0.012), hz(*m + 12.0), 0.4, 0.12, 0.2);
            }
            normalize(&mut out, 0.5);
            out
        }
        Sfx::Escape => {
            let mut out = vec![0.0; n(0.7)];
            pluck(&mut out, 0, hz(67.0), 0.5, 0.5, 0.5);
            pluck(&mut out, n(0.16), hz(62.0), 0.6, 0.5, 0.5);
            normalize(&mut out, 0.38);
            out
        }
        Sfx::Menu | Sfx::Back => {
            let mut out = vec![0.0; n(0.09)];
            let f = if s == Sfx::Menu { 1320.0 } else { 880.0 };
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / SR as f32;
                let sq = if (tau() * f * t).sin() > 0.0 { 1.0 } else { -1.0 };
                *o = sq * (-t * 60.0).exp();
            }
            normalize(&mut out, 0.16);
            out
        }
    }
}

/// Six seconds of lapping water that loops without a seam.
fn ambience() -> Vec<f32> {
    let len = n(6.0);
    let fade = n(0.6);
    let mut r = Noise(12345);
    let total = len + fade;
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let mut raw = vec![0.0f32; total];
    for (i, o) in raw.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        a += (r.next() - a) * 0.02;
        b += (a - b) * 0.05;
        let swell = 0.55 + 0.45 * (t * 0.9).sin() * (t * 0.37 + 1.0).sin();
        *o = b * swell;
    }
    // little laps against the hull
    for k in 0..9 {
        let at = n(0.3 + k as f32 * 0.66 + (k % 3) as f32 * 0.11);
        let mut lp = 0.0;
        for i in 0..n(0.18) {
            if at + i < total {
                let t = i as f32 / SR as f32;
                lp += (r.next() - lp) * 0.18;
                raw[at + i] += lp * (-t * 18.0).exp() * 0.35;
            }
        }
    }
    let mut out = raw[..len].to_vec();
    for i in 0..fade {
        let k = i as f32 / fade as f32;
        out[i] = out[i] * k + raw[len + i] * (1.0 - k);
    }
    normalize(&mut out, 0.5);
    out
}

/// About 46 seconds of a slow, pentatonic tune over a I–vi–IV–V bass.
fn music_loop() -> Vec<f32> {
    let bpm = 84.0;
    let beat = 60.0 / bpm;
    let bars = 16;
    let len = n(beat * 4.0 * bars as f32);
    let mut out = vec![0.0f32; len];
    let roots = [48.0, 45.0, 41.0, 43.0]; // C, A, F, G
    let chords: [[f32; 3]; 4] = [[60.0, 64.0, 67.0], [57.0, 60.0, 64.0], [53.0, 57.0, 60.0], [55.0, 59.0, 62.0]];
    let scale = [60.0, 62.0, 64.0, 67.0, 69.0, 72.0, 74.0, 76.0, 79.0];
    let mut r = Noise(777);
    let mut idx = 4i32;
    for bar in 0..bars {
        let c = bar % 4;
        let t0 = beat * 4.0 * bar as f32;
        // bass: a soft round note per bar, and one on beat three
        pluck(&mut out, n(t0), hz(roots[c] - 12.0), beat * 3.6, 0.32, 0.1);
        pluck(&mut out, n(t0 + beat * 2.0), hz(roots[c]), beat * 1.8, 0.16, 0.1);
        // pad: chord tones, very quiet, arpeggiated slowly
        for (k, m) in chords[c].iter().enumerate() {
            pluck(&mut out, n(t0 + k as f32 * beat * 0.5), hz(*m), beat * 3.5, 0.06, 0.3);
        }
        // melody on eighths, resting often; the last four bars thin out
        for e in 0..8 {
            let rest = if bar >= 12 { 0.65 } else { 0.42 };
            if (r.next() + 1.0) / 2.0 < rest {
                continue;
            }
            let step = ((r.next() * 2.2).round() as i32).clamp(-2, 2);
            idx = (idx + step).clamp(0, scale.len() as i32 - 1);
            // land on a chord tone at the start of the bar
            let mut m = scale[idx as usize];
            if e == 0 {
                m = chords[c][((r.next() + 1.0) * 1.4) as usize % 3] + 12.0;
                idx = scale.iter().position(|x| *x == m).unwrap_or(idx as usize) as i32;
            }
            pluck(&mut out, n(t0 + e as f32 * beat * 0.5), hz(m), beat * 1.4, 0.16, 0.6);
        }
    }
    // gentle echo
    let d = n(beat * 0.75);
    for i in d..len {
        out[i] += out[i - d] * 0.28;
    }
    normalize(&mut out, 0.6);
    out
}
