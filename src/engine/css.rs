//! CSS parser: stylesheets, selectors, media queries.

use super::dom::{Document, NodeId};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Arc<Vec<Decl>>,
    /// Declared inside @layer: loses to unlayered rules whatever the specificity.
    pub layered: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    pub imports: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Combinator {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

#[derive(Debug, Clone)]
pub enum AttrOp {
    Exists,
    Eq(String),
    Prefix(String),
    Suffix(String),
    Contains(String),
    Word(String),
    Dash(String),
}

#[derive(Debug, Clone)]
pub enum Pseudo {
    FirstChild,
    LastChild,
    OnlyChild,
    NthChild(i32, i32),
    Link,
    Root,
    Empty,
    Not(Box<Compound>),
    Is(Vec<Selector>),
    /// :where(), which matches like :is() but adds no specificity.
    Where(Vec<Selector>),
    Never,
}

#[derive(Debug, Clone, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrOp)>,
    pub pseudos: Vec<Pseudo>,
}

#[derive(Debug, Clone)]
pub struct Selector {
    /// Rightmost compound first; combinator links to the next (leftward) compound.
    pub parts: Vec<(Compound, Combinator)>,
    pub specificity: u32,
}

pub fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("/*") {
        out.push_str(&rest[..p]);
        match rest[p + 2..].find("*/") {
            Some(e) => rest = &rest[p + 2 + e + 2..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Find matching close brace from a position just after an opening '{'.
fn block_end(s: &[u8], mut i: usize) -> usize {
    let mut depth = 1;
    let mut quote = 0u8;
    while i < s.len() {
        let c = s[i];
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    s.len()
}

pub fn parse_stylesheet(src: &str, viewport_w: f32) -> Stylesheet {
    let src = strip_comments(src);
    let mut sheet = Stylesheet::default();
    parse_rules(&src, viewport_w, &mut sheet, None, false);
    sheet
}

/// Resolves nested selectors against their parents: `&:hover` → `a:hover`,
/// `.x` → `a .x`, `> li` → `a > li`.
fn nest_selectors(parents: &[String], prelude: &str) -> Vec<String> {
    let mut out = vec![];
    for c in split_top(prelude, ',') {
        let c = c.trim();
        if c.is_empty() {
            continue;
        }
        for p in parents {
            if c.contains('&') {
                out.push(c.replace('&', p));
            } else {
                out.push(format!("{p} {c}"));
            }
        }
    }
    out
}

/// A style rule's block: its own declarations, then any nested rules.
fn style_block(body: &str, sels: &[String], vw: f32, sheet: &mut Stylesheet, layered: bool) {
    let push = |decl_src: &str, sheet: &mut Stylesheet| {
        let decls = parse_declarations(decl_src);
        if decls.is_empty() {
            return;
        }
        let selectors: Vec<Selector> = sels.iter().filter_map(|s| parse_selector(s.trim())).collect();
        if !selectors.is_empty() {
            sheet.rules.push(Rule { selectors, decls: Arc::new(decls), layered });
        }
    };
    if !body.contains('{') {
        push(body, sheet);
        return;
    }
    // split top-level declarations from nested blocks
    let b = body.as_bytes();
    let mut decls = String::new();
    let mut nested = String::new();
    let mut seg = 0;
    let mut i = 0;
    let mut quote = 0u8;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b';' {
            decls.push_str(&body[seg..=i]);
            seg = i + 1;
        } else if c == b'{' {
            // block_end gives the matching '}' (or the end, if unclosed)
            let end = block_end(b, i + 1);
            nested.push_str(&body[seg..end.min(b.len())]);
            nested.push_str("}\n");
            i = end + 1;
            seg = i;
            continue;
        }
        i += 1;
    }
    if seg < body.len() {
        decls.push_str(&body[seg..]);
    }
    push(&decls, sheet);
    if !nested.is_empty() {
        parse_rules(&nested, vw, sheet, Some(sels), layered);
    }
}

fn parse_rules(src: &str, vw: f32, sheet: &mut Stylesheet, parents: Option<&[String]>, layered: bool) {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b';' || b[i] == b'}') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        // find '{' or ';' (for at-rules without block)
        let mut j = i;
        let mut quote = 0u8;
        while j < b.len() {
            let c = b[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'{' || (c == b';' && b[i] == b'@') {
                break;
            }
            j += 1;
        }
        let prelude = src[i..j.min(b.len())].trim();
        if j >= b.len() {
            break;
        }
        if b[j] == b';' {
            // @import / @charset
            if let Some(rest) = prelude.strip_prefix("@import") {
                if let Some(url) = extract_url(rest.trim()) {
                    // media condition after url
                    sheet.imports.push(url);
                }
            }
            i = j + 1;
            continue;
        }
        let end = block_end(b, j + 1);
        let body = &src[j + 1..end.min(src.len())];
        i = end + 1;
        if let Some(at) = prelude.strip_prefix('@') {
            let (name, cond) = at.split_once(|c: char| c.is_whitespace() || c == '(').map(|(a, _)| (a, &at[a.len()..])).unwrap_or((at, ""));
            let name = name.to_ascii_lowercase();
            let go = match name.as_str() {
                "media" => media_matches(cond, vw),
                "supports" | "layer" | "document" | "container" | "scope" => true,
                _ => false,
            };
            if go {
                let layered = layered || name == "layer";
                match parents {
                    // inside a style rule, an at-rule's body holds declarations for the parent too
                    Some(p) => style_block(body, p, vw, sheet, layered),
                    None => parse_rules(body, vw, sheet, None, layered),
                }
            }
            continue;
        }
        let sels: Vec<String> = match parents {
            Some(p) => nest_selectors(p, prelude),
            None => split_top(prelude, ',').iter().map(|s| s.trim().to_string()).collect(),
        };
        style_block(body, &sels, vw, sheet, layered);
    }
}

pub fn extract_url(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(r) = s.strip_prefix("url(") {
        let r = r.trim_start();
        if let Some(q) = r.chars().next().filter(|&c| c == '"' || c == '\'') {
            let e = r[1..].find(q)?;
            return Some(r[1..1 + e].to_string());
        }
        let e = r.find(')')?;
        return Some(r[..e].trim().to_string());
    }
    if s.starts_with('"') || s.starts_with('\'') {
        let q = s.chars().next()?;
        let e = s[1..].find(q)?;
        return Some(s[1..1 + e].to_string());
    }
    None
}

pub fn media_matches(cond: &str, vw: f32) -> bool {
    let cond = cond.trim().to_ascii_lowercase();
    if cond.is_empty() {
        return true;
    }
    split_top(&cond, ',').iter().any(|q| {
        let q = q.trim();
        let (neg, q) = match q.strip_prefix("not ") {
            Some(r) => (true, r),
            None => (false, q.strip_prefix("only ").unwrap_or(q)),
        };
        let mut ok = true;
        for part in q.split(" and ") {
            let p = part.trim();
            let r = if p.starts_with('(') {
                let inner = p.trim_matches(|c| c == '(' || c == ')');
                if let Some((f, v)) = inner.split_once(':') {
                    let f = f.trim();
                    let v = v.trim();
                    let px = parse_media_len(v);
                    match f {
                        "min-width" => px.map(|x| vw >= x).unwrap_or(false),
                        "max-width" => px.map(|x| vw <= x).unwrap_or(false),
                        "prefers-color-scheme" => v == "light",
                        "hover" | "any-hover" => v == "hover",
                        "pointer" | "any-pointer" => v == "fine",
                        "orientation" => v == "landscape",
                        "prefers-reduced-motion" => v == "no-preference",
                        "min-resolution" | "-webkit-min-device-pixel-ratio" => false,
                        _ => false,
                    }
                } else {
                    // (width >= 600px) style range syntax
                    let inner = inner.replace(' ', "");
                    if let Some(v) = inner.strip_prefix("width>=") {
                        parse_media_len(v).map(|x| vw >= x).unwrap_or(false)
                    } else if let Some(v) = inner.strip_prefix("width<=") {
                        parse_media_len(v).map(|x| vw <= x).unwrap_or(false)
                    } else if let Some(v) = inner.strip_prefix("width>") {
                        parse_media_len(v).map(|x| vw > x).unwrap_or(false)
                    } else if let Some(v) = inner.strip_prefix("width<") {
                        parse_media_len(v).map(|x| vw < x).unwrap_or(false)
                    } else {
                        false
                    }
                }
            } else {
                matches!(p, "screen" | "all" | "")
            };
            ok &= r;
        }
        ok != neg
    })
}

fn parse_media_len(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(n) = v.strip_suffix("px") {
        n.trim().parse().ok()
    } else if let Some(n) = v.strip_suffix("rem").or_else(|| v.strip_suffix("em")) {
        n.trim().parse::<f32>().ok().map(|x| x * 16.0)
    } else {
        v.parse().ok()
    }
}

/// Split on a delimiter at nesting depth 0 (parens/brackets/quotes aware).
pub fn split_top(s: &str, delim: char) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            _ if c == delim && depth == 0 => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

pub fn parse_declarations(body: &str) -> Vec<Decl> {
    let mut out = vec![];
    for d in split_top(body, ';') {
        let Some((name, value)) = d.split_once(':') else { continue };
        let name = name.trim().to_string();
        let name = if name.starts_with("--") { name } else { name.to_ascii_lowercase() };
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '{' || c == '}') {
            continue;
        }
        let mut value = value.trim().to_string();
        let mut important = false;
        if let Some(p) = value.to_ascii_lowercase().rfind("!important") {
            important = true;
            value.truncate(p);
            value = value.trim().to_string();
        }
        out.push(Decl { name, value, important });
    }
    out
}

pub fn parse_selector(s: &str) -> Option<Selector> {
    if s.is_empty() {
        return None;
    }
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut compounds: Vec<Compound> = vec![];
    let mut combs: Vec<Combinator> = vec![];
    let mut pending_comb: Option<Combinator> = None;
    loop {
        // whitespace / combinators
        let mut saw_ws = false;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
            saw_ws = true;
        }
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            '>' => {
                pending_comb = Some(Combinator::Child);
                i += 1;
                continue;
            }
            '+' => {
                pending_comb = Some(Combinator::Adjacent);
                i += 1;
                continue;
            }
            '~' => {
                pending_comb = Some(Combinator::Sibling);
                i += 1;
                continue;
            }
            _ => {}
        }
        if !compounds.is_empty() {
            combs.push(pending_comb.take().unwrap_or(if saw_ws { Combinator::Descendant } else { Combinator::Descendant }));
        }
        let (c, ni) = parse_compound(&chars, i)?;
        if ni == i {
            return None;
        }
        compounds.push(c);
        i = ni;
    }
    if compounds.is_empty() {
        return None;
    }
    let mut spec = 0u32;
    for c in &compounds {
        spec += compound_spec(c);
    }
    let mut parts = vec![];
    // reverse: rightmost first
    let n = compounds.len();
    for (k, c) in compounds.into_iter().enumerate().rev() {
        let comb = if k > 0 { combs[k - 1] } else { Combinator::Descendant };
        let _ = n;
        parts.push((c, comb));
    }
    Some(Selector { parts, specificity: spec })
}

