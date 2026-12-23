//! Notes, as in Arc: quick text notes kept in the profile (`notes/<id>.txt`, the first
//! line is the title) and written in an editor that fills the page pane. The Library
//! lists them; New Note (Ctrl+Shift+N) starts one.

use crate::browser::*;
use crate::engine::layout::R;
use crate::engine::style::Color;
use crate::gfx::{Canvas, UI_MEDIUM, UI_SEMIBOLD};
use crate::icons::{self, Icon};

#[derive(Clone, Debug)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub updated: u64,
}

impl Note {
    pub fn display_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        let first = self.body.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        if first.is_empty() { "Untitled note".into() } else { first.chars().take(60).collect() }
    }
}

fn notes_dir() -> std::path::PathBuf {
    crate::state::data_dir().join("notes")
}

/// Every saved note, newest first.
pub fn load_notes() -> Vec<Note> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(notes_dir()) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("txt") {
            continue;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok()) else { continue };
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let (title, body) = text.split_once('\n').unwrap_or((text.as_str(), ""));
        let updated = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        out.push(Note { id, title: title.to_string(), body: body.to_string(), updated });
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.id.cmp(&a.id)));
    out
}

pub struct NoteEditor {
    pub id: u64,
    pub title: LineEdit,
    pub body: String,
    /// Cursor in `body`, as a char index.
    pub cur: usize,
    pub focus_body: bool,
    pub scroll: usize,
    /// The cursor's x while moving up and down, so it keeps its column.
    pub goal_x: Option<f32>,
}

/// Lines of `text` wrapped to `w`: (start char index, end char index) of each.
fn wrap(fonts: &crate::gfx::Fonts, text: &[char], size: f32, w: f32) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    while start <= text.len() {
        let end = text[start..].iter().position(|&c| c == '\n').map(|p| p + start).unwrap_or(text.len());
        // break the paragraph [start, end) into lines
        let mut ls = start;
        loop {
            let mut x = 0.0;
            let mut i = ls;
            let mut last_space = None;
            while i < end {
                let cw = fonts.char_width(UI_MEDIUM, size, text[i]);
                if x + cw > w && i > ls {
                    break;
                }
                if text[i] == ' ' {
                    last_space = Some(i);
                }
                x += cw;
                i += 1;
            }
            if i >= end {
                out.push((ls, end));
                break;
            }
            let brk = last_space.filter(|&s| s > ls).map(|s| s + 1).unwrap_or(i);
            out.push((ls, brk));
            ls = brk;
        }
        if end >= text.len() {
            break;
        }
        start = end + 1;
    }
    out
}

const BODY_SIZE: f32 = 16.0;
const LINE_H: f32 = 26.0;

impl Browser {
    pub fn new_note(&mut self) {
        let id = crate::state::now() * 1000 + (self.user_notes.len() as u64 % 1000);
        self.open_note_editor(Note { id, title: String::new(), body: String::new(), updated: crate::state::now() });
    }

    pub fn open_note(&mut self, id: u64) {
        if let Some(n) = self.user_notes.iter().find(|n| n.id == id).cloned() {
            self.open_note_editor(n);
        }
    }

    fn open_note_editor(&mut self, n: Note) {
        self.close_note();
        let fresh = n.title.is_empty() && n.body.is_empty();
        let cur = n.body.chars().count();
        let mut title = LineEdit::new(&n.title);
        title.select_all = false;
        self.note_editor = Some(NoteEditor { id: n.id, title, body: n.body, cur, focus_body: !fresh, scroll: 0, goal_x: None });
    }

    /// Saves the open note (an empty one is dropped) and closes the editor.
    pub fn close_note(&mut self) {
        self.save_note();
        self.note_editor = None;
    }

    pub fn save_note(&mut self) {
        let Some(ed) = &self.note_editor else { return };
        let (id, title, body) = (ed.id, ed.title.text.replace('\n', " "), ed.body.clone());
        let path = notes_dir().join(format!("{id}.txt"));
        let empty = title.trim().is_empty() && body.trim().is_empty();
        let existing = self.user_notes.iter().position(|n| n.id == id);
        if let Some(i) = existing {
            if self.user_notes[i].title == title && self.user_notes[i].body == body {
                return;
            }
        }
        if empty {
            if let Some(i) = existing {
                self.user_notes.remove(i);
            }
            if !self.read_only {
                let _ = std::fs::remove_file(&path);
            }
            return;
        }
        let note = Note { id, title: title.clone(), body: body.clone(), updated: crate::state::now() };
        match existing {
            Some(i) => {
                self.user_notes.remove(i);
                self.user_notes.insert(0, note);
            }
            None => self.user_notes.insert(0, note),
        }
        if !self.read_only {
            let _ = std::fs::create_dir_all(notes_dir());
            let _ = std::fs::write(&path, format!("{title}\n{body}"));
        }
    }

