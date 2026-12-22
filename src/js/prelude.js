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
    else w = Object.create(elementProto(N.tag(id)));
    Object.defineProperty(w, "__id", { value: id });
    wrappers.set(id, w);
    return w;
  }
  const idOf = (n) => (n && n.__id !== undefined ? n.__id : -1);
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

  class Node extends EventTarget {
    get nodeType() { return N.ntype(this.__id); }
    get nodeName() { const t = N.ntype(this.__id); return t === 3 ? "#text" : t === 9 ? "#document" : N.tag(this.__id).toUpperCase(); }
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
    set textContent(v) { N.setText(this.__id, v == null ? "" : String(v)); }
    get nodeValue() { return N.ntype(this.__id) === 3 ? N.text(this.__id) : null; }
    set nodeValue(v) { if (N.ntype(this.__id) === 3) N.setText(this.__id, String(v)); }
    appendChild(c) { if (c instanceof DocumentFragment) { c.childNodes.forEach((k) => N.insert(this.__id, k.__id, -1)); return c; } N.insert(this.__id, idOf(c), -1); return c; }
    insertBefore(c, ref) {
      if (c instanceof DocumentFragment) { c.childNodes.forEach((k) => N.insert(this.__id, k.__id, ref ? idOf(ref) : -1)); return c; }
      N.insert(this.__id, idOf(c), ref ? idOf(ref) : -1); return c;
    }
    removeChild(c) { N.detach(idOf(c)); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); N.detach(idOf(o)); return o; }
    cloneNode(deep) { return wrap(N.clone(this.__id, !!deep)); }
    contains(o) { return !!o && N.contains(this.__id, idOf(o)); }
    hasChildNodes() { return N.kids(this.__id).length > 0; }
    getRootNode() { return G.document; }
    remove() { N.detach(this.__id); }
    isEqualNode(o) { return o === this; }
    compareDocumentPosition() { return 0; }
  }
  function sib(n, d, el) {
    const p = N.parent(n.__id);
    if (p < 0) return null;
    let k = N.kids(p);
    if (el) k = k.filter((i) => N.ntype(i) === 1);
    const i = k.indexOf(n.__id) + d;
    return i >= 0 && i < k.length ? wrap(k[i]) : null;
  }

  class Text extends Node {
    get data() { return N.text(this.__id); }
    set data(v) { N.setText(this.__id, String(v)); }
    get length() { return N.text(this.__id).length; }
    get wholeText() { return this.data; }
  }
  class Comment extends Text {}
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
    get dataset() {
      const el = this;
      return new Proxy({}, {
        get(_, k) { return typeof k === "string" ? el.getAttribute("data-" + kebab(k)) ?? undefined : undefined; },
        set(_, k, v) { el.setAttribute("data-" + kebab(String(k)), String(v)); return true; },
        has(_, k) { return el.hasAttribute("data-" + kebab(String(k))); },
      });
    }
    get attributes() { const a = N.attrs(this.__id); const out = []; for (let i = 0; i < a.length; i += 2) out.push({ name: a[i], value: a[i + 1], nodeName: a[i], nodeValue: a[i + 1] }); return out; }
    getAttribute(n) { return N.getA(this.__id, String(n).toLowerCase()); }
    setAttribute(n, v) { N.setA(this.__id, String(n).toLowerCase(), String(v)); }
    removeAttribute(n) { N.remA(this.__id, String(n).toLowerCase()); }
    hasAttribute(n) { return N.getA(this.__id, String(n).toLowerCase()) !== null; }
    toggleAttribute(n, f) { const h = this.hasAttribute(n); const w = f === undefined ? !h : !!f; if (w) this.setAttribute(n, ""); else this.removeAttribute(n); return w; }
    getAttributeNames() { return this.attributes.map((a) => a.name); }
    get children() { return list(N.kids(this.__id).filter((i) => N.ntype(i) === 1)); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.children[0] || null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get nextElementSibling() { return sib(this, 1, true); }
    get previousElementSibling() { return sib(this, -1, true); }
    get innerHTML() { return N.html(this.__id, false); }
    set innerHTML(v) { N.setHtml(this.__id, String(v)); }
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
    querySelector(s) { return wrap(N.qs(this.__id, String(s))); }
    querySelectorAll(s) { return list(N.qsa(this.__id, String(s))); }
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
    attachShadow() { return this; }
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, onfinish: null }; }
    getAnimations() { return []; }
  }

  // form controls: value lives in Drift's form state
  class HTMLInputElement extends Element {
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
  class HTMLFormElement extends Element {
    get elements() { return this.querySelectorAll("input, select, textarea, button"); }
    get action() { return this.getAttribute("action") || G.location.href; }
    get method() { return (this.getAttribute("method") || "get").toLowerCase(); }
    submit() { N.submit(this.__id); }
    requestSubmit() { if (dispatch(this.__id, new Event("submit", { bubbles: true, cancelable: true }))) N.submit(this.__id); }
    reset() {}
    checkValidity() { return true; }
  }
  class HTMLAnchorElement extends Element {
    get href() { const h = this.getAttribute("href"); return h == null ? "" : N.resolve(h); }
    set href(v) { this.setAttribute("href", v); }
  }
  class HTMLImageElement extends Element {
    get src() { const h = this.getAttribute("src"); return h == null ? "" : N.resolve(h); }
    set src(v) { this.setAttribute("src", v); }
    get complete() { return true; }
    get naturalWidth() { return this.offsetWidth; }
    get naturalHeight() { return this.offsetHeight; }
    decode() { return Promise.resolve(); }
  }
  class HTMLTemplateElement extends Element {
    get content() { const f = G.document.createDocumentFragment(); this.childNodes.forEach((c) => f.appendChild(c.cloneNode(true))); return f; }
  }
  class HTMLCanvasElement extends Element {
    getContext() { return null; }
    toDataURL() { return ""; }
  }
  class HTMLSelectElement extends HTMLInputElement {
    get options() { return this.querySelectorAll("option"); }
    get selectedIndex() { const v = this.value; return this.options.findIndex((o) => (o.getAttribute("value") ?? o.textContent) === v); }
  }
  class HTMLElement extends Element {}
  const PROTOS = {
    input: HTMLInputElement, textarea: HTMLInputElement, select: HTMLSelectElement, button: HTMLInputElement,
    form: HTMLFormElement, a: HTMLAnchorElement, img: HTMLImageElement, template: HTMLTemplateElement, canvas: HTMLCanvasElement,
  };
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
    createElementNS(_, t) { return this.createElement(t); }
    createTextNode(s) { return wrap(N.createText(String(s))); }
    createComment() { return wrap(N.createText("")); }
    createDocumentFragment() { const f = Object.create(DocumentFragment.prototype); Object.defineProperty(f, "__id", { value: N.create("#fragment") }); wrappers.set(f.__id, f); return f; }
    createEvent() { return new Event(""); }
    createRange() { return { setStart() {}, setEnd() {}, selectNodeContents() {}, collapse() {}, getBoundingClientRect: () => ({ x: 0, y: 0, width: 0, height: 0, top: 0, left: 0, right: 0, bottom: 0 }), createContextualFragment: (h) => { const d = this.createElement("div"); d.innerHTML = h; const f = this.createDocumentFragment(); d.childNodes.forEach((c) => f.appendChild(c)); return f; } }; }
    createTreeWalker(root) { const all = [root, ...root.querySelectorAll("*")]; let i = 0; return { currentNode: root, nextNode() { i++; return (this.currentNode = all[i] || null); } }; }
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
  class CustomEvent extends Event { constructor(t, i) { super(t, i); } }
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
  function report(e) { N.log("error", (e && e.stack) || String(e)); }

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
  G.queueMicrotask = (fn) => Promise.resolve().then(fn);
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
  Object.setPrototypeOf(G, EventTarget.prototype);
  Object.assign(G, {
    window: G, self: G, globalThis: G, top: G, parent: G, frames: G, opener: null, document: doc, closed: false, frameElement: null,
    Node, Text, Comment, Element, HTMLElement, HTMLInputElement, HTMLFormElement, HTMLAnchorElement, HTMLImageElement, HTMLTemplateElement, HTMLCanvasElement, HTMLSelectElement,
    HTMLDivElement: HTMLElement, HTMLSpanElement: HTMLElement, HTMLButtonElement: HTMLInputElement, HTMLTextAreaElement: HTMLInputElement, HTMLScriptElement: HTMLElement, HTMLStyleElement: HTMLElement, HTMLBodyElement: HTMLElement, HTMLIFrameElement: HTMLElement, HTMLVideoElement: HTMLElement, HTMLMediaElement: HTMLElement, SVGElement: HTMLElement,
    Document, HTMLDocument: Document, DocumentFragment, EventTarget, Event, UIEvent, MouseEvent, PointerEvent, KeyboardEvent, FocusEvent, InputEvent, CustomEvent, SubmitEvent,
    innerWidth: N.vw(), innerHeight: N.vh(), outerWidth: N.vw(), outerHeight: N.vh(), devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0,
    screen: { width: 1920, height: 1080, availWidth: 1920, availHeight: 1080, colorDepth: 24, pixelDepth: 24, orientation: { type: "landscape-primary", angle: 0, addEventListener() {} } },
    scrollTo() {}, scrollBy() {}, scroll() {}, focus() {}, blur() {}, print() {}, stop() {}, close() {}, postMessage() {}, moveTo() {}, resizeTo() {},
    alert: (m) => N.log("alert", String(m)), confirm: (m) => { N.log("confirm", String(m)); return true; }, prompt: () => null,
    getComputedStyle: (el) => computedStyle(el),
    matchMedia: (q) => ({ matches: N.media(String(q)), media: q, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, onchange: null }),
    open: (u) => { N.open(u ? N.resolve(String(u)) : "about:blank"); return null; },
    isSecureContext: N.secure(), origin: N.origin(), crossOriginIsolated: false,
  });
  G.console = {};
  ["log", "info", "warn", "error", "debug", "trace", "table", "dir"].forEach((k) => (G.console[k] = (...a) => N.log(k, a.map(fmt).join(" "))));
  G.console.group = G.console.groupCollapsed = G.console.groupEnd = G.console.time = G.console.timeEnd = G.console.count = G.console.assert = () => {};
  function fmt(v) { if (typeof v === "string") return v; try { return v instanceof Element ? "<" + v.localName + ">" : JSON.stringify(v); } catch (e) { return String(v); } }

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
    sendBeacon: () => true, vibrate: () => false, mediaDevices: undefined, serviceWorker: undefined,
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
    constructor(body, init) { init = init || {}; this._t = body == null ? "" : String(body); this.status = init.status ?? 200; this.ok = this.status >= 200 && this.status < 300; this.statusText = init.statusText || ""; this.headers = new Headers(init.headers); this.url = init.url || ""; this.redirected = false; this.type = "basic"; this.bodyUsed = false; }
    text() { return Promise.resolve(this._t); }
    json() { return new Promise((res, rej) => { try { res(JSON.parse(this._t)); } catch (e) { rej(e); } }); }
    blob() { return Promise.resolve({ size: this._t.length, type: this.headers.get("content-type") || "", text: () => Promise.resolve(this._t) }); }
    arrayBuffer() { return Promise.resolve(new TextEncoder().encode(this._t).buffer); }
    clone() { return new Response(this._t, { status: this.status, headers: this.headers, url: this.url }); }
  }
  class Request { constructor(u, o) { this.url = typeof u === "string" ? u : u.url; Object.assign(this, o || {}); this.headers = new Headers(o && o.headers); this.method = (o && o.method) || "GET"; } }
  function doFetch(method, url, body, headers) {
    if (N.lna(String(url)) !== "ok") return { status: 0, text: "", url: "", ct: "" };
    const r = N.fetch(String(method).toUpperCase(), N.resolve(String(url)), body == null ? "" : typeof body === "string" ? body : body instanceof URLSearchParams ? body.toString() : JSON.stringify(body), JSON.stringify(headers || {}));
    return { status: r[0], text: r[1], url: r[2], ct: r[3] };
  }
  G.fetch = function (input, opts) {
    opts = opts || {};
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
    const method = opts.method || (input && input.method) || "GET";
    const hdrs = opts.headers instanceof Headers ? Object.fromEntries(opts.headers.m) : opts.headers || {};
    const gate = N.lna(String(url)) === "prompt" ? askPerm("local-network-access") : Promise.resolve("granted");
    return gate.then(() => new Promise((resolve, reject) => {
      G.setTimeout(() => {
        try {
          const r = doFetch(method, url, opts.body, hdrs);
          if (r.status === 0) reject(new TypeError("Failed to fetch"));
          else resolve(new Response(r.text, { status: r.status, url: r.url, headers: { "content-type": r.ct } }));
        } catch (e) { reject(new TypeError("Failed to fetch")); }
      }, 0);
    }));
  };
  G.Headers = Headers; G.Response = Response; G.Request = Request;
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.responseText = ""; this.response = ""; this.responseType = ""; this._h = {}; this.onload = this.onerror = this.onreadystatechange = this.onloadend = null; this.withCredentials = false; this.timeout = 0; this.upload = { addEventListener() {} }; }
    open(m, u, async) { this._m = m; this._u = u; this._async = async !== false; this.readyState = 1; }
    setRequestHeader(k, v) { this._h[k] = v; }
    getResponseHeader(k) { return String(k).toLowerCase() === "content-type" ? this._ct || null : null; }
    getAllResponseHeaders() { return this._ct ? "content-type: " + this._ct + "\r\n" : ""; }
    overrideMimeType() {}
    abort() { this._aborted = true; }
    send(body) {
      if (!this._async && !N.policy("sync-xhr")) throw new DOMException("Synchronous XMLHttpRequest is disabled by the page's Permissions Policy.", "NetworkError");
      const run = () => {
        if (this._aborted) return;
        let r;
        try { r = doFetch(this._m, this._u, body, this._h); } catch (e) { r = { status: 0, text: "" }; }
        this.status = r.status; this.responseText = r.text; this._ct = r.ct; this.responseURL = r.url;
        this.response = this.responseType === "json" ? (() => { try { return JSON.parse(r.text); } catch (e) { return null; } })() : r.text;
        this.readyState = 4;
        const fire = (t) => { const h = this["on" + t]; const ev = new Event(t); ev.target = this; if (typeof h === "function") try { h.call(this, ev); } catch (e) { report(e); } };
        fire("readystatechange");
        fire(r.status ? "load" : "error");
        fire("loadend");
      };
      if (this._async) {
        if (N.lna(String(this._u)) === "prompt") askPerm("local-network-access").then(() => run());
        else G.setTimeout(run, 0);
      } else run();
    }
  }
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
      if (!r) throw new TypeError("Invalid URL: " + u);
      this._set(r);
    }
    _set(r) { [this.href, this.protocol, this.host, this.hostname, this.port, this.pathname, this.search, this.hash, this.origin] = r; this.searchParams = new URLSearchParams(this.search); this.username = ""; this.password = ""; }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(u, b) { return !!N.parseUrl(String(u), b === undefined ? "" : String(b)); }
    static createObjectURL() { return "blob:drift"; }
    static revokeObjectURL() {}
  }
  G.URL = URL; G.URLSearchParams = URLSearchParams;
  G.TextEncoder = class { encode(s) { const u = unescape(encodeURIComponent(String(s))); const a = new Uint8Array(u.length); for (let i = 0; i < u.length; i++) a[i] = u.charCodeAt(i); return a; } };
  G.TextDecoder = class { decode(a) { if (!a) return ""; const b = new Uint8Array(a.buffer || a); let s = ""; for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]); try { return decodeURIComponent(escape(s)); } catch (e) { return s; } } };
  G.atob = (s) => N.b64(String(s), false);
  G.btoa = (s) => N.b64(String(s), true);
  G.performance = { now: () => N.now(), timeOrigin: Date.now(), mark() {}, measure() {}, getEntriesByType: () => [], getEntriesByName: () => [] };
  const noopObserver = class { constructor(cb) { this.cb = cb; } observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } };
  G.MutationObserver = noopObserver; G.ResizeObserver = noopObserver; G.PerformanceObserver = noopObserver;
  G.IntersectionObserver = class { constructor(cb) { this.cb = cb; } observe(el) { G.setTimeout(() => this.cb([{ target: el, isIntersecting: true, intersectionRatio: 1, boundingClientRect: el.getBoundingClientRect() }], this), 0); } unobserve() {} disconnect() {} takeRecords() { return []; } };
  G.customElements = { define() {}, get() {}, whenDefined: () => Promise.resolve() };
  G.CSS = { supports: () => false, escape: (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, (c) => "\\" + c) };
  G.crypto = { getRandomValues: (a) => { for (let i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256); return a; }, randomUUID: () => "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => { const r = (Math.random() * 16) | 0; return (c === "x" ? r : (r & 3) | 8).toString(16); }) };
  G.FormData = class { constructor(form) { this.p = new URLSearchParams(); if (form) form.elements.forEach((e) => { if (e.name && (!["checkbox", "radio"].includes(e.type) || e.checked)) this.p.append(e.name, e.value); }); } get(k) { return this.p.get(k); } getAll(k) { return this.p.getAll(k); } set(k, v) { this.p.set(k, v); } append(k, v) { this.p.append(k, v); } has(k) { return this.p.has(k); } delete(k) { this.p.delete(k); } entries() { return this.p.entries(); } [Symbol.iterator]() { return this.p.entries(); } toString() { return this.p.toString(); } };
  G.Image = function (w, h) { const i = G.document.createElement("img"); if (w) i.setAttribute("width", w); if (h) i.setAttribute("height", h); return i; };
  G.AbortController = class { constructor() { this.signal = { aborted: false, addEventListener() {}, removeEventListener() {} }; } abort() { this.signal.aborted = true; } };
  G.Blob = class { constructor(parts, o) { this._t = (parts || []).join(""); this.size = this._t.length; this.type = (o && o.type) || ""; } text() { return Promise.resolve(this._t); } };
  G.Worker = class { constructor() {} postMessage() {} terminate() {} addEventListener() {} };
  G.BroadcastChannel = class { postMessage() {} close() {} addEventListener() {} };
  G.WebSocket = class { constructor() { G.setTimeout(() => this.onerror && this.onerror(new Event("error")), 0); } send() {} close() {} addEventListener() {} };
  G.indexedDB = undefined;
})(globalThis);
