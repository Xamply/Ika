//! Ika Launcher bridge in Rust: the port of `bridge/run.py` (with catalog.py,
//! wallfx.py, startup_cache.py, signals.py and engine_control.py). It opens
//! the wgpu viewer, starts Wallpaper Engine / video producers and answers the
//! viewer's file requests in the session folder, exactly like the Python
//! bridge, so `ika-launcher.exe` works unchanged with either.

mod catalog;
mod engine;
mod frames;
mod fsx;
mod jobs;
mod task;
mod video_inproc;
mod wallfx;
mod win;

use catalog::{Kind, Media};
use engine::{can_play, has_engine, scene_has_native_parallax, scene_settings, stage_engine, Worker, WorkerOptions, DEFAULT_SCENE_FPS};
use frames::FrameCache;
use fsx::{atomic, key, publish};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
pub use task::Cancel;
use task::{Serial, Task};
use win::Event;

/// Repository (or portable `app`) folder: the one with `bridge/default-wallpaper.png`.
pub static ROOT: OnceLock<PathBuf> = OnceLock::new();
static HEAP_TRIM_HOOK: OnceLock<fn()> = OnceLock::new();

pub fn set_heap_trim_hook(hook: fn()) {
    let _ = HEAP_TRIM_HOOK.set(hook);
}

const PREVIEW_HOVER: Duration = Duration::from_millis(180);

// ───────────────────────────── errors and the viewer ─────────────────────────────

#[derive(Debug)]
pub enum BridgeError {
    Cancelled,
    Msg(String),
}

impl BridgeError {
    pub fn msg(text: impl Into<String>) -> Self {
        Self::Msg(text.into())
    }
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Vista previa cancelada"),
            Self::Msg(text) => f.write_str(text),
        }
    }
}

impl From<std::io::Error> for BridgeError {
    fn from(error: std::io::Error) -> Self {
        Self::Msg(error.to_string())
    }
}

impl From<String> for BridgeError {
    fn from(error: String) -> Self {
        Self::Msg(error)
    }
}

/// The wgpu window process (`ika-launcher.exe`): started by this bridge, or
/// adopted by pid when the bridge runs as the window's child (see `regroup`).
pub struct Viewer {
    pub pid: u32,
    child: Mutex<Option<Child>>,
    adopted: Option<win::ProcessWatch>,
}

impl Viewer {
    pub fn exit_code(&self) -> Option<i32> {
        if let Some(watch) = &self.adopted {
            return watch.exit_code();
        }
        match self.child.lock().unwrap().as_mut()?.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            _ => None,
        }
    }
    pub fn alive(&self) -> bool {
        self.exit_code().is_none()
    }
    /// Closes the window (WM_CLOSE, then terminate), like run.py `stop`.
    pub fn stop(&self) {
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            win::stop(child, true);
        } else if let Some(watch) = &self.adopted {
            watch.close_window(self.pid);
        }
    }
}

// ───────────────────────────── shared configuration ─────────────────────────────

/// What background threads need from the playlist (run.py reaches it
/// through `self.playlist`).
pub struct Shared {
    folder: PathBuf,
    runtime: PathBuf,
    binaries: PathBuf,
    engine: PathBuf,
    engine_available: bool,
    scene_720p: bool,
    scene_fps: u32,
    web_fps: u32,
    settings_dir: PathBuf,
    frame_cache: Option<FrameCache>,
    viewer: Arc<Viewer>,
    engine_staged: Mutex<bool>,
    alternate_runtime: Mutex<Option<PathBuf>>,
    ready: Arc<Event>,
    request_wake: Arc<Event>,
}

impl Shared {
    fn can_play(&self, item: &Media) -> bool {
        can_play(item, self.engine_available)
    }

    fn fps_for(&self, item: &Media) -> u32 {
        if item.kind == Kind::Web { self.web_fps } else { self.scene_fps }
    }

    fn settings_path(&self, item: &Media) -> PathBuf {
        self.settings_dir.join(format!("{}.json", key(&item.id)))
    }

    fn frame_path(&self, item: &Media) -> Option<PathBuf> {
        let cache = self.frame_cache.as_ref()?;
        let settings = item.uses_engine().then(|| scene_settings(&self.settings_path(item)));
        Some(cache.path(item, settings.as_ref()))
    }

    /// `Playlist.start`: stages the engine once for the main runtime.
    fn start(&self, item: &Media, index: i64, generation: &str, runtime: Option<&Path>, warm: bool) -> Result<Worker, BridgeError> {
        let runtime = runtime.unwrap_or(&self.runtime).to_path_buf();
        if item.uses_engine() && runtime == self.runtime {
            let mut staged = self.engine_staged.lock().unwrap();
            if !*staged {
                stage_engine(&self.engine, &self.runtime)?;
                *staged = true;
            }
        }
        let file = self.frame_path(item);
        let cache_frame = file.filter(|f| !FrameCache::ready(Some(f)));
        Worker::start(
            item, index, generation, &runtime, &self.folder, &self.binaries, Some(&self.viewer), self.scene_720p,
            &self.settings_dir, self.fps_for(item), WorkerOptions { warm, cache_frame, ..Default::default() },
        )
    }

    /// `Playlist.prepare`: a speculative worker, in a second engine runtime
    /// while the visible scene still uses the first one.
    fn prepare(&self, item: &Media, index: i64, generation: &str, alternate: bool) -> Result<Worker, BridgeError> {
        let runtime = if alternate {
            let mut alt = self.alternate_runtime.lock().unwrap();
            if alt.is_none() {
                let runtime = fsx::mkdtemp("alternate-", &self.runtime)?;
                stage_engine(&self.engine, &runtime)?;
                *alt = Some(runtime);
            }
            alt.clone()
        } else {
            None
        };
        self.start(item, index, generation, runtime.as_deref(), true)
    }
}

// ───────────────────────────── previews (dock and profile cover) ─────────────────────────────

struct Opened {
    worker: Worker,
    _isolated: Option<fsx::TempDir>,
}

type PreviewTask = Task<Result<Option<Opened>, BridgeError>>;

/// Muted preview workers, independent of the applied wallpaper.
struct Previews {
    channel: &'static str,
    command: Option<(i64, i64, i64, i64)>,
    pending: Option<(i64, i64)>,
    jobs: HashMap<i64, (Cancel, PreviewTask)>,
    executor: Serial,
    closers: Vec<Task<()>>,
}

impl Previews {
    fn new(channel: &'static str) -> Self {
        Self { channel, command: None, pending: None, jobs: HashMap::new(), executor: Serial::new(&format!("{channel}-preview")), closers: Vec::new() }
    }

    fn prune_closers(&mut self) {
        self.closers.retain(|t| !t.done());
    }

    fn has_closers(&self) -> bool {
        !self.closers.is_empty()
    }

    fn retire(&mut self, token: i64) {
        if let Some((cancel, task)) = self.jobs.remove(&token) {
            cancel.set();
            self.closers.push(task::spawn("wallpaper-close", move || {
                task.wait(None);
                drop(task.take());
            }));
        }
        self.closers.retain(|t| !t.done());
    }

    fn publish(&self, shared: &Shared, token: i64, kind: &str, index: i64) {
        let _ = atomic(&shared.folder.join(format!("{}-result-{token}.txt", self.channel)), format!("{kind} {index}").as_bytes());
        shared.ready.set();
    }

    fn profile_cover(shared: &Shared, token: i64) -> Option<(Media, (f64, f64))> {
        let raw = fsx::read_json(&shared.folder.join(format!("profile-cover-{token}.json")))?;
        let path = fsx::resolve(Path::new(raw.get("path")?.as_str()?)).ok()?;
        let local = fsx::resolve(&fsx::local_app_data()).ok()?;
        let mut roots: Vec<PathBuf> = ["com.modcomparer.desktop", "com.modcomparer.app"]
            .iter()
            .map(|app| local.join(app).join("EBWebView").join("Default").join("IndexedDB"))
            .collect();
        roots.push(local.join("IkaNative").join("profile-covers"));
        if !path.is_file() || !roots.iter().any(|r| path.starts_with(r)) {
            return None;
        }
        let number = |k: &str| raw.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let (start, duration) = (number("start")?, number("duration")?);
        if !((0.0..=86400.0).contains(&start) && (0.1..=86400.0).contains(&duration)) {
            return None;
        }
        Some((Media::simple("Portada", path, Kind::Video, "profile", &token.to_string()), (start, start + duration)))
    }

    fn tick(&mut self, shared: &Arc<Shared>, items: &[Media]) {
        let command = (|| {
            let text = fs::read_to_string(shared.folder.join(format!("{}-preview.txt", self.channel))).ok()?;
            let fields: Vec<&str> = text.split_whitespace().collect();
            if fields.len() != 4 {
                return None;
            }
            let (keep, token, mode): (i64, i64, i64) = (fields[0].parse().ok()?, fields[1].parse().ok()?, fields[2].parse().ok()?);
            let base = if self.channel == "profile" && mode == 3 { -1 } else { fields[3].parse().ok()? };
            Some((keep, token, mode, base))
        })();
        let Some(command) = command else { return };
        if Some(command) != self.command {
            self.command = Some(command);
            let (keep, token, mode, base) = command;
            let stale: Vec<i64> = self.jobs.keys().copied().filter(|t| *t != keep && *t != token).collect();
            for t in stale {
                self.retire(t);
            }
            self.pending = None;
            if token > 0 && !self.jobs.contains_key(&token) {
                let (index, item, cover) = if self.channel == "profile" && mode == 3 {
                    match Self::profile_cover(shared, token) {
                        Some((item, cover)) => (-1, Some(item), Some(cover)),
                        None => (-1, None, None),
                    }
                } else {
                    let len = items.len() as i64;
                    let candidates: Vec<i64> = if mode != 0 { vec![base] } else { (1..len).map(|s| (base + s).rem_euclid(len)).collect() };
                    let index = candidates.into_iter().find(|&i| {
                        (0..len).contains(&i) && {
                            let it = &items[i as usize];
                            shared.can_play(it) && if self.channel == "dock" { it.kind != Kind::Web } else { it.animated() }
                        }
                    });
                    (index.unwrap_or(-1), index.map(|i| items[i as usize].clone()), None)
                };
                match item {
                    None => self.publish(shared, token, "skip", base),
                    Some(item) => {
                        let cancel = Cancel::new();
                        let (shared2, cancel2, channel) = (shared.clone(), cancel.clone(), self.channel);
                        let task = self.executor.submit(move || {
                            let result = preview_start(&shared2, &item, index, token, channel, &cancel2, cover);
                            shared2.request_wake.set();
                            result
                        });
                        self.jobs.insert(token, (cancel, task));
                        self.pending = Some((token, index));
                    }
                }
            }
        }
        if let Some((token, index)) = self.pending {
            let Some((_, task)) = self.jobs.get(&token) else {
                self.pending = None;
                return;
            };
            if task.done() {
                self.pending = None;
                let playing = task
                    .with(|result| match result {
                        Some(Ok(Some(opened))) => opened.worker.alive(),
                        Some(Ok(None)) | None => false,
                        Some(Err(error)) => {
                            eprintln!("No se pudo preparar la vista previa: {error}");
                            false
                        }
                    })
                    .unwrap_or(false);
                self.publish(shared, token, if playing { "worker" } else { "skip" }, index);
            }
        }
    }

