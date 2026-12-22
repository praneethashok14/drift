//! CSS Grid: tracks, placement (explicit lines, named areas, auto-flow) and sizing.

use super::*;

/// What a track contributes when sizing: its floor, its ceiling, and its `fr` factor.
#[derive(Clone, Copy)]
struct Sz {
    min: Floor,
    max: Ceil,
}
#[derive(Clone, Copy)]
enum Floor {
    Px(f32),
    Content,
}
#[derive(Clone, Copy)]
enum Ceil {
    Px(f32),
    Content,
    Fr(f32),
}

fn track_sz(t: &Track, basis: Option<f32>) -> Sz {
    let len = |l: &Len| match l {
        Len::Px(v) => Some(*v),
        Len::Percent(p) => basis.map(|b| b * p / 100.0),
        Len::Calc(px, p) => basis.map(|b| px + b * p / 100.0),
        Len::Auto => None,
    };
    match t {
        Track::Len(l) => match len(l) {
            Some(v) => Sz { min: Floor::Px(v), max: Ceil::Px(v) },
            None => Sz { min: Floor::Content, max: Ceil::Content },
        },
        Track::Fr(f) => Sz { min: Floor::Content, max: Ceil::Fr(*f) },
        Track::Auto => Sz { min: Floor::Content, max: Ceil::Content },
        Track::MinMax(a, b) => {
            let min = match &**a {
                Track::Len(l) => len(l).map(Floor::Px).unwrap_or(Floor::Content),
                _ => Floor::Content,
            };
            let max = match &**b {
                Track::Len(l) => len(l).map(Ceil::Px).unwrap_or(Ceil::Content),
                Track::Fr(f) => Ceil::Fr(*f),
                _ => Ceil::Content,
            };
            // minmax(300px, 200px) behaves as 300px
            let max = match (min, max) {
                (Floor::Px(a), Ceil::Px(b)) if b < a => Ceil::Px(a),
                _ => max,
            };
            Sz { min, max }
        }
    }
}

/// A track's smallest definite size, for counting auto-fill repetitions.
fn track_min_px(t: &Track, w: f32) -> f32 {
    let s = track_sz(t, Some(w));
    match (s.min, s.max) {
        (Floor::Px(a), _) if a > 0.0 => a,
        (_, Ceil::Px(b)) => b,
        _ => 0.0,
    }
}

struct Item {
    node: NodeId,
    r0: usize,
    r1: usize,
    c0: usize,
    c1: usize,
}

/// Placement request on one axis: a definite start, or none; and a span.
fn resolve_axis(p: &(GLine, GLine), explicit: usize, areas: &HashMap<String, (usize, usize, usize, usize)>, col: bool) -> (Option<usize>, usize) {
    let line = |g: &GLine, end: bool| -> Option<usize> {
        match g {
            GLine::Line(k) if *k > 0 => Some(*k as usize - 1),
            GLine::Line(k) => Some((explicit as i32 + 1 + k).max(0) as usize),
            GLine::Name(n) => {
                let (base, end) = if let Some(b) = n.strip_suffix("-start") { (b, false) } else if let Some(b) = n.strip_suffix("-end") { (b, true) } else { (n.as_str(), end) };
                areas.get(base).map(|&(r0, r1, c0, c1)| match (col, end) {
                    (true, false) => c0,
                    (true, true) => c1,
                    (false, false) => r0,
                    (false, true) => r1,
                })
            }
            _ => None,
        }
    };
    let a = line(&p.0, false);
    let b = line(&p.1, true);
    let span = |g: &GLine| if let GLine::Span(s) = g { Some(*s as usize) } else { None };
    match (a, b) {
        (Some(a), Some(b)) if b > a => (Some(a), b - a),
        (Some(a), Some(b)) if a > b => (Some(b), a - b),
        (Some(a), _) => (Some(a), span(&p.1).unwrap_or(1)),
        (None, Some(b)) => {
            let s = span(&p.0).unwrap_or(1);
            (Some(b.saturating_sub(s)), s.min(b.max(1)))
        }
        (None, None) => (None, span(&p.0).or(span(&p.1)).unwrap_or(1)),
    }
}