    pub fn delete_note(&mut self, id: u64) {
        self.user_notes.retain(|n| n.id != id);
        if self.note_editor.as_ref().map(|e| e.id) == Some(id) {
            self.note_editor = None;
        }
        if !self.read_only {
            let _ = std::fs::remove_file(notes_dir().join(format!("{id}.txt")));
        }
    }

    /// The editor covers the page pane.
    fn note_geom(&self) -> (R, R) {
        let x0 = if self.sidebar_visible { self.sidebar_w } else { 8.0 };
        let p = R::new(x0, 8.0, self.w - x0 - 8.0, self.h - 16.0);
        let tw = 720.0f32.min(p.w - 80.0).max(200.0);
        let body = R::new(p.x + (p.w - tw) / 2.0, p.y + 150.0, tw, p.h - 190.0);
        (p, body)
    }

    pub fn paint_note_editor(&mut self, cv: &mut Canvas, th: &Theme) {
        let fonts = self.fonts.clone();
        let (p, body) = self.note_geom();
        let (mx, my) = self.mouse;
        let bg = if th.dark { Color::rgb(30, 30, 36) } else { Color::rgb(252, 251, 248) };
        let ink = if th.dark { Color::rgb(236, 236, 240) } else { Color::rgb(28, 28, 34) };
        let sub = ink.with_alpha(0.5);
        cv.shadow(p.x, p.y, p.w, p.h, 10.0, 14.0, Color::rgba(0, 0, 0, 40));
        cv.fill_rrect(p.x, p.y, p.w, p.h, 10.0, bg);
        self.hits.push((p, Hit::NoteBody));
        let blink = (self.started.elapsed().as_millis() / 530) % 2 == 0;
        let accent = th.accent;
        let Some(ed) = &self.note_editor else { return };
        // top bar: what this is, then Delete and Done
        icons::draw(cv, Icon::Edit, p.x + 28.0, p.y + 28.0, 16.0, accent);
        cv.text_mid(p.x + 44.0, p.y + 14.0, 28.0, "Note", UI_SEMIBOLD, 13.5, sub);
        let done = R::new(p.x + p.w - 86.0, p.y + 14.0, 70.0, 30.0);
        let del = R::new(done.x - 40.0, p.y + 14.0, 30.0, 30.0);
        cv.fill_rrect(done.x, done.y, done.w, done.h, 15.0, if done.contains(mx, my) { accent.mix(Color::rgb(0, 0, 0), 0.15) } else { accent });
        let dw = fonts.measure(UI_SEMIBOLD, 13.5, "Done");
        cv.text_mid(done.x + (done.w - dw) / 2.0, done.y, done.h, "Done", UI_SEMIBOLD, 13.5, Color::WHITE);
        if del.contains(mx, my) {
            cv.fill_rrect(del.x, del.y, del.w, del.h, 8.0, ink.with_alpha(0.08));
        }
        icons::draw(cv, Icon::Trash, del.x + 15.0, del.y + 15.0, 16.0, sub);
        // title
        let tr = R::new(body.x, p.y + 64.0, body.w, 50.0);
        if ed.title.text.is_empty() {
            cv.text_mid(tr.x, tr.y, tr.h, "Title", UI_SEMIBOLD, 30.0, ink.with_alpha(0.25));
        } else {
            cv.text_mid(tr.x, tr.y, tr.h, &ed.title.text, UI_SEMIBOLD, 30.0, ink);
        }
        if !ed.focus_body && blink {
            let before: String = ed.title.text.chars().take(ed.title.cursor).collect();
            let cx = tr.x + fonts.measure(UI_SEMIBOLD, 30.0, &before);
            cv.fill_rect(cx, tr.y + 9.0, 2.0, 32.0, accent);
        }
        let fresh = ed.title.text.is_empty() && ed.body.is_empty();
        // body, wrapped
        let cs: Vec<char> = ed.body.chars().collect();
        let lines = wrap(&fonts, &cs, BODY_SIZE, body.w);
        let rows = ((body.h / LINE_H) as usize).max(1);
        let cur_line = lines.iter().rposition(|&(s, _)| s <= ed.cur).unwrap_or(0);
        let mut scroll = ed.scroll.min(lines.len().saturating_sub(1));
        if cur_line < scroll {
            scroll = cur_line;
        } else if cur_line >= scroll + rows {
            scroll = cur_line + 1 - rows;
        }
        if cs.is_empty() {
            let hint = if fresh { "Start writing…" } else { "" };
            cv.text_mid(body.x, body.y, LINE_H, hint, UI_MEDIUM, BODY_SIZE, ink.with_alpha(0.3));
        }
        for (row, &(s, e)) in lines.iter().enumerate().skip(scroll).take(rows) {
            let y = body.y + (row - scroll) as f32 * LINE_H;
            let t: String = cs[s..e].iter().filter(|&&c| c != '\n').collect();
            cv.text_mid(body.x, y, LINE_H, &t, UI_MEDIUM, BODY_SIZE, ink);
            if ed.focus_body && blink && row == cur_line {
                let before: String = cs[s..ed.cur.min(e)].iter().collect();
                let cx = body.x + fonts.measure(UI_MEDIUM, BODY_SIZE, &before);
                cv.fill_rect(cx, y + 4.0, 2.0, LINE_H - 8.0, accent);
            }
        }
        let n_words = ed.body.split_whitespace().count();
        let info = format!("{n_words} word{}", if n_words == 1 { "" } else { "s" });
        cv.text_mid(body.x, p.y + p.h - 34.0, 24.0, &info, UI_MEDIUM, 12.0, sub);
        if let Some(ed) = &mut self.note_editor {
            ed.scroll = scroll;
        }
        self.hits.push((tr, Hit::NoteTitle));
        self.hits.push((body, Hit::NoteText));
        self.hits.push((del, Hit::NoteDelete));
        self.hits.push((done, Hit::NoteDone));
    }