    fn close(&mut self) {
        let tokens: Vec<i64> = self.jobs.keys().copied().collect();
        for token in tokens {
            self.retire(token);
        }
        self.executor.shutdown();
        for closer in self.closers.drain(..) {
            closer.wait(None);
        }
    }
}

fn preview_start(shared: &Shared, item: &Media, index: i64, token: i64, channel: &str, cancel: &Cancel, cover: Option<(f64, f64)>) -> Result<Option<Opened>, BridgeError> {
    if cancel.is_set() {
        return Ok(None);
    }
    let isolated = if item.uses_engine() { Some(fsx::TempDir::new(&format!("{channel}-"), &shared.runtime)?) } else { None };
    let runtime = isolated.as_ref().map_or(shared.runtime.clone(), |t| t.path().to_path_buf());
    if item.uses_engine() {
        stage_engine(&shared.engine, &runtime)?;
    }
    let worker = Worker::start(
        item, index, &format!("{channel}-{token}"), &runtime, &shared.folder, &shared.binaries, Some(&shared.viewer),
        shared.scene_720p, &shared.settings_dir, shared.fps_for(item),
        WorkerOptions { warm: true, cancel: Some(cancel), cover, max_width: (channel == "dock").then_some(640), ..Default::default() },
    )?;
    Ok(Some(Opened { worker, _isolated: isolated }))
}

// ───────────────────────────── catalog jobs state ─────────────────────────────

#[derive(Clone)]
enum LoopItem {
    Local(Media),
    Online(Map<String, Value>),
}

impl LoopItem {
    fn id(&self) -> String {
        match self {
            LoopItem::Local(m) => m.id.clone(),
            LoopItem::Online(row) => row.get("id").map(catalog::py_str).unwrap_or_default(),
        }
    }
}

type LoopTask = Task<Result<bool, String>>;

#[derive(Clone)]
struct FanEntry {
    index: usize,
    item: Media,
    settings: Option<Map<String, Value>>,
}

struct CatalogState {
    scan: bool,
    seen: HashMap<String, Value>,
    jobs: HashMap<&'static str, (Value, &'static str, Task<jobs::JobResult>)>,
    online_rows: Vec<Map<String, Value>>,
    online_version: u64,
    loop_pool: Serial,
    loop_jobs: HashMap<bool, (String, LoopItem, Cancel, LoopTask)>,
    loop_wanted: Vec<String>,
    loop_seen: Option<(u64, u64, Vec<String>)>,
    loop_candidates: Vec<(String, LoopItem)>,
    loop_done: HashSet<String>,
    loop_retry: HashMap<String, (Instant, u32)>,
    loop_capture_at: Option<Instant>,
    loop_prune: bool,
    loop_disk_error: Option<String>,
    loop_disk_at: Instant,
    fan_display: (i32, i32),
    fan_entries: HashMap<String, FanEntry>,
    fan_order: Vec<String>,
    fan_wanted: Vec<String>,
    fan_scene_jobs: HashMap<String, (Cancel, Task<Result<(), String>>)>,
    fan_scene_limit: usize,
    fan_retry: HashMap<String, Instant>,
    fan_scan_at: Option<Instant>,
    fan_media_version: Option<(u64, Value)>,
    library_scanned: bool,
    library_version: u64,
    loop_local: HashMap<String, usize>,
    local_posters: HashMap<String, usize>,
    rescan: Option<Task<Vec<Media>>>,
}

// ───────────────────────────── playlist ─────────────────────────────

struct BridgeTrim {
    startup_done: bool,
    startup_since: Option<Instant>,
    followup_pending: bool,
    followup_since: Option<Instant>,
    dirty: bool,
    quiet_since: Option<Instant>,
    last_trim: Option<Instant>,
}

impl BridgeTrim {
    fn new() -> Self {
        Self {
            startup_done: false,
            startup_since: None,
            followup_pending: false,
            followup_since: None,
            dirty: false,
            quiet_since: None,
            last_trim: None,
        }
    }

    fn mark_activity(&mut self) {
        self.dirty = true;
        self.quiet_since = None;
    }

    fn tick(&mut self, now: Instant, busy: bool) {
        // Lab switch for memory measurements: no periodic trims.
        static LAB_NOTRIM: OnceLock<bool> = OnceLock::new();
        if *LAB_NOTRIM.get_or_init(|| std::env::var_os("IKA_LAB_NOTRIM").is_some()) {
            return;
        }
        if busy {
            self.quiet_since = None;
            return;
        }
        let hook = HEAP_TRIM_HOOK.get().copied();
        if !self.startup_done {
            let since = *self.startup_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= Duration::from_millis(1200) {
                self.startup_done = true;
                self.followup_pending = true;
                self.followup_since = Some(now);
                self.dirty = false;
                self.last_trim = Some(now);
                video_inproc::trim_video_engine();
                win::trim_working_set(hook);
            }
            return;
        }
        if self.followup_pending {
            let since = *self.followup_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= Duration::from_millis(3500) {
                self.followup_pending = false;
                self.dirty = false;
                self.last_trim = Some(now);
                video_inproc::trim_video_engine();
                win::trim_working_set(hook);
            }
            return;
        }
        if self.dirty {
            let since = *self.quiet_since.get_or_insert(now);
            let cooled = self.last_trim.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(4));
            if cooled && now.saturating_duration_since(since) >= Duration::from_millis(1500) {
                self.dirty = false;
                self.quiet_since = None;
                self.last_trim = Some(now);
                video_inproc::trim_video_engine();
                win::trim_working_set(hook);
            }
            return;
        }
        if self.last_trim.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(6)) {
            self.last_trim = Some(now);
            if win::private_working_set_bytes().is_some_and(|b| b > 5 * 512 * 1024) {
                video_inproc::trim_video_engine();
                win::trim_working_set(hook);
            }
        }
    }
}

struct Playlist {
    shared: Arc<Shared>,
    items: Vec<Media>,
    generation: u64,
    index: usize,
    worker: Worker,
    persist: bool,
    wallfx: Option<wallfx::Service>,
    preparing: Option<(usize, Task<Result<Worker, BridgeError>>)>,
    prepared_at: Instant,
    prepare_serial: i64,
    hover_serial: i64,
    hover_since: Instant,
    executor: Serial,
    retiring: Vec<Task<()>>,
    dock: Previews,
    profile: Previews,
    cat: Option<CatalogState>,
    trim: BridgeTrim,
}

impl Playlist {
    fn new(shared: Arc<Shared>, items: Vec<Media>) -> Result<Self, BridgeError> {
        let worker = shared.start(&items[0], 0, "0", None, false)?;
        let now = Instant::now();
        Ok(Self {
            shared,
            items,
            generation: 0,
            index: 0,
            worker,
            persist: false,
            wallfx: None,
            preparing: None,
            prepared_at: now,
            prepare_serial: 0,
            hover_serial: 0,
            hover_since: now,
            executor: Serial::new("wallpaper-preview"),
            retiring: Vec::new(),
            dock: Previews::new("dock"),
            profile: Previews::new("profile"),
            cat: None,
            trim: BridgeTrim::new(),
        })
    }

    fn can_play(&self, index: usize) -> bool {
        self.items.get(index).is_some_and(|item| self.shared.can_play(item))
    }

    fn next_index(&self) -> usize {
        let len = self.items.len();
        (self.index + 1..=self.index + len).map(|i| i % len).find(|&i| self.can_play(i)).unwrap_or(self.index)
    }

    fn start_wallfx(&mut self) {
        match wallfx::Service::new() {
            Ok(service) => {
                service.put("pool", false, 0.0);
                for index in 0..self.items.len() {
                    if let Some(src) = self.fx_source(index) {
                        service.put(fsx::path_str(&src), false, 0.0);
                    }
                }
                self.wallfx = Some(service);
            }
            Err(error) => eprintln!("Sin transiciones wallfx: {error}"),
        }
    }

    /// The image that gives the front its color: the image file or the saved
    /// first frame of a video or scene.
    fn fx_source(&self, index: usize) -> Option<PathBuf> {
        if !self.can_play(index) {
            return None;
        }
        let item = &self.items[index];
        if item.kind == Kind::Image {
            return Some(item.path.clone());
        }
        self.shared.frame_path(item).filter(|f| FrameCache::ready(Some(f)))
    }

    /// `fx-N.json`: which maps the viewer uses for this switch. Without it, a fade.
    fn plan_transition(&self, index: usize, generation: u64) {
        let Some(service) = &self.wallfx else { return };
        let src = self.fx_source(index);
        let (plan, k) = wallfx::choose(src.as_deref());
        if let Some(plan) = plan
            && let Err(error) = publish(&self.shared.folder.join(format!("fx-{generation}.json")), &plan)
        {
            eprintln!("No se pudo preparar la transición: {error}");
        }
        if let Some(k) = k {
            service.put(format!("renew {k}"), false, 6.0);
        }
        if let Some(src) = src {
            service.put(fsx::path_str(&src), false, 0.0);
        }
    }

    /// Applies properties to the running wallpaper without reloading it.
    fn apply_live(&mut self, index: usize, old: &Map<String, Value>, new: &Map<String, Value>, rows: &[Map<String, Value>]) -> bool {
        if index != self.index || !self.worker.engine || !self.worker.alive() {
            return false;
        }
        let item = &self.items[index];
        if scene_has_native_parallax(item, Some(old)) != scene_has_native_parallax(item, Some(new)) {
            return false;
        }
        let current = self.worker.settings.clone().unwrap_or_default();
        let mut props = Map::new();
        for row in rows {
            let kind = row.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind == "group" || kind == "text" {
                continue;
            }
            let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
            let value = row.get("value").cloned().unwrap_or(Value::Null);
            let shown = current.get(key).cloned().unwrap_or_else(|| row.get("default").cloned().unwrap_or(Value::Null));
            if !py_eq(&value, &shown) {
                props.insert(key.to_string(), value);
            }
        }
        if !props.is_empty() {
            let pid = self.worker.process.as_ref().map_or(0, Child::id);
            if !win::apply_properties(pid, &Value::Object(props)) {
                return false;
            }
        }
        self.worker.settings = Some(new.clone());
        true
    }

    fn submit_prepare(&mut self, index: usize, generation: String) {
        let alternate = self.items[index].uses_engine() && self.worker.runtime == self.shared.runtime;
        self.prepared_at = Instant::now();
        let (shared, item) = (self.shared.clone(), self.items[index].clone());
        let task = self.executor.submit(move || shared.prepare(&item, index as i64, &generation, alternate));
        self.preparing = Some((index, task));
    }

    /// Keeps a downloaded wallpaper's first frame ready for an instant click.
    fn prime(&mut self, index: usize) {
        if !self.can_play(index) || index == self.index {
            return;
        }
        if let Some((wanted, task)) = &self.preparing {
            if *wanted == index || !task.done() {
                return;
            }
            self.take_prepared(None, Duration::ZERO);
        }
        self.submit_prepare(index, format!("prime-{index}"));
    }

    fn take_prepared(&mut self, index: Option<usize>, timeout: Duration) -> Option<Worker> {
        let (wanted, task) = self.preparing.as_ref()?;
        let wanted = *wanted;
        if !task.wait(Some(timeout)) {
            // Keep the speculative load alive; a click can arrive just before its frame.
            return None;
        }
        let (_, task) = self.preparing.take()?;
        let mut worker = match task.take().flatten() {
            Some(Ok(worker)) => worker,
            _ => return None,
        };
        if Some(wanted) == index && worker.alive() {
            let item = &self.items[wanted];
            if !worker.engine || worker.settings.as_ref() == Some(&scene_settings(&self.shared.settings_path(item))) {
                return Some(worker);
            }
        }
        worker.close();
        None
    }

