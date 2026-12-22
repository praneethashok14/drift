//! HTML tokenizer and forgiving tree builder.

use super::dom::*;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title", "xmp", "svg"];
const HEAD_TAGS: &[&str] = &["base", "link", "meta", "script", "style", "title", "noscript"];
/// Tags that implicitly close an open <p>.
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "div", "dl", "fieldset", "figcaption", "figure", "footer",
    "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "main", "menu", "nav", "ol", "p", "pre", "section",
    "table", "ul",
];

#[derive(Debug)]
enum Token {
    Start(String, Vec<(String, String)>, bool),
    End(String),
    Text(String),
    Comment(String),
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'&' {
            // find terminator
            let rest = &s[i + 1..];
            let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).unwrap_or(rest.len());
            let name = &rest[..end];
            let has_semi = rest[end..].starts_with(';');
            if let Some(ch) = entity(name) {
                out.push_str(&ch);
                i += 1 + end + if has_semi { 1 } else { 0 };
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn entity(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return Some(char::from_u32(code).unwrap_or('\u{FFFD}').to_string());
    }
    let c = match name {
        "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", "nbsp" => "\u{a0}",
        "copy" => "©", "reg" => "®", "trade" => "™", "mdash" => "—", "ndash" => "–", "hellip" => "…",
        "laquo" => "«", "raquo" => "»", "lsquo" => "‘", "rsquo" => "’", "ldquo" => "“", "rdquo" => "”",
        "bull" => "•", "middot" => "·", "times" => "×", "divide" => "÷", "deg" => "°", "euro" => "€",
        "pound" => "£", "yen" => "¥", "cent" => "¢", "sect" => "§", "para" => "¶", "plusmn" => "±",
        "larr" => "←", "rarr" => "→", "uarr" => "↑", "darr" => "↓", "harr" => "↔", "hearts" => "♥",
        "check" => "✓", "star" => "☆", "frac12" => "½", "frac14" => "¼", "frac34" => "¾", "sup2" => "²",
        "zwj" => "\u{200d}", "zwnj" => "\u{200c}", "shy" => "\u{ad}", "ensp" => " ", "emsp" => " ",
        "thinsp" => " ", "iexcl" => "¡", "iquest" => "¿", "eacute" => "é", "egrave" => "è", "aacute" => "á",
        "agrave" => "à", "uuml" => "ü", "ouml" => "ö", "auml" => "ä", "szlig" => "ß", "ccedil" => "ç",
        "ntilde" => "ñ", "oacute" => "ó", "iacute" => "í", "uacute" => "ú", "minus" => "−", "le" => "≤",
        "ge" => "≥", "ne" => "≠", "infin" => "∞", "prime" => "′", "dagger" => "†", "lambda" => "λ",
        "pi" => "π", "alpha" => "α", "beta" => "β", "mu" => "μ", "sum" => "∑", "radic" => "√",
        _ => return None,
    };
    Some(c.to_string())
}

fn tokenize(src: &str) -> Vec<Token> {
    let mut toks = Vec::new();
    let b = src.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut text_start = 0;
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        // Possible tag
        let next = if i + 1 < n { b[i + 1] } else { 0 };
        let is_tag = next.is_ascii_alphabetic() || next == b'/' || next == b'!' || next == b'?';
        if !is_tag {
            i += 1;
            continue;
        }
        if text_start < i {
            toks.push(Token::Text(src[text_start..i].to_string()));
        }
        if src[i..].starts_with("<!--") {
            let end = src[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(n);
            let inner_end = if end >= i + 7 && src[..end].ends_with("-->") { end - 3 } else { end };
            toks.push(Token::Comment(src[i + 4..inner_end.max(i + 4)].to_string()));
            i = end;
            text_start = i;
            continue;
        }
        if next == b'!' || next == b'?' {
            let end = src[i..].find('>').map(|p| i + p + 1).unwrap_or(n);
            // CDATA
            i = end;
            text_start = i;
            continue;
        }
        let closing = next == b'/';
        let mut j = i + if closing { 2 } else { 1 };
        let name_start = j;
        while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        let name = src[name_start..j].to_ascii_lowercase();
        // Attributes
        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            while j < n && (b[j].is_ascii_whitespace()) {
                j += 1;
            }
            if j >= n {
                break;
            }
            if b[j] == b'>' {
                j += 1;
                break;
            }
            if b[j] == b'/' {
                self_closing = true;
                j += 1;
                continue;
            }
            let an_start = j;
            while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'=' && !(b[j] == b'/' && j + 1 < n && b[j + 1] == b'>') {
                j += 1;
            }
            let aname = src[an_start..j].to_ascii_lowercase();
            while j < n && b[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut value = String::new();
            if j < n && b[j] == b'=' {
                j += 1;
                while j < n && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < n && (b[j] == b'"' || b[j] == b'\'') {
                    let q = b[j];
                    j += 1;
                    let vs = j;
                    while j < n && b[j] != q {
                        j += 1;
                    }
                    value = decode_entities(&src[vs..j]);
                    j = (j + 1).min(n);
                } else {
                    let vs = j;
                    while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                        j += 1;
                    }
                    value = decode_entities(&src[vs..j]);
                }
            }
            if !aname.is_empty() && !attrs.iter().any(|(k, _): &(String, String)| *k == aname) {
                attrs.push((aname, value));
            }
        }
        i = j;
        text_start = i;
        if closing {
            toks.push(Token::End(name));
        } else {
            let raw = RAW_TEXT.contains(&name.as_str()) && !self_closing;
            toks.push(Token::Start(name.clone(), attrs, self_closing));
            if raw {
                // Find matching close tag case-insensitively
                let lower = src[i..].to_ascii_lowercase();
                let close = format!("</{}", name);
                let end = lower.find(&close).map(|p| i + p).unwrap_or(n);
                if end > i {
                    toks.push(Token::Text(src[i..end].to_string()));
                }
                toks.push(Token::End(name));
                i = src[end..].find('>').map(|p| end + p + 1).unwrap_or(n);
                text_start = i;
            }
        }
    }
    if text_start < n {
        toks.push(Token::Text(src[text_start..].to_string()));
    }
    toks
}

