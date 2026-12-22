// A small Intl for Drift's engine (boa is built without ICU, which would clash with
// Servo's). Everything formats as English (en-US): numbers, currencies, dates, relative
// times, plurals, lists, collation and grapheme segmentation, with the options sites
// actually use. Time zones: the machine's local zone and UTC.
(function (G) {
  "use strict";
  if (G.Intl) return;
  const LOCALE = "en-US";
  const pick = (l) => {
    const f = Array.isArray(l) ? l[0] : l;
    return typeof f === "string" && /^en\b/i.test(f) ? f : LOCALE;
  };
  const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

  // ---------------- numbers ----------------
  function group(intStr, sep) {
    let out = "";
    for (let i = 0; i < intStr.length; i++) {
      if (i && (intStr.length - i) % 3 === 0) out += sep;
      out += intStr[i];
    }
    return out;
  }
  function fixed(n, minF, maxF, minSig, maxSig) {
    let s;
    if (maxSig !== undefined) {
      s = n === 0 ? "0" : Number(n.toPrecision(Math.min(21, Math.max(1, maxSig)))).toString();
      if (s.includes("e")) s = Number(s).toFixed(Math.max(0, maxSig - Math.floor(Math.log10(Math.abs(n))) - 1));
      if (minSig) {
        const digits = s.replace(/^-?0*\.?0*/, "").replace(".", "").length;
        if (digits < minSig) s = Number(s).toFixed(Math.max(0, (s.split(".")[1] || "").length + minSig - digits));
      }
      return s;
    }
    s = n.toFixed(maxF);
    if (maxF > minF && s.includes(".")) {
      s = s.replace(/0+$/, "");
      const frac = s.split(".")[1] || "";
      if (frac.length < minF) s = s.replace(/\.?$/, ".") + "0".repeat(minF - frac.length);
      s = s.replace(/\.$/, "");
    }
    return s;
  }
  const CURRENCY = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", INR: "₹", CNY: "CN¥", CAD: "CA$", AUD: "A$", KRW: "₩", BRL: "R$", MXN: "MX$", CHF: "CHF" };
  class NumberFormat {
    constructor(locales, o) {
      o = o || {};
      this.o = {
        locale: pick(locales), style: o.style || "decimal", currency: o.currency ? String(o.currency).toUpperCase() : undefined,
        currencyDisplay: o.currencyDisplay || "symbol", unit: o.unit, unitDisplay: o.unitDisplay || "short",
        notation: o.notation || "standard", compactDisplay: o.compactDisplay || "short", signDisplay: o.signDisplay || "auto",
        useGrouping: o.useGrouping === undefined ? true : o.useGrouping !== false && o.useGrouping !== "false",
        minimumIntegerDigits: o.minimumIntegerDigits || 1,
        minimumSignificantDigits: o.minimumSignificantDigits, maximumSignificantDigits: o.maximumSignificantDigits,
      };
      const dflt = this.o.style === "currency" ? (this.o.currency === "JPY" || this.o.currency === "KRW" ? 0 : 2) : 0;
      const dMax = this.o.style === "currency" ? dflt : this.o.style === "percent" ? 0 : 3;
      let minF = o.minimumFractionDigits, maxF = o.maximumFractionDigits;
      if (minF === undefined && maxF === undefined) { minF = dflt; maxF = Math.max(dflt, dMax); }
      else if (minF === undefined) minF = Math.min(dflt, maxF);
      else if (maxF === undefined) maxF = Math.max(minF, dMax);
      this.o.minimumFractionDigits = minF;
      this.o.maximumFractionDigits = Math.max(minF, maxF);
      if (this.o.minimumSignificantDigits !== undefined && this.o.maximumSignificantDigits === undefined) this.o.maximumSignificantDigits = 21;
      if (this.o.maximumSignificantDigits !== undefined && this.o.minimumSignificantDigits === undefined) this.o.minimumSignificantDigits = 1;
    }
    static supportedLocalesOf(l) { return (Array.isArray(l) ? l : l ? [l] : []).filter((x) => /^en\b/i.test(x)); }
    resolvedOptions() { return Object.assign({ numberingSystem: "latn" }, this.o); }
    get format() { return (n) => this.formatToParts(n).map((p) => p.value).join(""); }
    formatRange(a, b) { return this.format(a) + "–" + this.format(b); }
    formatToParts(n) {
      const o = this.o;
      n = typeof n === "bigint" ? Number(n) : Number(n);
      const parts = [];
      if (Number.isNaN(n)) return [{ type: "nan", value: "NaN" }];
      const neg = n < 0 || Object.is(n, -0);
      let v = Math.abs(n);
      if (o.style === "percent") v *= 100;
      let suffix = "";
      let minF = o.minimumFractionDigits, maxF = o.maximumFractionDigits, minS = o.minimumSignificantDigits, maxS = o.maximumSignificantDigits;
      if (o.notation === "compact" && v >= 1000) {
        const units = o.compactDisplay === "long" ? [[1e12, " trillion"], [1e9, " billion"], [1e6, " million"], [1e3, " thousand"]] : [[1e12, "T"], [1e9, "B"], [1e6, "M"], [1e3, "K"]];
        for (const [d, u] of units) if (v >= d) { v /= d; suffix = u; break; }
        if (maxS === undefined && minF === 0) { maxS = v < 100 ? 2 : 3; minS = 1; }
      } else if (o.notation === "compact" && maxS === undefined && minF === 0) { maxS = 2; minS = 1; if (v >= 100) maxS = 3; }
      if (Number.isFinite(v) === false) parts.push({ type: "infinity", value: "∞" });
      else {
        let s = fixed(v, minF, maxF, minS, maxS);
        if (Number(s) === 0 && o.signDisplay !== "negative" && neg && o.signDisplay !== "always" && o.signDisplay !== "exceptZero") {}
        let [i, f] = s.split(".");
        if (i.length < o.minimumIntegerDigits) i = "0".repeat(o.minimumIntegerDigits - i.length) + i;
        const g = o.useGrouping && !(o.useGrouping === "min2" && i.length < 5) ? group(i, ",") : i;
        g.split(",").forEach((chunk, k) => { if (k) parts.push({ type: "group", value: "," }); parts.push({ type: "integer", value: chunk }); });
        if (f) { parts.push({ type: "decimal", value: "." }); parts.push({ type: "fraction", value: f }); }
        if (suffix) parts.push({ type: "compact", value: suffix });
      }
      const zero = parts.every((p) => p.type !== "integer" && p.type !== "fraction" || /^0*$/.test(p.value));
      let sign = "";
      if (o.signDisplay === "never") sign = "";
      else if (o.signDisplay === "always") sign = neg ? "-" : "+";
      else if (o.signDisplay === "exceptZero") sign = zero ? "" : neg ? "-" : "+";
      else if (o.signDisplay === "negative") sign = neg && !zero ? "-" : "";
      else sign = neg && !(zero && !Object.is(n, -0) && n === 0) ? "-" : "";
      if (sign) parts.unshift({ type: sign === "-" ? "minusSign" : "plusSign", value: sign });
      if (o.style === "percent") parts.push({ type: "percentSign", value: "%" });
      if (o.style === "currency") {
        const c = o.currency || "USD";
        const sym = o.currencyDisplay === "code" ? c + "\u00a0" : o.currencyDisplay === "name" ? null : CURRENCY[c] || c + "\u00a0";
        if (sym === null) parts.push({ type: "literal", value: " " }, { type: "currency", value: c === "USD" ? (Math.abs(n) === 1 ? "US dollar" : "US dollars") : c });
        else parts.splice(sign ? 1 : 0, 0, { type: "currency", value: sym });
      }
      if (o.style === "unit" && o.unit) {
        const u = String(o.unit);
        const short = { second: "sec", minute: "min", hour: "hr", day: "day", week: "wk", month: "mth", year: "yr", byte: "byte", kilobyte: "kB", megabyte: "MB", gigabyte: "GB", terabyte: "TB", percent: "%", millisecond: "ms", kilometer: "km", meter: "m", celsius: "°C", fahrenheit: "°F" };
        const narrow = { kilobyte: "kB", megabyte: "MB", gigabyte: "GB", terabyte: "TB", byte: "B", percent: "%", celsius: "°C", millisecond: "ms" };
        if (o.unitDisplay === "long") parts.push({ type: "literal", value: " " }, { type: "unit", value: u + (Math.abs(n) === 1 ? "" : "s") });
        else if (o.unitDisplay === "narrow" && narrow[u]) parts.push({ type: "unit", value: narrow[u] });
        else { const w = short[u] || u; parts.push({ type: "literal", value: w === "%" || w.startsWith("°") ? "" : " " }, { type: "unit", value: w }); }
      }
      return parts.filter((p) => p.value !== "");
    }
  }

  // ---------------- dates ----------------
  const pad = (n, w = 2) => String(n).padStart(w, "0");
  function fields(d, tz) {
    const utc = tz && /^(utc|gmt|etc\/utc|etc\/gmt)$/i.test(tz);
    return utc
      ? { y: d.getUTCFullYear(), m: d.getUTCMonth(), d: d.getUTCDate(), wd: d.getUTCDay(), h: d.getUTCHours(), mi: d.getUTCMinutes(), s: d.getUTCSeconds(), ms: d.getUTCMilliseconds(), off: 0 }
      : { y: d.getFullYear(), m: d.getMonth(), d: d.getDate(), wd: d.getDay(), h: d.getHours(), mi: d.getMinutes(), s: d.getSeconds(), ms: d.getMilliseconds(), off: -d.getTimezoneOffset() };
  }
  const LOCAL_TZ = (() => { try { return G.__n && G.__n.tz ? G.__n.tz() : "UTC"; } catch (e) { return "UTC"; } })();
  class DateTimeFormat {
    constructor(locales, o) {
      o = Object.assign({}, o || {});
      const has = ["weekday", "era", "year", "month", "day", "hour", "minute", "second", "fractionalSecondDigits", "dayPeriod", "timeZoneName"].some((k) => o[k] !== undefined);
      if (!has && !o.dateStyle && !o.timeStyle) { o.year = "numeric"; o.month = "numeric"; o.day = "numeric"; }
      if (o.dateStyle) {
        const ds = { full: { weekday: "long", year: "numeric", month: "long", day: "numeric" }, long: { year: "numeric", month: "long", day: "numeric" }, medium: { year: "numeric", month: "short", day: "numeric" }, short: { year: "2-digit", month: "numeric", day: "numeric" } }[o.dateStyle];
        Object.assign(o, ds);
      }
      if (o.timeStyle) {
        Object.assign(o, { hour: "numeric", minute: "2-digit" }, o.timeStyle === "short" ? {} : { second: "2-digit" }, o.timeStyle === "full" || o.timeStyle === "long" ? { timeZoneName: "short" } : {});
      }
      this.o = o;
      this.locale = pick(locales);
      this.tz = o.timeZone ? String(o.timeZone) : LOCAL_TZ;
      this.h12 = o.hour12 !== undefined ? !!o.hour12 : o.hourCycle ? o.hourCycle === "h12" || o.hourCycle === "h11" : true;
    }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() {
      const r = { locale: this.locale, calendar: "gregory", numberingSystem: "latn", timeZone: this.tz };
      for (const k of ["weekday", "era", "year", "month", "day", "hour", "minute", "second", "timeZoneName", "dateStyle", "timeStyle"]) if (this.o[k] !== undefined) r[k] = this.o[k];
      if (this.o.hour !== undefined) { r.hour12 = this.h12; r.hourCycle = this.h12 ? "h12" : "h23"; }
      return r;
    }
    get format() { return (d) => this.formatToParts(d).map((p) => p.value).join(""); }
    formatRange(a, b) { return this.format(a) + " – " + this.format(b); }
    formatToParts(date) {
      const d = date === undefined ? new Date() : date instanceof Date ? date : new Date(date);
      if (isNaN(d.getTime())) throw new RangeError("Invalid time value");
      const o = this.o, f = fields(d, this.tz), P = [];
      const lit = (v) => P.push({ type: "literal", value: v });
      const monthText = o.month === "long" ? MONTHS[f.m] : o.month === "short" ? MONTHS[f.m].slice(0, 3) : o.month === "narrow" ? MONTHS[f.m][0] : null;
      const dateParts = [];
      if (o.weekday) dateParts.push("weekday");
      const wd = o.weekday === "long" ? DAYS[f.wd] : o.weekday === "short" ? DAYS[f.wd].slice(0, 3) : DAYS[f.wd][0];
      const yv = o.year === "2-digit" ? pad(f.y % 100) : String(f.y);
      const dv = o.day === "2-digit" ? pad(f.d) : String(f.d);
      const hasDate = o.year || o.month || o.day;
      if (o.weekday) { P.push({ type: "weekday", value: wd }); if (hasDate) lit(", "); }
      if (monthText) {
        // "Dec 22, 2026" / "December 2026" / "Dec 22"
        P.push({ type: "month", value: monthText });
        if (o.day) { lit(" "); P.push({ type: "day", value: dv }); }
        if (o.year) { lit(o.day ? ", " : " "); P.push({ type: "year", value: yv }); }
      } else if (o.month || o.day || o.year) {
        const seq = [];
        if (o.month) seq.push({ type: "month", value: o.month === "2-digit" ? pad(f.m + 1) : String(f.m + 1) });
        if (o.day) seq.push({ type: "day", value: dv });
        if (o.year) seq.push({ type: "year", value: yv });
        seq.forEach((p, i) => { if (i) lit("/"); P.push(p); });
      }
      if (o.hour || o.minute || o.second) {
        if (hasDate || o.weekday) lit(", ");
        let h = f.h;
        const t = [];
        if (o.hour) { let hv = this.h12 ? (h % 12 || 12) : h; t.push({ type: "hour", value: o.hour === "2-digit" || (!this.h12 && o.minute) ? pad(hv) : String(hv) }); }
        if (o.minute !== undefined) t.push({ type: "minute", value: pad(f.mi) });
        if (o.second !== undefined) t.push({ type: "second", value: pad(f.s) });
        t.forEach((p, i) => { if (i) lit(":"); P.push(p); });
        if (o.fractionalSecondDigits) { lit("."); P.push({ type: "fractionalSecond", value: pad(f.ms, 3).slice(0, o.fractionalSecondDigits) }); }
        if (o.hour && this.h12) { lit(" "); P.push({ type: "dayPeriod", value: h < 12 ? "AM" : "PM" }); }
      }
      if (o.timeZoneName) {
        lit(" ");
        let name;
        if (/^(utc|gmt|etc\/utc)$/i.test(this.tz)) name = "UTC";
        else { const m = f.off, s = m < 0 ? "-" : "+", a = Math.abs(m); name = m === 0 ? "GMT" : "GMT" + s + Math.floor(a / 60) + (a % 60 ? ":" + pad(a % 60) : ""); }
        P.push({ type: "timeZoneName", value: name });
      }
      return P;
    }
  }

  // ---------------- the rest ----------------
  class RelativeTimeFormat {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), numeric: o.numeric || "always", style: o.style || "long", numberingSystem: "latn" }; }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() { return Object.assign({}, this.o); }
    format(v, unit) { return this.formatToParts(v, unit).map((p) => p.value).join(""); }
    formatToParts(v, unit) {
      v = Number(v);
      unit = String(unit).replace(/s$/, "");
      const UNITS = ["second", "minute", "hour", "day", "week", "month", "quarter", "year"];
      if (!UNITS.includes(unit)) throw new RangeError("Invalid unit argument for format() '" + unit + "'");
      if (this.o.numeric === "auto") {
        const words = { day: { "-1": "yesterday", 0: "today", 1: "tomorrow" }, year: { "-1": "last year", 0: "this year", 1: "next year" }, month: { "-1": "last month", 0: "this month", 1: "next month" }, week: { "-1": "last week", 0: "this week", 1: "next week" }, quarter: { "-1": "last quarter", 0: "this quarter", 1: "next quarter" }, hour: { 0: "this hour" }, minute: { 0: "this minute" }, second: { 0: "now" } };
        const w = words[unit] && words[unit][Object.is(v, -0) ? 0 : v];
        if (w) return [{ type: "literal", value: w }];
      }
      const n = Math.abs(v);
      const shortU = { second: "sec.", minute: "min.", hour: "hr.", day: "day", week: "wk.", month: "mo.", quarter: "qtr.", year: "yr." };
      let name = this.o.style === "long" ? unit + (n === 1 ? "" : "s") : shortU[unit];
      if (this.o.style !== "long" && unit === "day" && n !== 1) name = "days";
      if (this.o.style !== "long" && unit === "quarter" && n !== 1) name = "qtrs.";
      const num = new NumberFormat(LOCALE).formatToParts(n).map((p) => Object.assign(p, { unit }));
      const past = v < 0 || Object.is(v, -0);
      return past ? [...num, { type: "literal", value: " " + name + " ago" }] : [{ type: "literal", value: "in " }, ...num, { type: "literal", value: " " + name }];
    }
  }
  class PluralRules {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), type: o.type || "cardinal" }; }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() { return Object.assign({ pluralCategories: this.o.type === "ordinal" ? ["few", "one", "two", "other"] : ["one", "other"] }, this.o); }
    select(n) {
      n = Number(n);
      if (this.o.type === "ordinal") { const a = n % 10, b = n % 100; return a === 1 && b !== 11 ? "one" : a === 2 && b !== 12 ? "two" : a === 3 && b !== 13 ? "few" : "other"; }
      return n === 1 ? "one" : "other";
    }
  }
  class Collator {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), usage: o.usage || "sort", sensitivity: o.sensitivity || "variant", ignorePunctuation: !!o.ignorePunctuation, numeric: !!o.numeric, caseFirst: o.caseFirst || "false", collation: "default" }; }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() { return Object.assign({}, this.o); }
    get compare() {
      return (a, b) => {
        a = String(a); b = String(b);
        const base = (s) => s.normalize ? s.normalize("NFD").replace(/[\u0300-\u036f]/g, "") : s;
        let x = a, y = b;
        if (this.o.sensitivity === "base" || this.o.sensitivity === "accent") { x = x.toLowerCase(); y = y.toLowerCase(); }
        if (this.o.sensitivity === "base") { x = base(x); y = base(y); }
        if (this.o.numeric) {
          const re = /(\d+)|(\D+)/g, xa = x.match(re) || [], ya = y.match(re) || [];
          for (let i = 0; i < Math.min(xa.length, ya.length); i++) {
            const p = xa[i], q = ya[i];
            if (/^\d/.test(p) && /^\d/.test(q)) { const d = Number(p) - Number(q); if (d) return d < 0 ? -1 : 1; }
            else { const c = cmp(p, q); if (c) return c; }
          }
          return xa.length - ya.length < 0 ? -1 : xa.length > ya.length ? 1 : 0;
        }
        return cmp(x, y);
      };
    }
  }
  // case-insensitive first, then lower case before upper (like ICU's default)
  function cmp(a, b) {
    const la = a.toLowerCase(), lb = b.toLowerCase();
    if (la !== lb) return la < lb ? -1 : 1;
    if (a === b) return 0;
    return a > b ? -1 : 1;
  }
  class ListFormat {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), type: o.type || "conjunction", style: o.style || "long" }; }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() { return Object.assign({}, this.o); }
    format(list) { return this.formatToParts(list).map((p) => p.value).join(""); }
    formatToParts(list) {
      const a = [...list].map(String), word = this.o.type === "disjunction" ? "or" : this.o.type === "unit" ? "" : this.o.style === "long" ? "and" : "&";
      const P = [];
      a.forEach((v, i) => {
        if (i) P.push({ type: "literal", value: i === a.length - 1 ? (word ? (a.length > 2 ? ", " : " ") + word + " " : ", ") : ", " });
        P.push({ type: "element", value: v });
      });
      return P;
    }
  }
  class Segmenter {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), granularity: o.granularity || "grapheme" }; }
    static supportedLocalesOf(l) { return NumberFormat.supportedLocalesOf(l); }
    resolvedOptions() { return Object.assign({}, this.o); }
    segment(str) {
      str = String(str);
      const g = this.o.granularity, segs = [];
      if (g === "word") {
        const re = /[\p{L}\p{N}_']+|[^\p{L}\p{N}_']+/gu; let m;
        while ((m = re.exec(str))) segs.push({ segment: m[0], index: m.index, input: str, isWordLike: /[\p{L}\p{N}]/u.test(m[0]) });
      } else if (g === "sentence") {
        const re = /[^.!?]+[.!?]*\s*/g; let m;
        while ((m = re.exec(str))) segs.push({ segment: m[0], index: m.index, input: str });
      } else {
        // a code point plus any combining marks / joiners / variation selectors after it
        const re = /(?:\P{M}(?:\p{M}|\u200d\P{M}|[\ufe0e\ufe0f])*)|\p{M}+/gu; let m;
        while ((m = re.exec(str))) segs.push({ segment: m[0], index: m.index, input: str });
      }
      const it = segs[Symbol.iterator].bind(segs);
      return { [Symbol.iterator]: it, containing: (i) => segs.find((s) => i >= s.index && i < s.index + s.segment.length) };
    }
  }
  class DisplayNames {
    constructor(locales, o) { o = o || {}; this.o = { locale: pick(locales), type: o.type, style: o.style || "long", fallback: o.fallback || "code" }; }
    of(code) {
      const names = { language: { en: "English", fr: "French", de: "German", es: "Spanish", ja: "Japanese", zh: "Chinese", ko: "Korean", pt: "Portuguese", ru: "Russian", it: "Italian", hi: "Hindi", ta: "Tamil", ar: "Arabic", nl: "Dutch" }, region: { US: "United States", GB: "United Kingdom", IN: "India", DE: "Germany", FR: "France", JP: "Japan", CN: "China", CA: "Canada" }, currency: { USD: "US Dollar", EUR: "Euro", GBP: "British Pound", INR: "Indian Rupee", JPY: "Japanese Yen" } }[this.o.type] || {};
      return names[code] || names[String(code).split("-")[0]] || (this.o.fallback === "none" ? undefined : code);
    }
    resolvedOptions() { return Object.assign({}, this.o); }
  }
  class Locale {
    constructor(tag, o) {
      tag = String(tag);
      const [language, ...rest] = tag.split(/[-_]/);
      this.language = language.toLowerCase();
      this.script = rest.find((x) => x.length === 4);
      this.region = (rest.find((x) => x.length === 2 || /^\d{3}$/.test(x)) || "").toUpperCase() || undefined;
      Object.assign(this, o || {});
      this.baseName = [this.language, this.script, this.region].filter(Boolean).join("-");
    }
    toString() { return this.baseName; }
    maximize() { return this; }
    minimize() { return this; }
  }
  // the old Intl constructors also work as plain calls: Intl.DateTimeFormat()
  const callable = (C) => new Proxy(C, { apply: (t, _, args) => new t(...args) });
  G.Intl = {
    NumberFormat: callable(NumberFormat), DateTimeFormat: callable(DateTimeFormat), Collator: callable(Collator),
    RelativeTimeFormat, PluralRules, ListFormat, Segmenter, DisplayNames, Locale,
    getCanonicalLocales: (l) => (Array.isArray(l) ? l : l ? [l] : []).map((x) => new Locale(x).toString()),
    supportedValuesOf: (k) => ({ timeZone: ["UTC"], currency: Object.keys(CURRENCY), unit: ["second", "minute", "hour", "day", "byte", "kilobyte", "megabyte", "gigabyte", "percent"], calendar: ["gregory"], numberingSystem: ["latn"], collation: ["default"] })[k] || [],
  };
  // the toLocale* methods go through it too
  const nf = (l, o) => new NumberFormat(l, o);
  Number.prototype.toLocaleString = function (l, o) { return nf(l, o).format(this); };
  if (typeof BigInt !== "undefined") BigInt.prototype.toLocaleString = function (l, o) { return nf(l, o).format(this); };
  Date.prototype.toLocaleDateString = function (l, o) { return new DateTimeFormat(l, o || { year: "numeric", month: "numeric", day: "numeric" }).format(this); };
  Date.prototype.toLocaleTimeString = function (l, o) { return new DateTimeFormat(l, o || { hour: "numeric", minute: "2-digit", second: "2-digit" }).format(this); };
  Date.prototype.toLocaleString = function (l, o) { return new DateTimeFormat(l, o || { year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" }).format(this); };
  String.prototype.localeCompare = function (that, l, o) { return new Collator(l, o).compare(String(this), String(that)); };
  Array.prototype.toLocaleString = function (l, o) { return this.map((x) => (x == null ? "" : x.toLocaleString(l, o))).join(","); };
})(globalThis);