    fn poll_prepare(&mut self) {
        let Some((serial, choice)) = fs::read_to_string(self.shared.folder.join("prepare.txt")).ok().and_then(|text| {
            let mut parts = text.split_whitespace();
            let serial: i64 = parts.next()?.parse().ok()?;
            let choice: i64 = parts.next()?.parse().ok()?;
            parts.next().is_none().then_some((serial, choice))
        }) else {
            return;
        };
        let target = if choice == -1 { self.next_index() as i64 } else { choice };
        let wanted = (0..self.items.len() as i64).contains(&target) && target as usize != self.index && self.can_play(target as usize);
        let now = Instant::now();
        if serial != self.hover_serial {
            self.hover_serial = serial;
            self.hover_since = now;
        }
        let new = serial > self.prepare_serial;
        if new
            && wanted
            && let Some(service) = &self.wallfx
            && let Some(src) = self.fx_source(target as usize)
        {
            service.put(fsx::path_str(&src), true, 0.0);
        }
        if let Some((index, task)) = &self.preparing {
            if !task.done() {
                return;
            }
            if (new && wanted && target != *index as i64) || now.duration_since(self.prepared_at) > Duration::from_secs(4) {
                self.take_prepared(None, Duration::ZERO);
            }
        }
        if !new || (wanted && now.duration_since(self.hover_since) < PREVIEW_HOVER) {
            return;
        }
        self.prepare_serial = serial;
        if wanted && self.preparing.is_none() {
            self.submit_prepare(target as usize, format!("warm-{serial}"));
        }
    }

    /// The old host can stay blocked in its Present interception; close it in
    /// the background so the visible switch does not wait.
    fn retire(&mut self, worker: Worker) {
        self.retiring.retain(|t| !t.done());
        self.retiring.push(task::spawn("wallpaper-close", move || drop(worker)));
    }

    fn is_idle(&self) -> bool {
        self.preparing.is_none()
            && self.retiring.is_empty()
            && !self.dock.has_closers()
            && self.dock.pending.is_none()
            && self.dock.jobs.is_empty()
            && !self.profile.has_closers()
            && self.profile.pending.is_none()
            && self.profile.jobs.is_empty()
            && !self.wallfx.as_ref().is_some_and(wallfx::Service::is_busy)
            && !self.cat.as_ref().is_some_and(|c| c.rescan.is_some() || !c.jobs.is_empty() || !c.loop_jobs.is_empty() || !c.fan_scene_jobs.is_empty())
    }

    fn tick(&mut self) -> Result<(), BridgeError> {
        if !self.shared.viewer.alive() {
            return Ok(());
        }
        self.retiring.retain(|t| !t.done());
        self.dock.prune_closers();
        self.profile.prune_closers();
        if self.wallfx.as_ref().is_some_and(wallfx::Service::take_finished) {
            self.trim.mark_activity();
        }
        let shared = self.shared.clone();
        self.dock.tick(&shared, &self.items);
        self.profile.tick(&shared, &self.items);
        let generation = self.generation + 1;
        let request = shared.folder.join(format!("request-{generation}"));
        if !request.exists() {
            if let Some(code) = self.worker.exit_code() {
                return Err(BridgeError::msg(format!("Wallpaper producer exited: {code}")));
            }
            if self.cat.is_some() {
                self.catalog_tick();
            }
            self.poll_prepare();
            let busy = self.preparing.is_some()
                || !self.retiring.is_empty()
                || self.dock.has_closers()
                || self.profile.has_closers()
                || self.wallfx.as_ref().is_some_and(wallfx::Service::is_busy)
                || self.cat.as_ref().is_some_and(|c| c.rescan.is_some() || !c.jobs.is_empty() || !c.loop_jobs.is_empty());
            self.trim.tick(Instant::now(), busy);
            return Ok(());
        }
        self.trim.mark_activity();
        let choice = fs::read_to_string(&request).unwrap_or_default();
        let choice = choice.trim();
        let mut index = if choice.is_empty() { self.next_index() } else { choice.parse::<i64>().map_or(usize::MAX, |i| i as usize) };
        if index >= self.items.len() || !self.can_play(index) {
            index = self.index;
        }
        let mut message = self.items[index].title();
        if index != self.index {
            self.plan_transition(index, generation);
            if let Some(file) = shared.frame_path(&self.items[index])
                && FrameCache::ready(Some(&file))
            {
                let _ = atomic(&shared.folder.join(format!("preview-{generation}.txt")), fsx::path_str(&file).as_bytes());
                shared.ready.set();
            }
        }
        let gen_text = generation.to_string();
        let switched: Result<(), BridgeError> = (|| {
            let other_pending = self.preparing.as_ref().is_some_and(|(i, t)| *i != index && !t.done());
            if other_pending {
                // Start the clicked item first; the speculative worker may still be
                // writing to the other engine runtime.
                let runtime = self.worker.runtime.clone();
                let new = shared.start(&self.items[index], index as i64, &gen_text, Some(&runtime), false)?;
                let mut old = std::mem::replace(&mut self.worker, new);
                old.close();
            } else if let Some(prepared) = self.take_prepared(Some(index), Duration::from_millis(250)) {
                let old = std::mem::replace(&mut self.worker, prepared);
                self.retire(old);
            } else {
                self.worker.close();
                self.worker = shared.start(&self.items[index], index as i64, &gen_text, None, false)?;
            }
            Ok(())
        })();
        match switched {
            Ok(()) => self.index = index,
            Err(error) => {
                if !shared.viewer.alive() {
                    return Ok(());
                }
                eprintln!("Could not start {message}: {error}");
                let runtime = self.worker.runtime.clone();
                self.worker = shared.start(&self.items[self.index], self.index as i64, &format!("{generation}-recovered"), Some(&runtime), false)?;
                message = format!("{} (no se pudo cambiar)", self.items[self.index].title());
            }
        }
        let publication = shared.folder.join(format!("ready-{generation}.tmp"));
        let surface = shared.folder.join(format!("surface-{generation}.txt"));
        if self.worker.info != surface {
            fs::copy(&self.worker.info, &surface)?;
        }
        if self.worker.audio.is_some() && self.worker.audio_id != gen_text {
            fs::write(shared.folder.join(format!("audio-{generation}.txt")), &self.worker.audio_id)?;
        }
        fs::write(shared.folder.join(format!("active-{generation}.txt")), self.index.to_string())?;
        fs::write(&publication, message.as_bytes())?;
        fs::rename(&publication, shared.folder.join(format!("ready-{generation}.txt")))?;
        shared.ready.set();
        self.generation = generation;
        let _ = fs::remove_file(&request);
        if self.persist {
            let _ = atomic(&fsx::cache().join("active.txt"), self.items[self.index].id.as_bytes());
        }
        Ok(())
    }

    fn close(&mut self) {
        self.wallfx = None;
        if let Some(mut worker) = self.take_prepared(None, Duration::ZERO) {
            worker.close();
        }
        if let Some((_, task)) = self.preparing.take() {
            task.wait(None);
            drop(task.take());
        }
        self.dock.close();
        self.profile.close();
        self.executor.shutdown();
        for task in self.retiring.drain(..) {
            task.wait(None);
        }
        self.worker.close();
    }
}

/// Python `==` on JSON values: 1 == 1.0 and True == 1.
fn py_eq(a: &Value, b: &Value) -> bool {
    let n = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    };
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w))),
        _ => match (n(a), n(b)) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
    }
}

fn is_num(v: &Value) -> bool {
    v.is_number()
}

// ───────────────────────────── catalog jobs (CatalogJobs) ─────────────────────────────

