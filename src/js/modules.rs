//! ES modules for Drift's engine: `<script type="module">`, `import`, dynamic
//! `import()` and import maps (`<script type="importmap">`).
//!
//! boa calls [`DriftLoader`] for every import. A module's "path" in boa is its URL,
//! so relative imports resolve against the importing module. Modules are fetched with
//! Drift's own network code on the script thread (the fetch blocks it, like a classic
//! script does) and kept for the page's life, so each URL is evaluated once.

use super::with;
use crate::net::{self, Url};
use boa_engine::module::{Module, ModuleLoader, Referrer};
use boa_engine::{js_error, Context, JsResult, JsString, JsValue, Source};
use std::future::Future;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

/// Module texts being fetched (or fetched) in the background: URL → result.
/// `None` while in flight. Results are `Err` with a message when the fetch failed.
#[derive(Default)]
struct Prefetch {
    map: Mutex<HashMap<String, Option<Result<String, String>>>>,
    done: Condvar,
}

/// Static import specifiers in module source: `from "x"`, `import "x"`,
/// `export * from "x"`. A cheap scan; a false hit only costs a prefetch.
fn static_imports(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let mut out = vec![];
    for kw in ["from", "import"] {
        let mut i = 0;
        while let Some(p) = src[i..].find(kw) {
            let at = i + p;
            i = at + kw.len();
            // a whole word
            if at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_' || b[at - 1] == b'$' || b[at - 1] == b'.') {
                continue;
            }
            let mut j = i;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\n' || b[j] == b'\t') {
                j += 1;
            }
            if j >= b.len() || !(b[j] == b'"' || b[j] == b'\'') {
                continue;
            }
            let q = b[j];
            if let Some(e) = src[j + 1..].find(q as char) {
                let spec = &src[j + 1..j + 1 + e];
                if !spec.is_empty() && spec.len() < 300 && !spec.contains('\n') {
                    out.push(spec.to_string());
                }
            }
        }
    }
    out
}

/// An import map: specifier (or prefix ending in `/`) → URL, at the top level and per scope.
#[derive(Default, Debug)]
pub struct ImportMap {
    imports: Vec<(String, String)>,
    scopes: Vec<(String, Vec<(String, String)>)>,
}

impl ImportMap {
    /// Merges an importmap script's JSON into this map, resolving its URLs against `base`.
    pub fn add_json(&mut self, json: &str, base: &Url) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
        let entries = |o: Option<&serde_json::Value>| -> Vec<(String, String)> {
            let Some(m) = o.and_then(|x| x.as_object()) else { return vec![] };
            m.iter()
                .filter_map(|(k, v)| {
                    let to = v.as_str()?;
                    let url = base.resolve(to)?.to_string();
                    // a key that looks like a URL or path is itself resolved
                    let key = if k.starts_with('/') || k.starts_with("./") || k.starts_with("../") || k.contains("://") {
                        base.resolve(k).map(|u| u.to_string()).unwrap_or_else(|| k.clone())
                    } else {
                        k.clone()
                    };
                    Some((key, url))
                })
                .collect()
        };
        self.imports.extend(entries(v.get("imports")));
        if let Some(sc) = v.get("scopes").and_then(|s| s.as_object()) {
            for (scope, m) in sc {
                let scope = base.resolve(scope).map(|u| u.to_string()).unwrap_or_else(|| scope.clone());
                self.scopes.push((scope, entries(Some(m))));
            }
        }
        // longest keys first, so the most specific prefix wins
        self.imports.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        self.scopes.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        for s in &mut self.scopes {
            s.1.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        }
    }

    fn lookup(list: &[(String, String)], spec: &str) -> Option<String> {
        for (k, v) in list {
            if k == spec {
                return Some(v.clone());
            }
            if k.ends_with('/') && spec.starts_with(k.as_str()) {
                return Some(format!("{v}{}", &spec[k.len()..]));
            }
        }
        None
    }

    /// The URL `spec` maps to when imported from `referrer`, if the map names it.
    fn resolve(&self, spec: &str, referrer: &str) -> Option<String> {
        for (scope, list) in &self.scopes {
            if referrer.starts_with(scope.as_str()) {
                if let Some(u) = Self::lookup(list, spec) {
                    return Some(u);
                }
            }
        }
        Self::lookup(&self.imports, spec)
    }
}