fn compound_spec(c: &Compound) -> u32 {
    let mut s = 0;
    if c.id.is_some() {
        s += 10000;
    }
    s += 100 * (c.classes.len() + c.attrs.len()) as u32;
    for p in &c.pseudos {
        s += match p {
            Pseudo::Not(inner) => compound_spec(inner),
            Pseudo::Is(sels) => sels.iter().map(|s| s.specificity).max().unwrap_or(0),
            Pseudo::Where(_) => 0,
            _ => 100,
        };
    }
    if c.tag.is_some() {
        s += 1;
    }
    s
}

fn ident(chars: &[char], mut i: usize) -> (String, usize) {
    let st = i;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '-' || chars[i] == '_' || chars[i] == '\\' || (chars[i] as u32) > 127) {
        if chars[i] == '\\' {
            i += 1;
        }
        i += 1;
    }
    let i = i.min(chars.len());
    (chars[st..i].iter().filter(|&&c| c != '\\').collect(), i)
}

fn parse_compound(chars: &[char], mut i: usize) -> Option<(Compound, usize)> {
    let mut c = Compound::default();
    if i < chars.len() && chars[i] == '*' {
        i += 1;
    } else if i < chars.len() && (chars[i].is_alphabetic() || chars[i] == '_') {
        let (t, ni) = ident(chars, i);
        c.tag = Some(t.to_ascii_lowercase());
        i = ni;
    }
    while i < chars.len() {
        match chars[i] {
            '#' => {
                let (t, ni) = ident(chars, i + 1);
                c.id = Some(t);
                i = ni;
            }
            '.' => {
                let (t, ni) = ident(chars, i + 1);
                c.classes.push(t);
                i = ni;
            }
            '[' => {
                let end = chars[i..].iter().position(|&ch| ch == ']')? + i;
                let inner: String = chars[i + 1..end].iter().collect();
                i = end + 1;
                let ops = ["~=", "|=", "^=", "$=", "*=", "="];
                let mut parsed = None;
                for op in ops {
                    if let Some(p) = inner.find(op) {
                        let name = inner[..p].trim().to_ascii_lowercase();
                        let mut val = inner[p + op.len()..].trim().to_string();
                        // strip flags like " i"
                        if val.ends_with(" i") || val.ends_with(" s") {
                            val.truncate(val.len() - 2);
                        }
                        let val = val.trim().trim_matches(|ch| ch == '"' || ch == '\'').to_string();
                        let a = match op {
                            "~=" => AttrOp::Word(val),
                            "|=" => AttrOp::Dash(val),
                            "^=" => AttrOp::Prefix(val),
                            "$=" => AttrOp::Suffix(val),
                            "*=" => AttrOp::Contains(val),
                            _ => AttrOp::Eq(val),
                        };
                        parsed = Some((name, a));
                        break;
                    }
                }
                c.attrs.push(parsed.unwrap_or((inner.trim().to_ascii_lowercase(), AttrOp::Exists)));
            }
            ':' => {
                let double = i + 1 < chars.len() && chars[i + 1] == ':';
                let start = if double { i + 2 } else { i + 1 };
                let (name, mut ni) = ident(chars, start);
                let name = name.to_ascii_lowercase();
                let mut arg = String::new();
                if ni < chars.len() && chars[ni] == '(' {
                    let mut depth = 0;
                    let st = ni + 1;
                    while ni < chars.len() {
                        if chars[ni] == '(' {
                            depth += 1;
                        } else if chars[ni] == ')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        ni += 1;
                    }
                    arg = chars[st..ni.min(chars.len())].iter().collect();
                    ni += 1;
                }
                i = ni;
                if double || matches!(name.as_str(), "before" | "after" | "first-line" | "first-letter") {
                    c.pseudos.push(Pseudo::Never);
                    continue;
                }
                let p = match name.as_str() {
                    "first-child" => Pseudo::FirstChild,
                    "last-child" => Pseudo::LastChild,
                    "only-child" => Pseudo::OnlyChild,
                    "first-of-type" => Pseudo::FirstChild,
                    "last-of-type" => Pseudo::LastChild,
                    "link" | "any-link" => Pseudo::Link,
                    "visited" | "hover" | "active" | "focus" | "focus-within" | "focus-visible" | "checked"
                    | "disabled" | "target" | "invalid" | "placeholder-shown" | "indeterminate" | "defined" => {
                        if name == "defined" {
                            continue;
                        }
                        Pseudo::Never
                    }
                    "root" => Pseudo::Root,
                    "empty" => Pseudo::Empty,
                    "nth-child" | "nth-of-type" => {
                        let (a, b) = parse_nth(&arg);
                        Pseudo::NthChild(a, b)
                    }
                    "not" => {
                        let ch: Vec<char> = arg.trim().chars().collect();
                        match parse_compound(&ch, 0) {
                            Some((inner, n)) if n == ch.len() => Pseudo::Not(Box::new(inner)),
                            _ => Pseudo::Never,
                        }
                    }
                    "is" | "where" | "matches" | "-webkit-any" => {
                        let sels: Vec<Selector> = split_top(&arg, ',').iter().filter_map(|s| parse_selector(s.trim())).collect();
                        if sels.is_empty() {
                            Pseudo::Never
                        } else if name == "where" {
                            Pseudo::Where(sels)
                        } else {
                            Pseudo::Is(sels)
                        }
                    }
                    "lang" | "dir" => continue,
                    _ => Pseudo::Never,
                };
                c.pseudos.push(p);
            }
            _ => break,
        }
    }
    Some((c, i))
}