impl Playlist {
    fn catalog_init(&mut self, scan: bool) {
        let (w, h, _) = win::primary_display();
        let fan_scene_limit = std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 4));
        let _ = task::spawn("fan-migrate", jobs::migrate_fan_pngs);
        self.cat = Some(CatalogState {
            scan,
            seen: HashMap::new(),
            jobs: HashMap::new(),
            online_rows: Vec::new(),
            online_version: 0,
            loop_pool: Serial::new("catalog-loop"),
            loop_jobs: HashMap::new(),
            loop_wanted: Vec::new(),
            loop_seen: None,
            loop_candidates: Vec::new(),
            loop_done: HashSet::new(),
            loop_retry: HashMap::new(),
            loop_capture_at: None,
            loop_prune: false,
            loop_disk_error: None,
            loop_disk_at: Instant::now(),
            fan_display: (w, h),
            fan_entries: HashMap::new(),
            fan_order: Vec::new(),
            fan_wanted: Vec::new(),
            fan_scene_jobs: HashMap::new(),
            fan_scene_limit,
            fan_retry: HashMap::new(),
            fan_scan_at: None,
            fan_media_version: None,
            library_scanned: !scan || self.items.len() > 1,
            library_version: 0,
            loop_local: HashMap::new(),
            local_posters: HashMap::new(),
            rescan: None,
        });
        self.write_library();
        let cat = self.cat.as_mut().unwrap();
        if !cat.library_scanned {
            let engine = self.shared.engine.clone();
            cat.rescan = Some(task::spawn("catalog-rescan", move || catalog::discover(&engine)));
        }
    }

    fn write_library(&mut self) {
        let fan_display = self.cat.as_ref().map_or((0, 0), |c| c.fan_display);
        let mut rows = Vec::with_capacity(self.items.len());
        let mut loop_local = HashMap::new();
        let mut local_posters = HashMap::new();
        let mut fan_entries = HashMap::new();
        let mut fan_order = Vec::new();
        for (idx, item) in self.items.iter().enumerate() {
            let mut row = item.row();
            let playable = self.shared.can_play(item);
            row.insert("playable".into(), json!(playable));
            let clip = row["clip"].as_str().unwrap_or_default().to_string();
            let poster = row["poster"].as_str().unwrap_or_default().to_string();
            if playable && !poster.is_empty() {
                let mut preview = poster.clone();
                let mut settings = None;
                if item.uses_engine() {
                    let s = scene_settings(&self.shared.settings_dir.join(format!("{}.json", key(&item.id))));
                    let f = self.shared.frame_cache.as_ref().map(|c| c.path(item, Some(&s)));
                    let frame_stem = f.as_ref().and_then(|p| p.file_stem()).and_then(|st| st.to_str());
                    let payload = json!([
                        poster,
                        item.id,
                        item.modified_ns() as u64,
                        item.preset.clone().map_or(Value::Null, Value::Object),
                        Value::Object(s.clone()),
                        frame_stem.map_or(Value::Null, |st| json!(st)),
                        [fan_display.0, fan_display.1],
                    ]);
                    preview = key(&frames::sorted_dumps(&payload));
                    settings = Some(s);
                }
                row.insert("fan_preview".into(), json!(preview));
                if !fan_entries.contains_key(&preview) {
                    fan_order.push(preview.clone());
                    fan_entries.insert(preview, FanEntry { index: idx, item: item.clone(), settings });
                }
            }
            if row["animated"] == true && !clip.is_empty() {
                loop_local.insert(clip, idx);
            }
            if !poster.is_empty() {
                local_posters.insert(poster, idx);
            }
            rows.push(Value::Object(row));
        }
        let _ = publish(&self.shared.folder.join("library.json"), &Value::Array(rows));
        let cat = self.cat.as_mut().unwrap();
        cat.loop_local = loop_local;
        cat.local_posters = local_posters;
        cat.fan_entries = fan_entries;
        cat.fan_order = fan_order;
        cat.fan_media_version = None;
        cat.library_version += 1;
    }

    /// Indices are part of the switch protocol: known items keep their place.
    fn merge_library(&mut self, found: Vec<Media>) {
        let mut fresh: Vec<Option<Media>> = found.into_iter().map(Some).collect();
        let positions: HashMap<String, usize> = fresh.iter().enumerate().map(|(i, m)| (m.as_ref().unwrap().id.clone(), i)).collect();
        for item in &mut self.items {
            if let Some(&i) = positions.get(&item.id)
                && let Some(new) = fresh[i].take()
            {
                *item = new;
            }
        }
        self.items.extend(fresh.into_iter().flatten());
        self.items.shrink_to_fit();
        self.write_library();
        self.cat.as_mut().unwrap().library_scanned = true;
    }

    fn rescan_now(&mut self) {
        if self.cat.as_ref().is_some_and(|c| c.scan) {
            let found = catalog::discover(&self.shared.engine);
            self.merge_library(found);
        }
    }

    fn start_job(&mut self, channel: &'static str, serial: Value, action: &'static str, data: Value) {
        let task = task::spawn(&format!("catalog-{action}"), move || -> jobs::JobResult {
            match action {
                "online" => jobs::online(&data),
                "thumbs" => {
                    let list: Vec<jobs::Thumb> = data
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|t| {
                            let s = |i: usize| t.get(i).and_then(Value::as_str).unwrap_or_default().to_string();
                            (s(0), s(1), s(2), s(3))
                        })
                        .collect();
                    jobs::thumbs(&list);
                    Ok(json!({}))
                }
                "fan-previews" => {
                    let list: Vec<jobs::FanMedia> = data
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|row| {
                            let arr = row.as_array()?;
                            let key = arr.first()?.as_str()?.to_string();
                            let sources: Vec<String> = arr
                                .get(1)?
                                .as_array()?
                                .iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect();
                            Some((key, sources))
                        })
                        .collect();
                    jobs::fan_previews(&list);
                    Ok(json!({}))
                }
                "download" => jobs::download(data.as_object().unwrap_or(&Map::new())),
                "import" => jobs::import_file(),
                "url" => jobs::import_url(data.as_str().unwrap_or_default()),
                _ => Err("Trabajo de catálogo desconocido".into()),
            }
        });
        self.cat.as_mut().unwrap().jobs.insert(channel, (serial, action, task));
    }

    fn finish_job(&mut self, action: &str, serial: Value, result: Map<String, Value>) {
        let mut result = result;
        result.insert("serial".into(), serial);
        let folder = self.shared.folder.clone();
        if action == "online" {
            let mut rows: Vec<Map<String, Value>> =
                result.get("rows").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r.as_object().cloned()).collect();
            for row in &mut rows {
                let poster = jobs::online_poster(row);
                let animated = row.contains_key("slug") || row.get("image").is_some_and(catalog::truthy);
                row.insert("poster".into(), json!(poster));
                row.insert("animated".into(), json!(animated));
            }
            result.insert("rows".into(), Value::Array(rows.iter().cloned().map(Value::Object).collect()));
            let cat = self.cat.as_mut().unwrap();
            cat.online_rows = rows;
            cat.online_version += 1;
            let _ = publish(&folder.join("online.json"), &Value::Object(result));
            return;
        }
        if ["download", "import", "url"].contains(&action) {
            if let Some(file) = result.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let source = if action == "download" { "motion" } else { "imported" };
                match Media::from_path(Path::new(file), source) {
                    Ok(item) => {
                        let index = self.items.iter().position(|e| e.id == item.id).unwrap_or_else(|| {
                            self.items.push(item);
                            self.items.len() - 1
                        });
                        self.write_library();
                        result.insert("index".into(), json!(index));
                        self.prime(index);
                    }
                    Err(error) => {
                        result.insert("error".into(), json!(error));
                    }
                }
            }
            let _ = publish(&folder.join("action.json"), &Value::Object(result));
        }
    }

    fn catalog_tick(&mut self) {
        if let Some(task) = self.cat.as_ref().and_then(|c| c.rescan.clone())
            && task.done()
        {
            self.cat.as_mut().unwrap().rescan = None;
            if let Some(found) = task.take().flatten() {
                self.merge_library(found);
            }
            self.trim.mark_activity();
        }
        self.tick_loops();
        let finished: Vec<&'static str> = self.cat.as_ref().unwrap().jobs.iter().filter(|(_, (_, _, t))| t.done()).map(|(c, _)| *c).collect();
        for channel in finished {
            let (serial, action, task) = self.cat.as_mut().unwrap().jobs.remove(channel).unwrap();
            let value = match task.take().flatten() {
                Some(Ok(Value::Object(map))) => map,
                Some(Ok(_)) => Map::new(),
                Some(Err(error)) => [("error".to_string(), json!(error))].into_iter().collect(),
                None if !matches!(action, "thumbs" | "fan-previews") => {
                    [("error".to_string(), json!("No se pudo completar la operación"))].into_iter().collect()
                }
                None => Map::new(),
            };
            self.finish_job(action, serial, value);
        }
        for channel in ["library", "properties", "online", "thumbs", "action"] {
            if self.cat.as_ref().unwrap().jobs.contains_key(channel) {
                continue;
            }
            let Some(state) = fsx::read_json(&self.shared.folder.join(format!("{channel}.request"))) else { continue };
            let serial = state.get("serial").cloned().unwrap_or(Value::Null);
            let cat = self.cat.as_mut().unwrap();
            if cat.seen.get(channel) == Some(&serial) {
                continue;
            }
            cat.seen.insert(channel.to_string(), serial.clone());
            self.request(channel, serial, &state);
        }
        self.tick_fan_previews();
    }

    fn fan_destination(key: &str) -> PathBuf {
        fsx::cache().join(catalog::FAN_PREVIEWS).join(format!("{key}.ikfn"))
    }

    fn fan_ready(key: &str) -> bool {
        let dir = fsx::cache().join(catalog::FAN_PREVIEWS);
        dir.join(format!("{key}.ikfn")).is_file() || dir.join(format!("{key}.png")).is_file()
    }

    fn tick_fan_previews(&mut self) {
        let now = Instant::now();
        if let Some(state) = fsx::read_json(&self.shared.folder.join("fan-previews.request")) {
            let serial = state.get("serial").cloned().unwrap_or(Value::Null);
            let cat = self.cat.as_mut().unwrap();
            if cat.seen.get("fan-previews") != Some(&serial) {
                cat.seen.insert("fan-previews".to_string(), serial);
                cat.fan_wanted = state
                    .get("posters")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .take(30)
                    .filter_map(Value::as_str)
                    .filter(|k| cat.fan_entries.contains_key(*k))
                    .map(String::from)
                    .collect();
                cat.fan_retry.retain(|_, until| *until > now);
                cat.fan_scan_at = None;
                if cat.fan_scene_jobs.len() >= cat.fan_scene_limit && !cat.fan_wanted.is_empty() {
                    for (job_key, (cancel, _)) in &cat.fan_scene_jobs {
                        if !cat.fan_wanted.contains(job_key) {
                            cancel.set();
                        }
                    }
                }
            }
        }

        let current_key = {
            let cat = self.cat.as_ref().unwrap();
            (
                cat.library_version,
                cat.seen.get("fan-previews").cloned().unwrap_or(Value::Null),
            )
        };
        let should_queue_media = {
            let cat = self.cat.as_ref().unwrap();
            !cat.jobs.contains_key("fan-previews")
                && cat.fan_media_version.as_ref() != Some(&current_key)
                && (!cat.fan_wanted.is_empty() || cat.library_scanned)
        };
        if should_queue_media {
            let payload: Vec<Value> = {
                let cat = self.cat.as_mut().unwrap();
                cat.fan_media_version = Some(current_key.clone());
                let mut seen_keys = HashSet::new();
                let mut list = Vec::new();
                for key in cat.fan_wanted.iter().chain(cat.fan_order.iter()) {
                    if !seen_keys.insert(key.clone()) {
                        continue;
                    }
                    let Some(entry) = cat.fan_entries.get(key) else {
                        continue;
                    };
                    if entry.item.uses_engine() || Self::fan_ready(key) {
                        continue;
                    }
                    let mut sources = Vec::new();
                    let p = fsx::path_str(&entry.item.path);
                    if !p.is_empty() {
                        sources.push(p);
                    }
                    if let Some(prev) = &entry.item.preview {
                        let ps = fsx::path_str(prev);
                        if !ps.is_empty() && !sources.contains(&ps) {
                            sources.push(ps);
                        }
                    }
                    if !sources.is_empty() {
                        list.push(json!([key, sources]));
                    }
                }
                list
            };
            if !payload.is_empty() {
                self.start_job("fan-previews", current_key.1, "fan-previews", Value::Array(payload));
            }
        }
        self.tick_fan_scenes();
    }

    fn tick_fan_scenes(&mut self) {
        let now = Instant::now();
        let finished: Vec<String> = self
            .cat
            .as_ref()
            .unwrap()
            .fan_scene_jobs
            .iter()
            .filter(|(_, (_, task))| task.done())
            .map(|(k, _)| k.clone())
            .collect();
        for key in finished {
            let (cancel, task) = self.cat.as_mut().unwrap().fan_scene_jobs.remove(&key).unwrap();
            match task.take().flatten() {
                Some(Ok(())) => {}
                Some(Err(error)) if !cancel.is_set() => {
                    self.cat.as_mut().unwrap().fan_retry.insert(key.clone(), now + Duration::from_secs(60));
                    eprintln!("No se pudo capturar la escena para Abanico ({key}): {error}");
                }
                None if !cancel.is_set() => {
                    self.cat.as_mut().unwrap().fan_retry.insert(key.clone(), now + Duration::from_secs(60));
                }
                _ => {}
            }
        }
        loop {
            let next_job = {
                let cat = self.cat.as_ref().unwrap();
                if cat.fan_scene_jobs.len() >= cat.fan_scene_limit || cat.fan_scan_at.is_some_and(|t| now < t) {
                    return;
                }
                let ready_for_key = |key: &str| {
                    let entry = cat.fan_entries.get(key)?;
                    if entry.item.uses_engine()
                        && !cat.fan_scene_jobs.contains_key(key)
                        && cat.fan_retry.get(key).is_none_or(|&until| now >= until)
                        && !Self::fan_ready(key)
                    {
                        Some(entry.clone())
                    } else {
                        None
                    }
                };
                let mut chosen = None;
                for key in &cat.fan_wanted {
                    if let Some(entry) = ready_for_key(key) {
                        chosen = Some((key.clone(), entry));
                        break;
                    }
                }
                if chosen.is_none() && cat.library_scanned && self.preparing.is_none() {
                    for key in &cat.fan_order {
                        if let Some(entry) = ready_for_key(key) {
                            chosen = Some((key.clone(), entry));
                            break;
                        }
                    }
                }
                chosen
            };
            let Some((key, entry)) = next_job else {
                let cat = self.cat.as_mut().unwrap();
                if cat.fan_scene_jobs.is_empty() {
                    cat.fan_scan_at = Some(now + Duration::from_secs(1));
                }
                break;
            };
            let shared = self.shared.clone();
            let cancel = Cancel::new();
            let c = cancel.clone();
            let key_clone = key.clone();
            let task = task::spawn(&format!("fan-scene-{key}"), move || {
                render_fan_scene(&shared, &key_clone, &entry, &c)
            });
            self.cat.as_mut().unwrap().fan_scene_jobs.insert(key, (cancel, task));
        }
    }

    fn request(&mut self, channel: &'static str, serial: Value, state: &Value) {
        let folder = self.shared.folder.clone();
        match channel {
            "library" => {
                self.rescan_now();
                let _ = publish(&folder.join("library-ready.json"), &json!({"serial": serial}));
            }
            "properties" => self.properties(state),
            "online" => self.start_job(channel, serial, "online", state.clone()),
            "thumbs" => {
                let wanted: Vec<String> =
                    state.get("posters").and_then(Value::as_array).into_iter().flatten().take(30).filter_map(|p| p.as_str().map(String::from)).collect();
                let cat = self.cat.as_ref().unwrap();
                let mut paths: Vec<(String, (String, String, String))> = Vec::new();
                for row in &cat.online_rows {
                    let poster = row.get("poster").and_then(Value::as_str).unwrap_or_default();
                    if wanted.iter().any(|w| w == poster) {
                        let s = |k: &str| row.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                        paths.push((poster.to_string(), (s("image"), s("name"), String::new())));
                    }
                }
                let unique: HashSet<&String> = wanted.iter().collect();
                for poster in unique {
                    if let Some(&idx) = cat.local_posters.get(poster)
                        && let Some(item) = self.items.get(idx)
                    {
                        let source = item.poster_input();
                        let video = if item.kind == Kind::Video && source.as_deref() != Some(item.path.as_path()) { fsx::path_str(&item.path) } else { String::new() };
                        paths.push((poster.clone(), (source.map(|s| fsx::path_str(&s)).unwrap_or_default(), item.name.clone(), video)));
                    }
                }
                let mut seen: HashMap<String, (String, String, String)> = HashMap::new();
                let mut order = Vec::new();
                for (id, data) in paths {
                    if !seen.contains_key(&id) {
                        order.push(id.clone());
                    }
                    seen.insert(id, data);
                }
                let posters = fsx::cache().join(catalog::POSTERS);
                let list: Vec<Value> = order
                    .into_iter()
                    .filter(|id| !posters.join(format!("{id}.png")).is_file())
                    .map(|id| {
                        let (a, b, c) = seen.remove(&id).unwrap();
                        json!([id, a, b, c])
                    })
                    .collect();
                if !list.is_empty() {
                    self.start_job(channel, serial, "thumbs", Value::Array(list));
                }
            }
            _ => match state.get("kind").and_then(Value::as_str) {
                Some("import") => self.start_job(channel, serial, "import", Value::Null),
                Some("url") => self.start_job(channel, serial, "url", state.get("url").cloned().unwrap_or(Value::Null)),
                Some("download") => {
                    let id = state.get("id").cloned().unwrap_or(Value::Null);
                    let row = self.cat.as_ref().unwrap().online_rows.iter().find(|r| r.contains_key("slug") && r.get("id") == Some(&id)).cloned();
                    match row {
                        Some(row) => self.start_job(channel, serial, "download", Value::Object(row)),
                        None => {
                            let _ = publish(&folder.join("action.json"), &json!({"serial": serial, "error": "Vuelve a buscar este fondo"}));
                        }
                    }
                }
                Some("folder") => {
                    let mut result = json!({"serial": serial});
                    let dir = self.items.get(self.index).map(Media::directory);
                    if !dir.as_ref().is_some_and(|d| d.is_dir() && shell_open(d)) {
                        result["error"] = json!("No se pudo abrir la carpeta del fondo");
                    }
                    let _ = publish(&folder.join("action.json"), &result);
                }
                Some("delete") => {
                    let mut result = json!({"serial": serial});
                    let index = state.get("index").and_then(Value::as_u64).map(|i| i as usize);
                    match index.and_then(|i| self.items.get(i)) {
                        Some(item) => {
                            let target = item.project_dir.clone().unwrap_or_else(|| item.path.clone());
                            let removed = if target.is_dir() {
                                fs::remove_dir_all(&target)
                            } else if target.is_file() {
                                fs::remove_file(&target)
                            } else {
                                Ok(())
                            };
                            match removed {
                                Ok(()) => result["deleted"] = json!(true),
                                Err(error) => result["error"] = json!(error.to_string()),
                            }
                        }
                        None => result["error"] = json!("list index out of range"),
                    }
                    let _ = publish(&folder.join("action.json"), &result);
                }
                _ => {}
            },
        }
    }

    // ───────── catalog clips of the Wallpapers panel ─────────

    fn loop_has_space(&mut self, target: &Path, now: Instant) -> bool {
        let runtime = self.shared.runtime.clone();
        let cat = self.cat.as_mut().unwrap();
        if now >= cat.loop_disk_at {
            cat.loop_disk_at = now + Duration::from_secs(10);
            let error = (|| -> Result<Option<String>, String> {
                fs::create_dir_all(target).map_err(|e| e.to_string())?;
                let mut free = fsx::free_bytes(target).map_err(|e| e.to_string())?;
                if free < catalog::CLIP_FREE_BYTES && cat.scan && cat.library_scanned {
                    let local: HashSet<String> = cat.loop_local.keys().cloned().collect();
                    jobs::prune_clips(target, &local, &cat.loop_wanted, Some(free));
                    cat.loop_done.retain(|k| local.contains(k));
                    free = fsx::free_bytes(target).map_err(|e| e.to_string())?;
                }
                let runtime_free = fsx::free_bytes(&runtime).map_err(|e| e.to_string())?;
                Ok((free < catalog::CLIP_FREE_BYTES || runtime_free < catalog::CLIP_FREE_BYTES)
                    .then(|| "Espacio insuficiente para preparar clips del catálogo".to_string()))
            })()
            .unwrap_or_else(Some);
            if error.is_some() && error != cat.loop_disk_error {
                eprintln!("{}", error.as_deref().unwrap_or_default());
            }
            cat.loop_disk_error = error;
        }
        cat.loop_disk_error.is_none()
    }

    fn tick_loops(&mut self) {
        let target = fsx::cache().join(catalog::LOOPS);
        let now = Instant::now();
        let state = fsx::read_json(&self.shared.folder.join("loops.request"));
        let cat = self.cat.as_mut().unwrap();
        if let Some(state) = &state {
            let serial = state.get("serial").cloned().unwrap_or(Value::Null);
            if cat.seen.get("loops") != Some(&serial) {
                cat.seen.insert("loops".into(), serial);
                cat.loop_wanted =
                    state.get("posters").and_then(Value::as_array).into_iter().flatten().take(40).filter_map(|p| p.as_str().map(String::from)).collect();
                cat.loop_capture_at = state.get("capture").is_some_and(catalog::truthy).then(|| now + Duration::from_millis(400));
            }
        }
        let signature = (cat.library_version, cat.online_version, cat.loop_wanted.clone());
        if cat.loop_seen.as_ref() != Some(&signature) {
            cat.loop_seen = Some(signature);
            let online_by_key: HashMap<String, &Map<String, Value>> =
                cat.online_rows.iter().map(|r| (r.get("poster").and_then(Value::as_str).unwrap_or_default().to_string(), r)).collect();
            let mut visible = Vec::new();
            for key in &cat.loop_wanted {
                if visible.iter().any(|(k, _): &(String, LoopItem)| k == key) {
                    continue;
                }
                if let Some(&idx) = cat.loop_local.get(key)
                    && let Some(item) = self.items.get(idx)
                {
                    visible.push((key.clone(), LoopItem::Local(item.clone())));
                } else if let Some(row) = online_by_key.get(key) {
                    visible.push((key.clone(), LoopItem::Online((*row).clone())));
                }
            }
            let known: HashSet<&String> = cat.loop_local.keys().chain(online_by_key.keys()).collect();
            cat.loop_done.retain(|k| known.contains(k));
            cat.loop_retry.retain(|k, _| known.contains(k));
            for (key, _, cancel, _) in cat.loop_jobs.values() {
                if cat.loop_wanted.is_empty() || (!cat.loop_local.contains_key(key) && !visible.iter().any(|(k, _)| k == key)) {
                    cancel.set();
                }
            }
            cat.loop_candidates = visible;
        }
        if cat.loop_prune && cat.scan && cat.library_scanned && cat.loop_capture_at.is_some_and(|at| now >= at) {
            let local: HashSet<String> = cat.loop_local.keys().cloned().collect();
            for removed in jobs::prune_clips(&target, &local, &cat.loop_wanted, None) {
                cat.loop_done.remove(&removed);
            }
            cat.loop_prune = false;
        }
        let lanes: Vec<bool> = cat.loop_jobs.iter().filter(|(_, (_, _, _, t))| t.done()).map(|(l, _)| *l).collect();
        for lane in lanes {
            let (key, item, cancel, task) = cat.loop_jobs.remove(&lane).unwrap();
            let in_candidates = cat.loop_candidates.iter().any(|(k, _)| *k == key);
            if cancel.is_set() || (!cat.loop_local.contains_key(&key) && !in_candidates) {
                continue;
            }
            let outcome = match task.take().flatten() {
                Some(Ok(true)) => {
                    if jobs::clip_ready(&target.join(format!("{key}{}", catalog::CLIP_EXT))) {
                        jobs::drop_legacy(&target, &key);
                        Ok(())
                    } else {
                        Err("El clip generado no se puede leer".to_string())
                    }
                }
                Some(Ok(false)) => fs::write(target.join(format!("{key}.still")), b"").map_err(|e| e.to_string()),
                Some(Err(error)) => Err(error),
                None => Err("El trabajo del clip falló".to_string()),
            };
            match outcome {
                Ok(()) => {
                    cat.loop_retry.remove(&key);
                    cat.loop_done.insert(key.clone());
                    if !cat.loop_local.contains_key(&key) {
                        cat.loop_prune = true;
                    }
                }
                Err(error) => {
                    eprintln!("Clip del catálogo {}: {error}", item.id());
                    let attempts = cat.loop_retry.get(&key).map_or(0, |r| r.1) + 1;
                    cat.loop_retry.insert(key, (now + Duration::from_secs((30 * attempts).min(300) as u64), attempts));
                }
            }
        }
        if cat.loop_capture_at.is_none_or(|at| now < at) || !cat.loop_jobs.is_empty() {
            return;
        }
        let mut order: Vec<(String, LoopItem)> = cat.loop_candidates.clone();
        order.sort_by_key(|(k, _)| cat.loop_retry.get(k).map_or(0, |r| r.1));
        for (key, item) in order {
            let cat = self.cat.as_mut().unwrap();
            if cat.loop_done.contains(&key) || cat.loop_retry.get(&key).is_some_and(|r| now < r.0) {
                continue;
            }
            let local_engine = matches!(&item, LoopItem::Local(m) if m.kind == Kind::Video || m.uses_engine());
            let capture = matches!(&item, LoopItem::Local(m) if m.uses_engine() && self.shared.can_play(m));
            let clip = target.join(format!("{key}{}", catalog::CLIP_EXT));
            let still = target.join(format!("{key}.still"));
            let mut cached = jobs::clip_ready(&clip);
            let legacy = !cached && jobs::legacy_clip(&target, &key);
            if !cached && !legacy && !local_engine {
                cached = fsx::age(&still).is_some_and(|age| age < Duration::from_secs(600));
            }
            if cached {
                cat.loop_done.insert(key);
                continue;
            }
            if !self.loop_has_space(&target, now) {
                return;
            }
            let _ = fs::remove_file(&still);
            let cancel = Cancel::new();
            let (shared, job_item, job_key, job_cancel) = (self.shared.clone(), item.clone(), key.clone(), cancel.clone());
            let cat = self.cat.as_mut().unwrap();
            let task = cat.loop_pool.submit(move || make_catalog_loop(&shared, &job_key, &job_item, capture, &job_cancel));
            cat.loop_jobs.insert(capture, (key, item, cancel, task));
            return;
        }
    }

    // ───────── scene properties panel ─────────

    fn properties(&mut self, state: &Value) {
        let serial = state.get("serial").cloned().unwrap_or(Value::Null);
        // A slider being dragged goes to the engine only: no save, no reload, no answer.
        let live_only = state.get("live") == Some(&Value::Bool(true));
        let folder = self.shared.folder.clone();
        let result: Result<Map<String, Value>, String> = (|| {
            let index = state.get("index").and_then(Value::as_u64).ok_or("index")? as usize;
            let item = self.items.get(index).ok_or("list index out of range")?.clone();
            if !item.uses_engine() {
                return Err("Este fondo no es una escena".into());
            }
            let path = self.shared.settings_path(&item);
            let values = scene_settings(&path);
            let changes = state.get("values").and_then(Value::as_object).cloned();
            let has_changes = state.get("values").is_some_and(|v| !v.is_null());
            let mut controls: Vec<Map<String, Value>> = Vec::new();
            let mut output = Map::new();
            for (key, prop) in item.controls() {
                let Some(prop) = prop.as_object() else { continue };
                if key == "schemecolor" {
                    continue;
                }
                let text = prop.get("text").map(catalog::py_str).unwrap_or_default();
                let text = text.trim();
                if text.is_empty() || text.starts_with("ui_browse_") {
                    continue;
                }
                let (label, promo) = catalog::clean_we_label(text);
                let mut kind = prop.get("type").map(catalog::py_str).unwrap_or_default().to_lowercase();
                if kind == "txt" {
                    kind = "text".into();
                }
                if kind == "text" && (promo || label.is_empty()) {
                    continue;
                }
                if label.is_empty() && kind != "group" {
                    continue;
                }
                let default = item.preset.as_ref().and_then(|p| p.get(&key)).cloned().unwrap_or_else(|| prop.get("value").cloned().unwrap_or(Value::Null));
                let order = prop.get("order").or_else(|| prop.get("index")).cloned().unwrap_or(json!(9999));
                let mut row = Map::new();
                row.insert("key".into(), json!(key));
                row.insert("type".into(), json!(kind));
                row.insert("name".into(), json!(if label.is_empty() { key.clone() } else { label.clone() }));
                row.insert("default".into(), default.clone());
                row.insert("value".into(), values.get(&key).cloned().unwrap_or_else(|| default.clone()));
                row.insert("order".into(), if is_num(&order) { order } else { json!(9999) });
                match kind.as_str() {
                    "slider" => {
                        let (Some(min), Some(max)) = (catalog::num(prop.get("min"), 0.0), catalog::num(prop.get("max"), 100.0)) else { continue };
                        if max <= min {
                            continue;
                        }
                        let step = prop.get("step").and_then(Value::as_f64).filter(|s| *s > 0.0 && prop.get("step").is_some_and(is_num));
                        let step = match step {
                            Some(_) => prop["step"].clone(),
                            None => {
                                let floor = if default.is_i64() || default.is_u64() { 1.0 } else { 0.01 };
                                let span = (max - min) / 100.0;
                                if floor >= span && floor == 1.0 { json!(1) } else { json!(floor.max(span)) }
                            }
                        };
                        row.insert("min".into(), prop.get("min").cloned().unwrap_or(json!(0)));
                        row.insert("max".into(), prop.get("max").cloned().unwrap_or(json!(100)));
                        row.insert("step".into(), step);
                    }
                    "combo" => {
                        let options: Vec<Value> = prop
                            .get("options")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_object)
                            .filter(|o| o.get("value").is_some_and(|v| v.is_string() || v.is_number()))
                            .map(|o| {
                                let raw = o.get("label").filter(|v| catalog::truthy(v)).or_else(|| o.get("value")).map(catalog::py_str).unwrap_or_default();
                                let cleaned = catalog::clean_we_label(&raw).0;
                                json!({"label": if cleaned.is_empty() { catalog::clean(&raw) } else { cleaned }, "value": o["value"]})
                            })
                            .collect();
                        if options.is_empty() {
                            continue;
                        }
                        row.insert("options".into(), Value::Array(options));
                    }
                    "bool" | "group" | "text" | "color" | "textinput" => {}
                    _ => continue,
                }
                if let Some(changes) = &changes
                    && let Some(value) = changes.get(&key)
                {
                    let valid = match kind.as_str() {
                        "bool" => value.is_boolean(),
                        "slider" => value.as_f64().is_some_and(|v| {
                            value.is_number() && row["min"].as_f64().is_some_and(|m| m <= v) && row["max"].as_f64().is_some_and(|m| v <= m)
                        }),
                        "combo" => row["options"].as_array().is_some_and(|o| o.iter().any(|x| py_eq(&x["value"], value))),
                        "color" | "textinput" => value.is_string(),
                        _ => false,
                    };
                    if valid {
                        if !py_eq(value, &default) {
                            output.insert(key.clone(), value.clone());
                        }
                        row.insert("value".into(), value.clone());
                    }
                }
                controls.push(row);
            }
            controls.sort_by(|a, b| {
                let o = |r: &Map<String, Value>| r["order"].as_f64().unwrap_or(9999.0);
                o(a).partial_cmp(&o(b)).unwrap_or(std::cmp::Ordering::Equal)
            });
            let cache_path = self.shared.settings_dir.join("translations.json");
            let missing = if controls.is_empty() { Vec::new() } else { apply_cached(&mut controls, &cache_path) };
            let mut live = false;
            if has_changes {
                if !live_only {
                    let _ = fs::create_dir_all(path.parent().unwrap());
                    let _ = publish(&path, &Value::Object(output.clone()));
                }
                live = self.apply_live(index, &values, &output, &controls);
            }
            if live_only {
                return Ok(Map::new());
            }
            if !missing.is_empty() {
                let (folder, serial, mut rows) = (folder.clone(), serial.clone(), controls.clone());
                std::thread::spawn(move || {
                    if fetch_translations(&missing, &cache_path, "es") {
                        apply_cached(&mut rows, &cache_path);
                        let _ = publish(&folder.join("properties.json"), &json!({"serial": serial, "rows": rows, "index": index, "apply": false}));
                    }
                });
            }
            let mut out = Map::new();
            out.insert("rows".into(), Value::Array(controls.into_iter().map(Value::Object).collect()));
            out.insert("index".into(), json!(index));
            out.insert("apply".into(), json!(has_changes && !live));
            Ok(out)
        })();
        if live_only {
            return;
        }
        let mut body = Map::new();
        body.insert("serial".into(), serial);
        match result {
            Ok(map) => body.extend(map),
            Err(error) => {
                body.insert("error".into(), json!(error));
            }
        }
        let _ = publish(&folder.join("properties.json"), &Value::Object(body));
    }

    fn catalog_close(&mut self) {
        let Some(cat) = self.cat.as_mut() else { return };
        for (cancel, _) in cat.fan_scene_jobs.values() {
            cancel.set();
        }
        for (_, _, cancel, _) in cat.loop_jobs.values() {
            cancel.set();
        }
        cat.loop_pool.shutdown();
    }
}