struct Occ {
    cols: usize,
    rows: Vec<Vec<bool>>,
}
impl Occ {
    fn free(&mut self, r0: usize, rs: usize, c0: usize, cs: usize) -> bool {
        if c0 + cs > self.cols {
            return false;
        }
        for r in r0..r0 + rs {
            if r >= self.rows.len() {
                continue;
            }
            if self.rows[r][c0..c0 + cs].iter().any(|&b| b) {
                return false;
            }
        }
        true
    }
    fn take(&mut self, r0: usize, rs: usize, c0: usize, cs: usize) {
        if c0 + cs > self.cols {
            self.cols = c0 + cs;
            for row in &mut self.rows {
                row.resize(self.cols, false);
            }
        }
        while self.rows.len() < r0 + rs {
            self.rows.push(vec![false; self.cols]);
        }
        for r in r0..r0 + rs {
            for c in c0..c0 + cs {
                self.rows[r][c] = true;
            }
        }
    }
}

impl<'a> Layout<'a> {
    fn grid_items(&mut self, n: NodeId, x: f32, y: f32) -> Vec<NodeId> {
        let mut kids = vec![];
        self.element_children(n, &mut kids);
        let kids = self.take_abs_kids(kids, x, y);
        kids.into_iter().filter(|&c| !self.text_is_blank(c)).collect()
    }

    /// Column tracks for a container `w` wide (auto-fill/auto-fit expanded).
    fn grid_columns(&self, st: &Style, w: f32, n_items: usize) -> (Vec<Track>, usize) {
        let mut cols: Vec<Track> = vec![];
        if let Some(t) = &st.grid_cols {
            cols = t.list.clone();
            if let Some((rep, fit)) = &t.auto_repeat {
                let fixed: f32 = cols.iter().map(|c| track_min_px(c, w) + st.gap).sum();
                let unit: f32 = rep.iter().map(|c| track_min_px(c, w) + st.gap).sum();
                let mut k = if unit > 0.5 { ((w - fixed + st.gap) / unit).floor().max(1.0) as usize } else { 1 };
                k = k.min(200);
                if *fit {
                    // auto-fit collapses repetitions no item uses
                    let per = rep.len().max(1);
                    k = k.min(((n_items.saturating_sub(cols.len())) + per - 1) / per).max(1);
                }
                for _ in 0..k {
                    cols.extend(rep.iter().cloned());
                }
            }
        }
        if let Some(a) = &st.grid_areas {
            let wid = a.iter().map(|r| r.len()).max().unwrap_or(0);
            while cols.len() < wid {
                cols.push(Track::Auto);
            }
        }
        let explicit = cols.len();
        if cols.is_empty() {
            cols.push(Track::Auto);
        }
        (cols, explicit)
    }

    /// Margin-box min-/max-content width of a grid item.
    fn item_intrinsic(&mut self, c: NodeId, max: bool) -> f32 {
        self.intrinsic(c, max)
    }