pub fn parse(src: &str) -> Document {
    let mut doc = Document::new();
    let tokens = tokenize(src);
    let html = doc.add(0, NodeKind::Element(Element::new("html".into(), vec![])));
    let head = doc.add(html, NodeKind::Element(Element::new("head".into(), vec![])));
    let mut body: Option<NodeId> = None;
    let mut stack: Vec<NodeId> = vec![html];
    let mut in_head = true;

    let ensure_body = |doc: &mut Document, stack: &mut Vec<NodeId>, body: &mut Option<NodeId>, in_head: &mut bool| {
        if body.is_none() {
            let b = doc.add(html, NodeKind::Element(Element::new("body".into(), vec![])));
            *body = Some(b);
            stack.truncate(1);
            stack.push(b);
            *in_head = false;
        }
    };

    for tok in tokens {
        match tok {
            Token::Comment(t) => {
                if let Some(&parent) = stack.last() {
                    doc.add(parent, NodeKind::Comment(t));
                }
            }
            Token::Text(t) => {
                let raw_parent = stack.last().map(|&p| RAW_TEXT.contains(&doc.tag(p))).unwrap_or(false);
                if !raw_parent {
                    if body.is_none() && t.trim().is_empty() {
                        continue;
                    }
                    ensure_body(&mut doc, &mut stack, &mut body, &mut in_head);
                }
                let parent = *stack.last().unwrap();
                let text = if raw_parent { t } else { decode_entities(&t) };
                doc.add(parent, NodeKind::Text(text));
            }
            Token::Start(name, attrs, self_closing) => {
                match name.as_str() {
                    "html" => {
                        if let NodeKind::Element(e) = &mut doc.nodes[html].kind {
                            for a in attrs {
                                e.attrs.push(a);
                            }
                        }
                        continue;
                    }
                    "head" => continue,
                    "body" => {
                        ensure_body(&mut doc, &mut stack, &mut body, &mut in_head);
                        if let NodeKind::Element(e) = &mut doc.nodes[body.unwrap()].kind {
                            *e = Element::new("body".into(), attrs);
                        }
                        continue;
                    }
                    _ => {}
                }
                if in_head && body.is_none() && HEAD_TAGS.contains(&name.as_str()) {
                    let id = doc.add(head, NodeKind::Element(Element::new(name.clone(), attrs)));
                    if !VOID.contains(&name.as_str()) && !self_closing {
                        stack.truncate(1);
                        stack.push(head);
                        stack.push(id);
                    }
                    continue;
                }
                ensure_body(&mut doc, &mut stack, &mut body, &mut in_head);
                // Implicit closes
                let close_until = |doc: &Document, stack: &mut Vec<NodeId>, tags: &[&str], stop: &[&str]| {
                    for k in (0..stack.len()).rev() {
                        let t = doc.tag(stack[k]);
                        if stop.contains(&t) {
                            return;
                        }
                        if tags.contains(&t) {
                            stack.truncate(k);
                            return;
                        }
                    }
                };
                let n = name.as_str();
                if CLOSES_P.contains(&n) {
                    close_until(&doc, &mut stack, &["p"], &["div", "body", "td", "th", "li", "button", "section", "article"]);
                }
                match n {
                    "li" => close_until(&doc, &mut stack, &["li"], &["ul", "ol", "menu"]),
                    "dt" | "dd" => close_until(&doc, &mut stack, &["dt", "dd"], &["dl"]),
                    "tr" => close_until(&doc, &mut stack, &["tr"], &["table", "tbody", "thead", "tfoot"]),
                    "td" | "th" => close_until(&doc, &mut stack, &["td", "th"], &["tr", "table"]),
                    "thead" | "tbody" | "tfoot" => close_until(&doc, &mut stack, &["thead", "tbody", "tfoot"], &["table"]),
                    "option" => close_until(&doc, &mut stack, &["option"], &["select", "datalist"]),
                    "a" => close_until(&doc, &mut stack, &["a"], &["div", "li", "td", "p", "body"]),
                    _ => {}
                }
                // Table fix-up: td/th directly into table → make a tr
                if (n == "td" || n == "th") && !matches!(doc.tag(*stack.last().unwrap()), "tr") {
                    let p = *stack.last().unwrap();
                    if matches!(doc.tag(p), "table" | "tbody" | "thead" | "tfoot") {
                        let tr = doc.add(p, NodeKind::Element(Element::new("tr".into(), vec![])));
                        stack.push(tr);
                    }
                }
                let parent = *stack.last().unwrap();
                let id = doc.add(parent, NodeKind::Element(Element::new(name.clone(), attrs)));
                if !VOID.contains(&n) && !self_closing {
                    stack.push(id);
                }
            }
            Token::End(name) => {
                if name == "body" || name == "html" {
                    continue;
                }
                if name == "head" {
                    in_head = false;
                    continue;
                }
                if name == "p" && !stack.iter().any(|&s| doc.tag(s) == "p") {
                    // </p> without open p creates empty paragraph
                    continue;
                }
                if let Some(pos) = stack.iter().rposition(|&s| doc.tag(s) == name) {
                    if pos > 0 {
                        stack.truncate(pos);
                    }
                }
                if stack.is_empty() {
                    stack.push(html);
                }
                // When leaving head-only elements, return to body if present
                if let Some(b) = body {
                    if stack.len() == 1 {
                        stack.push(b);
                    }
                }
            }
        }
    }
    if body.is_none() {
        doc.add(html, NodeKind::Element(Element::new("body".into(), vec![])));
    }
    doc
}