    pub fn note_down(&mut self, hit: Option<Hit>, x: f32, y: f32) {
        match hit {
            Some(Hit::NoteDone) => self.close_note(),
            Some(Hit::NoteDelete) => {
                if let Some(id) = self.note_editor.as_ref().map(|e| e.id) {
                    self.delete_note(id);
                    self.toast("Note deleted");
                }
            }
            Some(Hit::NoteTitle) => {
                let fonts = self.fonts.clone();
                let (_, body) = self.note_geom();
                if let Some(ed) = &mut self.note_editor {
                    ed.focus_body = false;
                    ed.title.select_all = false;
                    let cs: Vec<char> = ed.title.text.chars().collect();
                    ed.title.cursor = index_at(&fonts, &cs, 0, cs.len(), x - body.x, 30.0, crate::gfx::UI_SEMIBOLD);
                }
            }
            Some(Hit::NoteText) | Some(Hit::NoteBody) => {
                let fonts = self.fonts.clone();
                let (_, body) = self.note_geom();
                let Some(ed) = &mut self.note_editor else { return };
                ed.focus_body = true;
                ed.goal_x = None;
                let cs: Vec<char> = ed.body.chars().collect();
                let lines = wrap(&fonts, &cs, BODY_SIZE, body.w);
                if y < body.y {
                    return;
                }
                let row = ed.scroll + ((y - body.y) / LINE_H) as usize;
                match lines.get(row) {
                    Some(&(s, e)) => ed.cur = index_at(&fonts, &cs, s, e, x - body.x, BODY_SIZE, UI_MEDIUM),
                    None => ed.cur = cs.len(),
                }
            }
            _ => {}
        }
    }

    pub fn note_wheel(&mut self, dy: f32) {
        if let Some(ed) = &mut self.note_editor {
            let n = (dy.abs() / LINE_H).ceil().max(1.0) as usize;
            ed.scroll = if dy < 0.0 { ed.scroll + n } else { ed.scroll.saturating_sub(n) };
        }
    }