fn render_fan_scene(shared: &Shared, key: &str, entry: &FanEntry, cancel: &Cancel) -> Result<(), String> {
    win::background_thread();
    let dst = Playlist::fan_destination(key);
    if cancel.is_set() || Playlist::fan_ready(key) {
        return Ok(());
    }
    let temp = fsx::TempDir::new("fan-scene-", &shared.runtime).map_err(|e| e.to_string())?;
    stage_engine(&shared.engine, temp.path()).map_err(|e| e.to_string())?;
    let still = temp.path().join("still.ikf");
    let mut worker = Worker::start(
        &entry.item,
        entry.index as i64,
        &format!("fan-{key}"),
        temp.path(),
        temp.path(),
        &shared.binaries,
        None,
        false,
        &shared.settings_dir,
        30,
        WorkerOptions {
            cache_frame: Some(still.clone()),
            cancel: Some(cancel),
            scene_overrides: entry.settings.as_ref(),
            still_delay_ms: Some(4000),
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    worker.close();
    let image = wallfx::load_rgb_limit(&still, catalog::FAN_SIZE)?;
    if !cancel.is_set() {
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let camera = if scene_has_native_parallax(&entry.item, entry.settings.as_ref()) { 2 } else { 1 };
        jobs::write_fan_preview(&dst, &image, camera)?;
        if let Some(parent) = dst.parent() {
            jobs::prune(parent, catalog::FAN_CACHE_LIMIT);
        }
    }
    Ok(())
}

fn shell_open(path: &Path) -> bool {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), win::wide("open").as_ptr(), win::wide(path).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL)
    };
    result as isize > 32
}