thread_local! {
    /// The script thread's loader, for natives that start modules (inline module
    /// scripts added by script).
    pub static LOADER: RefCell<Option<Rc<DriftLoader>>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub struct DriftLoader {
    pub map: RefCell<ImportMap>,
    cache: RefCell<HashMap<String, Module>>,
    pre: Arc<Prefetch>,
}

impl DriftLoader {
    /// The absolute URL for `spec` imported by the module at `referrer` (or the page).
    pub fn resolve(&self, spec: &str, referrer: Option<&str>) -> Option<Url> {
        let page = with(|st| st.url.clone());
        let base = referrer.and_then(Url::parse).unwrap_or(page);
        let from = base.to_string();
        // relative and absolute URLs first go through URL resolution, then the map
        let is_url_like = spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../") || spec.contains("://");
        let key = if is_url_like { base.resolve(spec)?.to_string() } else { spec.to_string() };
        if let Some(u) = self.map.borrow().resolve(&key, &from) {
            return Url::parse(&u);
        }
        if is_url_like {
            return Url::parse(&key);
        }
        // a bare specifier the import map doesn't name can't be found
        None
    }

    /// Starts fetching `url` on a worker thread (once). When it arrives its own static
    /// imports are prefetched too, so a module graph downloads in parallel.
    pub fn prefetch(&self, url: &Url) {
        let key = url.to_string();
        {
            let mut m = self.pre.map.lock().unwrap();
            if m.contains_key(&key) || self.cache.borrow().contains_key(&key) {
                return;
            }
            m.insert(key.clone(), None);
        }
        let (page, jar) = with(|st| (st.url.clone(), st.jar.clone()));
        let pre = self.pre.clone();
        let url = url.clone();
        // the import map is needed on the worker to resolve bare imports
        let map: Vec<(String, String)> = self.map.borrow().imports.clone();
        std::thread::spawn(move || {
            fetch_tree(pre, page, jar, url, map);
        });
    }

    /// Text of the module at `url`: from the prefetcher (waiting if it's in flight) or
    /// fetched now.
    fn text(&self, url: &Url) -> Result<String, String> {
        let key = url.to_string();
        // debugging: DRIFT_MODOVERRIDE=dir serves dir/<file name> in place of a module
        if let Some(dir) = std::env::var_os("DRIFT_MODOVERRIDE") {
            let name = key.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
            if let Ok(t) = std::fs::read_to_string(std::path::Path::new(&dir).join(name)) {
                eprintln!("[module] override {name}");
                return Ok(t);
            }
        }
        let mut m = self.pre.map.lock().unwrap();
        loop {
            match m.get(&key) {
                Some(Some(r)) => return r.clone(),
                Some(None) => m = self.pre.done.wait(m).unwrap(),
                None => break,
            }
        }
        drop(m);
        let (page, jar) = with(|st| (st.url.clone(), st.jar.clone()));
        get(&page, jar.as_ref(), url)
    }

    /// Fetches, parses and caches the module at `url`. JSON modules (import attribute
    /// `type: "json"`) become a module whose default export is the parsed value.
    pub fn fetch(&self, url: &Url, json: bool, ctx: &mut Context) -> JsResult<Module> {
        let key = url.to_string();
        if let Some(m) = self.cache.borrow().get(&key) {
            return Ok(m.clone());
        }
        let t = std::time::Instant::now();
        let text = self.text(url).map_err(|e| js_error!(TypeError: "Failed to fetch module {}: {}", key, e))?;
        let m = if json {
            Module::parse_json(JsString::from(text.as_str()), ctx)?
        } else {
            Module::parse(Source::from_bytes(text.as_bytes()).with_path(Path::new(&key)), None, ctx)?
        };
        if super::js_debug() {
            eprintln!("[module] {:7} KB  {:6.0} ms  {}", text.len() / 1024, t.elapsed().as_secs_f64() * 1000.0, key.chars().take(100).collect::<String>());
        }
        self.cache.borrow_mut().insert(key, m.clone());
        Ok(m)
    }
}

impl ModuleLoader for DriftLoader {
    fn load_imported_module(
        self: Rc<Self>,
        referrer: Referrer,
        request: boa_engine::module::ModuleRequest,
        context: &RefCell<&mut Context>,
    ) -> impl std::future::Future<Output = JsResult<Module>> {
        let result = (|| {
            let spec = request.specifier().to_std_string_escaped();
            let from = referrer.path().map(|p| p.to_string_lossy().to_string());
            let url = self.resolve(&spec, from.as_deref()).ok_or_else(|| js_error!(TypeError: "Failed to resolve module specifier \"{}\"", spec))?;
            let json = request.get_attribute("type").map(|t| t.to_std_string_escaped() == "json").unwrap_or(false);
            self.fetch(&url, json, &mut context.borrow_mut())
        })();
        async { result }
    }

    fn init_import_meta(self: Rc<Self>, import_meta: &boa_engine::JsObject, module: &Module, context: &mut Context) {
        if let Some(p) = module.path() {
            let url = p.to_string_lossy().to_string();
            let _ = import_meta.set(boa_engine::js_string!("url"), JsString::from(url.as_str()), false, context);
        }
    }
}

fn get(page: &Url, jar: Option<&net::Jar>, url: &Url) -> Result<String, String> {
    let r = net::fetch(url, "GET", None, crate::perms::jar_for(page, url, jar).as_ref()).map_err(|e| e.to_string())?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(net::decode_text(&r.body, "text/javascript"))
}

/// Worker: fetch `url`, store it, then fan out to its static imports (same site only,
/// at most 300 modules a page).
fn fetch_tree(pre: Arc<Prefetch>, page: Url, jar: Option<net::Jar>, url: Url, map: Vec<(String, String)>) {
    let r = get(&page, jar.as_ref(), &url);
    let kids: Vec<Url> = match &r {
        Ok(src) if !url.to_string().ends_with(".json") => static_imports(src)
            .into_iter()
            .filter_map(|spec| {
                let url_like = spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../") || spec.contains("://");
                let target = if url_like { url.resolve(&spec)?.to_string() } else { ImportMap::lookup(&map, &spec)? };
                let u = Url::parse(&target)?;
                (u.host == url.host || u.host == page.host).then_some(u)
            })
            .collect(),
        _ => vec![],
    };
    {
        let mut m = pre.map.lock().unwrap();
        m.insert(url.to_string(), Some(r));
        pre.done.notify_all();
    }
    for k in kids {
        let key = k.to_string();
        {
            let mut m = pre.map.lock().unwrap();
            if m.contains_key(&key) || m.len() > 300 {
                continue;
            }
            m.insert(key, None);
        }
        let (pre, page, jar, map) = (pre.clone(), page.clone(), jar.clone(), map.clone());
        std::thread::spawn(move || fetch_tree(pre, page, jar, k, map));
    }
}

/// The script thread's job queue. boa's own executor drops every queued job as soon
/// as one fails, which leaves frameworks waiting forever on microtasks that never
/// run (React's scheduler is one). Here a failing job is reported and the rest
/// still run, in order, until the queue is empty. Timers are the prelude's own.
#[derive(Default)]
pub struct DriftJobs {
    jobs: RefCell<std::collections::VecDeque<boa_engine::job::Job>>,
}

impl boa_engine::job::JobExecutor for DriftJobs {
    fn enqueue_job(self: Rc<Self>, job: boa_engine::job::Job, _: &mut Context) {
        self.jobs.borrow_mut().push_back(job);
    }

    fn run_jobs(self: Rc<Self>, ctx: &mut Context) -> JsResult<()> {
        use boa_engine::job::Job;
        // a runaway chain of microtasks still yields to the browser in the end
        let mut budget = 2_000_000u32;
        loop {
            let job = self.jobs.borrow_mut().pop_front();
            let Some(job) = job else { break };
            budget -= 1;
            let r = match job {
                Job::PromiseJob(j) => j.call(ctx),
                Job::GenericJob(j) => j.call(ctx),
                Job::AsyncJob(j) => {
                    let cell = RefCell::new(&mut *ctx);
                    let mut f = j.call(&cell);
                    let waker = std::task::Waker::noop();
                    let mut cx = std::task::Context::from_waker(waker);
                    let mut spins = 0u32;
                    loop {
                        match std::pin::Pin::new(&mut f).poll(&mut cx) {
                            std::task::Poll::Ready(r) => break r,
                            std::task::Poll::Pending => {
                                spins += 1;
                                if spins > 10_000 {
                                    break Ok(JsValue::undefined());
                                }
                                std::thread::yield_now();
                            }
                        }
                    }
                }
                Job::TimeoutJob(j) => j.call(ctx),
                _ => Ok(JsValue::undefined()),
            };
            if let Err(e) = r {
                super::job_error(&e.to_string());
            }
            ctx.clear_kept_objects();
            if budget == 0 {
                break;
            }
        }
        Ok(())
    }
}