    pub fn note_key(&mut self, k: &K, m: Mods, clip: &mut Option<arboard::Clipboard>) -> bool {
        let fonts = self.fonts.clone();
        let (_, body) = self.note_geom();
        let Some(ed) = &mut self.note_editor else { return false };
        match k {
            K::Esc => {
                self.close_note();
                return true;
            }
            K::Char('s') if m.primary() => {
                self.save_note();
                self.toast("Note saved");
                return true;
            }
            _ => {}
        }
        if !ed.focus_body {
            match k {
                K::Enter | K::Tab | K::Down => ed.focus_body = true,
                _ => {
                    ed.title.key(k, m, clip);
                }
            }
            self.save_note();
            return true;
        }
        let mut cs: Vec<char> = ed.body.chars().collect();
        let mut cur = ed.cur.min(cs.len());
        let lines = wrap(&fonts, &cs, BODY_SIZE, body.w);
        let li = lines.iter().rposition(|&(s, _)| s <= cur).unwrap_or(0);
        let word_left = |cs: &[char], mut i: usize| {
            while i > 0 && cs[i - 1].is_whitespace() {
                i -= 1;
            }
            while i > 0 && !cs[i - 1].is_whitespace() {
                i -= 1;
            }
            i
        };
        let word_right = |cs: &[char], mut i: usize| {
            while i < cs.len() && cs[i].is_whitespace() {
                i += 1;
            }
            while i < cs.len() && !cs[i].is_whitespace() {
                i += 1;
            }
            i
        };
        let mut keep_goal = false;
        match k {
            K::Left if m.primary() => cur = word_left(&cs, cur),
            K::Right if m.primary() => cur = word_right(&cs, cur),
            K::Left => cur = cur.saturating_sub(1),
            K::Right => cur = (cur + 1).min(cs.len()),
            K::Home => cur = if m.primary() { 0 } else { lines[li].0 },
            K::End => cur = if m.primary() { cs.len() } else { lines[li].1 },
            K::Up | K::Down => {
                let (s, _) = lines[li];
                let gx = ed.goal_x.unwrap_or_else(|| fonts.measure(UI_MEDIUM, BODY_SIZE, &cs[s..cur].iter().collect::<String>()));
                ed.goal_x = Some(gx);
                keep_goal = true;
                if *k == K::Up {
                    if li == 0 {
                        if cur == 0 {
                            ed.focus_body = false;
                        }
                        cur = 0;
                    } else {
                        let (ps, pe) = lines[li - 1];
                        cur = index_at(&fonts, &cs, ps, pe, gx, BODY_SIZE, UI_MEDIUM);
                    }
                } else if li + 1 < lines.len() {
                    let (ns, ne) = lines[li + 1];
                    cur = index_at(&fonts, &cs, ns, ne, gx, BODY_SIZE, UI_MEDIUM);
                } else {
                    cur = cs.len();
                }
            }
            K::Back => {
                if m.primary() {
                    let s = word_left(&cs, cur);
                    cs.drain(s..cur);
                    cur = s;
                } else if cur > 0 {
                    cs.remove(cur - 1);
                    cur -= 1;
                }
            }
            K::Del => {
                if cur < cs.len() {
                    cs.remove(cur);
                }
            }
            K::Tab => {
                cs.splice(cur..cur, "    ".chars());
                cur += 4;
            }
            K::Enter => {
                // keep a list going: "- ", "* " or "1. "
                let ps = cs[..cur].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                let line: String = cs[ps..cur].iter().collect();
                let t = line.trim_start();
                let indent = &line[..line.len() - t.len()];
                let bullet = if t.starts_with("- ") || t.starts_with("* ") {
                    Some(format!("{indent}{}", &t[..2]))
                } else {
                    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
                    (!digits.is_empty() && t[digits.len()..].starts_with(". ")).then(|| format!("{indent}{}. ", digits.parse::<u64>().unwrap_or(0) + 1))
                };
                match bullet {
                    // Enter on an empty item ends the list
                    Some(b) if t.trim() == b.trim() && !(t.trim().ends_with('.') && b.trim() != t.trim()) => {
                        cs.drain(ps..cur);
                        cur = ps;
                    }
                    Some(b) => {
                        let ins = format!("\n{b}");
                        let n = ins.chars().count();
                        cs.splice(cur..cur, ins.chars());
                        cur += n;
                    }
                    None => {
                        cs.insert(cur, '\n');
                        cur += 1;
                    }
                }
            }
            K::Char('v') if m.primary() => {
                if let Some(t) = clip.as_mut().and_then(|c| c.get_text().ok()) {
                    let t = t.replace('\r', "");
                    let n = t.chars().count();
                    cs.splice(cur..cur, t.chars());
                    cur += n;
                }
            }
            K::Char('c') if m.primary() => {
                if let Some(c) = clip {
                    let _ = c.set_text(ed.body.clone());
                }
            }
            _ => {}
        }
        if !keep_goal {
            ed.goal_x = None;
        }
        ed.body = cs.into_iter().collect();
        ed.cur = cur;
        self.save_note();
        true
    }

    pub fn note_text(&mut self, t: &str) {
        let Some(ed) = &mut self.note_editor else { return };
        if !ed.focus_body {
            ed.title.insert(t);
        } else {
            let mut cs: Vec<char> = ed.body.chars().collect();
            let cur = ed.cur.min(cs.len());
            let ins: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
            let n = ins.len();
            cs.splice(cur..cur, ins);
            ed.body = cs.into_iter().collect();
            ed.cur = cur + n;
            ed.goal_x = None;
        }
        self.save_note();
    }
}

/// The char index in `cs[s..e]` nearest to `x` from the line's start.
fn index_at(fonts: &crate::gfx::Fonts, cs: &[char], s: usize, e: usize, x: f32, size: f32, font: crate::gfx::FontId) -> usize {
    let mut acc = 0.0;
    for i in s..e {
        if cs[i] == '\n' {
            return i;
        }
        let w = fonts.char_width(font, size, cs[i]);
        if acc + w / 2.0 > x {
            return i;
        }
        acc += w;
    }
    // a wrapped line ends before its breaking space; stay on this line
    if e > s && e < cs.len() && cs[e - 1] == ' ' { e - 1 } else { e }
}