/// The clip of one catalog card: a capture of the isolated scene, or the
/// animated preview / the video itself.
fn make_catalog_loop(shared: &Shared, key: &str, item: &LoopItem, capture: bool, cancel: &Cancel) -> Result<bool, String> {
    win::background_thread();
    let temp = fsx::TempDir::new("catalog-loop-", &shared.runtime).map_err(|e| e.to_string())?;
    let folder = temp.path().to_path_buf();
    let mut error: Option<String> = None;
    if capture && let LoopItem::Local(media) = item {
        let pipe = PathBuf::from(format!(r"\\.\pipe\ika-{}-{}", std::process::id(), folder.file_name().unwrap().to_string_lossy()));
        let ready = folder.join("capture.ready");
        let attempt = (|| -> Result<bool, BridgeError> {
            stage_engine(&shared.engine, &folder)?;
            if cancel.is_set() {
                return Err(BridgeError::Cancelled);
            }
            let mut worker = Worker::start(
                media, 0, &format!("catalog-{key}"), &folder, &folder, &shared.binaries, Some(&shared.viewer), false,
                &shared.settings_dir, catalog::CLIP_FPS,
                WorkerOptions { cancel: Some(cancel), catalog_capture: Some((pipe.clone(), ready)), ..Default::default() },
            )?;
            let made = jobs::encode_clip(key, &pipe, &folder, cancel, true);
            worker.close();
            Ok(made?)
        })();
        match attempt {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(_) if cancel.is_set() => return Ok(false),
            Err(cause) => error = Some(cause.to_string()),
        }
        // An installed scene can fail to render in the isolated host. Keep its
        // animated preview as a fallback.
    }
    match item {
        LoopItem::Online(row) => {
            if let Some(file) = jobs::online_preview(row, &folder, cancel) {
                return jobs::encode_clip(key, &file, &folder, cancel, false);
            }
            if row.contains_key("slug") && !cancel.is_set() {
                return Err("No se pudo descargar la vista previa de vídeo".into());
            }
            Ok(false)
        }
        LoopItem::Local(media) => {
            // A local MP4 uses the real video, never a short GIF cover.
            let mut sources: Vec<PathBuf> = vec![media.path.clone()];
            if media.kind != Kind::Video
                && let Some(preview) = &media.preview
                && !sources.contains(preview)
            {
                sources.push(preview.clone());
            }
            for file in sources.into_iter().filter(|p| p.is_file()) {
                if cancel.is_set() {
                    return Ok(false);
                }
                match jobs::encode_clip(key, &file, &folder, cancel, false) {
                    Ok(true) => return Ok(true),
                    Ok(false) => {}
                    Err(cause) => {
                        error.get_or_insert(cause);
                    }
                }
            }
            if let Some(error) = error {
                return Err(error);
            }
            if media.kind == Kind::Video || media.uses_engine() {
                return Err("No se encontró una fuente animada utilizable".into());
            }
            Ok(false)
        }
    }
}