    /// Lays out a grid container's items in its content box at (x, y), `w` wide. Returns the content height.
    pub(super) fn grid(&mut self, n: NodeId, x: f32, y: f32, w: f32) -> f32 {
        let st = self.st(n).clone();
        let kids = self.grid_items(n, x, y);
        let (cgap, rgap) = (st.gap, st.row_gap);
        let (mut cols, ex_cols) = self.grid_columns(&st, w, kids.len());
        let mut rows: Vec<Track> = st.grid_rows.as_ref().map(|t| {
            let mut l = t.list.clone();
            if let Some((rep, _)) = &t.auto_repeat {
                l.extend(rep.iter().cloned());
            }
            l
        }).unwrap_or_default();
        if let Some(a) = &st.grid_areas {
            while rows.len() < a.len() {
                rows.push(Track::Auto);
            }
        }
        let ex_rows = rows.len();

        // named areas → (r0, r1, c0, c1), ends exclusive
        let mut areas: HashMap<String, (usize, usize, usize, usize)> = HashMap::new();
        if let Some(a) = &st.grid_areas {
            for (r, row) in a.iter().enumerate() {
                for (c, name) in row.iter().enumerate() {
                    if name.chars().all(|ch| ch == '.') {
                        continue;
                    }
                    let e = areas.entry(name.clone()).or_insert((r, r + 1, c, c + 1));
                    e.0 = e.0.min(r);
                    e.1 = e.1.max(r + 1);
                    e.2 = e.2.min(c);
                    e.3 = e.3.max(c + 1);
                }
            }
        }

        // placement
        let mut occ = Occ { cols: cols.len(), rows: vec![] };
        let mut items: Vec<Item> = vec![];
        let mut pending: Vec<(NodeId, (Option<usize>, usize), (Option<usize>, usize))> = vec![];
        for &c in &kids {
            let place = if self.doc.element(c).is_some() { self.st(c).grid_place.clone() } else { None };
            let (ca, ra) = match &place {
                Some(p) => (resolve_axis(&p.col, ex_cols, &areas, true), resolve_axis(&p.row, ex_rows, &areas, false)),
                None => ((None, 1), (None, 1)),
            };
            pending.push((c, ca, ra));
        }
        // 1. items with a definite row
        let mut later = vec![];
        for (c, (cs, cspan), (rs, rspan)) in pending {
            let cspan = cspan.max(1).min(1000);
            let rspan = rspan.max(1).min(1000);
            let Some(r0) = rs else {
                later.push((c, (cs, cspan), rspan));
                continue;
            };
            let r0 = r0.min(1000);
            let c0 = match cs {
                Some(c0) => c0.min(1000),
                None => (0..).find(|&c0| c0 + cspan > occ.cols.max(cspan) || occ.free(r0, rspan, c0, cspan)).unwrap_or(0),
            };
            occ.take(r0, rspan, c0, cspan);
            items.push(Item { node: c, r0, r1: r0 + rspan, c0, c1: c0 + cspan });
        }
        // 2. the rest, row-major from a cursor
        let (mut cr, mut cc) = (0usize, 0usize);
        for (c, (cs, cspan), rspan) in later {
            if cspan > occ.cols {
                occ.take(0, 0, 0, cspan);
            }
            let (r0, c0) = match cs {
                Some(c0) => {
                    if c0 < cc {
                        cr += 1;
                    }
                    let mut r = cr;
                    while !occ.free(r, rspan, c0, cspan) {
                        r += 1;
                    }
                    (r, c0)
                }
                None => {
                    let (mut r, mut c0) = (cr, cc);
                    loop {
                        if c0 + cspan > occ.cols {
                            r += 1;
                            c0 = 0;
                            continue;
                        }
                        if occ.free(r, rspan, c0, cspan) {
                            break;
                        }
                        c0 += 1;
                    }
                    (r, c0)
                }
            };
            occ.take(r0, rspan, c0, cspan);
            cr = r0;
            cc = c0 + cspan;
            items.push(Item { node: c, r0, r1: r0 + rspan, c0, c1: c0 + cspan });
        }
        while cols.len() < occ.cols {
            cols.push(Track::Auto);
        }
        let nrows = occ.rows.len().max(ex_rows);
        let auto_rows: Vec<Track> = st.grid_auto_rows.as_ref().map(|t| t.list.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| vec![Track::Auto]);
        let mut i = 0;
        while rows.len() < nrows {
            rows.push(auto_rows[i % auto_rows.len()].clone());
            i += 1;
        }

        // column sizing
        let csz: Vec<Sz> = cols.iter().map(|t| track_sz(t, Some(w))).collect();
        let nc = cols.len();
        let mut base = vec![0.0f32; nc];
        let mut limit = vec![0.0f32; nc];
        let mut mins = vec![0.0f32; nc];
        let mut maxs = vec![0.0f32; nc];
        let content_cols: Vec<bool> = csz.iter().map(|s| matches!(s.min, Floor::Content) || matches!(s.max, Ceil::Content)).collect();
        for it in &items {
            if it.c1 - it.c0 == 1 && content_cols[it.c0] {
                let mn = self.item_intrinsic(it.node, false);
                let mx = self.item_intrinsic(it.node, true).max(mn);
                mins[it.c0] = mins[it.c0].max(mn);
                maxs[it.c0] = maxs[it.c0].max(mx);
            }
        }
        for i in 0..nc {
            base[i] = match csz[i].min {
                Floor::Px(v) => v,
                Floor::Content => mins[i],
            };
            limit[i] = match csz[i].max {
                Ceil::Px(v) => v.max(base[i]),
                Ceil::Content => maxs[i].max(base[i]),
                Ceil::Fr(_) => f32::INFINITY,
            };
            // fit a fixed track's own min to its px max (e.g. minmax(auto, 200px))
            if let (Floor::Content, Ceil::Px(v)) = (csz[i].min, csz[i].max) {
                base[i] = base[i].min(v);
            }
        }
        // items spanning several columns: make room for their min-content
        for it in &items {
            if it.c1 - it.c0 > 1 {
                let span_cols: Vec<usize> = (it.c0..it.c1.min(nc)).filter(|&i| content_cols[i]).collect();
                if span_cols.is_empty() {
                    continue;
                }
                let mn = self.item_intrinsic(it.node, false);
                let have: f32 = (it.c0..it.c1.min(nc)).map(|i| base[i]).sum::<f32>() + cgap * (it.c1 - it.c0 - 1) as f32;
                if mn > have {
                    let add = (mn - have) / span_cols.len() as f32;
                    for &i in &span_cols {
                        base[i] += add;
                        limit[i] = limit[i].max(base[i]);
                    }
                }
            }
        }
        let gaps = cgap * (nc.saturating_sub(1)) as f32;
        let mut free = w - gaps - base.iter().sum::<f32>();
        // grow non-flexible tracks toward their limits
        for _ in 0..4 {
            if free <= 0.01 {
                break;
            }
            let growable: Vec<usize> = (0..nc).filter(|&i| limit[i].is_finite() && limit[i] > base[i] + 0.01).collect();
            if growable.is_empty() {
                break;
            }
            let share = free / growable.len() as f32;
            for i in growable {
                let g = share.min(limit[i] - base[i]);
                base[i] += g;
                free -= g;
            }
        }
        // fr tracks share what's left
        let flex: Vec<(usize, f32)> = (0..nc).filter_map(|i| if let Ceil::Fr(f) = csz[i].max { Some((i, f)) } else { None }).collect();
        if !flex.is_empty() {
            let mut inflexible = vec![false; nc];
            for _ in 0..4 {
                let space = w - gaps - (0..nc).filter(|&i| !flex.iter().any(|f| f.0 == i) || inflexible[i]).map(|i| base[i]).sum::<f32>();
                let sum_f: f32 = flex.iter().filter(|f| !inflexible[f.0]).map(|f| f.1).sum::<f32>().max(1.0);
                let unit = (space.max(0.0)) / sum_f;
                let mut again = false;
                for &(i, f) in &flex {
                    if !inflexible[i] && unit * f < base[i] {
                        inflexible[i] = true;
                        again = true;
                    }
                }
                if !again {
                    for &(i, f) in &flex {
                        if !inflexible[i] {
                            base[i] = unit * f;
                        }
                    }
                    break;
                }
            }
            free = w - gaps - base.iter().sum::<f32>();
        } else if free > 0.5 && st.justify == Justify::Start {
            // justify-content: normal stretches auto tracks
            let autos: Vec<usize> = (0..nc).filter(|&i| matches!(csz[i].max, Ceil::Content)).collect();
            if !autos.is_empty() {
                let share = free / autos.len() as f32;
                for i in autos {
                    base[i] += share;
                }
                free = 0.0;
            }
        }
        let free = free.max(0.0);
        let k = nc as f32;
        let (start, extra) = match st.justify {
            Justify::Start => (0.0, 0.0),
            Justify::End => (free, 0.0),
            Justify::Center => (free / 2.0, 0.0),
            Justify::SpaceBetween => (0.0, if nc > 1 { free / (k - 1.0) } else { 0.0 }),
            Justify::SpaceAround => (free / k / 2.0, free / k),
            Justify::SpaceEvenly => (free / (k + 1.0), free / (k + 1.0)),
        };
        let mut colx = Vec::with_capacity(nc + 1);
        let mut cx = x + start;
        for i in 0..nc {
            colx.push(cx);
            cx += base[i] + cgap + extra;
        }
        colx.push(cx - cgap - extra);
        // width of columns c0..c1, gaps between them included
        let span_w = |c0: usize, c1: usize| -> f32 {
            let (c0, c1) = (c0.min(nc), c1.min(nc));
            (colx[c1] - colx[c0] - if c1 < nc { cgap + extra } else { 0.0 }).max(0.0)
        };

        // lay out each item once at its column width, at y = 0, to learn its height
        let mut laid: Vec<(Output, f32, f32, f32)> = Vec::with_capacity(items.len());
        for it in &items {
            let cw = span_w(it.c0, it.c1);
            let saved = std::mem::take(&mut self.out);
            let probe = self.baseline_probe.take();
            let el = self.doc.element(it.node).is_some();
            let js = if el { self.st(it.node).justify_self.unwrap_or(st.justify_items) } else { Align::Stretch };
            let (h, dx, cw) = if el {
                self.cb_next = true;
                if matches!(js, Align::Stretch | Align::Baseline) || !self.st(it.node).width.is_auto() && js == Align::Start {
                    (self.block(it.node, 0.0, 0.0, cw, WMode::Forced(cw)).1, 0.0, cw)
                } else {
                    // justify-self: shrink to fit, then position within the area
                    let (bw, bh) = self.block(it.node, 0.0, 0.0, cw, WMode::Shrink);
                    let dx = match js {
                        Align::Center => ((cw - bw) / 2.0).max(0.0),
                        Align::End => (cw - bw).max(0.0),
                        _ => 0.0,
                    };
                    (bh, dx, cw)
                }
            } else {
                (self.inline_layout(&[it.node], 0.0, 0.0, cw + 1.0, &st), 0.0, cw)
            };
            self.baseline_probe = probe;
            let sub = std::mem::replace(&mut self.out, saved);
            laid.push((sub, h, cw, dx));
        }

        // row sizing
        let definite_h = match st.height {
            Len::Px(v) => Some(if st.border_box { (v - len_px(st.padding[0], w) - len_px(st.padding[2], w) - st.border_w[0] - st.border_w[2]).max(0.0) } else { v }),
            _ => None,
        };
        let rsz: Vec<Sz> = rows.iter().map(|t| track_sz(t, definite_h)).collect();
        let nr = rows.len();
        let mut rh = vec![0.0f32; nr];
        for i in 0..nr {
            rh[i] = match rsz[i].min {
                Floor::Px(v) => v,
                _ => 0.0,
            };
        }
        let content_row = |i: usize| matches!(rsz[i].max, Ceil::Content | Ceil::Fr(_)) || matches!(rsz[i].min, Floor::Content);
        for (it, l) in items.iter().zip(&laid) {
            if it.r1 - it.r0 == 1 && it.r0 < nr && content_row(it.r0) {
                let cap = match rsz[it.r0].max {
                    Ceil::Px(v) if matches!(rsz[it.r0].min, Floor::Px(_)) => v,
                    _ => f32::INFINITY,
                };
                rh[it.r0] = rh[it.r0].max(l.1.min(cap));
            }
        }
        // a fixed px ceiling with a px floor (e.g. 80px, minmax(50px, 80px)) sizes the row to it
        for i in 0..nr {
            if let (Floor::Px(_), Ceil::Px(v)) = (rsz[i].min, rsz[i].max) {
                rh[i] = rh[i].max(v);
            }
        }
        // spanning items push their last content row
        for (it, l) in items.iter().zip(&laid) {
            if it.r1 - it.r0 > 1 {
                let r1 = it.r1.min(nr);
                let have: f32 = (it.r0..r1).map(|i| rh[i]).sum::<f32>() + rgap * (r1 - it.r0 - 1) as f32;
                if l.1 > have {
                    let tgt = (it.r0..r1).rev().find(|&i| content_row(i)).unwrap_or(r1 - 1);
                    rh[tgt] += l.1 - have;
                }
            }
        }
        if let Some(h) = definite_h {
            let flex: Vec<(usize, f32)> = (0..nr).filter_map(|i| if let Ceil::Fr(f) = rsz[i].max { Some((i, f)) } else { None }).collect();
            if !flex.is_empty() {
                let fixed: f32 = (0..nr).filter(|i| !flex.iter().any(|f| f.0 == *i)).map(|i| rh[i]).sum::<f32>() + rgap * nr.saturating_sub(1) as f32;
                let sum_f: f32 = flex.iter().map(|f| f.1).sum::<f32>().max(1.0);
                let unit = (h - fixed).max(0.0) / sum_f;
                for &(i, f) in &flex {
                    rh[i] = rh[i].max(unit * f);
                }
            } else {
                // align-content: normal stretches auto rows into a definite height
                let used: f32 = rh.iter().sum::<f32>() + rgap * nr.saturating_sub(1) as f32;
                let autos: Vec<usize> = (0..nr).filter(|&i| matches!(rsz[i].max, Ceil::Content)).collect();
                if used < h && !autos.is_empty() {
                    let share = (h - used) / autos.len() as f32;
                    for i in autos {
                        rh[i] += share;
                    }
                }
            }
        }
        let mut rowy = Vec::with_capacity(nr + 1);
        let mut ry = y;
        for i in 0..nr {
            rowy.push(ry);
            ry += rh[i] + rgap;
        }
        let total = if nr > 0 { ry - rgap - y } else { 0.0 };
        rowy.push(y + total);

        // place
        for (it, (sub, h, cw, dx)) in items.iter().zip(laid) {
            let ix = colx[it.c0.min(nc)];
            let iy = rowy[it.r0.min(nr)];
            let r1 = it.r1.min(nr);
            let area_h = (rowy[r1] - iy - if r1 < nr { rgap } else { 0.0 }).max(0.0);
            let is_el = self.doc.element(it.node).is_some();
            let align = if is_el { self.st(it.node).align_self.unwrap_or(st.align_items) } else { st.align_items };
            let dy = match align {
                Align::Center => ((area_h - h) / 2.0).max(0.0),
                Align::End => (area_h - h).max(0.0),
                _ => 0.0,
            };
            let needs_stretch = align == Align::Stretch && dx == 0.0 && is_el && h + 0.5 < area_h && {
                let cs = self.st(it.node);
                cs.height.is_auto() && (!cs.background.is_transparent() || cs.bg_image.is_some() || cs.border_w.iter().any(|&b| b > 0.0) || matches!(cs.display, Display::Flex | Display::Grid))
            };
            if needs_stretch {
                self.force_h = Some(area_h);
                self.cb_next = true;
                self.block(it.node, ix, iy, cw, WMode::Forced(cw));
            } else {
                self.out.append(sub, ix + dx, iy + dy);
            }
        }
        total
    }

