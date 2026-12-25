//! Arena-based DOM tree.

pub type NodeId = usize;

#[derive(Debug, Clone)]
pub enum NodeKind {
    Document,
    Element(Element),
    Text(String),
    /// `<!-- ... -->`: kept for scripts (React marks hydration boundaries with them);
    /// never drawn.
    Comment(String),
}

#[derive(Debug, Clone)]
pub struct Element {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub classes: Vec<String>,
    pub id: Option<String>,
}

impl Element {
    pub fn new(tag: String, attrs: Vec<(String, String)>) -> Self {
        let id = attrs.iter().find(|(k, _)| k == "id").map(|(_, v)| v.clone());
        let classes = attrs
            .iter()
            .find(|(k, _)| k == "class")
            .map(|(_, v)| v.split_whitespace().map(|s| s.to_string()).collect())
            .unwrap_or_default();
        Element { tag, attrs, classes, id }
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: NodeKind,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub nodes: Vec<Node>,
}

impl Document {
    pub fn new() -> Self {
        Document { nodes: vec![Node { parent: None, children: vec![], kind: NodeKind::Document }] }
    }
    pub fn root(&self) -> NodeId {
        0
    }
    pub fn add(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { parent: Some(parent), children: vec![], kind });
        self.nodes[parent].children.push(id);
        id
    }
    /// A node not yet in the tree (document.createElement).
    pub fn add_detached(&mut self, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { parent: None, children: vec![], kind });
        id
    }
    pub fn detach(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id].parent.take() {
            self.nodes[p].children.retain(|&c| c != id);
        }
    }
    /// Is `a` an ancestor of (or equal to) `b`?
    pub fn contains(&self, a: NodeId, b: NodeId) -> bool {
        a == b || self.ancestors(b).any(|x| x == a)
    }
    /// Insert `child` under `parent` before `before` (or at the end). Moves it if attached.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) -> bool {
        if parent >= self.nodes.len() || child >= self.nodes.len() || self.contains(child, parent) {
            return false;
        }
        self.detach(child);
        let pos = before.and_then(|b| self.nodes[parent].children.iter().position(|&c| c == b)).unwrap_or(self.nodes[parent].children.len());
        self.nodes[parent].children.insert(pos, child);
        self.nodes[child].parent = Some(parent);
        true
    }
    pub fn set_attr(&mut self, id: NodeId, name: &str, value: &str) {
        if let NodeKind::Element(e) = &mut self.nodes[id].kind {
            let mut attrs = std::mem::take(&mut e.attrs);
            match attrs.iter_mut().find(|(k, _)| k == name) {
                Some(kv) => kv.1 = value.to_string(),
                None => attrs.push((name.to_string(), value.to_string())),
            }
            *e = Element::new(std::mem::take(&mut e.tag), attrs);
        }
    }
    pub fn remove_attr(&mut self, id: NodeId, name: &str) {
        if let NodeKind::Element(e) = &mut self.nodes[id].kind {
            let mut attrs = std::mem::take(&mut e.attrs);
            attrs.retain(|(k, _)| k != name);
            *e = Element::new(std::mem::take(&mut e.tag), attrs);
        }
    }
    /// Remove all children and put a single text node in their place.
    pub fn set_text(&mut self, id: NodeId, text: &str) {
        if let NodeKind::Text(t) | NodeKind::Comment(t) = &mut self.nodes[id].kind {
            *t = text.to_string();
            return;
        }
        for c in std::mem::take(&mut self.nodes[id].children) {
            self.nodes[c].parent = None;
        }
        if !text.is_empty() {
            self.add(id, NodeKind::Text(text.to_string()));
        }
    }
    /// Copy a subtree from another document (or this one) as a new detached node.
    pub fn import(&mut self, other: &Document, id: NodeId, deep: bool) -> NodeId {
        let kind = match &other.nodes[id].kind {
            NodeKind::Document => NodeKind::Element(Element::new("div".into(), vec![])),
            k => k.clone(),
        };
        let n = self.add_detached(kind);
        if deep {
            for &c in &other.nodes[id].children {
                let cc = self.import(other, c, true);
                self.insert_before(n, cc, None);
            }
        }
        n
    }
    /// Replace the children of `id` with parsed HTML (innerHTML).
    pub fn set_inner_html(&mut self, id: NodeId, html: &str) {
        for c in std::mem::take(&mut self.nodes[id].children) {
            self.nodes[c].parent = None;
        }
        let frag = crate::engine::html::parse(&format!("<body>{html}</body>"));
        let body = frag.find_tag(0, "body").unwrap_or(0);
        for &c in &frag.nodes[body].children {
            let n = self.import(&frag, c, true);
            self.insert_before(id, n, None);
        }
    }
    /// Serialize children (inner) or the node itself (outer) back to HTML.
    pub fn serialize(&self, id: NodeId, outer: bool) -> String {
        let mut s = String::new();
        if outer {
            self.ser(id, &mut s);
        } else {
            for &c in &self.nodes[id].children {
                self.ser(c, &mut s);
            }
        }
        s
    }
    fn ser(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].kind {
            NodeKind::Text(t) => {
                let raw = self.nodes[id].parent.map(|p| matches!(self.tag(p), "script" | "style")).unwrap_or(false);
                if raw {
                    out.push_str(t)
                } else {
                    out.push_str(&t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))
                }
            }
            NodeKind::Comment(t) => {
                out.push_str("<!--");
                out.push_str(t);
                out.push_str("-->");
            }
            NodeKind::Document => {
                for &c in &self.nodes[id].children {
                    self.ser(c, out);
                }
            }
            NodeKind::Element(e) => {
                out.push('<');
                out.push_str(&e.tag);
                for (k, v) in &e.attrs {
                    out.push_str(&format!(" {}=\"{}\"", k, v.replace('&', "&amp;").replace('"', "&quot;")));
                }
                out.push('>');
                const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
                if VOID.contains(&e.tag.as_str()) {
                    return;
                }
                for &c in &self.nodes[id].children {
                    self.ser(c, out);
                }
                out.push_str(&format!("</{}>", e.tag));
            }
        }
    }
    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }
    pub fn tag(&self, id: NodeId) -> &str {
        self.element(id).map(|e| e.tag.as_str()).unwrap_or("")
    }
    /// Depth-first search for first element with tag.
    pub fn find_tag(&self, from: NodeId, tag: &str) -> Option<NodeId> {
        let mut stack = vec![from];
        while let Some(n) = stack.pop() {
            if self.tag(n) == tag {
                return Some(n);
            }
            for &c in self.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        None
    }
    pub fn find_all(&self, tag: &str) -> Vec<NodeId> {
        let mut out = vec![];
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            let t = self.tag(n);
            if t == tag {
                out.push(n);
            }
            // a <template>'s contents are inert: no scripts run, no images load
            if t == "template" {
                continue;
            }
            for &c in self.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }
    pub fn find_id(&self, id: &str) -> Option<NodeId> {
        (0..self.nodes.len()).find(|&n| {
            self.element(n).map(|e| e.id.as_deref() == Some(id) || (e.tag == "a" && e.attr("name") == Some(id))).unwrap_or(false)
        })
    }
    pub fn text_content(&self, id: NodeId) -> String {
        // a comment's own text (comments inside other nodes don't count)
        if let NodeKind::Comment(t) = &self.nodes[id].kind {
            return t.clone();
        }
        let mut s = String::new();
        self.collect_text(id, &mut s);
        s
    }
    fn collect_text(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].kind {
            NodeKind::Text(t) => out.push_str(t),
            _ => {
                for &c in &self.nodes[id].children {
                    self.collect_text(c, out);
                }
            }
        }
    }
    pub fn title(&self) -> Option<String> {
        let t = self.find_tag(0, "title")?;
        let s = self.text_content(t);
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() { None } else { Some(s) }
    }
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let mut cur = self.nodes[id].parent;
        std::iter::from_fn(move || {
            let c = cur?;
            cur = self.nodes[c].parent;
            Some(c)
        })
    }
    /// Element siblings preceding `id` (nearest first).
    pub fn prev_element_siblings(&self, id: NodeId) -> Vec<NodeId> {
        let Some(p) = self.nodes[id].parent else { return vec![] };
        let sibs = &self.nodes[p].children;
        let pos = sibs.iter().position(|&s| s == id).unwrap_or(0);
        sibs[..pos].iter().rev().copied().filter(|&s| self.is_real_element(s)).collect()
    }
    /// Position among siblings with the same tag, and how many there are.
    pub fn type_index(&self, id: NodeId) -> (usize, usize) {
        let Some(p) = self.nodes[id].parent else { return (0, 1) };
        let tag = self.element(id).map(|e| e.tag.clone()).unwrap_or_default();
        let els: Vec<NodeId> = self.nodes[p].children.iter().copied().filter(|&s| self.element(s).is_some_and(|e| e.tag == tag)).collect();
        (els.iter().position(|&s| s == id).unwrap_or(0), els.len())
    }

    pub fn element_index(&self, id: NodeId) -> (usize, usize) {
        let Some(p) = self.nodes[id].parent else { return (0, 1) };
        let els: Vec<NodeId> = self.nodes[p].children.iter().copied().filter(|&s| self.is_real_element(s)).collect();
        (els.iter().position(|&s| s == id).unwrap_or(0), els.len())
    }
    /// An element that isn't a generated `::before` / `::after` box.
    pub fn is_real_element(&self, id: NodeId) -> bool {
        self.element(id).is_some_and(|e| !e.tag.starts_with("::"))
    }
}