// ───────────────────────────── translations of property labels ─────────────────────────────

fn load_translation_cache(cache_path: &Path) -> Map<String, Value> {
    let mut cache = Map::new();
    let legacy = fsx::local_app_data().join("Ika").join("cache").join("translations.json");
    for path in [legacy.as_path(), cache_path] {
        if let Some(Value::Object(data)) = fsx::read_json(path) {
            cache.extend(data);
        }
    }
    cache
}

fn tidy(value: &str) -> String {
    let value = value.trim().trim_end_matches(['.', '。']);
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Replaces names and combo labels with cached Spanish translations. Returns
/// the texts still missing from the cache.
fn apply_cached(rows: &mut [Map<String, Value>], cache_path: &Path) -> Vec<String> {
    let cache = load_translation_cache(cache_path);
    let mut missing: Vec<String> = Vec::new();
    let mut lookup = |text: &str| -> String {
        let t = text.trim();
        let k = format!("es|{t}");
        match cache.get(&k).and_then(Value::as_str) {
            Some(found) => tidy(found),
            None => {
                if !t.is_empty() && !missing.iter().any(|m| m == t) {
                    missing.push(t.to_string());
                }
                tidy(t)
            }
        }
    };
    for row in rows.iter_mut() {
        let name = lookup(row["name"].as_str().unwrap_or_default());
        let group = row["type"] == "group";
        row.insert("name".into(), json!(if group { name.to_uppercase() } else { name }));
    }
    for row in rows.iter_mut() {
        if row["type"] == "combo"
            && let Some(Value::Array(options)) = row.get_mut("options")
        {
            for option in options {
                let label = lookup(option["label"].as_str().unwrap_or_default());
                option["label"] = json!(label);
            }
        }
    }
    missing
}

/// Google Translate in batches (25 texts or 1600 characters), like run.py.
fn fetch_translations(missing: &[String], cache_path: &Path, target: &str) -> bool {
    let mut cache = load_translation_cache(cache_path);
    let mut changed = false;
    let mut flush = |batch: &mut Vec<String>| {
        if batch.is_empty() {
            return;
        }
        let q = batch.iter().map(|s| s.replace('\n', " ")).collect::<Vec<_>>().join("\n");
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
            percent(target),
            percent(&q)
        );
        if let Ok(temp) = fsx::TempDir::in_temp("ika-translate-") {
            let file = temp.path().join("out.json");
            if jobs::remote(&url, &file, 4, 4_000_000, None)
                && let Some(data) = fsx::read_json(&file)
            {
                let translated: String = data[0].as_array().into_iter().flatten().filter_map(|p| p.get(0).and_then(Value::as_str)).collect();
                let lines: Vec<&str> = translated.split('\n').map(str::trim).collect();
                if lines.len() == batch.len() {
                    for (src, out) in batch.iter().zip(lines) {
                        if !out.is_empty() {
                            cache.insert(format!("{target}|{src}"), json!(out));
                            changed = true;
                        }
                    }
                }
            }
        }
        batch.clear();
    };
    let (mut batch, mut chars) = (Vec::new(), 0usize);
    for text in missing {
        if batch.len() >= 25 || (!batch.is_empty() && chars + text.chars().count() > 1600) {
            flush(&mut batch);
            chars = 0;
        }
        batch.push(text.clone());
        chars += text.chars().count() + 1;
    }
    flush(&mut batch);
    if changed {
        let _ = atomic(cache_path, serde_json::to_string(&Value::Object(cache)).unwrap_or_default().as_bytes());
    }
    changed
}

/// `urllib.parse.quote` (safe='/').
fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ───────────────────────────── startup ─────────────────────────────

#[derive(Default)]
struct Args {
    engine: Option<PathBuf>,
    chisa: Option<PathBuf>,
    scene: Vec<PathBuf>,
    mp4: Vec<PathBuf>,
    bin: Option<PathBuf>,
    viewer: Option<PathBuf>,
    single: bool,
    fullscreen: bool,
    scene_720p: bool,
    scene_fps: Option<u32>,
    no_trim: bool,
    no_save: bool,
    no_build: bool,
    no_regroup: bool,
}

const USAGE: &str = "Uso: ika-bridge [--engine DIR] [--chisa DIR] [--scene DIR]... [--mp4 FILE]... [--bin DIR] \
[--viewer EXE] [--single] [--fullscreen] [--scene-720p] [--scene-fps 30|60|120] [--no-trim] [--no-save] [--no-build]";

fn parse_args(it: impl Iterator<Item = std::ffi::OsString>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = it;
    while let Some(arg) = it.next() {
        let arg = arg.to_string_lossy().into_owned();
        let mut value = || it.next().map(PathBuf::from).ok_or(format!("{arg} necesita un valor\n{USAGE}"));
        match arg.as_str() {
            "--engine" => args.engine = Some(value()?),
            "--chisa" => args.chisa = Some(value()?),
            "--scene" => args.scene.push(value()?),
            "--mp4" => args.mp4.push(value()?),
            "--bin" => args.bin = Some(value()?),
            "--viewer" => args.viewer = Some(value()?),
            "--scene-fps" => {
                let fps: u32 = value()?.to_string_lossy().parse().map_err(|_| USAGE.to_string())?;
                if ![30, 60, 120].contains(&fps) {
                    return Err(format!("--scene-fps: 30, 60 o 120\n{USAGE}"));
                }
                args.scene_fps = Some(fps);
            }
            "--single" => args.single = true,
            "--fullscreen" => args.fullscreen = true,
            "--scene-720p" => args.scene_720p = true,
            "--no-trim" => args.no_trim = true,
            "--no-save" => args.no_save = true,
            "--no-build" => args.no_build = true,
            "--no-regroup" => args.no_regroup = true,
            "--verify" | "--fixtures" | "--leave-open" | "--soak-seconds" => {
                return Err("Las pruebas de verificación siguen en la rama Python (bridge/run.py --verify).".into());
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("Argumento desconocido: {other}\n{USAGE}")),
        }
    }
    Ok(args)
}

fn find_root() -> PathBuf {
    if let Some(root) = std::env::var_os("IKA_ROOT") {
        return PathBuf::from(root);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .find(|dir| dir.join("bridge").join("default-wallpaper.png").is_file())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| exe.parent().map(Path::to_path_buf).unwrap_or_default())
}

/// Compiles what changed before opening, like `tauri dev`: the launcher with
/// cargo (its progress bar shows here) and the C++ bridge only when its
/// sources are newer than its binaries.
fn build_all(root: &Path) -> bool {
    println!("Compilando el launcher...");
    let ok = std::process::Command::new("cargo").args(["build", "--release", "--locked"]).current_dir(root).status().is_ok_and(|s| s.success());
    if !ok {
        println!("\nLa compilación falló; el launcher no se abrió.\nSi dice \"Acceso denegado\", cierra el launcher que está abierto y repite.");
        return false;
    }
    let bridge = root.join("bridge");
    let sources: Vec<PathBuf> = fsx::entries(&bridge)
        .into_iter()
        .filter(|p| matches!(fsx::ext(p).as_str(), ".cpp" | ".h" | ".def" | ".rc") || p.file_name().is_some_and(|n| n == "build.cmd"))
        .collect();
    let bin = root.join("scratch").join("we-bridge-bin");
    let outputs: Vec<PathBuf> = ["host.exe", "producer.dll", "video.exe", engine::VIDEO_PART].iter().map(|n| bin.join(n)).collect();
    let mtime = |p: &PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
    let newest = sources.iter().filter_map(mtime).max();
    let oldest_out = outputs.iter().map(mtime).collect::<Option<Vec<_>>>().and_then(|v| v.into_iter().min());
    if let (Some(newest), Some(oldest)) = (newest, oldest_out)
        && oldest >= newest
    {
        return true;
    }
    println!("Compilando el puente de video y Wallpaper Engine...");
    let script = root.join("tools").join("build.ps1");
    let ok = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-BridgeOnly")
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        println!("\nLa compilación del puente falló; el launcher no se abrió.");
    }
    ok
}

fn default_wallpaper(root: &Path) -> Media {
    let path = root.join("bridge").join("default-wallpaper.png");
    let mut media = Media::simple("Fondo de Ika", path.clone(), Kind::Image, "builtin", "builtin:ika");
    media.preview = Some(path);
    media
}

/// Starts `ika-launcher.exe --bridge` whose parent process is the window (VIEWER),
/// with the same arguments plus the window and session to use. Task Manager groups
/// both processes under one `Ika Launcher` row.
fn regroup(viewer_exe: &Path, viewer: u32, folder: &Path, raw_args: &[std::ffi::OsString]) -> std::io::Result<()> {
    let mut args: Vec<std::ffi::OsString> = Vec::with_capacity(raw_args.len() + 2);
    args.push("--bridge".into());
    args.extend(raw_args.iter().filter(|a| *a != "--no-build").cloned());
    args.push("--no-build".into());
    let env = [("IKA_BRIDGE_VIEWER_PID", viewer.to_string()), ("IKA_BRIDGE_SESSION", fsx::path_str(folder))];
    win::spawn_with_parent(viewer_exe, &args, &env, viewer)
}