fn parse_nth(arg: &str) -> (i32, i32) {
    let a = arg.trim().to_ascii_lowercase().replace(' ', "");
    match a.as_str() {
        "odd" => return (2, 1),
        "even" => return (2, 0),
        _ => {}
    }
    if let Some(p) = a.find('n') {
        let coef = &a[..p];
        let coef = match coef {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().unwrap_or(1),
        };
        let off = a[p + 1..].parse().unwrap_or(0);
        (coef, off)
    } else {
        (0, a.parse().unwrap_or(0))
    }
}

fn compound_matches(doc: &Document, node: NodeId, c: &Compound) -> bool {
    let Some(e) = doc.element(node) else { return false };
    if let Some(t) = &c.tag {
        if *t != e.tag {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if e.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for cl in &c.classes {
        if !e.classes.iter().any(|x| x == cl) {
            return false;
        }
    }
    for (name, op) in &c.attrs {
        let Some(v) = e.attr(name) else { return false };
        let ok = match op {
            AttrOp::Exists => true,
            AttrOp::Eq(x) => v == x,
            AttrOp::Prefix(x) => !x.is_empty() && v.starts_with(x.as_str()),
            AttrOp::Suffix(x) => !x.is_empty() && v.ends_with(x.as_str()),
            AttrOp::Contains(x) => !x.is_empty() && v.contains(x.as_str()),
            AttrOp::Word(x) => v.split_whitespace().any(|w| w == x),
            AttrOp::Dash(x) => v == x || v.starts_with(&format!("{}-", x)),
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Never => false,
            Pseudo::FirstChild => doc.element_index(node).0 == 0,
            Pseudo::LastChild => {
                let (i, n) = doc.element_index(node);
                i + 1 == n
            }
            Pseudo::OnlyChild => doc.element_index(node).1 == 1,
            Pseudo::NthChild(a, b) => {
                let idx = doc.element_index(node).0 as i32 + 1;
                if *a == 0 {
                    idx == *b
                } else {
                    let d = idx - b;
                    d % a == 0 && d / a >= 0
                }
            }
            Pseudo::Link => e.tag == "a" && e.attr("href").is_some(),
            Pseudo::Root => e.tag == "html",
            Pseudo::Empty => doc.nodes[node].children.is_empty(),
            Pseudo::Not(inner) => !compound_matches(doc, node, inner),
            Pseudo::Is(sels) | Pseudo::Where(sels) => sels.iter().any(|s| selector_matches(doc, node, s)),
        };
        if !ok {
            return false;
        }
    }
    true
}

pub fn selector_matches(doc: &Document, node: NodeId, sel: &Selector) -> bool {
    match_from(doc, node, &sel.parts, 0)
}

fn match_from(doc: &Document, node: NodeId, parts: &[(Compound, Combinator)], k: usize) -> bool {
    if !compound_matches(doc, node, &parts[k].0) {
        return false;
    }
    if k + 1 == parts.len() {
        return true;
    }
    match parts[k].1 {
        Combinator::Child => doc.nodes[node].parent.map(|p| match_from(doc, p, parts, k + 1)).unwrap_or(false),
        Combinator::Descendant => doc.ancestors(node).any(|a| match_from(doc, a, parts, k + 1)),
        Combinator::Adjacent => doc.prev_element_siblings(node).first().map(|&s| match_from(doc, s, parts, k + 1)).unwrap_or(false),
        Combinator::Sibling => doc.prev_element_siblings(node).into_iter().any(|s| match_from(doc, s, parts, k + 1)),
    }
}

#[cfg(test)]
mod nesting_tests {
    use super::*;

    fn sels(sheet: &Stylesheet) -> Vec<(usize, Vec<String>, bool)> {
        sheet.rules.iter().map(|r| (r.selectors.len(), r.decls.iter().map(|d| format!("{}:{}", d.name, d.value)).collect(), r.layered)).collect()
    }

    #[test]
    fn nested_rules_and_media() {
        let s = parse_stylesheet(".a, .b { color: red; &:hover { color: blue } .c { margin: 0 } @media (min-width: 10px) { padding: 1px } }", 800.0);
        let r = sels(&s);
        assert_eq!(r.len(), 4, "{r:?}");
        assert_eq!(r[0], (2, vec!["color:red".to_string()], false));
        assert_eq!(r[1].1, vec!["color:blue".to_string()]);
        assert_eq!(r[2].0, 2);
        assert_eq!(r[3].1, vec!["padding:1px".to_string()]);
    }

    #[test]
    fn where_is_zero_and_layers_flagged() {
        let s = parse_stylesheet("@layer base { :where(button) { background: grey } } .x { color: red }", 800.0);
        assert_eq!(s.rules.len(), 2);
        assert!(s.rules[0].layered && !s.rules[1].layered);
        assert_eq!(s.rules[0].selectors[0].specificity, 0);
    }
}

/// Whether `list` is a selector list Drift can parse (commas inside brackets or
/// parentheses don't split it).
pub fn selector_ok(list: &str) -> bool {
    let mut depth = 0i32;
    let mut start = 0;
    let b = list.as_bytes();
    let mut parts = vec![];
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&list[start..]);
    depth == 0 && parts.iter().all(|p| !p.trim().is_empty() && parse_selector(p.trim()).is_some())
}