    /// Approximate min-/max-content width of a grid container's content.
    pub(super) fn grid_intrinsic(&mut self, n: NodeId, kids: &[NodeId], max: bool) -> f32 {
        let st = self.st(n).clone();
        let kids: Vec<NodeId> = kids.iter().copied().filter(|&c| !self.text_is_blank(c)).collect();
        let (cols, _) = self.grid_columns(&st, if max { 1e6 } else { 0.0 }, kids.len());
        let cols: Vec<Track> = if st.grid_cols.as_ref().is_some_and(|t| t.auto_repeat.is_some()) {
            // auto-fill: max-content lays every item in one row, min-content one per row
            if max { st.grid_cols.as_ref().unwrap().auto_repeat.as_ref().unwrap().0.iter().cycle().take(kids.len().max(1)).cloned().collect() } else { vec![st.grid_cols.as_ref().unwrap().auto_repeat.as_ref().unwrap().0[0].clone()] }
        } else {
            cols
        };
        let nc = cols.len().max(1);
        let mut widths = vec![0.0f32; nc];
        for (i, t) in cols.iter().enumerate() {
            if let Floor::Px(v) = track_sz(t, None).min {
                widths[i] = v;
            }
        }
        for (k, &c) in kids.iter().enumerate() {
            let i = k % nc;
            let fixed = matches!(track_sz(&cols[i], None), Sz { max: Ceil::Px(_), min: Floor::Px(_) });
            if !fixed {
                widths[i] = widths[i].max(self.intrinsic(c, max));
            }
        }
        widths.iter().sum::<f32>() + st.gap * (nc - 1) as f32
    }
}