fn run(raw_args: &[std::ffi::OsString]) -> Result<(), BridgeError> {
    let root = find_root();
    let _ = ROOT.set(root.clone());
    let args = parse_args(raw_args.iter().cloned()).map_err(BridgeError::Msg)?;
    let media = root.join("media");
    let chisa_default = media.join("3608457742");
    let lynae = media.join("3635457818");
    let mp4_default = media.join("3003524837").join("Chainsaw Man Girls 1080p.mp4");
    let viewer_default = root.join("target").join("release").join("ika-launcher.exe");
    let bin_default = root.join("scratch").join("we-bridge-bin");
    let we = PathBuf::from(std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into()))
        .join("Steam/steamapps/common/wallpaper_engine");
    let sessions = std::env::var_os("IKA_SESSIONS").map(PathBuf::from);

    let viewer_arg = args.viewer.clone().unwrap_or_else(|| viewer_default.clone());
    let bin_arg = args.bin.clone().unwrap_or_else(|| bin_default.clone());
    if !args.no_build && viewer_arg == viewer_default && bin_arg == bin_default && !build_all(&root) {
        std::process::exit(1);
    }
    let viewer_exe = fsx::resolve(&viewer_arg).map_err(|_| BridgeError::msg(format!("Compila el visor o indica el ejecutable con --viewer: {}", viewer_arg.display())))?;
    if args.single && (!args.scene.is_empty() || !args.mp4.is_empty()) {
        return Err(BridgeError::msg("--scene and --mp4 require the switch button"));
    }
    let chisa = args.chisa.clone().unwrap_or_else(|| chisa_default.clone());
    let scan = !(args.single || !args.scene.is_empty() || !args.mp4.is_empty());
    let engine = match &args.engine {
        Some(e) => fsx::resolve_lossy(e),
        None => std::iter::once(we.clone())
            .chain(catalog::steam_roots(&we).iter().map(|r| r.join("steamapps/common/wallpaper_engine")))
            .find(|p| has_engine(p))
            .unwrap_or(we.clone()),
    };
    let engine_available = has_engine(&engine);
    let scene_fps = args.scene_fps.unwrap_or_else(engine::default_scene_fps);
    let cache = fsx::cache();
    let items: Vec<Media> = if scan {
        fs::create_dir_all(&cache)?;
        let saved = cache.join("active.txt");
        let chosen = if saved.is_file() && !args.no_save {
            fs::read_to_string(&saved).unwrap_or_default().trim().to_string()
        } else {
            format!("we:{}", chisa.file_name().unwrap_or_default().to_string_lossy())
        };
        let mut first = None;
        if chisa != chisa_default
            && let Ok(m) = Media::from_path(&chisa, "imported")
            && can_play(&m, engine_available)
        {
            first = Some(m);
        }
        if first.is_none() {
            if let Some(target) = chosen.strip_prefix("we:").filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())) {
                for dir in catalog::steam_dirs(&engine) {
                    let p = dir.join(target);
                    if p.is_dir()
                        && let Ok(m) = Media::from_path(&p, "imported")
                        && can_play(&m, engine_available)
                    {
                        first = Some(m);
                        break;
                    }
                }
            } else if chosen.starts_with("file:") {
                let downloads = fsx::downloads();
                'outer: for (source, dir) in [("motion", downloads.clone()), ("imported", downloads.join("imported"))] {
                    for path in fsx::entries(&dir) {
                        if let Ok(m) = Media::from_path(&path, source)
                            && m.id == chosen
                            && can_play(&m, engine_available)
                        {
                            first = Some(m);
                            break 'outer;
                        }
                    }
                }
            }
        }
        match first {
            Some(first) => vec![first],
            None => {
                let all = catalog::discover(&engine);
                let first = all
                    .iter()
                    .find(|i| i.id == chosen && can_play(i, engine_available))
                    .or_else(|| all.iter().find(|i| can_play(i, engine_available)))
                    .cloned()
                    .unwrap_or_else(|| default_wallpaper(&root));
                let mut items = vec![first.clone()];
                items.extend(all.into_iter().filter(|i| i.id != first.id));
                items
            }
        }
    } else {
        if !args.scene.is_empty() && !engine_available {
            return Err(BridgeError::msg(format!("Las escenas de prueba requieren Wallpaper Engine: {}", engine.display())));
        }
        let mut paths = Vec::new();
        if engine_available || chisa != chisa_default {
            paths.push(chisa.clone());
        }
        if !args.single {
            if args.scene.is_empty() {
                if engine_available {
                    paths.push(lynae.clone());
                }
            } else {
                paths.extend(args.scene.clone());
            }
            if args.mp4.is_empty() {
                paths.push(mp4_default.clone());
            } else {
                paths.extend(args.mp4.clone());
            }
        }
        paths.iter().map(|p| Media::from_path(p, "imported")).collect::<Result<_, _>>()?
    };
    if items.is_empty() {
        return Err(BridgeError::msg("No hay fondos que reproducir"));
    }
    let out_root = sessions.clone().unwrap_or_else(|| root.join("scratch"));
    fs::create_dir_all(&out_root)?;
    if sessions.is_some() {
        // Portable build: keep only recent session folders (logs, requests).
        for old in fsx::entries(&out_root) {
            if old.file_name().is_some_and(|n| n.to_string_lossy().starts_with("we-wgpu-bridge-"))
                && fsx::age(&old).is_some_and(|a| a > Duration::from_secs(86_400))
            {
                fsx::remove_tree(&old);
            }
        }
    }
    let session = std::env::var_os("IKA_BRIDGE_SESSION").map(PathBuf::from);
    let folder = match &session {
        Some(folder) => folder.clone(),
        None => fsx::mkdtemp("we-wgpu-bridge-", &out_root)?,
    };
    if session.is_none() {
        println!("Resultados: {}", folder.display());
    }
    let persist = scan && !args.no_save;
    let startup_source = folder.join("startup-surface.txt");

    // The viewer opens first and waits for the startup surface.
    let mut command = std::process::Command::new(&viewer_exe);
    command.arg("--await-source").arg(&startup_source).arg("--title").arg(items[0].title());
    if args.fullscreen {
        command.arg("--fullscreen");
    }
    if !args.single {
        command.arg("--switch-dir").arg(&folder);
    }
    if !(args.single || args.no_trim) {
        command.arg("--trim-viewer-once");
    }
    command
        .env("IKA_TRANSFER_ARCH", engine::transfer_arch())
        .env("IKA_WALLPAPER_CACHE", &cache)
        .env("IKA_BRIDGE_EXE", std::env::current_exe().unwrap_or_default())
        .env_remove("IKA_BRIDGE_SCRIPT")
        .env_remove("IKA_BRIDGE_PYTHON");
    if scan || items.iter().any(|i| i.kind == Kind::Video) {
        command.env("IKA_PRESENT_COPY", "1");
    }
    if persist {
        command.env("IKA_WALLPAPER_PREFS", cache.join("playlist.json"));
    }
    let log = fs::File::create(folder.join("viewer.log"))?;
    {
        use std::os::windows::process::CommandExt;
        command.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).creation_flags(win::CREATE_NO_WINDOW);
    }
    let viewer = match std::env::var("IKA_BRIDGE_VIEWER_PID").ok().and_then(|p| p.parse::<u32>().ok()) {
        // Second half of `regroup`: this process is the window's child and only
        // adopts it; the first bridge already opened it.
        Some(pid) => Arc::new(Viewer { pid, child: Mutex::new(None), adopted: Some(win::ProcessWatch::open(pid)?) }),
        None => {
            let child = command.spawn()?;
            let pid = child.id();
            // Task Manager groups processes under the app that started them:
            // continue as a child of the window, so "Ika Launcher" is one row.
            if !args.no_regroup && regroup(&viewer_exe, pid, &folder, raw_args).is_ok() {
                // The child bridge owns the session now; leave the window running.
                std::mem::forget(child);
                return Ok(());
            }
            Arc::new(Viewer { pid, child: Mutex::new(Some(child)), adopted: None })
        }
    };

    let runtime_dir = fsx::TempDir::in_temp("ika-we-isolated-")?;
    let request_event = Arc::new(Event::new(&folder, "request", false)?);
    let ready_event = Arc::new(Event::new(&folder, "ready", false)?);
    let binaries = fsx::resolve_lossy(&bin_arg);
    let frame_cache = if scan {
        FrameCache::new(cache.join("frames-v1"), &engine, &binaries, args.scene_720p, scene_fps)
            .map_err(|e| eprintln!("No se pudo abrir la caché de fotogramas: {e}"))
            .ok()
    } else {
        None
    };
    let shared = Arc::new(Shared {
        folder: folder.clone(),
        runtime: runtime_dir.path().to_path_buf(),
        binaries,
        engine: engine.clone(),
        engine_available,
        scene_720p: args.scene_720p,
        scene_fps,
        web_fps: args.scene_fps.unwrap_or(DEFAULT_SCENE_FPS),
        settings_dir: if scan && !args.no_save { cache.join("scene-controls") } else { runtime_dir.path().to_path_buf() },
        frame_cache,
        viewer: viewer.clone(),
        engine_staged: Mutex::new(false),
        alternate_runtime: Mutex::new(None),
        ready: ready_event.clone(),
        request_wake: request_event.clone(),
    });

    let result = (|| -> Result<(), BridgeError> {
        let mut playlist = Playlist::new(shared.clone(), items)?;
        playlist.persist = persist;
        let outcome = (|| -> Result<(), BridgeError> {
            // preload_library: the active wallpaper is ready; nothing is pre-rendered.
            let total = playlist.items.len().max(1);
            atomic(&folder.join("preload-progress.txt"), format!("{total} {total}").as_bytes())?;
            publish(&folder.join("preload-result.json"), &json!({"total": total, "reused": total, "rendered": 0, "failures": []}))?;
            if let Some(code) = viewer.exit_code() {
                return if code != 0 { Err(BridgeError::msg(format!("Viewer exited with code {code}"))) } else { Ok(()) };
            }
            if playlist.worker.exit_code().is_some() {
                return Err(BridgeError::msg("El fondo inicial se cerró durante la precarga"));
            }
            atomic(&startup_source, &fs::read(&playlist.worker.info)?)?;
            ready_event.set();
            playlist.catalog_init(scan);
            if scan {
                playlist.start_wallfx();
            }
            while viewer.alive() {
                playlist.tick()?;
                let wait = if playlist.is_idle() { 0.25 } else { 0.05 };
                request_event.wait(wait);
            }
            match viewer.exit_code() {
                Some(code) if code != 0 => Err(BridgeError::msg(format!("Viewer exited with code {code}"))),
                _ => Ok(()),
            }
        })();
        playlist.catalog_close();
        playlist.close();
        outcome
    })();
    viewer.stop();
    drop(runtime_dir);
    result
}

/// `ika-bridge --dump-library ENGINE`: library rows and frame-cache names as JSON,
/// to compare with the Python bridge.
fn dump_library(engine: &Path) {
    let root = find_root();
    let _ = ROOT.set(root);
    let binaries = ROOT.get().unwrap().join("scratch").join("we-bridge-bin");
    let cache = FrameCache::new(std::env::temp_dir().join("ika-dump-frames"), engine, &binaries, false, engine::default_scene_fps()).ok();
    let settings_dir = fsx::cache().join("scene-controls");
    let rows: Vec<Value> = catalog::discover(engine)
        .iter()
        .map(|item| {
            let mut row = item.row();
            let settings = item.uses_engine().then(|| scene_settings(&settings_dir.join(format!("{}.json", key(&item.id)))));
            let frame = cache.as_ref().map(|c| c.path(item, settings.as_ref()).file_name().unwrap().to_string_lossy().into_owned());
            row.insert("frame".into(), json!(frame));
            row.insert("title".into(), json!(item.title()));
            row.insert("path".into(), json!(fsx::path_str(&item.path)));
            Value::Object(row)
        })
        .collect();
    println!("{}", serde_json::to_string(&rows).unwrap());
}

pub fn run_subcommand(raw_args: Vec<std::ffi::OsString>) {
    win::attach_parent_console();
    if raw_args.len() == 2 && raw_args[0] == "--dump-library" {
        dump_library(Path::new(&raw_args[1]));
        return;
    }
    if let Err(error) = run(&raw_args) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

pub fn main_cli() {
    run_subcommand(std::env::args_os().skip(1).collect());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_equality() {
        assert!(py_eq(&json!(1), &json!(1.0)));
        assert!(py_eq(&json!(true), &json!(1)));
        assert!(!py_eq(&json!("1"), &json!(1)));
    }

    #[test]
    fn tidy_like_python() {
        assert_eq!(tidy(" brillo. "), "Brillo");
        assert_eq!(tidy("ñandú。"), "Ñandú");
    }
}
