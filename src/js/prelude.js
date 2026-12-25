// Drift's DOM / Web API layer, written in JS on top of a small set of native
// operations (__n_*) that read and write Drift's own DOM.
(function (G) {
  "use strict";
  const N = G.__n;
  const wrappers = new Map();
  const listeners = new Map(); // node id (-2 = window) -> { type: [{fn, capture, once}] }
  const WIN = -2;

  // ---------------- nodes ----------------
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = wrappers.get(id);
    if (w) return w;
    const t = N.ntype(id);
    if (t === 9) w = Object.create(Document.prototype);
    else if (t === 3) w = Object.create(Text.prototype);
    else if (t === 8) w = Object.create(Comment.prototype);
    else if (t === 11) w = Object.create(DocumentFragment.prototype);
    else w = Object.create(elementProto(N.tag(id)));
    Object.defineProperty(w, "__id", { value: id });
    wrappers.set(id, w);
    if (t === 1 && CE.size) { const d = CE.get(N.tag(id)); if (d) ceUpgrade(w, d); }
    return w;
  }
  const idOf = (n) => (n && n.__id !== undefined ? n.__id : -1);

  // ---------------- custom elements ----------------
  const CE = new Map(); // name -> { cls, observed }
  const CE_BY_CLASS = new Map(); // class -> name
  const CE_WAIT = new Map(); // name -> [resolve]
  const ceDone = new WeakSet(); // upgraded
  const ELEMENT_NS = new Map(); // node id -> namespace, for createElementNS
  const TEMPLATE_CONTENT = new WeakMap();
  let templatesUsed = false;
  const TEMPLATE_CONTENT_ANY = () => templatesUsed;
  const ceConn = new WeakSet(); // connectedCallback has run
  let ceTarget = null; // the element HTMLElement's constructor should become
  function ceUpgrade(w, d) {
    if (ceDone.has(w)) return;
    ceDone.add(w);
    ceTarget = w;
    try { new d.cls(); } catch (e) { console.error("custom element <" + N.tag(w.__id) + ">: " + (e && e.stack || e)); Object.setPrototypeOf(w, d.cls.prototype); }
    ceTarget = null;
    if (d.observed.length && typeof w.attributeChangedCallback === "function") {
      for (const a of d.observed) { const v = N.getA(w.__id, a); if (v !== null && v !== undefined) ceCall(w, "attributeChangedCallback", a, null, v); }
    }
  }
  function ceCall(w, name, ...args) {
    try { if (typeof w[name] === "function") w[name](...args); } catch (e) { console.error(name + " (" + (w.localName || "") + "): " + String(e) + (e && e.stack ? "\n" + e.stack : "")); }
  }
  function ceSel() { return [...CE.keys()].join(","); }
  // after a node was put in the document: upgrade and connect custom elements in it
  function ceInserted(n) {
    if (!CE.size || !n || n.__id === undefined || N.ntype(n.__id) !== 1 || !N.connected(n.__id)) return;
    const els = [n, ...N.qsa(n.__id, ceSel()).map(wrap)];
    for (const el of els) {
      if (!el || !CE.has(N.tag(el.__id))) continue;
      if (!ceConn.has(el)) { ceConn.add(el); ceCall(el, "connectedCallback"); }
    }
  }
  // ---------------- scripts and links added by script ----------------
  // Scripts from the page itself (run by the loader) and ones made by innerHTML never
  // run here; others run when they're first connected, as in browsers.
  const scriptStarted = new Set();
  for (const id of N.qsa(0, "script")) scriptStarted.add(id);
  function markInert(el) { for (const id of N.qsa(el.__id, "script")) scriptStarted.add(id); }
  function nodeInserted(n) {
    ceInserted(n);
    if (!n || n.__id === undefined || N.ntype(n.__id) !== 1 || !N.connected(n.__id)) return;
    const tag = N.tag(n.__id);
    const ids = tag === "script" || tag === "link" ? [n.__id] : [];
    if (N.kids(n.__id).length) for (const id of N.qsa(n.__id, "script, link")) ids.push(id);
    for (const id of ids) { const t = N.tag(id); if (t === "script") startScript(wrap(id)); else if (t === "link") startLink(wrap(id)); }
  }
  const fireEl = (el, type) => G.setTimeout(() => dispatch(el.__id, new Event(type)), 0);
  function runClassic(code, el, url) {
    N.setCurrentScript(el.__id);
    try { (0, eval)(code + (url ? "\n//# sourceURL=" + url : "")); } catch (e) { report(e); }
    N.setCurrentScript(-1);
  }
  function startScript(el) {
    const id = el.__id;
    if (scriptStarted.has(id)) return;
    const type = (el.getAttribute("type") || "").trim().toLowerCase();
    const src = el.getAttribute("src");
    const isModule = type === "module";
    const classic = !type || /javascript|ecmascript|jscript/.test(type);
    if (!isModule && !classic) return; // data blocks (JSON, templates...) never run
    if (src === null && !el.textContent) return; // empty: may get text later
    scriptStarted.add(id);
    if (el.hasAttribute("nomodule")) return;
    if (isModule) {
      if (src !== null) import(N.resolve(src)).then(() => fireEl(el, "load"), (e) => { report(e); fireEl(el, "error"); });
      else N.moduleInline(el.textContent, id);
      return;
    }
    if (src === null) { runClassic(el.textContent, el, ""); return; }
    const url = N.resolve(src);
    fetchAsync("GET", url, null, {}).then((r) => {
      if (!r.status || r.status >= 400) return fireEl(el, "error");
      runClassic(r.text, el, url);
      dispatch(el.__id, new Event("load"));
    }, () => fireEl(el, "error"));
  }
  const linkWaiting = new Map(); // stylesheet URL -> [link]
  function startLink(el) {
    const rel = (el.getAttribute("rel") || "").toLowerCase().split(/\s+/);
    const href = el.getAttribute("href");
    if (!href) return;
    if (rel.includes("stylesheet")) {
      const url = N.resolve(href);
      const state = N.cssState(url);
      if (state === "loaded") return fireEl(el, "load");
      if (!linkWaiting.has(url)) linkWaiting.set(url, []);
      linkWaiting.get(url).push(el);
      // the next flush starts the fetch; __drift_link_loaded reports it
    } else if (rel.includes("preload") || rel.includes("modulepreload") || rel.includes("prefetch") || rel.includes("icon")) {
      fireEl(el, "load");
    }
  }
  G.__drift_link_loaded = (url, ok) => {
    const els = linkWaiting.get(url) || [];
    linkWaiting.delete(url);
    for (const el of els) dispatch(el.__id, new Event(ok ? "load" : "error"));
  };
  function ceRemoved(n) {
    if (!CE.size || !n || n.__id === undefined || N.ntype(n.__id) !== 1) return;
    const els = [n, ...N.qsa(n.__id, ceSel()).map(wrap)];
    for (const el of els) if (el && ceConn.has(el)) { ceConn.delete(el); ceCall(el, "disconnectedCallback"); }
  }
  function ceAttr(el, name, old, v) {
    if (!CE.size || !ceDone.has(el)) return;
    const d = CE.get(N.tag(el.__id));
    if (d && d.observed.includes(name)) ceCall(el, "attributeChangedCallback", name, old, v);
  }
  const list = (ids) => ids.map(wrap);

  class EventTarget {
    addEventListener(type, fn, opts) {
      if (!fn) return;
      const id = this === G ? WIN : idOf(this);
      let m = listeners.get(id);
      if (!m) listeners.set(id, (m = {}));
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const once = !!(opts && opts.once);
      (m[type] = m[type] || []).push({ fn, capture, once });
      N.listen(id, type);
    }
    removeEventListener(type, fn) {
      const id = this === G ? WIN : idOf(this);
      const m = listeners.get(id);
      if (m && m[type]) m[type] = m[type].filter((l) => l.fn !== fn);
    }
    dispatchEvent(ev) {
      return dispatch(this === G ? WIN : idOf(this), ev);
    }
  }

  // ---------------- MutationObserver ----------------
  // Records are queued as scripts change the DOM and delivered together in a microtask.
  const moAll = new Set();
  let moPending = false;
  const moOn = () => moAll.size > 0;
  class MutationRecord {
    constructor(type, target, o) { this.type = type; this.target = target; this.addedNodes = o.added || []; this.removedNodes = o.removed || []; this.previousSibling = o.prev || null; this.nextSibling = o.next || null; this.attributeName = o.name ?? null; this.attributeNamespace = null; this.oldValue = o.old ?? null; }
  }
  function moQueue(type, target, o) {
    for (const ob of moAll) {
      let opts = null;
      for (let n = target, self = true; n; n = n.parentNode, self = false) {
        const op = ob._targets.get(n);
        if (op && (self || op.subtree)) { opts = op; break; }
      }
      if (!opts) continue;
      if (type === "childList" && !opts.childList) continue;
      if (type === "attributes" && (!opts.attributes || (opts.attributeFilter && !opts.attributeFilter.includes(o.name)))) continue;
      if (type === "characterData" && !opts.characterData) continue;
      const keepOld = type === "attributes" ? opts.attributeOldValue : type === "characterData" ? opts.characterDataOldValue : false;
      ob._records.push(new MutationRecord(type, target, keepOld ? o : { ...o, old: null }));
      if (!moPending) { moPending = true; G.queueMicrotask(moDeliver); }
    }
  }
  function moDeliver() {
    moPending = false;
    for (const ob of [...moAll]) {
      if (!ob._records.length) continue;
      const rs = ob._records; ob._records = [];
      try { ob._cb.call(ob, rs, ob); } catch (e) { report(e); }
    }
  }
  const moList = (target, added, removed, prev, next) => { if (moOn() && (added.length || removed.length)) moQueue("childList", target, { added: [...added], removed: [...removed], prev, next }); };
  const moAttr = (el, name, old) => { if (moOn()) moQueue("attributes", el, { name, old }); };
  const moData = (node, old) => { if (moOn()) moQueue("characterData", node, { old }); };
  const moRemoving = (c) => { if (moOn()) { const p = c.parentNode; if (p) moList(p, [], [c], c.previousSibling, c.nextSibling); } };
  class MutationObserver {
    constructor(cb) { if (typeof cb !== "function") throw new TypeError("MutationObserver needs a callback"); this._cb = cb; this._targets = new Map(); this._records = []; }
    observe(target, o) {
      o = Object.assign({}, o || {});
      if (o.attributeOldValue || o.attributeFilter) o.attributes = o.attributes ?? true;
      if (o.characterDataOldValue) o.characterData = o.characterData ?? true;
      if (o.attributeFilter) o.attributeFilter = [...o.attributeFilter].map((a) => String(a).toLowerCase());
      if (!o.childList && !o.attributes && !o.characterData) throw new TypeError("observe() needs childList, attributes or characterData");
      this._targets.set(target, o); moAll.add(this);
    }
    disconnect() { this._targets.clear(); this._records = []; moAll.delete(this); }
    takeRecords() { const r = this._records; this._records = []; return r; }
  }

  // selector search over a node with no backing DOM node (a polyfilled shadow root):
  // walk its children as the page sees them
  function qsWalk(root, sel, all) {
    const out = [];
    const walk = (n) => { for (const c of n.childNodes || []) { if (c.nodeType === 1) { if (c.matches(sel)) { out.push(c); if (!all) return true; } if (walk(c)) return true; } } return false; };
    walk(root);
    return all ? list(out.map((e) => e.__id)) : out[0] || null;
  }
  class Node extends EventTarget {
    isSameNode(o) { return o === this; }
    lookupNamespaceURI(p) { return p ? null : this.namespaceURI || "http://www.w3.org/1999/xhtml"; }
    lookupPrefix() { return null; }
    isDefaultNamespace(ns) { return ns === "http://www.w3.org/1999/xhtml"; }
    normalize() {
      for (let c = this.firstChild; c; ) {
        const next = c.nextSibling;
        if (c.nodeType === 3) {
          let t = c;
          while (t.nextSibling && t.nextSibling.nodeType === 3) { const s2 = t.nextSibling; c.data += s2.data; this.removeChild(s2); }
          if (c.data === "") this.removeChild(c);
          c = c.nextSibling === undefined ? null : (c.parentNode === this ? c.nextSibling : next);
        } else { if (c.normalize) c.normalize(); c = next; }
      }
    }
    get nodeType() { return N.ntype(this.__id); }
    get nodeName() { const t = N.ntype(this.__id); return t === 3 ? "#text" : t === 8 ? "#comment" : t === 9 ? "#document" : t === 11 ? "#document-fragment" : N.tag(this.__id).toUpperCase(); }
    get parentNode() { return wrap(N.parent(this.__id)); }
    get parentElement() { const p = wrap(N.parent(this.__id)); return p && p.nodeType === 1 ? p : null; }
    get childNodes() { return list(N.kids(this.__id)); }
    get firstChild() { const k = N.kids(this.__id); return k.length ? wrap(k[0]) : null; }
    get lastChild() { const k = N.kids(this.__id); return k.length ? wrap(k[k.length - 1]) : null; }
    get nextSibling() { return sib(this, 1, false); }
    get previousSibling() { return sib(this, -1, false); }
    get ownerDocument() { return G.document; }
    get isConnected() { return N.connected(this.__id); }
    get textContent() { return N.text(this.__id); }
    set textContent(v) {
      const t = N.ntype(this.__id);
      if (t === 3 || t === 8) { const old = moOn() ? N.text(this.__id) : null; N.setText(this.__id, v == null ? "" : String(v)); moData(this, old); return; }
      const gone = moOn() ? this.childNodes : null;
      const olds = CE.size && N.connected(this.__id) ? this.childNodes : null;
      N.setText(this.__id, v == null ? "" : String(v));
      if (olds) olds.forEach(ceRemoved);
      if (gone && (gone.length || this.firstChild)) moList(this, this.childNodes, gone, null, null);
      if (N.ntype(this.__id) === 1 && N.tag(this.__id) === "script" && N.connected(this.__id)) startScript(this); }
    get nodeValue() { const t = N.ntype(this.__id); return t === 3 || t === 8 ? N.text(this.__id) : null; }
    set nodeValue(v) { const t = N.ntype(this.__id); if (t === 3 || t === 8) { const old = moOn() ? N.text(this.__id) : null; N.setText(this.__id, String(v)); moData(this, old); } }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      const at = ref ? idOf(ref) : -1;
      if (c instanceof DocumentFragment) {
        const ks = c.childNodes; if (!ks.length) return c;
        if (moOn()) moList(c, [], ks, null, null);
        ks.forEach((k) => N.insert(this.__id, k.__id, at)); ks.forEach(nodeInserted);
        if (moOn()) moList(this, ks, [], ks[0].previousSibling, ks[ks.length - 1].nextSibling);
        return c;
      }
      if (moOn()) { const op = c.parentNode; if (op) moList(op, [], [c], c.previousSibling, c.nextSibling); }
      // a move disconnects first, then connects where it lands, as in browsers
      if (CE.size && c.__id !== undefined && N.connected(c.__id)) ceRemoved(c);
      N.insert(this.__id, idOf(c), at); nodeInserted(c);
      if (moOn()) moList(this, [c], [], c.previousSibling, c.nextSibling);
      return c;
    }
    removeChild(c) { moRemoving(c); N.detach(idOf(c)); ceRemoved(c); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); moRemoving(o); N.detach(idOf(o)); ceRemoved(o); return o; }
    cloneNode(deep) {
      const c = wrap(N.clone(this.__id, !!deep));
      // templates carry their content with them
      const tpl = (n) => (n.localName === "template" ? [n] : []).concat(deep && n.querySelectorAll ? [...n.querySelectorAll("template")] : []);
      if (TEMPLATE_CONTENT_ANY()) {
        const a = tpl(this), b = tpl(c);
        for (let i = 0; i < a.length && i < b.length; i++) { const f = TEMPLATE_CONTENT.get(a[i]); if (f) { const g = G.document.createDocumentFragment(); for (const k of f.childNodes) g.appendChild(k.cloneNode(true)); TEMPLATE_CONTENT.set(b[i], g); } }
      }
      return c;
    }
    contains(o) { return !!o && N.contains(this.__id, idOf(o)); }
    hasChildNodes() { return N.kids(this.__id).length > 0; }
    getRootNode() { return G.document; }
    remove() { moRemoving(this); N.detach(this.__id); ceRemoved(this); }
    isEqualNode(o) { return o === this; }
    compareDocumentPosition(o) {
      if (!o || o === this) return 0;
      const chain = (n) => { const c = []; for (; n; n = n.parentNode) c.unshift(n); return c; };
      const a = chain(this), b = chain(o);
      if (a[0] !== b[0]) return 1 | 32 | (N.ntype(this.__id) < N.ntype(o.__id) ? 4 : 2);
      let i = 0; while (i < a.length && i < b.length && a[i] === b[i]) i++;
      if (i === a.length) return 16 | 4; // o is inside this
      if (i === b.length) return 8 | 2; // this is inside o
      for (let c = a[i].nextSibling; c; c = c.nextSibling) if (c === b[i]) return 4;
      return 2;
    }
  }
  function sib(n, d, el) {
    const p = N.parent(n.__id);
    if (p < 0) return null;
    let k = N.kids(p);
    if (el) k = k.filter((i) => N.ntype(i) === 1);
    const i = k.indexOf(n.__id) + d;
    return i >= 0 && i < k.length ? wrap(k[i]) : null;
  }

  {
    const k = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, ENTITY_REFERENCE_NODE: 5, ENTITY_NODE: 6, PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, NOTATION_NODE: 12,
      DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16, DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32 };
    for (const [n, v] of Object.entries(k)) { Object.defineProperty(Node, n, { value: v, enumerable: true }); Object.defineProperty(Node.prototype, n, { value: v, enumerable: true }); }
  }
  class CharacterData extends Node {
    before(...ns) { const p = this.parentNode; if (!p) return; for (const n of ns) p.insertBefore(typeof n === "string" ? G.document.createTextNode(n) : n, this); }
    after(...ns) { const p = this.parentNode; if (!p) return; const ref = this.nextSibling; for (const n of ns) p.insertBefore(typeof n === "string" ? G.document.createTextNode(n) : n, ref); }
    replaceWith(...ns) { const p = this.parentNode; if (!p) return; this.after(...ns); p.removeChild(this); }
    get data() { return N.text(this.__id); }
    set data(v) { const old = moOn() ? N.text(this.__id) : null; N.setText(this.__id, String(v)); moData(this, old); }
    get nodeValue() { return this.data; }
    set nodeValue(v) { this.data = v; }
    get length() { return N.text(this.__id).length; }
    substringData(o, n) { return this.data.substr(o, n); }
    appendData(t) { this.data += String(t); }
    insertData(o, t) { const d = this.data; this.data = d.slice(0, o) + t + d.slice(o); }
    deleteData(o, n) { const d = this.data; this.data = d.slice(0, o) + d.slice(o + n); }
    replaceData(o, n, t) { const d = this.data; this.data = d.slice(0, o) + t + d.slice(o + n); }
  }
  class Text extends CharacterData {
    get wholeText() { return this.data; }
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = G.document.createTextNode(d.slice(o)); if (this.parentNode) this.parentNode.insertBefore(t, this.nextSibling); return t; }
  }
  class Comment extends CharacterData {}
  class CDATASection extends Text {}
  class ProcessingInstruction extends CharacterData { get target() { return ""; } }
  G.CDATASection = CDATASection; G.ProcessingInstruction = ProcessingInstruction;

  // ---------------- tree traversal ----------------
  const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_PROCESSING_INSTRUCTION: 0x40, SHOW_COMMENT: 0x80, SHOW_DOCUMENT: 0x100, SHOW_DOCUMENT_TYPE: 0x200, SHOW_DOCUMENT_FRAGMENT: 0x400 };
  G.NodeFilter = NodeFilter;
  function acceptNode(w, n) {
    const t = n.nodeType;
    if (!((w.whatToShow >>> 0) & (1 << (t - 1)))) return 3;
    const f = w.filter;
    if (!f) return 1;
    return typeof f === "function" ? f(n) : f.acceptNode(n);
  }
  class TreeWalker {
    constructor(root, what, filter) { this.root = root; this.whatToShow = what === undefined ? 0xffffffff : what; this.filter = filter || null; this.currentNode = root; }
    parentNode() { let n = this.currentNode; while (n && n !== this.root) { n = n.parentNode; if (n && acceptNode(this, n) === 1) return (this.currentNode = n); } return null; }
    _first(last) {
      let n = last ? this.currentNode.lastChild : this.currentNode.firstChild;
      while (n) {
        const r = acceptNode(this, n);
        if (r === 1) return (this.currentNode = n);
        if (r === 3) { const c = last ? n.lastChild : n.firstChild; if (c) { n = c; continue; } }
        while (n) { const sib = last ? n.previousSibling : n.nextSibling; if (sib) { n = sib; break; } const p = n.parentNode; if (!p || p === this.root || p === this.currentNode) return null; n = p; }
      }
      return null;
    }
    firstChild() { return this._first(false); }
    lastChild() { return this._first(true); }
    _sibling(prev) {
      let n = this.currentNode; if (n === this.root) return null;
      for (;;) {
        let sib = prev ? n.previousSibling : n.nextSibling;
        while (sib) {
          n = sib; const r = acceptNode(this, n);
          if (r === 1) return (this.currentNode = n);
          sib = prev ? n.lastChild : n.firstChild;
          if (r === 2 || !sib) sib = prev ? n.previousSibling : n.nextSibling;
        }
        n = n.parentNode;
        if (!n || n === this.root) return null;
        if (acceptNode(this, n) === 1) return null;
      }
    }
    nextSibling() { return this._sibling(false); }
    previousSibling() { return this._sibling(true); }
    nextNode() {
      let n = this.currentNode, r = 1;
      for (;;) {
        while (r !== 2 && n.firstChild) { n = n.firstChild; r = acceptNode(this, n); if (r === 1) return (this.currentNode = n); }
        let sib = null, t = n;
        while (t) { if (t === this.root) return null; sib = t.nextSibling; if (sib) break; t = t.parentNode; }
        if (!sib) return null;
        n = sib; r = acceptNode(this, n); if (r === 1) return (this.currentNode = n);
      }
    }
    previousNode() {
      let n = this.currentNode;
      while (n !== this.root) {
        let sib = n.previousSibling;
        while (sib) { n = sib; let r = acceptNode(this, n); while (r !== 2 && n.lastChild) { n = n.lastChild; r = acceptNode(this, n); } if (r === 1) return (this.currentNode = n); sib = n.previousSibling; }
        if (n === this.root || !n.parentNode) return null;
        n = n.parentNode; if (acceptNode(this, n) === 1) return (this.currentNode = n);
      }
      return null;
    }
  }
  class NodeIterator {
    constructor(root, what, filter) { this.root = root; this.whatToShow = what === undefined ? 0xffffffff : what; this.filter = filter || null; this.referenceNode = root; this._before = true; }
    _order() { const out = []; const walk = (n) => { out.push(n); for (let c = n.firstChild; c; c = c.nextSibling) walk(c); }; walk(this.root); return out; }
    nextNode() {
      const all = this._order(); let i = all.indexOf(this.referenceNode); if (!this._before) i++;
      for (; i < all.length; i++) { if (acceptNode(this, all[i]) === 1) { this.referenceNode = all[i]; this._before = false; return all[i]; } }
      return null;
    }
    previousNode() {
      const all = this._order(); let i = all.indexOf(this.referenceNode); if (this._before) i--;
      for (; i >= 0; i--) { if (acceptNode(this, all[i]) === 1) { this.referenceNode = all[i]; this._before = true; return all[i]; } }
      return null;
    }
    detach() {}
  }
  G.TreeWalker = TreeWalker; G.NodeIterator = NodeIterator;

  // ---------------- Range & Selection ----------------
  const nodeLen = (n) => (n.nodeType === 3 || n.nodeType === 8 || n.nodeType === 4 || n.nodeType === 7 ? n.data.length : n.childNodes.length);
  const indexIn = (n) => { let i = 0; for (let c = n.previousSibling; c; c = c.previousSibling) i++; return i; };
  // -1, 0, 1: where boundary point (a, ao) is relative to (b, bo)
  function cmpPoint(a, ao, b, bo) {
    if (a === b) return ao === bo ? 0 : ao < bo ? -1 : 1;
    const pos = a.compareDocumentPosition ? a.compareDocumentPosition(b) : 0;
    if (pos & 8) { // b contains a... (b is ancestor of a)
      let c = a; while (c.parentNode !== b) c = c.parentNode;
      return indexIn(c) < bo ? -1 : 1;
    }
    if (pos & 16) { // a is ancestor of b
      let c = b; while (c.parentNode !== a) c = c.parentNode;
      return ao <= indexIn(c) ? -1 : 1;
    }
    return pos & 4 ? -1 : 1;
  }
  class AbstractRange {
    get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
  }
  class StaticRange extends AbstractRange {
    constructor(i) { super(); this.startContainer = i.startContainer; this.startOffset = i.startOffset; this.endContainer = i.endContainer; this.endOffset = i.endOffset; }
  }
  class Range extends AbstractRange {
    constructor() { super(); this.startContainer = this.endContainer = G.document; this.startOffset = this.endOffset = 0; }
    get commonAncestorContainer() { let a = this.startContainer; while (a && !(a === this.endContainer || a.contains(this.endContainer))) a = a.parentNode; return a || G.document; }
    setStart(n, o) { this.startContainer = n; this.startOffset = Math.min(o, nodeLen(n)); if (cmpPoint(this.startContainer, this.startOffset, this.endContainer, this.endOffset) > 0 || this.endContainer.getRootNode() !== n.getRootNode()) { this.endContainer = n; this.endOffset = this.startOffset; } }
    setEnd(n, o) { this.endContainer = n; this.endOffset = Math.min(o, nodeLen(n)); if (cmpPoint(this.startContainer, this.startOffset, this.endContainer, this.endOffset) > 0 || this.startContainer.getRootNode() !== n.getRootNode()) { this.startContainer = n; this.startOffset = this.endOffset; } }
    setStartBefore(n) { this.setStart(n.parentNode, indexIn(n)); }
    setStartAfter(n) { this.setStart(n.parentNode, indexIn(n) + 1); }
    setEndBefore(n) { this.setEnd(n.parentNode, indexIn(n)); }
    setEndAfter(n) { this.setEnd(n.parentNode, indexIn(n) + 1); }
    selectNode(n) { const p = n.parentNode, i = indexIn(n); this.startContainer = this.endContainer = p; this.startOffset = i; this.endOffset = i + 1; }
    selectNodeContents(n) { this.startContainer = this.endContainer = n; this.startOffset = 0; this.endOffset = nodeLen(n); }
    collapse(toStart) { if (toStart) { this.endContainer = this.startContainer; this.endOffset = this.startOffset; } else { this.startContainer = this.endContainer; this.startOffset = this.endOffset; } }
    cloneRange() { const r = new Range(); r.startContainer = this.startContainer; r.startOffset = this.startOffset; r.endContainer = this.endContainer; r.endOffset = this.endOffset; return r; }
    compareBoundaryPoints(how, r) {
      const [a, ao] = how === 0 || how === 3 ? [this.startContainer, this.startOffset] : [this.endContainer, this.endOffset];
      const [b, bo] = how === 0 || how === 1 ? [r.startContainer, r.startOffset] : [r.endContainer, r.endOffset];
      return cmpPoint(a, ao, b, bo);
    }
    comparePoint(n, o) { if (cmpPoint(n, o, this.startContainer, this.startOffset) < 0) return -1; if (cmpPoint(n, o, this.endContainer, this.endOffset) > 0) return 1; return 0; }
    isPointInRange(n, o) { try { return this.comparePoint(n, o) === 0; } catch (e) { return false; } }
    intersectsNode(n) { const p = n.parentNode; if (!p) return true; const i = indexIn(n); return cmpPoint(p, i, this.endContainer, this.endOffset) < 0 && cmpPoint(p, i + 1, this.startContainer, this.startOffset) > 0; }
    // the nodes wholly inside the range, outermost first
    _contained() {
      const out = []; const root = this.commonAncestorContainer;
      const walk = (n) => { for (let c = n.firstChild; c; c = c.nextSibling) { const p = c.parentNode, i = indexIn(c); if (cmpPoint(p, i, this.startContainer, this.startOffset) >= 0 && cmpPoint(p, i + 1, this.endContainer, this.endOffset) <= 0) out.push(c); else walk(c); } };
      walk(root); return out;
    }
    _frag(remove) {
      const f = G.document.createDocumentFragment();
      const sc = this.startContainer, ec = this.endContainer, so = this.startOffset, eo = this.endOffset;
      const isText = (n) => n.nodeType === 3 || n.nodeType === 8 || n.nodeType === 4;
      if (sc === ec && isText(sc)) {
        f.appendChild(G.document.createTextNode(sc.data.slice(so, eo)));
        if (remove) { sc.data = sc.data.slice(0, so) + sc.data.slice(eo); this.collapse(true); }
        return f;
      }
      if (isText(sc)) { f.appendChild(G.document.createTextNode(sc.data.slice(so))); }
      for (const n of this._contained()) f.appendChild(remove ? n : n.cloneNode(true));
      if (isText(ec) && ec !== sc) { f.appendChild(G.document.createTextNode(ec.data.slice(0, eo))); }
      if (remove) {
        if (isText(sc)) sc.data = sc.data.slice(0, so);
        if (isText(ec) && ec !== sc) ec.data = ec.data.slice(eo);
        this.collapse(true);
      }
      return f;
    }
    cloneContents() { return this._frag(false); }
    extractContents() { return this._frag(true); }
    deleteContents() { this._frag(true); }
    insertNode(n) {
      const sc = this.startContainer, so = this.startOffset;
      if (sc.nodeType === 3) { const after = sc.splitText(so); sc.parentNode.insertBefore(n, after); }
      else sc.insertBefore(n, sc.childNodes[so] || null);
      if (this.collapsed) this.setEndAfter(n.nodeType === 11 ? sc.childNodes[so] || n : n);
    }
    surroundContents(n) { const f = this.extractContents(); n.appendChild(f); this.insertNode(n); this.selectNode(n); }
    createContextualFragment(html) { const t = G.document.createElement("template"); t.innerHTML = String(html); const f = G.document.createDocumentFragment(); for (const c of t.content ? t.content.childNodes : t.childNodes) f.appendChild(c); return f; }
    getClientRects() {
      const rs = [];
      const sc = this.startContainer;
      if (sc.nodeType === 1 && sc === this.endContainer) { for (let i = this.startOffset; i < this.endOffset; i++) { const c = sc.childNodes[i]; if (c && c.getBoundingClientRect) rs.push(c.getBoundingClientRect()); } }
      else for (const n of [this.startContainer, ...this._contained(), this.endContainer]) { const e = n.nodeType === 1 ? n : n.parentNode; if (e && e.getBoundingClientRect) rs.push(e.getBoundingClientRect()); }
      return rs;
    }
    getBoundingClientRect() {
      const rs = this.getClientRects().filter((r) => r.width || r.height);
      if (!rs.length) { const e = this.startContainer.nodeType === 1 ? this.startContainer : this.startContainer.parentNode; const r = e && e.getBoundingClientRect ? e.getBoundingClientRect() : null; const x = r ? r.left : 0, y = r ? r.top : 0; return { x, y, left: x, top: y, right: x, bottom: y, width: 0, height: r ? r.height : 0 }; }
      const l = Math.min(...rs.map((r) => r.left)), t = Math.min(...rs.map((r) => r.top)), rt = Math.max(...rs.map((r) => r.right)), b = Math.max(...rs.map((r) => r.bottom));
      return { x: l, y: t, left: l, top: t, right: rt, bottom: b, width: rt - l, height: b - t };
    }
    toString() { return this.cloneContents().textContent; }
    detach() {}
  }
  Range.START_TO_START = 0; Range.START_TO_END = 1; Range.END_TO_END = 2; Range.END_TO_START = 3;
  class Selection {
    constructor() { this._r = null; }
    get rangeCount() { return this._r ? 1 : 0; }
    get isCollapsed() { return !this._r || this._r.collapsed; }
    get type() { return !this._r ? "None" : this._r.collapsed ? "Caret" : "Range"; }
    get anchorNode() { return this._r ? this._r.startContainer : null; }
    get anchorOffset() { return this._r ? this._r.startOffset : 0; }
    get focusNode() { return this._r ? this._r.endContainer : null; }
    get focusOffset() { return this._r ? this._r.endOffset : 0; }
    getRangeAt(i) { if (!this._r || i !== 0) throw new DOMException("No range", "IndexSizeError"); return this._r; }
    addRange(r) { this._r = r; }
    removeRange() { this._r = null; }
    removeAllRanges() { this._r = null; }
    empty() { this._r = null; }
    collapse(n, o) { if (!n) { this._r = null; return; } const r = new Range(); r.setStart(n, o || 0); this._r = r; }
    collapseToStart() { if (this._r) this._r.collapse(true); }
    collapseToEnd() { if (this._r) this._r.collapse(false); }
    selectAllChildren(n) { const r = new Range(); r.selectNodeContents(n); this._r = r; }
    setBaseAndExtent(a, ao, f, fo) { const r = new Range(); r.setStart(a, ao); r.setEnd(f, fo); this._r = r; }
    extend(n, o) { if (this._r) this._r.setEnd(n, o); }
    containsNode(n) { return !!this._r && this._r.intersectsNode(n); }
    deleteFromDocument() { if (this._r) this._r.deleteContents(); }
    modify() {}
    toString() { return this._r ? this._r.toString() : ""; }
  }
  const theSelection = new Selection();
  G.Range = Range; G.StaticRange = StaticRange; G.AbstractRange = AbstractRange; G.Selection = Selection;
  G.getSelection = () => theSelection;

  // ---------------- MessageChannel ----------------
  // Messages are delivered as tasks (after the current script and its microtasks).
  class MessagePort extends EventTarget {
    constructor() { super(); this._other = null; this._started = false; this._q = []; this._closed = false; this.onmessage = null; this.onmessageerror = null; }
    postMessage(data, transfer) {
      if (this._closed) return;
      if (transfer && !Array.isArray(transfer)) transfer = transfer.transfer;
      if (this._rid) {
        // the other end lives in another frame's scripts: the browser carries it there
        N.postPort(this._rid, this._rside, frameData(data), JSON.stringify(sendPorts(transfer)));
        return;
      }
      const o = this._other; if (!o) return;
      let copy = data; try { copy = G.structuredClone ? G.structuredClone(data) : data; } catch (e) {}
      const ports = (transfer || []).filter((p) => p instanceof MessagePort);
      G.setTimeout(() => o._deliver(copy, ports), 0);
    }
    _deliver(data, ports) {
      if (this._closed) return;
      const ev = new G.MessageEvent("message", { data, ports: ports || [] }); try { Object.defineProperty(ev, "target", { value: this }); } catch (e) {}
      if (typeof this.onmessage === "function") try { this.onmessage.call(this, ev); } catch (e) { report(e); }
      for (const l of (this.__ml || []).slice()) try { typeof l === "function" ? l.call(this, ev) : l.handleEvent(ev); } catch (e) { report(e); }
    }
    addEventListener(t, fn) { if (t === "message" && fn) (this.__ml || (this.__ml = [])).push(fn); else if (super.addEventListener) super.addEventListener(t, fn); }
    removeEventListener(t, fn) { if (t === "message") this.__ml = (this.__ml || []).filter((f) => f !== fn); else if (super.removeEventListener) super.removeEventListener(t, fn); }
    start() {}
    close() { this._closed = true; }
  }
  class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1; } }
  G.MessageChannel = MessageChannel; G.MessagePort = MessagePort;

  // ---------------- frames ----------------
  // Each frame runs in its own script engine. Messages between them (postMessage,
  // and MessagePorts handed over in one) go through the browser as JSON text.
  // A port whose other end is elsewhere has _rid (the pair's id) and _rside ("a"
  // or "b", its own end); the browser hands its messages to the opposite end.
  const REMOTE_PORTS = new Map();
  function frameData(d) { try { const j = JSON.stringify(d); return j === undefined ? "null" : j; } catch (e) { return "null"; } }
  function sendPorts(transfer) {
    const out = [];
    for (const p of transfer || []) {
      if (!(p instanceof MessagePort)) continue;
      if (p._rid) {
        // a port from elsewhere, passed on again: its new holder answers for it
        REMOTE_PORTS.delete(p._rid + p._rside);
        out.push([p._rid, p._rside]);
      } else {
        const id = N.portId();
        const o = p._other;
        if (o) { o._other = null; o._rid = id; o._rside = "a"; REMOTE_PORTS.set(id + "a", o); }
        out.push([id, "b"]);
      }
      p._closed = true;
      p._other = null;
    }
    return out;
  }
  function takePorts(json) {
    let list = []; try { list = JSON.parse(json || "[]"); } catch (e) {}
    return list.map(([id, side]) => { const p = new MessagePort(); p._rid = id; p._rside = side; REMOTE_PORTS.set(id + side, p); return p; });
  }
  function parseData(json) { try { return JSON.parse(json); } catch (e) { return null; } }
  G.__drift_port = (id, side, json, ports) => {
    const p = REMOTE_PORTS.get(id + side);
    if (p) p._deliver(parseData(json), takePorts(ports));
  };
  // A window in another engine: all a page can do with one is post to it.
  function remoteWindow(post) {
    const w = {
      postMessage(data, a, b) {
        let origin = "*", transfer = b;
        if (a && typeof a === "object") { origin = a.targetOrigin || "/"; transfer = a.transfer; } else if (a !== undefined) origin = String(a);
        post(frameData(data), origin, JSON.stringify(sendPorts(transfer)));
      },
      closed: false, length: 0, focus() {}, blur() {}, close() {},
    };
    w.window = w.self = w.frames = w;
    return w;
  }
  const frameWindows = new Map();
  function frameWindow(id) {
    let w = frameWindows.get(id);
    if (!w) { w = remoteWindow((d, o, p) => N.postFrame(id, d, o, p)); frameWindows.set(id, w); }
    return w;
  }
  const PARENT = N.framed() ? remoteWindow((d, o, p) => N.postParent(d, o, p)) : null;
  G.__drift_message = (json, origin, source, ports) => {
    const src = source === -1 ? PARENT : source === -2 ? G : frameWindow(source);
    const ev = new G.MessageEvent("message", { data: parseData(json), origin, source: src, ports: takePorts(ports) });
    dispatch(WIN, ev);
  };
  class DocumentFragment extends Node {}
  // el.onclick = fn: an IDL handler property must reach Drift's listener registry too,
  // or the engine won't route the event to the page.
  ["click", "dblclick", "mousedown", "mouseup", "mouseover", "mouseout", "mousemove", "mouseenter", "mouseleave", "contextmenu",
   "keydown", "keyup", "keypress", "input", "change", "submit", "focus", "blur", "pointerdown", "pointerup", "wheel", "scroll"].forEach((t) => {
    Object.defineProperty(Node.prototype, "on" + t, {
      configurable: true,
      get() { return this["__on" + t] || null; },
      set(f) { this["__on" + t] = typeof f === "function" ? f : null; if (f && this.__id !== undefined) N.listen(this.__id, t); },
    });
  });

  class ClassList {
    constructor(el) { this.el = el; }
    _get() { return (this.el.getAttribute("class") || "").split(/\s+/).filter(Boolean); }
    _set(a) { this.el.setAttribute("class", a.join(" ")); }
    get length() { return this._get().length; }
    item(i) { return this._get()[i] || null; }
    contains(c) { return this._get().includes(c); }
    add(...cs) { const a = this._get(); cs.forEach((c) => { if (!a.includes(c)) a.push(c); }); this._set(a); }
    remove(...cs) { this._set(this._get().filter((c) => !cs.includes(c))); }
    toggle(c, force) {
      const has = this.contains(c);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.add(c);
      if (!want && has) this.remove(c);
      return want;
    }
    replace(a, b) { if (!this.contains(a)) return false; this._set(this._get().map((c) => (c === a ? b : c))); return true; }
    forEach(f) { this._get().forEach(f); }
    toString() { return this._get().join(" "); }
    [Symbol.iterator]() { return this._get()[Symbol.iterator](); }
  }

  const camel = (p) => p.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const kebab = (p) => p.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
  function parseStyle(s) {
    const m = new Map();
    (s || "").split(";").forEach((d) => {
      const i = d.indexOf(":");
      if (i > 0) m.set(d.slice(0, i).trim().toLowerCase(), d.slice(i + 1).trim());
    });
    return m;
  }
  function styleProxy(el) {
    const target = {
      setProperty(p, v) { const m = parseStyle(el.getAttribute("style")); if (v === null || v === "") m.delete(p); else m.set(p, String(v)); el.setAttribute("style", [...m].map(([k, v]) => k + ": " + v).join("; ")); },
      getPropertyValue(p) { return parseStyle(el.getAttribute("style")).get(p) || ""; },
      removeProperty(p) { const v = this.getPropertyValue(p); this.setProperty(p, ""); return v; },
    };
    return new Proxy(target, {
      get(t, k) {
        if (k in t) return t[k];
        if (k === "cssText") return el.getAttribute("style") || "";
        if (typeof k !== "string") return undefined;
        return t.getPropertyValue(kebab(k));
      },
      set(t, k, v) {
        if (k === "cssText") { el.setAttribute("style", String(v)); return true; }
        t.setProperty(kebab(String(k)), v);
        return true;
      },
    });
  }

  class Element extends Node {
    get tagName() { return N.tag(this.__id).toUpperCase(); }
    get localName() { return N.tag(this.__id); }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", v); }
    get classList() { return this.__cl || Object.defineProperty(this, "__cl", { value: new ClassList(this) }).__cl; }
    get style() { return this.__st || Object.defineProperty(this, "__st", { value: styleProxy(this) }).__st; }
    set style(v) { this.setAttribute("style", v == null ? "" : String(v)); }
    get dataset() {
      const el = this;
      return new Proxy({}, {
        get(_, k) { return typeof k === "string" ? el.getAttribute("data-" + kebab(k)) ?? undefined : undefined; },
        set(_, k, v) { el.setAttribute("data-" + kebab(String(k)), String(v)); return true; },
        has(_, k) { return el.hasAttribute("data-" + kebab(String(k))); },
      });
    }
    get namespaceURI() { if (N.ntype(this.__id) !== 1) return null; const ns = ELEMENT_NS.get(this.__id); if (ns) return ns; const t = N.tag(this.__id); return t === "svg" || (this.parentNode && this.parentNode.namespaceURI === "http://www.w3.org/2000/svg" && t !== "foreignobject") ? "http://www.w3.org/2000/svg" : t === "math" ? "http://www.w3.org/1998/Math/MathML" : "http://www.w3.org/1999/xhtml"; }
    get attributes() {
      // a NamedNodeMap: by index and by name
      const a = N.attrs(this.__id); const out = []; const el = this;
      for (let i = 0; i < a.length; i += 2) {
        const at = { name: a[i], localName: a[i], value: a[i + 1], nodeName: a[i], nodeValue: a[i + 1], nodeType: 2, specified: true, ownerElement: el, namespaceURI: null, prefix: null };
        out.push(at);
        if (!(a[i] in out)) out[a[i]] = at;
      }
      out.getNamedItem = (n) => out.find((x) => x.name === String(n).toLowerCase()) || null;
      out.item = (i) => out[i] || null;
      out.removeNamedItem = (n) => { const x = out.getNamedItem(n); el.removeAttribute(n); return x; };
      out.setNamedItem = (at) => { el.setAttribute(at.name, at.value); return null; };
      return out;
    }
    getAttribute(n) { return N.getA(this.__id, String(n).toLowerCase()); }
    setAttribute(n, v) {
      n = String(n).toLowerCase(); v = String(v);
      const old = ceDone.has(this) || moOn() ? N.getA(this.__id, n) : null;
      N.setA(this.__id, n, v);
      moAttr(this, n, old);
      if (ceDone.has(this)) ceAttr(this, n, old ?? null, v);
      if (n === "src" && N.tag(this.__id) === "script" && N.connected(this.__id)) startScript(this);
    }
    removeAttribute(n) {
      n = String(n).toLowerCase();
      const old = ceDone.has(this) || moOn() ? N.getA(this.__id, n) : null;
      N.remA(this.__id, n);
      if (old !== null && old !== undefined) moAttr(this, n, old);
      if (ceDone.has(this) && old !== null && old !== undefined) ceAttr(this, n, old, null);
    }
    hasAttribute(n) { return N.getA(this.__id, String(n).toLowerCase()) !== null; }
    toggleAttribute(n, f) { const h = this.hasAttribute(n); const w = f === undefined ? !h : !!f; if (w) this.setAttribute(n, ""); else this.removeAttribute(n); return w; }
    getAttributeNames() { return this.attributes.map((a) => a.name); }
    hasAttributes() { return N.attrs(this.__id).length > 0; }
    getAttributeNS(ns, n) { return this.getAttribute(String(n).replace(/^[^:]*:/, "")); }
    setAttributeNS(ns, n, v) { this.setAttribute(String(n).replace(/^xmlns:/, "xmlns:").replace(/^(xlink|xml):/, "$1:"), v); }
    hasAttributeNS(ns, n) { return this.hasAttribute(n); }
    removeAttributeNS(ns, n) { this.removeAttribute(n); }
    getAttributeNode(n) { return this.attributes.getNamedItem(n); }
    getAttributeNodeNS(ns, n) { return this.attributes.getNamedItem(n); }
    setAttributeNode(a) { const old = this.getAttributeNode(a.name); this.setAttribute(a.name, a.value); return old; }
    removeAttributeNode(a) { this.removeAttribute(a.name); return a; }
    webkitMatchesSelector(s) { return this.matches(s); }
    getElementsByTagNameNS(ns, t) { return this.getElementsByTagName(t); }
    get assignedSlot() { return null; }
    scrollBy(x, y) { const o = typeof x === "object" && x ? x : { left: x, top: y }; this.scrollTo((this.scrollLeft || 0) + (+o.left || 0), (this.scrollTop || 0) + (+o.top || 0)); }
    setPointerCapture(id) { (this.__cap || (this.__cap = new Set())).add(id); }
    releasePointerCapture(id) { if (this.__cap) this.__cap.delete(id); }
    hasPointerCapture(id) { return !!this.__cap && this.__cap.has(id); }
    checkVisibility() { const r = this.getBoundingClientRect(); return r.width > 0 || r.height > 0; }
    computedStyleMap() { const cs = G.getComputedStyle(this); return { get: (p) => { const v = cs.getPropertyValue(p); return v ? { value: v, toString: () => v } : null; }, has: (p) => !!cs.getPropertyValue(p) }; }
    get children() { return list(N.kids(this.__id).filter((i) => N.ntype(i) === 1)); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.children[0] || null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get nextElementSibling() { return sib(this, 1, true); }
    get previousElementSibling() { return sib(this, -1, true); }
    get innerHTML() { return N.html(this.__id, false); }
    set innerHTML(v) { const gone = moOn() ? this.childNodes : null; const olds = CE.size && N.connected(this.__id) ? this.childNodes : null; N.setHtml(this.__id, String(v)); if (olds) olds.forEach(ceRemoved); if (gone) moList(this, this.childNodes, gone, null, null); markInert(this); if (CE.size) this.childNodes.forEach(ceInserted); }
    get outerHTML() { return N.html(this.__id, true); }
    set outerHTML(v) { const t = G.document.createElement("template"); t.innerHTML = v; const p = this.parentNode; if (p) { t.childNodes.forEach((c) => p.insertBefore(c, this)); this.remove(); } }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get hidden() { return this.hasAttribute("hidden"); }
    set hidden(v) { this.toggleAttribute("hidden", !!v); }
    get title() { return this.getAttribute("title") || ""; }
    set title(v) { this.setAttribute("title", v); }
    insertAdjacentHTML(pos, html) {
      const t = G.document.createElement("div"); t.innerHTML = html; const kids = t.childNodes;
      const p = this.parentNode;
      switch (String(pos).toLowerCase()) {
        case "beforebegin": kids.forEach((c) => p && p.insertBefore(c, this)); break;
        case "afterbegin": { const f = this.firstChild; kids.forEach((c) => this.insertBefore(c, f)); break; }
        case "beforeend": kids.forEach((c) => this.appendChild(c)); break;
        case "afterend": { const n = this.nextSibling; kids.forEach((c) => p && p.insertBefore(c, n)); break; }
      }
    }
    insertAdjacentElement(pos, el) { const p = this.parentNode; switch (String(pos).toLowerCase()) { case "beforebegin": p && p.insertBefore(el, this); break; case "afterbegin": this.insertBefore(el, this.firstChild); break; case "beforeend": this.appendChild(el); break; case "afterend": p && p.insertBefore(el, this.nextSibling); break; } return el; }
    insertAdjacentText(pos, t) { this.insertAdjacentElement(pos, G.document.createTextNode(t)); }
    append(...ns) { ns.forEach((n) => this.appendChild(typeof n === "string" ? G.document.createTextNode(n) : n)); }
    prepend(...ns) { const f = this.firstChild; ns.forEach((n) => this.insertBefore(typeof n === "string" ? G.document.createTextNode(n) : n, f)); }
    before(...ns) { const p = this.parentNode; if (p) ns.forEach((n) => p.insertBefore(typeof n === "string" ? G.document.createTextNode(n) : n, this)); }
    after(...ns) { const p = this.parentNode; const nx = this.nextSibling; if (p) ns.forEach((n) => p.insertBefore(typeof n === "string" ? G.document.createTextNode(n) : n, nx)); }
    replaceWith(...ns) { this.before(...ns); this.remove(); }
    replaceChildren(...ns) { this.textContent = ""; this.append(...ns); }
    querySelector(s) { if (this.__id === undefined) return qsWalk(this, String(s), false); return wrap(N.qs(this.__id, String(s))); }
    querySelectorAll(s) { if (this.__id === undefined) return qsWalk(this, String(s), true); return list(N.qsa(this.__id, String(s))); }
    getElementsByTagName(t) { return this.querySelectorAll(t === "*" ? "*" : t); }
    getElementsByClassName(c) { return this.querySelectorAll(String(c).trim().split(/\s+/).map((x) => "." + x).join("")); }
    matches(s) { return N.matches(this.__id, String(s)); }
    closest(s) { let e = this; while (e && e.nodeType === 1) { if (e.matches(s)) return e; e = e.parentNode; } return null; }
    getBoundingClientRect() { const r = N.rect(this.__id); return { x: r[0], y: r[1], left: r[0], top: r[1], width: r[2], height: r[3], right: r[0] + r[2], bottom: r[1] + r[3] }; }
    getClientRects() { return [this.getBoundingClientRect()]; }
    get offsetWidth() { return N.rect(this.__id)[2]; }
    get offsetHeight() { return N.rect(this.__id)[3]; }
    get offsetLeft() { return N.rect(this.__id)[0]; }
    get offsetTop() { return N.rect(this.__id)[1]; }
    get clientWidth() { return this.offsetWidth; }
    get clientHeight() { return this.offsetHeight; }
    get scrollWidth() { return this.offsetWidth; }
    get scrollHeight() { return this.offsetHeight; }
    get scrollTop() { return 0; }
    set scrollTop(v) {}
    get scrollLeft() { return 0; }
    set scrollLeft(v) {}
    scrollIntoView() { N.scrollTo(this.__id); }
    scrollTo() {}
    focus() { N.focus(this.__id); }
    blur() {}
    click() { dispatch(this.__id, new MouseEvent("click", { bubbles: true, cancelable: true })); }
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, onfinish: null }; }
    getAnimations() { return []; }
  }

  class HTMLElement extends Element {
    constructor() {
      super();
      // upgrading an element that is already in the DOM: become that object
      if (ceTarget) { const w = ceTarget; ceTarget = null; Object.setPrototypeOf(w, new.target.prototype); return w; }
      const name = CE_BY_CLASS.get(new.target);
      if (!name) throw new TypeError("Illegal constructor");
      const id = N.create(name);
      Object.defineProperty(this, "__id", { value: id });
      wrappers.set(id, this);
      ceDone.add(this);
    }
    attachInternals() { const el = this; return { setFormValue() {}, setValidity() {}, checkValidity: () => true, reportValidity: () => true, states: new Set(), form: null, labels: [], get shadowRoot() { return el.shadowRoot; } }; }
  }

  // form controls: value lives in Drift's form state
  class HTMLInputElement extends HTMLElement {
    get value() { return N.val(this.__id); }
    set value(v) { N.setVal(this.__id, v == null ? "" : String(v)); }
    get checked() { return N.checked(this.__id); }
    set checked(v) { N.setChecked(this.__id, !!v); }
    get type() { return (this.getAttribute("type") || "text").toLowerCase(); }
    set type(v) { this.setAttribute("type", v); }
    get name() { return this.getAttribute("name") || ""; }
    get disabled() { return this.hasAttribute("disabled"); }
    set disabled(v) { this.toggleAttribute("disabled", !!v); }
    get placeholder() { return this.getAttribute("placeholder") || ""; }
    set placeholder(v) { this.setAttribute("placeholder", v); }
    get form() { return this.closest("form"); }
    select() {}
    setSelectionRange() {}
    checkValidity() { return true; }
    reportValidity() { return true; }
    setCustomValidity() {}
  }
  class HTMLFormElement extends HTMLElement {
    get elements() { return this.querySelectorAll("input, select, textarea, button"); }
    get action() { return this.getAttribute("action") || G.location.href; }
    get method() { return (this.getAttribute("method") || "get").toLowerCase(); }
    submit() { N.submit(this.__id); }
    requestSubmit() { if (dispatch(this.__id, new Event("submit", { bubbles: true, cancelable: true }))) N.submit(this.__id); }
    reset() {}
    checkValidity() { return true; }
  }
  class HTMLAnchorElement extends HTMLElement {
    get href() { const h = this.getAttribute("href"); return h == null ? "" : N.resolve(h); }
    set href(v) { this.setAttribute("href", v); }
    __u() { try { return new URL(this.href); } catch (e) { return null; } }
    get protocol() { const u = this.__u(); return u ? u.protocol : ":"; }
    get host() { const u = this.__u(); return u ? u.host : ""; }
    get hostname() { const u = this.__u(); return u ? u.hostname : ""; }
    get port() { const u = this.__u(); return u ? u.port : ""; }
    get pathname() { const u = this.__u(); return u ? u.pathname : ""; }
    get search() { const u = this.__u(); return u ? u.search : ""; }
    get hash() { const u = this.__u(); return u ? u.hash : ""; }
    get origin() { const u = this.__u(); return u ? u.origin : ""; }
    get rel() { return this.getAttribute("rel") || ""; }
    set rel(v) { this.setAttribute("rel", v); }
    get target() { return this.getAttribute("target") || ""; }
    toString() { return this.href; }
  }
  class HTMLLinkElement extends HTMLAnchorElement {
    get as() { return this.getAttribute("as") || ""; }
    get media() { return this.getAttribute("media") || ""; }
    get sheet() { return null; }
    toString() { return "[object HTMLLinkElement]"; }
  }
  class HTMLSrcElement extends HTMLElement {
    get src() { const h = this.getAttribute("src"); return h == null ? "" : N.resolve(h); }
    set src(v) { this.setAttribute("src", v); }
  }
  class HTMLScriptElement extends HTMLSrcElement {
    get type() { return this.getAttribute("type") || ""; }
    set type(v) { this.setAttribute("type", v); }
    get async() { return this.hasAttribute("async"); }
    set async(v) { v ? this.setAttribute("async", "") : this.removeAttribute("async"); }
    get defer() { return this.hasAttribute("defer"); }
    get text() { return this.textContent; }
    set text(v) { this.textContent = v; }
    static supports(t) { return t === "classic" || t === "module" || t === "importmap"; }
  }
  class HTMLImageElement extends HTMLElement {
    get src() { const h = this.getAttribute("src"); return h == null ? "" : N.resolve(h); }
    set src(v) { this.setAttribute("src", v); }
    get complete() { return true; }
    get naturalWidth() { return this.offsetWidth; }
    get naturalHeight() { return this.offsetHeight; }
    decode() { return Promise.resolve(); }
  }
  class HTMLTemplateElement extends HTMLElement {
    // the template's content lives in its own inert fragment, made once and kept, so
    // changes to it stick (Polymer and Lit annotate it, then stamp clones of it)
    get content() {
      let f = TEMPLATE_CONTENT.get(this);
      if (!f) { templatesUsed = true; f = G.document.createDocumentFragment(); TEMPLATE_CONTENT.set(this, f); for (const c of [...this.childNodes]) f.appendChild(c); }
      return f;
    }
    get innerHTML() { const d = G.document.createElement("div"); for (const c of this.content.childNodes) d.appendChild(c.cloneNode(true)); return d.innerHTML; }
    set innerHTML(v) { const d = G.document.createElement("div"); d.innerHTML = v; const f = this.content; while (f.firstChild) f.removeChild(f.firstChild); for (const c of [...d.childNodes]) f.appendChild(c); }
  }
  class HTMLCanvasElement extends HTMLElement {
    getContext() { return null; }
    toDataURL() { return ""; }
  }
  class HTMLSelectElement extends HTMLInputElement {
    get options() { return this.querySelectorAll("option"); }
    get selectedIndex() { const v = this.value; return this.options.findIndex((o) => (o.getAttribute("value") ?? o.textContent) === v); }
  }
  // the rest of the element interfaces, so `instanceof` checks and tag-specific
  // properties work (a class per interface; the name shows in toString)
  const mk = (name, base, body) => { const C = { [name]: class extends base {} }[name]; if (body) Object.defineProperties(C.prototype, Object.getOwnPropertyDescriptors(body)); return C; };
  const strAttr = (a) => ({ get() { return this.getAttribute(a) || ""; }, set(v) { this.setAttribute(a, v); }, configurable: true });
  const boolAttr = (a) => ({ get() { return this.hasAttribute(a); }, set(v) { this.toggleAttribute(a, !!v); }, configurable: true });
  const withProps = (C, props) => { for (const k in props) Object.defineProperty(C.prototype, k, props[k]); return C; };
  const HTMLButtonElement = mk("HTMLButtonElement", HTMLInputElement);
  withProps(HTMLButtonElement, { type: { get() { return (this.getAttribute("type") || "submit").toLowerCase(); }, set(v) { this.setAttribute("type", v); }, configurable: true } });
  const HTMLTextAreaElement = mk("HTMLTextAreaElement", HTMLInputElement);
  withProps(HTMLTextAreaElement, { type: { get() { return "textarea"; }, configurable: true } });
  const HTMLOptionElement = withProps(mk("HTMLOptionElement", HTMLElement), { value: { get() { return this.getAttribute("value") ?? this.textContent; }, set(v) { this.setAttribute("value", v); }, configurable: true }, text: { get() { return this.textContent; }, configurable: true }, selected: boolAttr("selected"), disabled: boolAttr("disabled") });
  const HTMLMetaElement = withProps(mk("HTMLMetaElement", HTMLElement), { content: strAttr("content"), name: strAttr("name"), httpEquiv: strAttr("http-equiv") });
  const HTMLMediaElement = mk("HTMLMediaElement", HTMLSrcElement, {
    play() { return Promise.reject(new G.DOMException("media playback isn't supported", "NotSupportedError")); }, pause() {}, load() {}, canPlayType() { return ""; },
    get paused() { return true; }, get currentTime() { return 0; }, set currentTime(v) {}, get duration() { return NaN; }, get readyState() { return 0; }, get volume() { return 1; }, set volume(v) {},
  });
  withProps(HTMLMediaElement, { muted: boolAttr("muted"), autoplay: boolAttr("autoplay"), loop: boolAttr("loop"), controls: boolAttr("controls") });
  const HTMLVideoElement = mk("HTMLVideoElement", HTMLMediaElement);
  const HTMLAudioElement = mk("HTMLAudioElement", HTMLMediaElement);
  const HTMLIFrameElement = mk("HTMLIFrameElement", HTMLSrcElement, { get contentWindow() { return this.isConnected ? frameWindow(this.__id) : null; }, get contentDocument() { return null; } });
  const HTMLDetailsElement = withProps(mk("HTMLDetailsElement", HTMLElement), { open: boolAttr("open") });
  const HTMLDialogElement = mk("HTMLDialogElement", HTMLElement, {
    show() { this.setAttribute("open", ""); }, showModal() { this.setAttribute("open", ""); },
    close(v) { if (v !== undefined) this.returnValue = String(v); this.removeAttribute("open"); dispatch(this.__id, new Event("close")); },
  });
  withProps(HTMLDialogElement, { open: boolAttr("open") });
  const HTMLLabelElement = withProps(mk("HTMLLabelElement", HTMLElement), { htmlFor: strAttr("for") });
  withProps(HTMLLabelElement, { control: { get() { const f = this.getAttribute("for"); return f ? G.document.getElementById(f) : this.querySelector("input, select, textarea, button"); }, configurable: true } });
  const HTMLStyleElement = withProps(mk("HTMLStyleElement", HTMLElement), { media: strAttr("media"), sheet: { get() { return null; }, configurable: true } });
  const HTMLUnknownElement = mk("HTMLUnknownElement", HTMLElement);
  const SVGElement = mk("SVGElement", Element);
  const SVGSVGElement = mk("SVGSVGElement", SVGElement);
  const SVGGraphicsElement = mk("SVGGraphicsElement", SVGElement);
  const simple = {
    div: "HTMLDivElement", span: "HTMLSpanElement", p: "HTMLParagraphElement", ul: "HTMLUListElement", ol: "HTMLOListElement", li: "HTMLLIElement",
    h1: "HTMLHeadingElement", h2: "HTMLHeadingElement", h3: "HTMLHeadingElement", h4: "HTMLHeadingElement", h5: "HTMLHeadingElement", h6: "HTMLHeadingElement",
    body: "HTMLBodyElement", html: "HTMLHtmlElement", head: "HTMLHeadElement", title: "HTMLTitleElement", br: "HTMLBRElement", hr: "HTMLHRElement", pre: "HTMLPreElement",
    table: "HTMLTableElement", tr: "HTMLTableRowElement", td: "HTMLTableCellElement", th: "HTMLTableCellElement", tbody: "HTMLTableSectionElement", thead: "HTMLTableSectionElement", tfoot: "HTMLTableSectionElement",
    fieldset: "HTMLFieldSetElement", legend: "HTMLLegendElement", picture: "HTMLPictureElement", slot: "HTMLSlotElement", output: "HTMLOutputElement", progress: "HTMLProgressElement",
    dl: "HTMLDListElement", menu: "HTMLMenuElement", noscript: "HTMLElement", nav: "HTMLElement", section: "HTMLElement", main: "HTMLElement", header: "HTMLElement", footer: "HTMLElement",
  };
  const ELEMENT_CLASSES = { HTMLButtonElement, HTMLTextAreaElement, HTMLOptionElement, HTMLMetaElement, HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLIFrameElement, HTMLDetailsElement, HTMLDialogElement, HTMLLabelElement, HTMLStyleElement, HTMLUnknownElement, SVGElement, SVGSVGElement, SVGGraphicsElement };
  const PROTOS = {
    input: HTMLInputElement, textarea: HTMLTextAreaElement, select: HTMLSelectElement, button: HTMLButtonElement, option: HTMLOptionElement,
    form: HTMLFormElement, a: HTMLAnchorElement, area: HTMLAnchorElement, link: HTMLLinkElement, base: HTMLAnchorElement, script: HTMLScriptElement,
    iframe: HTMLIFrameElement, video: HTMLVideoElement, audio: HTMLAudioElement, source: HTMLSrcElement, embed: HTMLSrcElement, track: HTMLSrcElement,
    img: HTMLImageElement, template: HTMLTemplateElement, canvas: HTMLCanvasElement, meta: HTMLMetaElement, details: HTMLDetailsElement, dialog: HTMLDialogElement,
    label: HTMLLabelElement, style: HTMLStyleElement, svg: SVGSVGElement,
  };
  for (const [tag, name] of Object.entries(simple)) {
    if (name === "HTMLElement") continue;
    if (!ELEMENT_CLASSES[name]) ELEMENT_CLASSES[name] = mk(name, HTMLElement);
    PROTOS[tag] = ELEMENT_CLASSES[name];
  }
  // fragments (and template contents) are parent nodes too: give them the query and
  // child-list methods elements have
  for (const k of ["querySelector", "querySelectorAll", "children", "firstElementChild", "lastElementChild", "childElementCount", "append", "prepend", "replaceChildren", "getElementsByTagName", "getElementsByClassName", "innerHTML"]) {
    const d = Object.getOwnPropertyDescriptor(Element.prototype, k);
    if (d && !Object.getOwnPropertyDescriptor(DocumentFragment.prototype, k)) Object.defineProperty(DocumentFragment.prototype, k, d);
  }
  DocumentFragment.prototype.getElementById = function (id) { return this.querySelector("#" + G.CSS.escape(String(id))); };
  // SVG children (path, g, circle...) are SVG elements too
  for (const t of ["path", "g", "circle", "rect", "line", "polyline", "polygon", "ellipse", "use", "defs", "symbol", "clippath", "lineargradient", "radialgradient", "stop", "mask", "text", "tspan", "foreignobject", "image"]) if (!PROTOS[t]) PROTOS[t] = SVGGraphicsElement;
  // getComputedStyle: inline style first, then what Drift's layout computed
  const CS_PROPS = ["display", "position", "visibility", "opacity", "color", "background-color", "font-size", "font-weight", "font-style", "overflow", "box-sizing", "border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "line-height", "flex-direction"];
  const camel = (p) => p.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const kebab = (p) => p.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
  function computedStyle(el) {
    const id = el && el.__id;
    const inline = (el && el.style) || {};
    const get = (p) => {
      const k = kebab(String(p));
      const own = inline[camel(k)];
      if (own !== undefined && own !== "" && typeof own !== "function") return String(own);
      return id === undefined ? "" : N.cstyle(id, k);
    };
    const target = { getPropertyValue: get, getPropertyPriority: () => "", item: (i) => CS_PROPS[i] || "", length: CS_PROPS.length, cssText: "" };
    return new Proxy(target, {
      get(t, p) { if (typeof p !== "string" || p in t) return t[p]; return get(p); },
      set() { return true; },
    });
  }

  // document.implementation: jQuery needs createHTMLDocument to start up
  const implementation = {
    hasFeature: () => true,
    createHTMLDocument(title) {
      const d = G.document;
      const html = d.createElement("html"), head = d.createElement("head"), body = d.createElement("body");
      html.appendChild(head);
      html.appendChild(body);
      if (title !== undefined) { const t = d.createElement("title"); t.textContent = String(title); head.appendChild(t); }
      return detachedDoc(html, head, body);
    },
    createDocument() { const d = G.document; const html = d.createElement("html"); return detachedDoc(html, null, null); },
    createDocumentType: (name, publicId, systemId) => ({ nodeType: 10, name, publicId, systemId, nodeName: name }),
  };
  function detachedDoc(html, head, body) {
    const doc = Object.create(Document.prototype);
    const own = { documentElement: html, head, body, nodeType: 9, nodeName: "#document", readyState: "complete", defaultView: null, location: null, cookie: "" };
    for (const k in own) Object.defineProperty(doc, k, { value: own[k], writable: true, configurable: true });
    Object.defineProperty(doc, "__id", { value: html.__id });
    doc.querySelector = (s) => html.querySelector(s);
    doc.querySelectorAll = (s) => html.querySelectorAll(s);
    doc.getElementById = (i) => html.querySelector("#" + CSS.escape(String(i)));
    doc.getElementsByTagName = (t) => html.querySelectorAll(t);
    doc.getElementsByClassName = (c) => html.getElementsByClassName(c);
    doc.write = (...h) => { if (body) body.insertAdjacentHTML("beforeend", h.join("")); };
    doc.open = doc.close = () => {};
    return doc;
  }

  function elementProto(tag) { return (PROTOS[tag] || HTMLElement).prototype; }

  class Document extends Node {
    get documentElement() { return wrap(N.docEl()); }
    get head() { return wrap(N.byTag("head")); }
    get body() { return wrap(N.byTag("body")); }
    get title() { return N.title(); }
    set title(v) { N.setTitle(String(v)); }
    get readyState() { return N.ready(); }
    get URL() { return G.location.href; }
    get documentURI() { return G.location.href; }
    get baseURI() { const b = this.querySelector("base[href]"); return b ? new URL(b.getAttribute("href"), G.location.href).href : G.location.href; }
    get referrer() { return ""; }
    get cookie() { return N.cookie(); }
    set cookie(v) { N.setCookie(String(v)); }
    get defaultView() { return G; }
    get implementation() { return implementation; }
    get visibilityState() { return "visible"; }
    get hidden() { return false; }
    get activeElement() { return wrap(N.focused()) || this.body; }
    get currentScript() { return wrap(N.currentScript()); }
    get forms() { return this.querySelectorAll("form"); }
    get images() { return this.querySelectorAll("img"); }
    get links() { return this.querySelectorAll("a[href]"); }
    get scripts() { return this.querySelectorAll("script"); }
    get characterSet() { return "UTF-8"; }
    get compatMode() { return "CSS1Compat"; }
    get fonts() { return { ready: Promise.resolve(), load: () => Promise.resolve([]), check: () => true, add() {} }; }
    createElement(t) { return wrap(N.create(String(t).toLowerCase())); }
    createElementNS(ns, t) { const e = this.createElement(String(t).replace(/^[^:]*:/, "")); if (ns) ELEMENT_NS.set(e.__id, String(ns)); return e; }
    createTextNode(s) { return wrap(N.createText(String(s))); }
    createComment(s) { return wrap(N.createComment(s === undefined ? "" : String(s))); }
    createDocumentFragment() { const f = Object.create(DocumentFragment.prototype); Object.defineProperty(f, "__id", { value: N.create("#fragment") }); wrappers.set(f.__id, f); return f; }
    createEvent(kind) { const k = String(kind || "").toLowerCase(); return k === "customevent" ? new CustomEvent("") : k.startsWith("message") ? new G.MessageEvent("") : new Event(""); }
    importNode(n, deep) { return n.cloneNode(!!deep); }
    createAttribute(n) { return { name: String(n).toLowerCase(), localName: String(n).toLowerCase(), value: "", nodeType: 2, specified: true, ownerElement: null, namespaceURI: null, prefix: null }; }
    createAttributeNS(ns, n) { return this.createAttribute(n); }
    elementsFromPoint(x, y) { const out = []; for (let e = this.elementFromPoint(x, y); e; e = e.parentElement) out.push(e); return out; }
    caretRangeFromPoint(x, y) { const e = this.elementFromPoint(x, y); if (!e) return null; const r = new Range(); r.setStart(e, 0); return r; }
    queryCommandSupported() { return false; }
    queryCommandEnabled() { return false; }
    get styleSheets() { return [...this.querySelectorAll('style, link[rel~="stylesheet"]')].map((n) => n.sheet || { ownerNode: n, cssRules: [], href: n.href || null, disabled: false }); }
    get scrollingElement() { return this.documentElement; }
    get dir() { return this.documentElement.getAttribute("dir") || ""; }
    set dir(v) { this.documentElement.setAttribute("dir", v); }
    get designMode() { return "off"; }
    set designMode(v) {}
    get lastModified() { const d = new Date(); const p = (n) => String(n).padStart(2, "0"); return `${p(d.getMonth() + 1)}/${p(d.getDate())}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`; }
    get contentType() { return "text/html"; }
    get doctype() { return { nodeType: 10, name: "html", publicId: "", systemId: "", nodeName: "html" }; }
    getAnimations() { return []; }
    adoptNode(n) { if (n.parentNode) n.parentNode.removeChild(n); return n; }
    getSelection() { return G.getSelection(); }
    createRange() { const r = new Range(); r.setStart(G.document, 0); return r; }
    createTreeWalker(root, what, filter) { return new TreeWalker(root, what, filter); }
    createNodeIterator(root, what, filter) { return new NodeIterator(root, what, filter); }
    getElementById(i) { return wrap(N.byId(String(i))); }
    querySelector(s) { return wrap(N.qs(0, String(s))); }
    querySelectorAll(s) { return list(N.qsa(0, String(s))); }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName(c) { return this.documentElement.getElementsByClassName(c); }
    getElementsByName(n) { return this.querySelectorAll('[name="' + n + '"]'); }
    hasFocus() { return true; }
    write(...s) { N.write(s.join("")); }
    writeln(...s) { N.write(s.join("") + "\n"); }
    open() { return this; }
    close() {}
    execCommand() { return false; }
    elementFromPoint() { return this.body; }
  }

  // ---------------- events ----------------
  class Event {
    constructor(type, init) {
      init = init || {};
      this.type = type; this.bubbles = !!init.bubbles; this.cancelable = !!init.cancelable; this.composed = !!init.composed;
      this.defaultPrevented = false; this.target = null; this.currentTarget = null; this.eventPhase = 0;
      this.timeStamp = N.now(); this.isTrusted = false; this.__stop = false; this.__stopNow = false; this.detail = init.detail;
    }
    preventDefault() { if (this.cancelable !== false) this.defaultPrevented = true; }
    stopPropagation() { this.__stop = true; }
    stopImmediatePropagation() { this.__stop = true; this.__stopNow = true; }
    composedPath() { return this.__path || []; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(v) { if (!v) this.preventDefault(); }
    initEvent(t, b, c) { this.type = t; this.bubbles = b; this.cancelable = c; }
  }
  G.ErrorEvent = class ErrorEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.message = i.message || ""; this.filename = i.filename || ""; this.lineno = i.lineno || 0; this.colno = i.colno || 0; this.error = i.error ?? null; } };
  G.MessageEvent = class MessageEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.data = i.data; this.origin = i.origin || ""; this.lastEventId = i.lastEventId || ""; this.source = i.source || null; this.ports = i.ports || []; } };
  // structured clone: plain data, Dates, RegExps, Maps, Sets, typed arrays, cycles
  G.structuredClone = function structuredClone(v) {
    const seen = new Map();
    const c = (x) => {
      if (x === null || typeof x !== "object") { if (typeof x === "function" || typeof x === "symbol") throw new DOMException("could not be cloned", "DataCloneError"); return x; }
      if (seen.has(x)) return seen.get(x);
      let o;
      if (x instanceof Date) o = new Date(x.getTime());
      else if (x instanceof RegExp) o = new RegExp(x.source, x.flags);
      else if (x instanceof ArrayBuffer) o = x.slice(0);
      else if (ArrayBuffer.isView(x)) o = new x.constructor(x);
      else if (x instanceof Map) { o = new Map(); seen.set(x, o); x.forEach((val, k) => o.set(c(k), c(val))); return o; }
      else if (x instanceof Set) { o = new Set(); seen.set(x, o); x.forEach((val) => o.add(c(val))); return o; }
      else if (Array.isArray(x)) { o = []; seen.set(x, o); x.forEach((val, k) => { o[k] = c(val); }); return o; }
      else if (x instanceof Error) { o = new x.constructor(x.message); seen.set(x, o); return o; }
      else { o = {}; seen.set(x, o); for (const k of Object.keys(x)) o[k] = c(x[k]); return o; }
      seen.set(x, o); return o;
    };
    return c(v);
  };

  class UIEvent extends Event { constructor(t, i) { super(t, i); i = i || {}; this.view = G; this.which = i.which || 0; } }
  class MouseEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.clientX = i.clientX || 0; this.clientY = i.clientY || 0; this.pageX = this.clientX; this.pageY = this.clientY; this.offsetX = this.clientX; this.offsetY = this.clientY; this.screenX = this.clientX; this.screenY = this.clientY; this.button = i.button || 0; this.buttons = i.buttons || 0; this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey; this.relatedTarget = null; }
  }
  class PointerEvent extends MouseEvent { constructor(t, i) { super(t, i); this.pointerId = 1; this.pointerType = "mouse"; this.isPrimary = true; } }
  class KeyboardEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.key = i.key || ""; this.code = i.code || ""; this.keyCode = i.keyCode || 0; this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey; this.metaKey = !!i.metaKey; this.repeat = false; }
  }
  class FocusEvent extends UIEvent {}
  class InputEvent extends UIEvent { constructor(t, i) { super(t, i); i = i || {}; this.data = i.data || null; this.inputType = i.inputType || "insertText"; } }
  class CustomEvent extends Event { constructor(t, i) { super(t, i); this.detail = i && i.detail !== undefined ? i.detail : null; } initCustomEvent(t, b, c, d) { this.initEvent(t, b, c); this.detail = d === undefined ? null : d; } }
  class SubmitEvent extends Event {}

  function inlineHandler(id, type) {
    if (id < 0) return null;
    if (N.ntype(id) !== 1) return null;
    const el = wrap(id);
    const prop = el["on" + type];
    if (typeof prop === "function") return prop;
    const code = N.getA(id, "on" + type);
    if (!code) return null;
    try { return new Function("event", code); } catch (e) { report(e); return null; }
  }
  function callList(id, ev, capture) {
    const m = listeners.get(id);
    const tgt = id === WIN ? G : wrap(id);
    ev.currentTarget = tgt;
    if (m && m[ev.type]) {
      for (const l of m[ev.type].slice()) {
        if (l.capture !== capture) continue;
        if (l.once) m[ev.type] = m[ev.type].filter((x) => x !== l);
        try { typeof l.fn === "function" ? l.fn.call(tgt, ev) : l.fn.handleEvent(ev); } catch (e) { report(e); }
        if (ev.__stopNow) return;
      }
    }
    if (!capture) {
      const h = id === WIN ? G["on" + ev.type] : inlineHandler(id, ev.type);
      if (typeof h === "function") {
        try { if (h.call(tgt, ev) === false) ev.preventDefault(); } catch (e) { report(e); }
      }
    }
  }
  function dispatch(id, ev) {
    if (!(ev instanceof Event)) ev = new Event(String(ev && ev.type || ev));
    const path = [];
    if (id !== WIN) {
      let n = id;
      while (n >= 0) { path.push(n); n = N.parent(n); }
    }
    path.push(WIN);
    ev.target = id === WIN ? G : wrap(id);
    ev.__path = path.map((i) => (i === WIN ? G : wrap(i)));
    ev.eventPhase = 1;
    for (let i = path.length - 1; i > 0 && !ev.__stop; i--) callList(path[i], ev, true);
    ev.eventPhase = 2;
    if (!ev.__stop) { callList(path[0], ev, true); callList(path[0], ev, false); }
    ev.eventPhase = 3;
    if (ev.bubbles) for (let i = 1; i < path.length && !ev.__stop; i++) callList(path[i], ev, false);
    return !ev.defaultPrevented;
  }
  function report(e) { N.log("error", String(e) + (e && e.stack ? "\n" + e.stack : "")); }

  // ---------------- timers ----------------
  let timerSeq = 1;
  const timers = new Map();
  function addTimer(fn, ms, args, repeat) {
    const id = timerSeq++;
    ms = Math.max(0, +ms || 0);
    timers.set(id, { fn, ms, args, repeat, due: N.now() + ms });
    return id;
  }
  G.setTimeout = (fn, ms, ...a) => addTimer(fn, ms, a, false);
  G.setInterval = (fn, ms, ...a) => addTimer(fn, Math.max(4, +ms || 0), a, true);
  G.clearTimeout = G.clearInterval = (id) => timers.delete(id);
  G.requestAnimationFrame = (fn) => addTimer(() => fn(N.now()), 16, [], false);
  G.cancelAnimationFrame = G.clearTimeout;
  G.requestIdleCallback = (fn) => addTimer(() => fn({ didTimeout: false, timeRemaining: () => 10 }), 1, [], false);
  G.cancelIdleCallback = G.clearTimeout;
  G.queueMicrotask = (fn) => { Promise.resolve().then(() => { try { fn(); } catch (e) { report(e); } }); };
  G.__drift_tick = function () {
    const now = N.now();
    let ran = 0;
    const due = [...timers].filter(([, t]) => t.due <= now).sort((a, b) => a[1].due - b[1].due);
    for (const [id, t] of due) {
      if (!timers.has(id)) continue;
      if (t.repeat) t.due = now + t.ms; else timers.delete(id);
      try { typeof t.fn === "function" ? t.fn(...t.args) : (0, eval)(String(t.fn)); } catch (e) { report(e); }
      if (++ran > 500) break;
    }
    let next = -1;
    for (const t of timers.values()) if (next < 0 || t.due < next) next = t.due;
    return next < 0 ? -1 : Math.max(0, next - N.now());
  };
  G.__drift_dispatch = function (id, type, init) {
    let ev;
    if (type === "click" || type.startsWith("mouse") || type.startsWith("pointer") || type === "dblclick" || type === "contextmenu") ev = new (type.startsWith("pointer") ? PointerEvent : MouseEvent)(type, Object.assign({ bubbles: true, cancelable: true }, init));
    else if (type.startsWith("key")) ev = new KeyboardEvent(type, Object.assign({ bubbles: true, cancelable: true }, init));
    else if (type === "input") ev = new InputEvent(type, Object.assign({ bubbles: true }, init));
    else if (type === "focus" || type === "blur") ev = new FocusEvent(type, init);
    else ev = new Event(type, Object.assign({ bubbles: type !== "load" && type !== "scroll" && type !== "resize", cancelable: true }, init));
    ev.isTrusted = true;
    return dispatch(id === -1 ? WIN : id, ev);
  };
  G.__drift_has = (id, type) => { const m = listeners.get(id); return !!(m && m[type] && m[type].length) || !!inlineHandler(id, type); };

  // ---------------- window & friends ----------------
  const doc = wrap(0);
  function Window() { throw new TypeError("Illegal constructor"); }
  Window.prototype = Object.create(EventTarget.prototype, { constructor: { value: Window, writable: true, configurable: true }, [Symbol.toStringTag]: { value: "Window", configurable: true } });
  Object.setPrototypeOf(G, Window.prototype);
  G.Window = Window;
  Object.assign(G, {
    window: G, self: G, globalThis: G, top: PARENT || G, parent: PARENT || G, frames: G, opener: null, document: doc, closed: false, frameElement: null,
    Node, CharacterData, Text, Comment, Element, HTMLElement, HTMLInputElement, HTMLFormElement, HTMLAnchorElement, HTMLLinkElement, HTMLScriptElement, HTMLImageElement, HTMLTemplateElement, HTMLCanvasElement, HTMLSelectElement,
    ...ELEMENT_CLASSES,
    Document, HTMLDocument: Document, DocumentFragment, EventTarget, Event, UIEvent, MouseEvent, PointerEvent, KeyboardEvent, FocusEvent, InputEvent, CustomEvent, SubmitEvent,
    innerWidth: N.vw(), innerHeight: N.vh(), outerWidth: N.vw(), outerHeight: N.vh(), devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0,
    screen: { width: 1920, height: 1080, availWidth: 1920, availHeight: 1080, colorDepth: 24, pixelDepth: 24, orientation: { type: "landscape-primary", angle: 0, addEventListener() {} } },
    scrollTo() {}, scrollBy() {}, scroll() {}, focus() {}, blur() {}, print() {}, stop() {}, close() {}, moveTo() {}, resizeTo() {},
    postMessage(data, a, b) {
      // to this window itself: a task, like a browser's
      let transfer = b; if (a && typeof a === "object") transfer = a.transfer;
      const ports = (transfer || []).filter((p) => p instanceof MessagePort);
      let copy = data; try { copy = G.structuredClone ? G.structuredClone(data) : data; } catch (e) {}
      G.setTimeout(() => dispatch(WIN, new G.MessageEvent("message", { data: copy, origin: N.origin(), source: G, ports })), 0);
    },
    alert: (m) => N.log("alert", String(m)), confirm: (m) => { N.log("confirm", String(m)); return true; }, prompt: () => null,
    getComputedStyle: (el) => computedStyle(el),
    matchMedia: (q) => ({ matches: N.media(String(q)), media: q, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, onchange: null }),
    open: (u) => { N.open(u ? N.resolve(String(u)) : "about:blank"); return null; },
    isSecureContext: N.secure(), origin: N.origin(), crossOriginIsolated: false,
  });
  G.console = {};
  ["log", "info", "warn", "error", "debug", "trace", "table", "dir"].forEach((k) => (G.console[k] = (...a) => N.log(k, a.map(fmt).join(" "))));
  G.console.group = G.console.groupCollapsed = G.console.groupEnd = G.console.time = G.console.timeEnd = G.console.count = G.console.assert = () => {};
  function fmt(v) {
    if (typeof v === "string") return v;
    if (v instanceof Error || (v && typeof v === "object" && typeof v.message === "string" && "stack" in v)) return String(v) + (v.stack ? "\n" + v.stack : "") + (v.cause ? "\ncaused by: " + fmt(v.cause) : "");
    if (typeof v === "function") return "function " + (v.name || "anonymous");
    if (typeof v !== "object" || v === null) return String(v);
    try { return v instanceof Element ? "<" + v.localName + ">" : JSON.stringify(v); } catch (e) { return String(v); }
  }

  const loc = {
    get href() { return N.href(); }, set href(v) { N.nav(N.resolve(String(v))); },
    get protocol() { return N.urlPart("protocol"); }, get host() { return N.urlPart("host"); }, get hostname() { return N.urlPart("hostname"); },
    get port() { return N.urlPart("port"); }, get pathname() { return N.urlPart("pathname"); }, get search() { return N.urlPart("search"); },
    get hash() { return N.urlPart("hash"); }, set hash(v) { N.setHash(String(v)); }, get origin() { return N.origin(); },
    assign(u) { N.nav(N.resolve(String(u))); }, replace(u) { N.nav(N.resolve(String(u))); }, reload() { N.nav(N.href()); },
    toString() { return N.href(); },
  };
  Object.defineProperty(G, "location", { get: () => loc, set: (v) => N.nav(N.resolve(String(v))) });
  Object.defineProperty(doc, "location", { get: () => loc, set: (v) => N.nav(N.resolve(String(v))) });
  G.history = { length: 1, state: null, pushState(s, _, u) { this.state = s; if (u) N.setUrl(N.resolve(String(u))); }, replaceState(s, _, u) { this.state = s; if (u) N.setUrl(N.resolve(String(u))); }, back() { N.histGo(-1); }, forward() { N.histGo(1); }, go(n) { N.histGo(n || 0); }, scrollRestoration: "auto" };
  G.navigator = {
    userAgent: N.ua(), appName: "Netscape", appVersion: "5.0", platform: N.platform(), vendor: "", language: "en-US", languages: ["en-US", "en"],
    onLine: true, cookieEnabled: true, hardwareConcurrency: 4, maxTouchPoints: 0, webdriver: false, doNotTrack: "1",
    sendBeacon: (u, d) => { if (N.debug()) N.log("debug", "[beacon] " + u + " " + (typeof d === "string" ? d : d && d.text ? "(blob)" : JSON.stringify(d)).slice(0, 3000)); return true; }, vibrate: () => false, mediaDevices: undefined, serviceWorker: undefined,
    userAgentData: { brands: [{ brand: "Drift", version: "0.1" }], mobile: false, platform: N.platform() },
  };

  function storage(kind) {
    const api = {
      getItem: (k) => N.store("get", kind, String(k), ""),
      setItem: (k, v) => { N.store("set", kind, String(k), String(v)); },
      removeItem: (k) => { N.store("del", kind, String(k), ""); },
      clear: () => { N.store("clear", kind, "", ""); },
      key: (i) => N.storeKeys(kind)[i] ?? null,
      get length() { return N.storeKeys(kind).length; },
    };
    return new Proxy(api, {
      get: (t, k) => (k in t ? t[k] : typeof k === "string" ? t.getItem(k) ?? undefined : undefined),
      set: (t, k, v) => { t.setItem(k, v); return true; },
      deleteProperty: (t, k) => { t.removeItem(k); return true; },
    });
  }
  G.localStorage = storage("local");
  G.sessionStorage = storage("session");

  // ---------------- network ----------------
  class Headers {
    constructor(h) { this.m = new Map(); if (h) (h instanceof Headers ? [...h.m] : Array.isArray(h) ? h : Object.entries(h)).forEach(([k, v]) => this.m.set(String(k).toLowerCase(), String(v))); }
    get(k) { return this.m.has(String(k).toLowerCase()) ? this.m.get(String(k).toLowerCase()) : null; }
    set(k, v) { this.m.set(String(k).toLowerCase(), String(v)); }
    append(k, v) { this.set(k, v); }
    has(k) { return this.m.has(String(k).toLowerCase()); }
    delete(k) { this.m.delete(String(k).toLowerCase()); }
    forEach(f) { this.m.forEach((v, k) => f(v, k, this)); }
    entries() { return this.m.entries(); }
    [Symbol.iterator]() { return this.m.entries(); }
  }
  class Response {
    constructor(body, init) { init = init || {}; this._s = isStream(body) ? body : null; this._t = body == null || this._s ? "" : typeof body === "string" ? body : body instanceof ArrayBuffer || ArrayBuffer.isView(body) || body._b instanceof Uint8Array ? new G.TextDecoder().decode(toBytes(body)) : String(body); this.status = init.status ?? 200; this.ok = this.status >= 200 && this.status < 300; this.statusText = init.statusText || ""; this.headers = new Headers(init.headers); this.url = init.url || ""; this.redirected = false; this.type = "basic"; this.bodyUsed = false; }
    _ready() { if (!this._s) return Promise.resolve(this._t); const s = this._s; this._s = null; return readAll(s).then((b) => (this._t = new G.TextDecoder().decode(b))); }
    get body() { if (this._s) return this._s; const t = this._t; return new G.ReadableStream({ start(c) { if (t) c.enqueue(new G.TextEncoder().encode(t)); c.close(); } }); }
    text() { return this._ready(); }
    json() { return this._ready().then((t) => JSON.parse(t)); }
    blob() { return Promise.resolve({ size: this._t.length, type: this.headers.get("content-type") || "", text: () => Promise.resolve(this._t) }); }
    arrayBuffer() { return Promise.resolve(new TextEncoder().encode(this._t).buffer); }
    clone() { return new Response(this._t, { status: this.status, headers: this.headers, url: this.url }); }
  }
  class Request {
    constructor(u, o) {
      o = o || {};
      const src = u instanceof Request ? u : null;
      this.url = src ? src.url : N.resolve(String(u instanceof URL ? u.href : u));
      this.method = String(o.method || (src && src.method) || "GET").toUpperCase();
      this.headers = new Headers(o.headers || (src && src.headers));
      this.body = o.body !== undefined ? o.body : src ? src.body : null;
      for (const k of ["credentials", "mode", "cache", "redirect", "referrer", "referrerPolicy", "integrity", "keepalive", "signal", "priority", "duplex"]) this[k] = o[k] !== undefined ? o[k] : src ? src[k] : undefined;
      this.bodyUsed = false;
    }
    clone() { return new Request(this); }
    arrayBuffer() { return bodyBytes(this.body).then((b) => b.slice().buffer); }
    text() { return bodyBytes(this.body).then((b) => new G.TextDecoder().decode(b)); }
    json() { return this.text().then(JSON.parse); }
    blob() { return bodyBytes(this.body).then((b) => new G.Blob([b], { type: this.headers.get("content-type") || "" })); }
  }
  // any HeadersInit (Headers, [[k, v]], {k: v}) as a plain object
  function headerObject(h) {
    const o = {};
    if (!h) return o;
    if (h instanceof Headers) h.forEach((v, k) => (o[k] = v));
    else if (Array.isArray(h)) h.forEach(([k, v]) => (o[String(k).toLowerCase()] = String(v)));
    else if (typeof h.forEach === "function" && typeof h.get === "function") h.forEach((v, k) => (o[k] = v));
    else for (const k of Object.keys(h)) o[k.toLowerCase()] = String(h[k]);
    return o;
  }
  // ---- bytes: what Blob, streams and request bodies carry ----
  const toBytes = (v) => v == null ? new Uint8Array(0)
    : typeof v === "string" ? new G.TextEncoder().encode(v)
    : v instanceof ArrayBuffer ? new Uint8Array(v)
    : ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength)
    : v._b instanceof Uint8Array ? v._b
    : new G.TextEncoder().encode(String(v));
  const concatBytes = (list) => { let n = 0; for (const c of list) n += c.length; const o = new Uint8Array(n); let i = 0; for (const c of list) { o.set(c, i); i += c.length; } return o; };
  const bytesB64 = (u8) => { let s = ""; for (let i = 0; i < u8.length; i += 8192) s += String.fromCharCode.apply(null, u8.subarray(i, i + 8192)); return N.b64(s, true); };
  const b64Bytes = (b) => { const s = N.b64(b, false); const u = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) u[i] = s.charCodeAt(i); return u; };
  const readAll = async (st) => { const r = st.getReader(); const parts = []; for (;;) { const { value, done } = await r.read(); if (done) break; parts.push(toBytes(value)); } return concatBytes(parts); };
  const isStream = (b) => b != null && typeof b === "object" && typeof b.getReader === "function";
  const bodyBytes = (b) => isStream(b) ? readAll(b) : Promise.resolve(toBytes(b));
  // bytes travel to Drift as base64 behind a marker, so gzip and protobuf bodies arrive intact
  const binBody = (b) => "\u0000b64:" + bytesB64(toBytes(b));
  const bodyText = (body) => body == null ? "" : typeof body === "string" ? body : body instanceof URLSearchParams ? body.toString() : typeof FormData !== "undefined" && body instanceof FormData ? new URLSearchParams([...body.entries()].map(([k, v]) => [k, String(v)])).toString() : body instanceof ArrayBuffer || ArrayBuffer.isView(body) || body._b instanceof Uint8Array ? binBody(body) : typeof body === "object" && typeof body.text === "function" && body._t !== undefined ? body._t : String(body);
  const unpack = (r) => { let hs = {}; try { hs = JSON.parse(r[4] || "{}"); } catch (e) {} return { status: r[0], text: r[1], url: r[2], ct: r[3], headers: hs, reason: r[5] || "" }; };
  // blocking (sync XHR only)
  function doFetch(method, url, body, headers) {
    if (N.lna(String(url)) !== "ok") return { status: 0, text: "", url: "", ct: "" };
    return unpack(N.fetch(String(method).toUpperCase(), N.resolve(String(url)), bodyText(body), JSON.stringify(headers || {})));
  }
  // on a worker: the script thread keeps running while it waits
  function fetchAsync(method, url, body, headers) {
    if (N.lna(String(url)) !== "ok") return Promise.resolve({ status: 0, text: "", url: "", ct: "" });
    return browserReq((id) => N.fetchAsync(String(method).toUpperCase(), N.resolve(String(url)), bodyText(body), JSON.stringify(headers || {}), id)).then(unpack);
  }
  G.fetch = function (input, opts) {
    opts = opts || {};
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
    const method = opts.method || (input && input.method) || "GET";
    const hdrs = headerObject(opts.headers || (input && input.headers));
    const signal = opts.signal || (input && input.signal);
    if (signal && signal.aborted) return Promise.reject(signal.reason);
    const gate = N.lna(String(url)) === "prompt" ? askPerm("local-network-access") : Promise.resolve("granted");
    const body0 = opts.body !== undefined ? opts.body : input && input.body;
    const ready = isStream(body0) ? readAll(body0) : Promise.resolve(body0);
    return Promise.all([gate, ready]).then(([, body]) => new Promise((resolve, reject) => {
      if (signal) signal.addEventListener("abort", () => reject(signal.reason), { once: true });
      fetchAsync(method, url, body, hdrs).then((r) => {
        if (signal && signal.aborted) return;
        if (r.status === 0) return reject(new TypeError("Failed to fetch"));
        const res = new Response(r.text, { status: r.status, statusText: r.reason, headers: r.headers });
        res.url = r.url; res.redirected = r.url !== N.resolve(String(url)); res.type = "basic";
        resolve(res);
      }, () => reject(new TypeError("Failed to fetch")));
    }));
  };
  G.Headers = Headers; G.Response = Response; G.Request = Request;
  // a plain event target for non-DOM objects (XHR, its upload, ...): its own listeners
  class LocalTarget {
    addEventListener(t, fn, o) { if (!fn) return; (this.__l || (this.__l = {}))[t] = (this.__l[t] || []).concat([{ fn, once: !!(o && o.once) }]); }
    removeEventListener(t, fn) { if (this.__l && this.__l[t]) this.__l[t] = this.__l[t].filter((l) => l.fn !== fn); }
    dispatchEvent(ev) {
      try { Object.defineProperty(ev, "target", { value: this, configurable: true }); Object.defineProperty(ev, "currentTarget", { value: this, configurable: true }); } catch (e) {}
      const h = this["on" + ev.type];
      if (typeof h === "function") try { h.call(this, ev); } catch (e) { report(e); }
      const ls = (this.__l && this.__l[ev.type]) || [];
      if (this.__l) this.__l[ev.type] = ls.filter((l) => !l.once);
      for (const l of ls) try { typeof l.fn === "function" ? l.fn.call(this, ev) : l.fn.handleEvent(ev); } catch (e) { report(e); }
      return !ev.defaultPrevented;
    }
  }
  class XMLHttpRequest extends LocalTarget {
    constructor() {
      super();
      this.readyState = 0; this.status = 0; this.statusText = ""; this.responseText = ""; this.response = ""; this.responseType = ""; this.responseURL = "";
      this._h = {}; this.onload = this.onerror = this.onreadystatechange = this.onloadend = this.onloadstart = this.onprogress = this.onabort = this.ontimeout = null;
      this.withCredentials = false; this.timeout = 0; this.upload = new LocalTarget();
    }
    open(m, u, async) { this._m = m; this._u = String(u); this._async = async !== false; this._aborted = false; this._h = {}; this.readyState = 1; this._fire("readystatechange"); }
    setRequestHeader(k, v) { k = String(k).toLowerCase(); this._h[k] = this._h[k] ? this._h[k] + ", " + v : String(v); }
    getResponseHeader(k) { const h = this._rh || {}; k = String(k).toLowerCase(); return k in h ? h[k] : k === "content-type" && this._ct ? this._ct : null; }
    getAllResponseHeaders() { const h = this._rh || {}; return Object.keys(h).map((k) => k + ": " + h[k] + "\r\n").join(""); }
    overrideMimeType() {}
    abort() { if (this.readyState === 0 || this.readyState === 4) return; this._aborted = true; this.readyState = 0; this._fire("abort"); this._fire("loadend"); }
    _fire(t) { const ev = new Event(t); ev.loaded = this.responseText.length; ev.total = ev.loaded; ev.lengthComputable = true; this.dispatchEvent(ev); }
    _done(r) {
      if (this._aborted) return;
      this.status = r.status; this.statusText = r.reason || ""; this.responseText = r.text || ""; this._ct = r.ct; this._rh = r.headers || {}; this.responseURL = r.url || "";
      const rt = this.responseType;
      this.response = rt === "json" ? (() => { try { return JSON.parse(this.responseText); } catch (e) { return null; } })()
        : rt === "arraybuffer" ? new TextEncoder().encode(this.responseText).buffer
        : rt === "blob" ? new G.Blob([this.responseText], { type: this._ct || "" })
        : rt === "document" ? (() => { const d = G.document.implementation.createHTMLDocument(""); d.documentElement.innerHTML = this.responseText; return d; })()
        : this.responseText;
      this.readyState = 2; this._fire("readystatechange");
      this.readyState = 3; this._fire("readystatechange");
      this.readyState = 4; this._fire("readystatechange");
      this._fire(r.status ? "load" : "error");
      this._fire("loadend");
    }
    send(body) {
      if (!this._async && !N.policy("sync-xhr")) throw new DOMException("Synchronous XMLHttpRequest is disabled by the page's Permissions Policy.", "NetworkError");
      if (!this._async) { let r; try { r = doFetch(this._m, this._u, body, this._h); } catch (e) { r = { status: 0, text: "" }; } this._done(r); return; }
      this._fire("loadstart");
      const go = () => fetchAsync(this._m, this._u, body, this._h).then((r) => this._done(r), () => this._done({ status: 0, text: "" }));
      if (N.lna(String(this._u)) === "prompt") askPerm("local-network-access").then(go); else go();
      if (this.timeout > 0) G.setTimeout(() => { if (this.readyState !== 4 && !this._aborted) { this._aborted = true; this._fire("timeout"); this._fire("loadend"); } }, this.timeout);
    }
  }
  XMLHttpRequest.UNSENT = 0; XMLHttpRequest.OPENED = 1; XMLHttpRequest.HEADERS_RECEIVED = 2; XMLHttpRequest.LOADING = 3;
  XMLHttpRequest.DONE = 4;
  G.XMLHttpRequest = XMLHttpRequest;

  // ---------------- permissions ----------------
  // Every answer comes from Drift's permission store (perms.rs); nothing here grants anything.
  class DOMException extends Error {
    constructor(message, name) { super(message || ""); this.name = name || "Error"; }
  }
  G.DOMException = G.DOMException || DOMException;
  const pending = new Map();
  let nextReq = 1;
  function browserReq(fn) { return new Promise((res) => { const id = nextReq++; pending.set(id, res); fn(id); }); }
  G.__drift_resolve = (id, v) => { const r = pending.get(id); if (r) { pending.delete(id); r(v); } };
  // Ask Drift for `key`; resolves "granted", or "denied"/"default" (dismissed).
  function askPerm(key) {
    const s = N.perm(key);
    if (s === "granted" || s === "denied" || s === "unsupported") return Promise.resolve(s === "granted" ? "granted" : "denied");
    return browserReq((id) => N.permAsk(key, id));
  }
  const statuses = new Set();
  class PermissionStatus extends EventTarget {
    constructor(name) { super(); this.name = name; this._s = N.perm(name); this.onchange = null; statuses.add(this); }
    get state() { return this._s; }
    _refresh() {
      const s = N.perm(this.name);
      if (s !== this._s) { this._s = s; const e = new Event("change"); this.dispatchEvent(e); if (typeof this.onchange === "function") try { this.onchange.call(this, e); } catch (x) { report(x); } }
    }
  }
  G.__drift_perm_changed = () => statuses.forEach((s) => s._refresh());
  G.PermissionStatus = PermissionStatus;
  G.navigator.permissions = {
    query(desc) {
      const name = desc && desc.name;
      if (typeof name !== "string") return Promise.reject(new TypeError("Failed to execute 'query' on 'Permissions': required member name is undefined."));
      if (N.perm(name) === "unsupported") return Promise.reject(new TypeError("Failed to execute 'query' on 'Permissions': The provided value '" + name + "' is not a valid enum value of type PermissionName."));
      return Promise.resolve(new PermissionStatus(name));
    },
  };
  G.Permissions = function Permissions() {};

  // Notifications (shown by Drift itself, inside the window)
  const notifPerm = () => ({ granted: "granted", denied: "denied" })[N.perm("notifications")] || "default";
  if (N.secure()) {
    class Notification extends EventTarget {
      constructor(title, opts) {
        super();
        if (!arguments.length) throw new TypeError("Failed to construct 'Notification': 1 argument required, but only 0 present.");
        opts = opts || {};
        this.title = String(title); this.body = String(opts.body || ""); this.tag = opts.tag || ""; this.icon = opts.icon || ""; this.data = opts.data ?? null;
        this.onshow = this.onerror = this.onclick = this.onclose = null;
        const ok = N.notify(this.title, this.body);
        G.setTimeout(() => this._fire(ok ? "show" : "error"), 0);
      }
      _fire(t) { const e = new Event(t); this.dispatchEvent(e); const h = this["on" + t]; if (typeof h === "function") try { h.call(this, e); } catch (x) { report(x); } }
      close() { this._fire("close"); }
      static get permission() { return notifPerm(); }
      static requestPermission(cb) {
        const p = askPerm("notifications").then(() => notifPerm());
        if (typeof cb === "function") p.then(cb);
        return p;
      }
    }
    Notification.maxActions = 0;
    G.Notification = Notification;
  }

  // Clipboard: secure contexts only, writes need a click/keypress, reads need permission
  if (N.secure()) {
    const notAllowed = (m) => Promise.reject(new DOMException(m, "NotAllowedError"));
    G.navigator.clipboard = {
      writeText(t) {
        if (!N.gesture()) return notAllowed("Write permission denied: clipboard writes need a click or key press.");
        return N.clip(String(t)) ? Promise.resolve() : notAllowed("Write permission denied.");
      },
      write(items) { return this.writeText(""); },
      readText() {
        if (!N.policy("clipboard-read") || N.perm("clipboard-read") === "denied") return notAllowed("Read permission denied.");
        return browserReq((id) => N.clipRead(id)).then((v) => (v == null ? notAllowed("Read permission denied.") : v));
      },
      read() { return this.readText().then((t) => [{ types: ["text/plain"], getType: () => Promise.resolve({ text: () => Promise.resolve(t) }) }]); },
    };
  }

  // Fullscreen: needs a click/keypress and the "fullscreen" policy
  let fsEl = null;
  function fsChange(el) { const e = new Event("fullscreenchange", { bubbles: true }); (el || doc).dispatchEvent(e); }
  Element.prototype.requestFullscreen = Element.prototype.webkitRequestFullscreen = function () {
    const r = N.fullscreen(true);
    if (r !== "ok") {
      const e = new Event("fullscreenerror", { bubbles: true }); this.dispatchEvent(e);
      return Promise.reject(new TypeError(r === "policy" ? "Disallowed by permissions policy" : "Permissions check failed"));
    }
    fsEl = this; fsChange(this);
    return Promise.resolve();
  };
  doc.exitFullscreen = doc.webkitExitFullscreen = function () {
    if (!fsEl) return Promise.reject(new TypeError("Document not active"));
    const el = fsEl; fsEl = null; N.fullscreen(false); fsChange(el);
    return Promise.resolve();
  };
  G.__drift_fullscreen_exited = () => { if (fsEl) { const el = fsEl; fsEl = null; fsChange(el); } };
  Object.defineProperty(doc, "fullscreenElement", { get: () => fsEl });
  Object.defineProperty(doc, "webkitFullscreenElement", { get: () => fsEl });
  Object.defineProperty(doc, "fullscreenEnabled", { get: () => N.policy("fullscreen") });
  Object.defineProperty(doc, "fullscreen", { get: () => !!fsEl });

  // Permissions Policy introspection (the top-level document's header)
  doc.permissionsPolicy = doc.featurePolicy = {
    allowsFeature: (f) => N.policy(String(f)),
    features: () => N.policyList(),
    allowedFeatures: () => N.policyList(),
    getAllowlistForFeature: (f) => (N.policy(String(f)) ? ["'self'"] : []),
  };
  // document.domain: readable; setting it is a no-op (origin-keyed, as in current Chromium)
  Object.defineProperty(doc, "domain", {
    get: () => N.urlPart("hostname"),
    set: (v) => { if (!N.policy("document-domain")) throw new DOMException("Assignment is forbidden by the Permissions Policy.", "SecurityError"); },
  });

  // ---------------- small standard pieces ----------------
  class URLSearchParams {
    constructor(init) {
      this.p = [];
      if (typeof init === "string") init.replace(/^\?/, "").split("&").filter(Boolean).forEach((kv) => { const i = kv.indexOf("="); const k = i < 0 ? kv : kv.slice(0, i); const v = i < 0 ? "" : kv.slice(i + 1); this.p.push([dec(k), dec(v)]); });
      else if (init && typeof init === "object") (Array.isArray(init) ? init : Object.entries(init)).forEach(([k, v]) => this.p.push([String(k), String(v)]));
    }
    get(k) { const e = this.p.find((x) => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this.p.filter((x) => x[0] === k).map((x) => x[1]); }
    set(k, v) { this.delete(k); this.p.push([k, String(v)]); }
    append(k, v) { this.p.push([k, String(v)]); }
    has(k) { return this.p.some((x) => x[0] === k); }
    delete(k) { this.p = this.p.filter((x) => x[0] !== k); }
    forEach(f) { this.p.forEach(([k, v]) => f(v, k, this)); }
    entries() { return this.p[Symbol.iterator](); }
    keys() { return this.p.map((x) => x[0])[Symbol.iterator](); }
    values() { return this.p.map((x) => x[1])[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this.p.map(([k, v]) => encodeURIComponent(k) + "=" + encodeURIComponent(v)).join("&"); }
  }
  const dec = (s) => { try { return decodeURIComponent(s.replace(/\+/g, " ")); } catch (e) { return s; } };
  class URL {
    constructor(u, base) {
      const r = N.parseUrl(String(u), base === undefined ? "" : String(base));
      if (!r) { const e = new TypeError("Invalid URL: " + u); if (N.debug && N.debug()) console.error(e.message + "\n" + (new Error().stack || "")); throw e; }
      this._set(r);
    }
    _set(r) { [this.href, this.protocol, this.host, this.hostname, this.port, this.pathname, this.search, this.hash, this.origin] = r; this.searchParams = new URLSearchParams(this.search); this.username = ""; this.password = ""; }
    toString() { return this.href; }
    static parse(u, base) { try { return new URL(u, base); } catch (e) { return null; } }
    toJSON() { return this.href; }
    static canParse(u, b) { return !!N.parseUrl(String(u), b === undefined ? "" : String(b)); }
    static createObjectURL() { return "blob:drift"; }
    static revokeObjectURL() {}
  }
  G.URL = URL; G.URLSearchParams = URLSearchParams;
  // UTF-8 (lone surrogates become U+FFFD, as in browsers)
  G.TextEncoder = class {
    get encoding() { return "utf-8"; }
    encode(str = "") {
      str = String(str);
      const out = new Uint8Array(str.length * 3);
      let j = 0;
      for (let i = 0; i < str.length; i++) {
        let c = str.charCodeAt(i);
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
          const d = str.charCodeAt(i + 1);
          if (d >= 0xdc00 && d <= 0xdfff) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; } else c = 0xfffd;
        } else if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
        if (c < 0x80) out[j++] = c;
        else if (c < 0x800) { out[j++] = 0xc0 | (c >> 6); out[j++] = 0x80 | (c & 63); }
        else if (c < 0x10000) { out[j++] = 0xe0 | (c >> 12); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
        else { out[j++] = 0xf0 | (c >> 18); out[j++] = 0x80 | ((c >> 12) & 63); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
      }
      return out.slice(0, j);
    }
    encodeInto(str, dest) { const b = this.encode(str); const n = Math.min(b.length, dest.length); dest.set(b.subarray(0, n)); return { read: String(str).length, written: n }; }
  };
  G.TextDecoder = class {
    constructor(label = "utf-8", opts) { this.encoding = String(label).toLowerCase().replace("utf8", "utf-8"); this.fatal = !!(opts && opts.fatal); this.ignoreBOM = !!(opts && opts.ignoreBOM); }
    decode(a) {
      if (!a) return "";
      // respect the view's own window into its buffer
      const b = a instanceof ArrayBuffer ? new Uint8Array(a) : new Uint8Array(a.buffer, a.byteOffset || 0, a.byteLength !== undefined ? a.byteLength : a.length);
      if (this.encoding === "latin1" || this.encoding === "iso-8859-1" || this.encoding === "windows-1252" || this.encoding === "ascii") {
        let s = ""; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192)); return s;
      }
      let i = 0;
      if (!this.ignoreBOM && b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) i = 3;
      const parts = []; let codes = [];
      const bad = () => { if (this.fatal) throw new TypeError("The encoded data was not valid utf-8"); codes.push(0xfffd); };
      while (i < b.length) {
        const c = b[i];
        if (c < 0x80) { codes.push(c); i++; }
        else {
          const n = c >= 0xf0 && c < 0xf8 ? 3 : c >= 0xe0 ? 2 : c >= 0xc2 && c < 0xe0 ? 1 : 0;
          if (!n) { bad(); i++; continue; }
          let cp = c & (n === 1 ? 0x1f : n === 2 ? 0x0f : 0x07), ok = true;
          for (let k = 1; k <= n; k++) { const d = b[i + k]; if (d === undefined || (d & 0xc0) !== 0x80) { ok = false; break; } cp = (cp << 6) | (d & 63); }
          if (!ok || cp > 0x10ffff || (n === 2 && cp < 0x800) || (n === 3 && cp < 0x10000) || (cp >= 0xd800 && cp <= 0xdfff)) { bad(); i++; continue; }
          i += n + 1;
          if (cp >= 0x10000) { cp -= 0x10000; codes.push(0xd800 + (cp >> 10), 0xdc00 + (cp & 1023)); } else codes.push(cp);
        }
        if (codes.length >= 8192) { parts.push(String.fromCharCode.apply(null, codes)); codes = []; }
      }
      parts.push(String.fromCharCode.apply(null, codes));
      return parts.join("");
    }
  };
  G.atob = (s) => N.b64(String(s), false);
  G.btoa = (s) => N.b64(String(s), true);
  {
    // Performance: clock, user timing marks and measures, legacy navigation timing
    const origin = Date.now() - N.now();
    const entries = [];
    const t0 = Math.round(origin);
    const timing = {};
    for (const k of ["navigationStart", "fetchStart", "domainLookupStart", "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart", "requestStart", "responseStart", "responseEnd", "domLoading"]) timing[k] = t0;
    for (const k of ["unloadEventStart", "unloadEventEnd", "redirectStart", "redirectEnd", "domInteractive", "domContentLoadedEventStart", "domContentLoadedEventEnd", "domComplete", "loadEventStart", "loadEventEnd"]) timing[k] = 0;
    timing.toJSON = () => ({ ...timing });
    const byName = (n, t) => entries.filter((e) => e.name === n && (!t || e.entryType === t));
    G.performance = {
      now: () => N.now(), timeOrigin: origin, timing, navigation: { type: 0, redirectCount: 0, TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2 },
      mark(name, o) { const e = { name: String(name), entryType: "mark", startTime: o && o.startTime !== undefined ? o.startTime : N.now(), duration: 0, detail: o && o.detail !== undefined ? o.detail : null, toJSON() { return { ...this }; } }; entries.push(e); return e; },
      measure(name, a, b) {
        const at = (x) => (typeof x === "number" ? x : x ? (byName(x, "mark").pop() || { startTime: 0 }).startTime : undefined);
        let start, end;
        if (a && typeof a === "object") { start = at(a.start) ?? 0; end = a.end !== undefined ? at(a.end) : a.duration !== undefined ? start + a.duration : N.now(); }
        else { start = a === undefined ? 0 : at(a); end = b === undefined ? N.now() : at(b); }
        const e = { name: String(name), entryType: "measure", startTime: start, duration: end - start, detail: (a && a.detail) ?? null, toJSON() { return { ...this }; } };
        entries.push(e); return e;
      },
      clearMarks(n) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === "mark" && (n === undefined || entries[i].name === n)) entries.splice(i, 1); },
      clearMeasures(n) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === "measure" && (n === undefined || entries[i].name === n)) entries.splice(i, 1); },
      clearResourceTimings() {}, setResourceTimingBufferSize() {},
      getEntries: () => entries.slice(),
      getEntriesByType: (t) => entries.filter((e) => e.entryType === t),
      getEntriesByName: (n, t) => byName(n, t),
      toJSON() { return { timeOrigin: origin, timing }; },
      addEventListener() {}, removeEventListener() {},
    };
    G.__drift_timing = (k, v) => { timing[k] = Math.round(origin + v); };
    G.PerformanceObserver = class PerformanceObserver { constructor(cb) { this.cb = cb; } observe() {} disconnect() {} takeRecords() { return []; } };
    G.PerformanceObserver.supportedEntryTypes = ["mark", "measure"];
  }
  G.MutationObserver = MutationObserver;
  G.MutationRecord = MutationRecord;
  // ResizeObserver: reports each element's box once when observed, then when it changes
  // size at a later frame.
  G.ResizeObserver = class ResizeObserver {
    constructor(cb) { this.cb = cb; this.els = new Map(); this._iv = null; }
    _check(first) {
      const out = [];
      for (const [el, last] of this.els) {
        const r = el.getBoundingClientRect();
        if (first.has(el) || r.width !== last.w || r.height !== last.h) {
          this.els.set(el, { w: r.width, h: r.height });
          const size = [{ inlineSize: r.width, blockSize: r.height }];
          out.push({ target: el, contentRect: { x: 0, y: 0, top: 0, left: 0, width: r.width, height: r.height, right: r.width, bottom: r.height }, borderBoxSize: size, contentBoxSize: size, devicePixelContentBoxSize: size });
        }
      }
      if (out.length) try { this.cb(out, this); } catch (e) { report(e); }
    }
    observe(el) {
      if (this.els.has(el)) return;
      this.els.set(el, { w: -1, h: -1 });
      const first = new Set([el]);
      G.requestAnimationFrame(() => this._check(first));
      if (!this._iv) this._iv = G.setInterval(() => this._check(new Set()), 250);
    }
    unobserve(el) { this.els.delete(el); if (!this.els.size && this._iv) { G.clearInterval(this._iv); this._iv = null; } }
    disconnect() { this.els.clear(); if (this._iv) { G.clearInterval(this._iv); this._iv = null; } }
  };
  G.IntersectionObserver = class { constructor(cb) { this.cb = cb; } observe(el) { G.setTimeout(() => this.cb([{ target: el, isIntersecting: true, intersectionRatio: 1, boundingClientRect: el.getBoundingClientRect() }], this), 0); } unobserve() {} disconnect() {} takeRecords() { return []; } };
  const ceProto = {
    define(name, cls, opts) {
      name = String(name).toLowerCase();
      if (CE.has(name)) throw new G.DOMException("the name \"" + name + "\" has already been used with this registry", "NotSupportedError");
      if (opts && opts.extends) return; // customized built-ins aren't supported
      const observed = Array.isArray(cls.observedAttributes) ? cls.observedAttributes.map((a) => String(a).toLowerCase()) : [];
      const d = { cls, observed };
      CE.set(name, d);
      CE_BY_CLASS.set(cls, name);
      // upgrade the ones already in the page (wrappers made before now included)
      for (const id of N.qsa(N.docEl(), name)) {
        let w = wrappers.get(id);
        if (w) ceUpgrade(w, d); else w = wrap(id);
        if (N.connected(id) && !ceConn.has(w)) { ceConn.add(w); ceCall(w, "connectedCallback"); }
      }
      const ws = CE_WAIT.get(name);
      if (ws) { CE_WAIT.delete(name); ws.forEach((r) => r(cls)); }
    },
    get(name) { const d = CE.get(String(name).toLowerCase()); return d ? d.cls : undefined; },
    getName(cls) { return CE_BY_CLASS.get(cls) || null; },
    whenDefined(name) {
      name = String(name).toLowerCase();
      const d = CE.get(name);
      if (d) return Promise.resolve(d.cls);
      return new Promise((r) => { if (!CE_WAIT.has(name)) CE_WAIT.set(name, []); CE_WAIT.get(name).push(r); });
    },
    upgrade(root) { if (root && root.__id !== undefined) N.qsa(root.__id, ceSel() || "x-none").forEach(wrap); },
  };
  function CustomElementRegistry() { throw new TypeError("Illegal constructor"); }
  CustomElementRegistry.prototype = ceProto;
  Object.defineProperty(ceProto, "constructor", { value: CustomElementRegistry, configurable: true, writable: true });
  G.CustomElementRegistry = CustomElementRegistry;
  G.customElements = Object.create(ceProto);
  G.CSS = { supports: () => false, escape: (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, (c) => "\\" + c) };
  G.crypto = { getRandomValues: (a) => { for (let i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256); return a; }, randomUUID: () => "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => { const r = (Math.random() * 16) | 0; return (c === "x" ? r : (r & 3) | 8).toString(16); }) };
  G.FormData = class { constructor(form) { this.p = new URLSearchParams(); if (form) form.elements.forEach((e) => { if (e.name && (!["checkbox", "radio"].includes(e.type) || e.checked)) this.p.append(e.name, e.value); }); } get(k) { return this.p.get(k); } getAll(k) { return this.p.getAll(k); } set(k, v) { this.p.set(k, v); } append(k, v) { this.p.append(k, v); } has(k) { return this.p.has(k); } delete(k) { this.p.delete(k); } entries() { return this.p.entries(); } [Symbol.iterator]() { return this.p.entries(); } toString() { return this.p.toString(); } };
  G.Image = function (w, h) { const i = G.document.createElement("img"); if (w) i.setAttribute("width", w); if (h) i.setAttribute("height", h); return i; };
  // ---------------- more platform interfaces ----------------
  {
    const ev = (name, base, fields) => { const C = class extends base { constructor(t, i) { super(t, i); i = i || {}; for (const [k, d] of Object.entries(fields)) this[k] = i[k] !== undefined ? i[k] : d; } }; Object.defineProperty(C, "name", { value: name }); G[name] = C; return C; };
    ev("WheelEvent", MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
    Object.assign(G.WheelEvent, { DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 });
    ev("DragEvent", MouseEvent, { dataTransfer: null });
    ev("TouchEvent", UIEvent, { touches: [], targetTouches: [], changedTouches: [], altKey: false, ctrlKey: false, metaKey: false, shiftKey: false });
    G.Touch = class Touch { constructor(i) { Object.assign(this, { identifier: 0, target: null, clientX: 0, clientY: 0, pageX: 0, pageY: 0, screenX: 0, screenY: 0, radiusX: 0, radiusY: 0, force: 0 }, i || {}); } };
    ev("CompositionEvent", UIEvent, { data: "" });
    ev("ClipboardEvent", Event, { clipboardData: null });
    ev("PopStateEvent", Event, { state: null });
    ev("HashChangeEvent", Event, { oldURL: "", newURL: "" });
    ev("PageTransitionEvent", Event, { persisted: false });
    ev("ProgressEvent", Event, { lengthComputable: false, loaded: 0, total: 0 });
    ev("StorageEvent", Event, { key: null, oldValue: null, newValue: null, url: "", storageArea: null });
    ev("FormDataEvent", Event, { formData: null });
    ev("PromiseRejectionEvent", Event, { promise: null, reason: undefined });
    ev("SecurityPolicyViolationEvent", Event, { blockedURI: "", violatedDirective: "", effectiveDirective: "", originalPolicy: "", disposition: "enforce" });
    ev("ToggleEvent", Event, { oldState: "", newState: "" });
    ev("AnimationEvent", Event, { animationName: "", elapsedTime: 0, pseudoElement: "" });
    ev("TransitionEvent", Event, { propertyName: "", elapsedTime: 0, pseudoElement: "" });
    ev("BeforeUnloadEvent", Event, { returnValue: "" });
    ev("DeviceOrientationEvent", Event, { alpha: null, beta: null, gamma: null, absolute: false });
    ev("MediaQueryListEvent", Event, { media: "", matches: false });
    ev("CloseEvent", Event, { code: 0, reason: "", wasClean: false });
    G.DataTransfer = class DataTransfer {
      constructor() { this._d = new Map(); this.dropEffect = "none"; this.effectAllowed = "all"; this.files = []; this.items = []; }
      get types() { return [...this._d.keys()]; }
      setData(t, v) { this._d.set(String(t), String(v)); } getData(t) { return this._d.get(String(t)) || ""; } clearData(t) { if (t === undefined) this._d.clear(); else this._d.delete(String(t)); } setDragImage() {}
    };
    // geometry
    class DOMRectReadOnly {
      constructor(x = 0, y = 0, w = 0, h = 0) { this._x = +x; this._y = +y; this._w = +w; this._h = +h; }
      get x() { return this._x; } get y() { return this._y; } get width() { return this._w; } get height() { return this._h; }
      get left() { return Math.min(this._x, this._x + this._w); } get right() { return Math.max(this._x, this._x + this._w); }
      get top() { return Math.min(this._y, this._y + this._h); } get bottom() { return Math.max(this._y, this._y + this._h); }
      toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, right: this.right, bottom: this.bottom, left: this.left }; }
      static fromRect(r) { r = r || {}; return new this(r.x, r.y, r.width, r.height); }
    }
    class DOMRect extends DOMRectReadOnly {
      set x(v) { this._x = +v; } set y(v) { this._y = +v; } set width(v) { this._w = +v; } set height(v) { this._h = +v; }
      get x() { return this._x; } get y() { return this._y; } get width() { return this._w; } get height() { return this._h; }
    }
    G.DOMRectReadOnly = DOMRectReadOnly; G.DOMRect = DOMRect;
    G.DOMPoint = G.DOMPointReadOnly = class DOMPoint { constructor(x = 0, y = 0, z = 0, w = 1) { this.x = x; this.y = y; this.z = z; this.w = w; } static fromPoint(p) { p = p || {}; return new this(p.x, p.y, p.z, p.w); } toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; } };
    G.DOMMatrix = G.DOMMatrixReadOnly = class DOMMatrix {
      constructor(init) { const v = Array.isArray(init) && init.length === 6 ? init : [1, 0, 0, 1, 0, 0]; [this.a, this.b, this.c, this.d, this.e, this.f] = v; this.is2D = true; }
      get m11() { return this.a; } get m12() { return this.b; } get m21() { return this.c; } get m22() { return this.d; } get m41() { return this.e; } get m42() { return this.f; }
      get isIdentity() { return this.a === 1 && this.b === 0 && this.c === 0 && this.d === 1 && this.e === 0 && this.f === 0; }
      multiply(m) { return new G.DOMMatrix([this.a * m.a + this.c * m.b, this.b * m.a + this.d * m.b, this.a * m.c + this.c * m.d, this.b * m.c + this.d * m.d, this.a * m.e + this.c * m.f + this.e, this.b * m.e + this.d * m.f + this.f]); }
      translate(x = 0, y = 0) { return this.multiply(new G.DOMMatrix([1, 0, 0, 1, x, y])); }
      scale(sx = 1, sy = sx) { return this.multiply(new G.DOMMatrix([sx, 0, 0, sy, 0, 0])); }
      rotate(deg = 0) { const r = deg * Math.PI / 180, c = Math.cos(r), s = Math.sin(r); return this.multiply(new G.DOMMatrix([c, s, -s, c, 0, 0])); }
      inverse() { const det = this.a * this.d - this.b * this.c; if (!det) return new G.DOMMatrix([NaN, NaN, NaN, NaN, NaN, NaN]); return new G.DOMMatrix([this.d / det, -this.b / det, -this.c / det, this.a / det, (this.c * this.f - this.d * this.e) / det, (this.b * this.e - this.a * this.f) / det]); }
      transformPoint(p) { p = p || {}; const x = p.x || 0, y = p.y || 0; return new G.DOMPoint(this.a * x + this.c * y + this.e, this.b * x + this.d * y + this.f, p.z || 0, p.w ?? 1); }
      toString() { return `matrix(${this.a}, ${this.b}, ${this.c}, ${this.d}, ${this.e}, ${this.f})`; }
    };
    // collections: our lists are arrays; these exist for instanceof and feature checks
    const listClass = (name) => { const C = function () { throw new TypeError("Illegal constructor"); }; Object.defineProperty(C, "name", { value: name }); C.prototype = Object.create(Array.prototype); C.prototype.item = function (i) { return this[i] ?? null; }; Object.defineProperty(C, Symbol.hasInstance, { value: (o) => Array.isArray(o) || (o != null && Object.getPrototypeOf(o) === C.prototype) }); G[name] = C; };
    listClass("NodeList"); listClass("HTMLCollection"); listClass("DOMTokenList"); listClass("NamedNodeMap");
    G.CSSStyleDeclaration = function CSSStyleDeclaration() { throw new TypeError("Illegal constructor"); };
    // files
    G.FileReader = class FileReader extends LocalTarget {
      constructor() { super(); this.readyState = 0; this.result = null; this.error = null; }
      _read(b, f) { this.readyState = 1; Promise.resolve(b && typeof b.text === "function" ? b.text() : String(b ?? "")).then((t) => { this.result = f(t); this.readyState = 2; for (const ty of ["load", "loadend"]) this.dispatchEvent(new Event(ty)); }); }
      readAsText(b) { this._read(b, (t) => t); }
      readAsDataURL(b) { this._read(b, (t) => "data:" + ((b && b.type) || "application/octet-stream") + ";base64," + btoa(unescape(encodeURIComponent(t)))); }
      readAsArrayBuffer(b) { this._read(b, (t) => new TextEncoder().encode(t).buffer); }
      readAsBinaryString(b) { this._read(b, (t) => t); }
      abort() { this.readyState = 2; }
    };
    G.FileReader.EMPTY = 0; G.FileReader.LOADING = 1; G.FileReader.DONE = 2;
    // parsing & serializing markup
    G.DOMParser = class DOMParser { parseFromString(str, type) { const d = G.document.implementation.createHTMLDocument(""); d.documentElement.innerHTML = String(str).replace(/^<!doctype[^>]*>/i, "").replace(/<\/?html[^>]*>/gi, ""); return d; } };
    G.XMLSerializer = class XMLSerializer { serializeToString(n) { return n.nodeType === 9 ? n.documentElement.outerHTML : n.nodeType === 1 ? n.outerHTML : n.nodeType === 11 ? n.childNodes.map((c) => c.outerHTML ?? c.textContent).join("") : n.textContent; } };
    G.Option = function Option(text, value, defSel, sel) { const o = G.document.createElement("option"); if (text !== undefined) o.textContent = text; if (value !== undefined) o.setAttribute("value", value); if (defSel) o.setAttribute("selected", ""); if (sel) o.selected = true; return o; };
    G.Audio = function Audio(src) { const a = G.document.createElement("audio"); if (src !== undefined) a.setAttribute("src", src); return a; };
    // media queries
    class MediaQueryList extends LocalTarget {
      constructor(q) { super(); this.media = String(q); this.onchange = null; }
      get matches() { return N.media(this.media); }
      addListener(fn) { this.addEventListener("change", fn); } removeListener(fn) { this.removeEventListener("change", fn); }
    }
    G.MediaQueryList = MediaQueryList;
    G.matchMedia = (q) => new MediaQueryList(q);
    G.FontFace = class FontFace { constructor(family, source, desc) { this.family = family; this.source = source; Object.assign(this, { style: "normal", weight: "normal", display: "auto" }, desc || {}); this.status = "loaded"; this.loaded = Promise.resolve(this); } load() { return Promise.resolve(this); } };
    G.visualViewport = Object.assign(new LocalTarget(), { offsetLeft: 0, offsetTop: 0, pageLeft: 0, pageTop: 0, scale: 1, get width() { return G.innerWidth; }, get height() { return G.innerHeight; } });
    G.EventSource = class EventSource extends LocalTarget { constructor(url) { super(); this.url = String(url); this.readyState = 2; this.withCredentials = false; setTimeout(() => { const e = new Event("error"); if (this.onerror) this.onerror(e); this.dispatchEvent(e); }, 0); } close() { this.readyState = 2; } };
    Object.assign(G.EventSource, { CONNECTING: 0, OPEN: 1, CLOSED: 2 });
    // streams: enough for feature checks and simple enqueue/read use
    G.ReadableStream = class ReadableStream {
      constructor(src) { this._q = []; this._done = false; this._wait = null; const c = this._c = { enqueue: (v) => { this._q.push(v); this._wake(); }, close: () => { this._done = true; this._wake(); }, error: (e) => { this._err = e; this._wake(); }, desiredSize: 1 }; this.locked = false; if (src && src.start) Promise.resolve().then(() => src.start(c)); this._pull = src && src.pull ? () => src.pull(c) : null; }
      _wake() { if (this._wait) { const w = this._wait; this._wait = null; w(); } }
      getReader() { this.locked = true; const st = this; return { read() { return new Promise(function go(res, rej) { if (st._err) return rej(st._err); if (st._q.length) return res({ value: st._q.shift(), done: false }); if (st._done) return res({ value: undefined, done: true }); st._wait = () => go(res, rej); if (st._pull) st._pull(); }); }, releaseLock() { st.locked = false; }, cancel() { st._done = true; return Promise.resolve(); }, closed: Promise.resolve() }; }
      cancel() { this._done = true; return Promise.resolve(); }
      pipeThrough(t, o) { this.pipeTo(t.writable, o).catch(() => {}); return t.readable; }
      async pipeTo(ws, o) { const r = this.getReader(); const w = ws.getWriter(); for (;;) { const { value, done } = await r.read(); if (done) break; await w.write(value); } if (!(o && o.preventClose)) await w.close(); }
      tee() { const a = new G.ReadableStream(), b = new G.ReadableStream(); (async () => { const r = this.getReader(); for (;;) { const { value, done } = await r.read(); if (done) break; a._c.enqueue(value); b._c.enqueue(value); } a._c.close(); b._c.close(); })(); return [a, b]; }
      async *[Symbol.asyncIterator]() { const r = this.getReader(); for (;;) { const { value, done } = await r.read(); if (done) return; yield value; } }
    };
    G.WritableStream = class WritableStream { constructor(sink) { this._s = sink || {}; this.locked = false; } getWriter() { const s = this._s; return { write: (c) => Promise.resolve(s.write && s.write(c)), close: () => Promise.resolve(s.close && s.close()), abort: () => Promise.resolve(), releaseLock() {}, ready: Promise.resolve(), closed: Promise.resolve() }; } };
    G.TransformStream = class TransformStream {
      constructor(tr) {
        tr = tr || {};
        this.readable = new G.ReadableStream();
        const c = this.readable._c;
        const ctl = { enqueue: (v) => c.enqueue(v), terminate: () => c.close(), error: (e) => c.error(e), desiredSize: 1 };
        if (tr.start) tr.start(ctl);
        this.writable = new G.WritableStream({
          write: (chunk) => (tr.transform ? tr.transform(chunk, ctl) : ctl.enqueue(chunk)),
          close: () => Promise.resolve(tr.flush && tr.flush(ctl)).then(() => c.close(), (e) => c.error(e)),
          abort: (e) => c.error(e),
        });
      }
    };
    // gzip / deflate, done by Drift in one go when the stream closes
    const zipStream = (fmt, compress) => {
      const parts = [];
      return new G.TransformStream({
        transform(ch) { parts.push(toBytes(ch).slice()); },
        flush(ctl) { const r = N.zip(bytesB64(concatBytes(parts)), fmt, compress); if (r == null) throw new TypeError("The compressed data was not valid " + fmt); ctl.enqueue(b64Bytes(r)); },
      });
    };
    const zipClass = (name, compress) => class {
      constructor(f) {
        f = String(f);
        if (!["gzip", "deflate", "deflate-raw"].includes(f)) throw new TypeError("Failed to construct '" + name + "': Unsupported compression format: '" + f + "'");
        const t = zipStream(f, compress); this.readable = t.readable; this.writable = t.writable;
      }
    };
    G.CompressionStream = zipClass("CompressionStream", true);
    G.DecompressionStream = zipClass("DecompressionStream", false);
    G.Crypto = function Crypto() { throw new TypeError("Illegal constructor"); };
    Object.setPrototypeOf(G.crypto, G.Crypto.prototype);
  }
  // AbortSignal keeps its own listeners (it isn't a DOM node)
  class AbortSignal {
    constructor() { this.aborted = false; this.reason = undefined; this.onabort = null; this.__l = []; }
    addEventListener(type, fn, opts) { if (type === "abort" && fn) this.__l.push({ fn, once: !!(opts && opts.once) }); }
    removeEventListener(type, fn) { this.__l = this.__l.filter((l) => l.fn !== fn); }
    dispatchEvent(ev) {
      const ls = this.__l; this.__l = ls.filter((l) => !l.once);
      if (typeof this.onabort === "function") { try { this.onabort.call(this, ev); } catch (e) { console.error(String(e)); } }
      for (const l of ls) { try { typeof l.fn === "function" ? l.fn.call(this, ev) : l.fn.handleEvent(ev); } catch (e) { console.error(String(e)); } }
      return true;
    }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    __abort(reason) {
      if (this.aborted) return;
      this.aborted = true;
      this.reason = reason === undefined ? new G.DOMException("signal is aborted without reason", "AbortError") : reason;
      this.dispatchEvent({ type: "abort", target: this, currentTarget: this });
    }
    static abort(reason) { const s = new AbortSignal(); s.__abort(reason); return s; }
    static timeout(ms) { const s = new AbortSignal(); setTimeout(() => s.__abort(new G.DOMException("signal timed out", "TimeoutError")), ms); return s; }
    static any(signals) {
      const s = new AbortSignal();
      for (const x of signals) { if (x.aborted) { s.__abort(x.reason); return s; } }
      for (const x of signals) x.addEventListener("abort", () => s.__abort(x.reason), { once: true });
      return s;
    }
  }
  G.AbortSignal = AbortSignal;
  // constructable stylesheets: rules are kept as text (Drift doesn't apply them yet),
  // and insertRule rejects text that isn't a rule, as feature checks expect
  class CSSStyleSheet {
    constructor() { this.__rules = []; this.disabled = false; this.media = []; }
    get cssRules() { return this.__rules.map((t) => ({ cssText: t, type: t.startsWith("@") ? 0 : 1, selectorText: t.slice(0, t.indexOf("{")).trim() })); }
    get rules() { return this.cssRules; }
    insertRule(rule, i = 0) {
      rule = String(rule).trim();
      const b = rule.indexOf("{");
      if (b <= 0 || !rule.endsWith("}") || !N.validSelector(rule.slice(0, b).trim()) && !rule.startsWith("@")) throw new G.DOMException("Failed to parse the rule '" + rule + "'", "SyntaxError");
      this.__rules.splice(i, 0, rule);
      return i;
    }
    deleteRule(i) { this.__rules.splice(i, 1); }
    addRule(sel, style, i) { return this.insertRule(sel + "{" + style + "}", i === undefined ? this.__rules.length : i); }
    removeRule(i) { this.deleteRule(i || 0); }
    replaceSync(text) { this.__rules = [String(text)]; }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
  }
  G.CSSStyleSheet = CSSStyleSheet;
  if (!("adoptedStyleSheets" in G.document)) G.document.adoptedStyleSheets = [];
  G.reportError = (e) => { console.error(String(e) + (e && e.stack ? "\n" + e.stack : "")); try { G.dispatchEvent({ type: "error", error: e, message: String(e && e.message || e) }); } catch (_) {} };
  G.AbortController = class { constructor() { this.signal = new AbortSignal(); } abort(reason) { this.signal.__abort(reason); } };
  G.Blob = class Blob {
    constructor(parts, o) { this._b = concatBytes([...(parts || [])].map(toBytes)); this.size = this._b.length; this.type = String((o && o.type) || "").toLowerCase(); }
    get _t() { return new G.TextDecoder().decode(this._b); }
    text() { return Promise.resolve(this._t); }
    arrayBuffer() { return Promise.resolve(this._b.slice().buffer); }
    bytes() { return Promise.resolve(this._b.slice()); }
    slice(a, b, type) {
      const n = this.size;
      a = a == null ? 0 : a < 0 ? Math.max(n + a, 0) : Math.min(a, n);
      b = b == null ? n : b < 0 ? Math.max(n + b, 0) : Math.min(b, n);
      return new G.Blob([this._b.slice(a, Math.max(a, b))], { type: type || "" });
    }
    stream() { const b = this._b; return new G.ReadableStream({ start(c) { if (b.length) c.enqueue(b.slice()); c.close(); } }); }
  };
  G.File = class File extends G.Blob { constructor(parts, name, o) { super(parts, o); this.name = String(name); this.lastModified = (o && o.lastModified) || Date.now(); this.webkitRelativePath = ""; } };
  G.Worker = class { constructor() {} postMessage() {} terminate() {} addEventListener() {} removeEventListener() {} };
  G.BroadcastChannel = class { postMessage() {} close() {} addEventListener() {} removeEventListener() {} };
  G.WebSocket = class { constructor() { G.setTimeout(() => this.onerror && this.onerror(new Event("error")), 0); } send() {} close() {} addEventListener() {} };
  G.indexedDB = undefined;
})(globalThis);
