//! Gestor de Instancia: an instance's layers as holographic plates over the Minecraft island
//! (resource packs, shaders, mods, configuración) between the instance carousel and the content
//! of the chosen layer. Ported from `src/sections/manager.js` of the WebView2 launcher.

mod data;
pub(crate) mod icons;
mod net;
pub mod stage;
mod ui;

use crate::comparador::detail::{self, DetailData, DetailMode, DetailUpdate};
use crate::comparador::icons::{IconRequest, IconUpdate};
use crate::comparador::scanner::{self, ModInfo};
use crate::minecraft::Instance;
use data::{ConfigFile, InstanceMeta, InstancePacks};
use egui::{Pos2, Rect, TextureHandle};
use net::{Filters, Hit, Kind, PackInfo, Update as ModUpdate, Version};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

const CHAKRA_SEMIBOLD: &[u8] = include_bytes!("assets/ChakraPetch-SemiBold.ttf");
const CHAKRA_BOLD: &[u8] = include_bytes!("assets/ChakraPetch-Bold.ttf");
pub(crate) const MODRINTH_LOGO: &[u8] = include_bytes!("assets/modrinth.png");
pub(crate) const CURSEFORGE_LOGO: &[u8] = include_bytes!("assets/curseforge.png");

/// Chakra Petch, the plates' labels and versions (OFL, assets/chakrapetch-OFL.txt).
pub fn install_fonts(fonts: &mut egui::FontDefinitions) {
    let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for (key, name, bytes) in [("chakra-600", "chakra-semibold", CHAKRA_SEMIBOLD), ("chakra-700", "chakra-bold", CHAKRA_BOLD)] {
        fonts.font_data.insert(key.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
        let mut chain = vec![key.to_string()];
        chain.extend(fallback.iter().cloned());
        fonts.families.insert(egui::FontFamily::Name(name.into()), chain);
    }
}

/// The plates, top to bottom (ORDER of manager.js).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Packs,
    Shaders,
    Mods,
    Config,
    Base,
}

impl Tab {
    pub const ORDER: [Tab; 5] = [Tab::Packs, Tab::Shaders, Tab::Mods, Tab::Config, Tab::Base];
    pub fn index(self) -> usize {
        Self::ORDER.iter().position(|&t| t == self).unwrap_or(0)
    }
    pub fn title(self) -> &'static str {
        match self {
            Tab::Packs => "Resource Packs",
            Tab::Shaders => "Shaders",
            Tab::Mods => "Mods",
            Tab::Config => "Configuración",
            Tab::Base => "Minecraft",
        }
    }
    pub fn noun(self) -> &'static str {
        match self {
            Tab::Packs => "resource packs",
            Tab::Shaders => "shaders",
            Tab::Mods => "mods",
            _ => "",
        }
    }
    pub fn kind(self) -> Option<Kind> {
        match self {
            Tab::Packs => Some(Kind::Packs),
            Tab::Shaders => Some(Kind::Shaders),
            Tab::Mods => Some(Kind::Mods),
            _ => None,
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Tab::Packs => icons::LAYERS,
            Tab::Shaders => icons::IMAGE,
            Tab::Mods => icons::PUZZLE,
            Tab::Config => icons::FILE,
            Tab::Base => icons::CUBE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstFilter {
    All,
    Recent,
    Fav,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Installed,
    Download,
}

/// An open menu and the row (or file) it belongs to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Menu {
    Mod(String),
    Ver(String),
    Pack(String),
    PackVer(String),
    Cfg(String),
    Transfer { copy: bool, folder: &'static str, key: String },
}

/// The content of an instance, read in the background.
#[derive(Clone, Default)]
pub struct Contents {
    pub mods: Option<Vec<ModInfo>>,
    pub packs: Option<InstancePacks>,
    pub configs: Option<Vec<String>>,
    pub cfg_files: Option<Vec<ConfigFile>>,
    pub mods_at: Option<Instant>,
}

pub struct CfgEdit {
    pub inst: String,
    pub path: String,
    pub orig: String,
    pub text: String,
    pub modified: u64,
    pub crlf: bool,
    pub bom: bool,
    pub overwrite: bool,
    pub warned: Option<String>,
    pub undo: Option<String>,
    /// text, informative (blue) rather than a warning, and the action of its button
    pub note: Option<(String, bool, Option<&'static str>)>,
    pub saved_at: Option<Instant>,
    pub nudge_at: Option<Instant>,
    pub opened_at: Instant,
    pub changed: Vec<bool>,
}

pub struct DetailState {
    pub key: String,
    pub m: ModInfo,
    pub pack: Option<Kind>,
    pub size: Option<String>,
    pub tab: Option<&'static str>,
    pub opened_at: Instant,
}

#[derive(Default)]
pub struct Download {
    pub key: String,
    pub hits: Vec<Hit>,
    pub total: usize,
    pub loading: bool,
    pub error: String,
    pub generation: u64,
    pub shown_at: HashMap<String, Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallState {
    Installing,
    Done,
    Error,
    Blocked,
}

enum Msg {
    Meta(String, InstanceMeta),
    Mods(String, Vec<ModInfo>),
    Packs(String, InstancePacks),
    Configs(String, Vec<String>, Vec<ConfigFile>),
    Updates(String, Result<HashMap<String, ModUpdate>, String>),
    Installed(String, HashSet<String>),
    PackInfo(String, PackInfo),
    Versions(String, Option<Vec<Version>>),
    Issues(String, u64, Vec<(String, Vec<String>)>),
    Search(u64, String, Result<(Vec<Hit>, usize), String>, bool),
    Categories(String, Option<Vec<(String, Vec<(String, String)>)>>),
    Install { path: String, key: String, kind: Kind, title: String, result: Result<(Vec<String>, Vec<String>), net::InstallError> },
    Done { path: String, toast: String, reload: Reload, busy: Option<String> },
    ModChanged { path: String, old: String, new: Option<ModInfo>, removed: bool, toast: Option<String>, busy: String },
    Duplicated(Result<String, String>),
    Trashed(String, Result<(), String>),
    CfgOpened(String, String, Result<data::ConfigText, String>),
    CfgSaved(String, String, Result<u64, String>, String),
    CfgReloaded(String, String, Result<data::ConfigText, String>),
}

#[derive(Default)]
struct RemoteQueue {
    queue: std::collections::VecDeque<String>,
    queued: HashSet<String>,
    running: bool,
    epoch: u64,
}

#[derive(Clone, Default)]
struct RemoteIconLoader {
    state: std::sync::Arc<std::sync::Mutex<RemoteQueue>>,
}

impl RemoteIconLoader {
    fn is_queued(&self, url: &str) -> bool {
        self.state.lock().ok().is_some_and(|s| s.queued.contains(url))
    }

    fn is_busy(&self) -> bool {
        self.state.lock().ok().is_some_and(|s| s.running || !s.queue.is_empty())
    }

    fn clear(&self) -> u64 {
        self.state.lock().map_or(0, |mut s| {
            s.epoch = s.epoch.wrapping_add(1);
            s.queue.clear();
            s.queued.clear();
            s.epoch
        })
    }

    fn enqueue(&self, urls: Vec<String>, tx: mpsc::Sender<(u64, String, Option<image::RgbaImage>)>, wake: EventLoopProxy<()>) {
        if urls.is_empty() {
            return;
        }
        let spawn = {
            let Ok(mut s) = self.state.lock() else { return };
            for u in urls.into_iter().rev() {
                if s.queued.insert(u.clone()) {
                    s.queue.push_front(u);
                }
            }
            while s.queue.len() > 32 {
                if let Some(dropped) = s.queue.pop_back() {
                    s.queued.remove(&dropped);
                }
            }
            if !s.running && !s.queue.is_empty() {
                s.running = true;
                true
            } else {
                false
            }
        };
        if !spawn {
            return;
        }
        let state = self.state.clone();
        std::thread::spawn(move || {
            crate::comparador::stage_gpu::lower_thread_priority();
            static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
            let sz = crate::comparador::icons::ATLAS_CELL as u32;
            loop {
                let next = {
                    let Ok(mut s) = state.lock() else { return };
                    if let Some(u) = s.queue.pop_front() {
                        s.queued.remove(&u);
                        Some((s.epoch, u))
                    } else {
                        s.running = false;
                        break;
                    }
                };
                if let Some((epoch, u)) = next {
                    let bytes = if u.starts_with("http") {
                        let agent = AGENT.get_or_init(|| ureq::AgentBuilder::new().timeout(Duration::from_secs(12)).build());
                        agent.get(&u).call().ok().and_then(|r| {
                            let mut b = Vec::new();
                            std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 2 * 1024 * 1024), &mut b).ok().map(|_| b)
                        })
                    } else {
                        std::fs::read(&u).ok()
                    };
                    let img = bytes
                        .and_then(|b| image::load_from_memory(&b).ok())
                        .filter(|i| i.width() > 0 && i.height() > 0 && i.width() <= 2048 && i.height() <= 2048)
                        .map(|i| i.resize_to_fill(sz, sz, image::imageops::FilterType::Triangle).to_rgba8());
                    let _ = tx.send((epoch, u, img));
                    let _ = wake.send_event(());
                }
            }
            crate::resident_memory::collect_heap();
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reload {
    Packs,
    Mods,
    Configs,
    Nothing,
}

fn native_file(name: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("IkaNative").join(name)
}

/// Recientes of WebView2 (`modcomparer_launched_recents`), once, when the native list is new.
pub fn import_recents(legacy: &[String]) {
    // Called from every frame; the import only matters once per run.
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if load_recents().is_none() && !legacy.is_empty() {
        save_recents(legacy);
    }
}

/// Instances launched from the launcher (Recientes), like `modcomparer_launched_recents`.
pub(crate) fn load_recents() -> Option<Vec<String>> {
    std::fs::read(native_file("gestor-recents.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn save_recents(list: &[String]) {
    let f = native_file("gestor-recents.json");
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(list) {
        let _ = std::fs::write(f, json);
    }
}

/// Called when Minecraft starts from the launcher (the last 15 are kept).
pub fn record_launch(path: &str) {
    let mut list = load_recents().unwrap_or_default();
    let key = path_key(path);
    list.retain(|p| path_key(p) != key);
    list.push(path.to_string());
    let n = list.len();
    if n > 15 {
        list.drain(..n - 15);
    }
    save_recents(&list);
}

/// What is kept between sessions: ika_mgr_prefs, the windows' places and sizes, the zooms.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Prefs {
    sel: Option<String>,
    tab: Tab,
    curseforge: bool,
    inst_min: bool,
    panel_min: bool,
    inst_place: [f32; 2],
    panel_place: [f32; 2],
    inst_size: [f32; 2],
    panel_size: [f32; 2],
    filters_w: f32,
    list_zoom: f32,
    cfg_zoom: f32,
    plate_zoom: f32,
    flt_zoom: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            sel: None,
            tab: Tab::Mods,
            curseforge: false,
            inst_min: false,
            panel_min: false,
            inst_place: [0.0; 2],
            panel_place: [0.0; 2],
            inst_size: [0.0; 2],
            panel_size: [0.0; 2],
            filters_w: 0.0,
            list_zoom: 1.0,
            cfg_zoom: 1.0,
            plate_zoom: 1.0,
            flt_zoom: 1.0,
        }
    }
}

/// What the section asks the launcher to do (the parts it does not own).
#[derive(Debug)]
pub enum Action {
    Create,
    Edit(Instance),
    Select(String),
    Refresh(Option<String>),
    ToggleFavorite(String),
}

pub(crate) fn path_key(p: &str) -> String {
    crate::comparador::norm_path(p)
}

pub struct Gestor {
    wake: EventLoopProxy<()>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    icon_tx: mpsc::Sender<IconUpdate>,
    icon_rx: mpsc::Receiver<IconUpdate>,
    detail_tx: mpsc::Sender<DetailUpdate>,
    detail_rx: mpsc::Receiver<DetailUpdate>,
    pub(crate) assets: stage::Assets,

    pub active: bool,
    pub slide_offset: f32,
    pub opacity: f32,
    pub reduced_motion: bool,
    pub(crate) shown_at: Instant,
    epoch: Instant,
    pub(crate) frame_seq: u64,
    next_frame: Instant,

    pub(crate) instances: Vec<(Instance, usize, u32, u32)>,
    pub(crate) favorites: HashSet<String>,
    pub(crate) recents: Vec<String>,
    pub(crate) running: HashSet<String>,
    prefs: Prefs,

    pub(crate) sel: Option<String>,
    pub(crate) cur: Option<String>,
    commit_at: Option<Instant>,
    pub(crate) filter: InstFilter,
    pub(crate) inst_q: String,
    pub(crate) tab: Tab,
    pub(crate) mode: Mode,
    pub(crate) curseforge: bool,
    pub(crate) mq: String,
    pub(crate) dq: String,
    dq_at: Option<Instant>,
    pub(crate) hover: Option<usize>,
    pub(crate) menu: Option<Menu>,
    pub(crate) confirm: Option<String>,
    pub(crate) transfer_q: String,

    pub(crate) meta: HashMap<String, InstanceMeta>,
    meta_pending: bool,
    pub(crate) contents: HashMap<String, Contents>,
    loading: HashSet<(String, &'static str)>,
    pub(crate) updates: HashMap<String, HashMap<String, ModUpdate>>,
    updates_pending: HashSet<String>,
    pub(crate) installed: HashMap<String, HashSet<String>>,
    installed_sig: HashMap<String, String>,
    pub(crate) pack_info: HashMap<String, PackInfo>,
    pack_info_sig: HashMap<String, String>,
    pub(crate) versions: HashMap<String, Option<Vec<Version>>>,
    versions_pending: HashSet<String>,
    pub(crate) issues: HashMap<String, (u64, Vec<(String, Vec<String>)>)>,
    pub(crate) busy: HashSet<String>,
    pub(crate) install_state: HashMap<String, (InstallState, Instant)>,
    pub(crate) open_cats: HashSet<String>,
    pub(crate) open_cfg: HashSet<String>,

    pub(crate) dl: Download,
    search_gen: u64,
    pub(crate) filters: HashMap<(bool, Tab), Filters>,
    pub(crate) categories: HashMap<String, Option<Vec<(String, Vec<(String, String)>)>>>,

    pub(crate) cfg: Option<CfgEdit>,
    pub(crate) detail: Option<DetailState>,
    pub(crate) detail_cache: HashMap<String, DetailData>,
    detail_pending: HashSet<String>,
    pub(crate) detail_icons: HashMap<String, TextureHandle>,

    pub(crate) mod_icons: crate::comparador::icons::ModIconAtlas,
    icon_loader: crate::comparador::icons::IconLoader,
    icon_epoch: u64,
    visible_icon_reqs: RefCell<Vec<IconRequest>>,
    pub(crate) remote_icons: crate::comparador::icons::ModIconAtlas,
    remote_loader: RemoteIconLoader,
    remote_epoch: u64,
    remote_tx: mpsc::Sender<(u64, String, Option<image::RgbaImage>)>,
    remote_rx: mpsc::Receiver<(u64, String, Option<image::RgbaImage>)>,
    visible_remote_reqs: RefCell<Vec<String>>,
    pub(crate) logos: Option<[TextureHandle; 2]>,
    pub(crate) vendors: Option<[TextureHandle; 4]>,
    pub(crate) scrolling: bool,

    pub(crate) toast: Option<(String, Instant)>,

    // carousel, plates and windows (ui.rs)
    pub(crate) cards: HashMap<String, ui::CardAnim>,
    pub(crate) ring_tick: Option<Instant>,
    pub(crate) glider: ui::Glide,
    wheel_sum: f32,
    wheel_at: Instant,
    wheel_step_at: Instant,
    pub(crate) lift: [f32; 4],
    pub(crate) lift_base: [f32; 4],
    pub(crate) label_over: Option<usize>,
    pub(crate) label_lift: [f32; 5],
    pub(crate) label_hover_at: [Option<Instant>; 5],
    pub(crate) inst_min: bool,
    pub(crate) panel_min: bool,
    pub(crate) inst_place: egui::Vec2,
    pub(crate) panel_place: egui::Vec2,
    pub(crate) inst_size: egui::Vec2,
    pub(crate) panel_size: egui::Vec2,
    pub(crate) filters_w: f32,
    pub(crate) drag: Option<ui::Drag>,
    pub(crate) list_zoom: f32,
    pub(crate) cfg_zoom: f32,
    pub(crate) plate_zoom: f32,
    pub(crate) flt_zoom: f32,
    pub(crate) last_frame: Instant,

    pub(crate) hit: Vec<Rect>,
    pub(crate) pending_pops: Vec<ui::Pop>,
    pub(crate) panel_left: f32,
    pub(crate) zoom_zones: ui::ZoomZones,
    pub(crate) modal_open: bool,
    pub(crate) actions: Vec<Action>,
    pub(crate) scroll_reset: u64,
}

impl Gestor {
    pub fn new(wake: EventLoopProxy<()>, reduced_motion: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let (icon_tx, icon_rx) = mpsc::channel();
        let (remote_tx, remote_rx) = mpsc::channel();
        let (detail_tx, detail_rx) = mpsc::channel();
        let prefs: Prefs = std::fs::read(native_file("gestor.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let now = Instant::now();
        let zoom = |z: f32, lo: f32, hi: f32| if z.is_finite() && z > 0.0 { (z.clamp(lo, hi) * 10.0).round() / 10.0 } else { 1.0 };
        Self {
            wake,
            tx,
            rx,
            icon_tx,
            icon_rx,
            detail_tx,
            detail_rx,
            assets: stage::shared(),
            active: false,
            slide_offset: 0.0,
            opacity: 1.0,
            reduced_motion,
            shown_at: now,
            epoch: now,
            frame_seq: 0,
            next_frame: now,
            instances: Vec::new(),
            favorites: HashSet::new(),
            recents: load_recents().unwrap_or_default(),
            running: HashSet::new(),
            sel: prefs.sel.clone(),
            cur: prefs.sel.clone(),
            commit_at: None,
            filter: InstFilter::All,
            inst_q: String::new(),
            tab: prefs.tab,
            mode: Mode::Installed,
            curseforge: prefs.curseforge,
            mq: String::new(),
            dq: String::new(),
            dq_at: None,
            hover: None,
            menu: None,
            confirm: None,
            transfer_q: String::new(),
            meta: HashMap::new(),
            meta_pending: false,
            contents: HashMap::new(),
            loading: HashSet::new(),
            updates: HashMap::new(),
            updates_pending: HashSet::new(),
            installed: HashMap::new(),
            installed_sig: HashMap::new(),
            pack_info: HashMap::new(),
            pack_info_sig: HashMap::new(),
            versions: HashMap::new(),
            versions_pending: HashSet::new(),
            issues: HashMap::new(),
            busy: HashSet::new(),
            install_state: HashMap::new(),
            open_cats: HashSet::new(),
            open_cfg: HashSet::new(),
            dl: Download::default(),
            search_gen: 0,
            filters: HashMap::new(),
            categories: HashMap::new(),
            cfg: None,
            detail: None,
            detail_cache: HashMap::new(),
            detail_pending: HashSet::new(),
            detail_icons: HashMap::new(),
            mod_icons: crate::comparador::icons::ModIconAtlas::new("mgr-mod-atlas"),
            icon_loader: crate::comparador::icons::IconLoader::new(),
            icon_epoch: 0,
            visible_icon_reqs: RefCell::new(Vec::new()),
            remote_icons: crate::comparador::icons::ModIconAtlas::new("mgr-remote-atlas"),
            remote_loader: RemoteIconLoader::default(),
            remote_epoch: 0,
            remote_tx,
            remote_rx,
            visible_remote_reqs: RefCell::new(Vec::new()),
            logos: None,
            vendors: None,
            scrolling: false,
            toast: None,
            cards: HashMap::new(),
            ring_tick: None,
            glider: ui::Glide::default(),
            wheel_sum: 0.0,
            wheel_at: now,
            wheel_step_at: now,
            lift: [0.0; 4],
            lift_base: [0.0; 4],
            label_over: None,
            label_lift: [0.0; 5],
            label_hover_at: [None; 5],
            inst_min: prefs.inst_min,
            panel_min: prefs.panel_min,
            inst_place: egui::vec2(prefs.inst_place[0], prefs.inst_place[1]),
            panel_place: egui::vec2(prefs.panel_place[0], prefs.panel_place[1]),
            inst_size: egui::vec2(prefs.inst_size[0], prefs.inst_size[1]),
            panel_size: egui::vec2(prefs.panel_size[0], prefs.panel_size[1]),
            filters_w: if (140.0..=600.0).contains(&prefs.filters_w) { prefs.filters_w } else { 0.0 },
            drag: None,
            list_zoom: zoom(prefs.list_zoom, 0.8, 1.6),
            cfg_zoom: zoom(prefs.cfg_zoom, 0.7, 2.0),
            plate_zoom: zoom(prefs.plate_zoom, 0.75, 1.6),
            flt_zoom: zoom(prefs.flt_zoom, 0.75, 1.8),
            last_frame: now,
            prefs,
            hit: Vec::new(),
            pending_pops: Vec::new(),
            panel_left: 0.0,
            zoom_zones: ui::ZoomZones::default(),
            modal_open: false,
            actions: Vec::new(),
            scroll_reset: 0,
        }
    }

    pub(crate) fn save_prefs(&mut self) {
        let p = &mut self.prefs;
        p.sel = self.sel.clone();
        p.tab = self.tab;
        p.curseforge = self.curseforge;
        p.inst_min = self.inst_min;
        p.panel_min = self.panel_min;
        p.inst_place = [self.inst_place.x, self.inst_place.y];
        p.panel_place = [self.panel_place.x, self.panel_place.y];
        p.inst_size = [self.inst_size.x, self.inst_size.y];
        p.panel_size = [self.panel_size.x, self.panel_size.y];
        p.filters_w = self.filters_w;
        p.list_zoom = self.list_zoom;
        p.cfg_zoom = self.cfg_zoom;
        p.plate_zoom = self.plate_zoom;
        p.flt_zoom = self.flt_zoom;
        let f = native_file("gestor.json");
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(&self.prefs) {
            let _ = std::fs::write(f, json);
        }
    }

    pub(crate) fn time(&self, now: Instant) -> f32 {
        if self.reduced_motion { 2.0 } else { 2.0 + now.saturating_duration_since(self.epoch).as_secs_f32() }
    }

    fn spawn(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            let _ = wake.send_event(());
            crate::resident_memory::collect_heap();
        });
    }

    pub(crate) fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    // ---------------- instances ----------------
    pub fn sync(&mut self, home: Option<&crate::home::Home>, widgets: Option<&crate::home_widgets::Widgets>) {
        let Some(home) = home else { return };
        let list: Vec<(Instance, usize, u32, u32)> =
            (0..home.collection().len()).filter_map(|i| home.collection_card_full(i).map(|(inst, ic, cc)| (inst.clone(), i, ic, cc))).collect();
        let same = list.len() == self.instances.len()
            && list.iter().zip(&self.instances).all(|(a, b)| {
                a.0.path == b.0.path && a.0.name == b.0.name && a.0.mod_count == b.0.mod_count && a.0.mc_version == b.0.mc_version && a.0.loader == b.0.loader && a.2 == b.2 && a.3 == b.3
            });
        if !same {
            self.instances = list;
        }
        if let Some(w) = widgets {
            self.favorites = self.instances.iter().filter(|(i, ..)| w.is_favorite(&i.path)).map(|(i, ..)| path_key(&i.path)).collect();
        }
        self.running = self.instances.iter().filter(|(i, ..)| home.game_pid(&i.path).is_some()).map(|(i, ..)| path_key(&i.path)).collect();
        if self.sel.as_ref().is_none_or(|s| !self.instances.iter().any(|(i, ..)| &i.path == s)) {
            self.sel = home.active_instance().map(|i| i.path.clone()).or_else(|| self.instances.first().map(|(i, ..)| i.path.clone()));
            self.cur = self.sel.clone();
        }
        if !self.meta_pending
            && let Some(sel_path) = self.sel.clone()
            && !self.meta.contains_key(&sel_path)
        {
            self.meta_pending = true;
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let m = data::instance_meta(&sel_path);
                let _ = tx.send(Msg::Meta(sel_path, m));
                let _ = wake.send_event(());
            });
        }
    }

    pub(crate) fn sel_inst(&self) -> Option<&Instance> {
        self.sel.as_ref().and_then(|s| self.instances.iter().find(|(i, ..)| &i.path == s)).or(self.instances.first()).map(|(i, ..)| i)
    }

    pub(crate) fn inst(&self, path: &str) -> Option<&Instance> {
        self.instances.iter().find(|(i, ..)| i.path == path).map(|(i, ..)| i)
    }

    pub(crate) fn is_fav(&self, path: &str) -> bool {
        self.favorites.contains(&path_key(path))
    }

    pub(crate) fn is_recent(&self, path: &str) -> bool {
        let k = path_key(path);
        self.recents.iter().any(|p| path_key(p) == k)
    }

    pub(crate) fn is_running(&self, path: &str) -> bool {
        self.running.contains(&path_key(path))
    }

    pub(crate) fn visible(&self) -> Vec<usize> {
        let q = self.inst_q.trim().to_lowercase();
        (0..self.instances.len())
            .filter(|&n| {
                let i = &self.instances[n].0;
                let keep = match self.filter {
                    InstFilter::Fav => self.is_fav(&i.path),
                    InstFilter::Recent => self.is_recent(&i.path),
                    InstFilter::All => true,
                };
                keep && (q.is_empty() || i.name.to_lowercase().contains(&q))
            })
            .collect()
    }

    fn retain_only_instance(&mut self, path: &str) {
        self.contents.retain(|k, _| k == path);
        self.updates.retain(|k, _| k == path);
        self.pack_info.retain(|k, _| k == path);
        self.pack_info_sig.retain(|k, _| k == path);
        self.issues.retain(|k, _| k == path);
        self.meta.retain(|k, _| k == path);
    }

    /// Opens the section on an instance (the dock menu of Inicio).
    pub fn open_instance(&mut self, path: &str) {
        self.close_detail();
        self.menu = None;
        self.confirm = None;
        self.sel = Some(path.to_string());
        self.cur = self.sel.clone();
        self.mq.clear();
        self.retain_only_instance(path);
        self.save_prefs();
    }

    /// The instance chosen in Inicio (it is the same one in both places).
    pub fn sync_from_home(&mut self, path: &str) {
        if self.commit_at.is_some() || (self.sel.as_deref() == Some(path) && self.cur.as_deref() == Some(path)) {
            return;
        }
        if self.cfg_blocked() {
            return;
        }
        self.cfg = None;
        if !self.visible().iter().any(|&n| self.instances[n].0.path == path) {
            self.filter = InstFilter::All;
            self.inst_q.clear();
        }
        self.open_instance(path);
        if self.active {
            self.load(false);
        }
    }

    pub(crate) fn select(&mut self, path: &str) {
        if self.sel.as_deref() != Some(path) && self.cfg_blocked() {
            self.cur = self.sel.clone();
            return;
        }
        if self.sel.as_deref() != Some(path) {
            self.cfg = None;
        }
        self.close_detail();
        self.menu = None;
        self.confirm = None;
        self.sel = Some(path.to_string());
        self.cur = self.sel.clone();
        self.mq.clear();
        self.scroll_reset += 1;
        self.retain_only_instance(path);
        self.save_prefs();
        self.actions.push(Action::Select(path.to_string()));
        self.load(false);
    }

    /// One instance further (d = 1) or back (-1). The carousel moves at once; the rest of the
    /// section follows when the wheel stops.
    pub(crate) fn step(&mut self, d: i32, now: Instant) {
        let vis = self.visible();
        if vis.len() < 2 {
            return;
        }
        let idx = vis.iter().position(|&n| Some(&self.instances[n].0.path) == self.cur.as_ref()).unwrap_or(0) as i32;
        let next = vis[((idx + d).rem_euclid(vis.len() as i32)) as usize];
        self.cur = Some(self.instances[next].0.path.clone());
        self.ring_tick = Some(now);
        self.commit_at = Some(now + Duration::from_millis(180));
    }

    /// The wheel goes through the instances, one per notch (a touchpad adds up to a notch).
    pub(crate) fn wheel_instances(&mut self, delta: f32, now: Instant) {
        if now.saturating_duration_since(self.wheel_at) > Duration::from_millis(240) {
            self.wheel_sum = 0.0;
        }
        self.wheel_at = now;
        self.wheel_sum += delta;
        if self.wheel_sum.abs() < 60.0 || now.saturating_duration_since(self.wheel_step_at) < Duration::from_millis(70) {
            return;
        }
        self.wheel_step_at = now;
        self.step(if self.wheel_sum > 0.0 { 1 } else { -1 }, now);
        self.wheel_sum = 0.0;
    }

    pub(crate) fn set_tab(&mut self, tab: Tab) {
        if tab != self.tab && self.cfg_blocked() {
            return;
        }
        if tab != self.tab {
            self.cfg = None;
        }
        self.close_detail();
        if matches!(tab, Tab::Config | Tab::Base) || matches!(self.tab, Tab::Config | Tab::Base) {
            self.mode = Mode::Installed;
        }
        self.tab = tab;
        self.menu = None;
        self.confirm = None;
        self.mq.clear();
        self.remote_icons.clear();
        self.remote_epoch = self.remote_loader.clear();
        self.visible_remote_reqs.borrow_mut().clear();
        while self.remote_rx.try_recv().is_ok() {}
        self.scroll_reset += 1;
        self.save_prefs();
        self.load(false);
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        self.close_detail();
        self.mode = mode;
        self.menu = None;
        self.mq.clear();
        self.scroll_reset += 1;
        self.load(false);
    }

    // ---------------- data ----------------
    pub(crate) fn mods_of(&self, path: &str) -> Option<&Vec<ModInfo>> {
        self.contents.get(path).and_then(|c| c.mods.as_ref())
    }

    pub(crate) fn packs_of(&self, path: &str) -> Option<&InstancePacks> {
        self.contents.get(path).and_then(|c| c.packs.as_ref())
    }

    /// Reads what the chosen layer needs (`force`: again, even if it is known).
    pub(crate) fn load(&mut self, force: bool) {
        let tab = self.tab;
        self.load_for(tab, force);
    }

    fn load_for(&mut self, tab: Tab, force: bool) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let p = i.path.clone();
        let c = self.contents.entry(p.clone()).or_default();
        let need_mods = matches!(tab, Tab::Mods | Tab::Config | Tab::Base) && (force || c.mods.is_none());
        let need_pack_hashes = matches!(tab, Tab::Packs | Tab::Shaders);
        let need_packs = (need_pack_hashes && (force || c.packs.as_ref().is_none_or(|p| !p.has_hashes)))
            || c.packs.is_none();
        let need_cfg = matches!(tab, Tab::Config | Tab::Base) && (force || c.cfg_files.is_none());
        if need_mods && self.loading.insert((p.clone(), "mods")) {
            let dir = crate::comparador::mod_dir_of_path(&p);
            let path = p.clone();
            self.spawn(move || {
                let mut out = scanner::scan_mods_in_dir(&dir.to_string_lossy());
                scanner::apply_user_categories(&mut out.mods);
                Msg::Mods(path, out.mods)
            });
        }
        if need_packs && self.loading.insert((p.clone(), "packs")) {
            let path = p.clone();
            self.spawn(move || {
                let packs = data::list_instance_packs_opts(&path, need_pack_hashes);
                Msg::Packs(path, packs)
            });
        }
        if need_cfg && self.loading.insert((p.clone(), "cfg")) {
            let path = p.clone();
            self.spawn(move || Msg::Configs(path.clone(), data::list_instance_configs(&path), data::list_instance_config_files(&path)));
        }
        self.after_load(&p);
    }

    /// What depends on the files once they are known: updates, installed projects, packs' icons, problems.
    fn after_load(&mut self, p: &str) {
        let Some(i) = self.inst(p).cloned() else { return };
        if self.sel_inst().is_none_or(|s| s.path != p) {
            return;
        }
        if self.tab == Tab::Mods && self.mode == Mode::Installed
            && let Some(mods) = self.mods_of(p).cloned()
            && !self.updates.contains_key(p)
            && self.updates_pending.insert(p.to_string())
        {
            let path = p.to_string();
            let (loader, mc) = (i.loader.clone(), i.mc_version.clone());
            self.spawn(move || Msg::Updates(path, net::mod_updates(&mods, &loader, &mc)));
        }
        if matches!(self.tab, Tab::Shaders | Tab::Packs) && self.mode == Mode::Installed
            && let Some(packs) = self.packs_of(p).cloned()
        {
            let sig: String = packs.shaders.iter().chain(&packs.resourcepacks).filter_map(|f| f.sha1.clone()).collect::<Vec<_>>().join("|");
            if !sig.is_empty() && self.pack_info_sig.get(p) != Some(&sig) {
                self.pack_info_sig.insert(p.to_string(), sig);
                let path = p.to_string();
                let mc = i.mc_version.clone();
                self.spawn(move || Msg::PackInfo(path, net::pack_info(&packs, &mc).unwrap_or_default()));
            }
        }
        if self.mode == Mode::Download && self.tab.kind().is_some() {
            let key = format!("{:?}:{p}", self.tab);
            let hashes: Vec<String> = match self.tab {
                Tab::Mods => self.mods_of(p).map(|m| m.iter().map(|m| m.sha1.clone()).filter(|h| !h.is_empty()).collect()),
                Tab::Shaders => self.packs_of(p).map(|x| x.shaders.iter().filter_map(|f| f.sha1.clone()).collect()),
                _ => self.packs_of(p).map(|x| x.resourcepacks.iter().filter_map(|f| f.sha1.clone()).collect()),
            }
            .unwrap_or_default();
            let sig = hashes.join("|");
            if self.installed_sig.get(&key) != Some(&sig) {
                self.installed_sig.insert(key.clone(), sig);
                self.spawn(move || Msg::Installed(key, net::installed_projects(&hashes).unwrap_or_default()));
            }
        }
        if self.tab == Tab::Mods && self.mode == Mode::Installed {
            self.schedule_issues(p);
        }
    }

    /// A required library that is missing (the Comparador's check of the instance alone).
    fn schedule_issues(&mut self, p: &str) {
        let Some(mods) = self.mods_of(p) else { return };
        let enabled: Vec<ModInfo> = mods.iter().filter(|m| !m.is_disabled).cloned().collect();
        let sig = mods_sig(mods);
        if self.issues.get(p).is_some_and(|(s, _)| *s == sig) || enabled.len() < 2 {
            return;
        }
        self.issues.insert(p.to_string(), (sig, Vec::new()));
        let path = p.to_string();
        self.spawn(move || {
            let issues = scanner::dependency_issues(&enabled).into_iter().map(|d| (d.missing_dep_name, d.required_by)).collect();
            Msg::Issues(path, sig, issues)
        });
    }

    pub(crate) fn installed_ids(&self, path: &str) -> HashSet<String> {
        self.installed.get(&format!("{:?}:{path}", self.tab)).cloned().unwrap_or_default()
    }

    pub(crate) fn filter_now(&self) -> Filters {
        self.filters.get(&(self.curseforge, self.tab)).cloned().unwrap_or_default()
    }

    pub(crate) fn dl_key(&self, i: &Instance) -> String {
        let f = self.filter_now();
        format!("{}|{:?}|{}|{}|{}|{}|{}", i.path, self.tab, self.curseforge, self.dq.trim(), f.sort, f.cats.join(","), f.env.join(","))
    }

    pub(crate) fn search(&mut self, more: bool) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let Some(kind) = self.tab.kind() else { return };
        if more && self.dl.loading {
            return;
        }
        self.search_gen += 1;
        let generation = self.search_gen;
        let key = self.dl_key(&i);
        if !more {
            self.remote_icons.clear();
            self.remote_epoch = self.remote_loader.clear();
            self.visible_remote_reqs.borrow_mut().clear();
            while self.remote_rx.try_recv().is_ok() {}
            let shown_at = if self.dl.key == key { std::mem::take(&mut self.dl.shown_at) } else { HashMap::new() };
            self.dl = Download { key: key.clone(), loading: true, generation, shown_at, ..Default::default() };
        } else {
            self.dl.loading = true;
            self.dl.generation = generation;
        }
        let offset = if more { self.dl.hits.len() } else { 0 };
        let filters = self.filter_now();
        let (cf, text) = (self.curseforge, self.dq.clone());
        let shader_loader = self.packs_of(&i.path).and_then(|p| p.shader_loader.clone());
        self.spawn(move || {
            let q = net::Query { kind, curseforge: cf, text: &text, mc: &i.mc_version, loader: &i.loader, shader_loader: shader_loader.as_deref(), filters: &filters, offset };
            Msg::Search(generation, key, net::search(&q), more)
        });
    }

    pub(crate) fn ensure_categories(&mut self) {
        let Some(kind) = self.tab.kind() else { return };
        let key = format!("{}|{:?}", self.curseforge, self.tab);
        if self.categories.contains_key(&key) {
            return;
        }
        self.categories.insert(key.clone(), None);
        let cf = self.curseforge;
        self.spawn(move || Msg::Categories(key, net::categories(kind, cf).ok()));
    }

    pub(crate) fn want_versions(&mut self, sha1: &str, kind: Kind) {
        if sha1.is_empty() || self.versions.contains_key(sha1) || !self.versions_pending.insert(sha1.to_string()) {
            return;
        }
        let Some(i) = self.sel_inst().cloned() else { return };
        let sha = sha1.to_string();
        self.spawn(move || Msg::Versions(sha.clone(), net::versions(&sha, kind, &i.loader, &i.mc_version)));
    }

    pub(crate) fn request_visible_icon(&self, m: &ModInfo) {
        let key = crate::comparador::icons::mod_icon_key(m);
        if self.mod_icons.is_known(&key) || self.icon_loader.is_queued(&key) {
            return;
        }
        self.visible_icon_reqs.borrow_mut().push(IconRequest {
            key,
            filepath: m.filepath.clone(),
            sha1: m.sha1.clone(),
            pack_icon: None,
        });
    }

    pub(crate) fn flush_icon_requests(&mut self) {
        let mut reqs = self.visible_icon_reqs.borrow_mut();
        if !reqs.is_empty() {
            let batch: Vec<IconRequest> = reqs
                .drain(..)
                .filter(|r| !self.mod_icons.is_known(&r.key) && !self.icon_loader.is_queued(&r.key))
                .collect();
            if !batch.is_empty() {
                self.icon_loader
                    .enqueue(batch, self.icon_tx.clone(), self.wake.clone());
            }
        }
        let mut rreqs = self.visible_remote_reqs.borrow_mut();
        if !rreqs.is_empty() {
            let batch: Vec<String> = rreqs
                .drain(..)
                .filter(|u| !self.remote_icons.is_known(u) && !self.remote_loader.is_queued(u))
                .collect();
            if !batch.is_empty() {
                self.remote_loader
                    .enqueue(batch, self.remote_tx.clone(), self.wake.clone());
            }
        }
    }

    pub fn is_loading(&self) -> bool {
        !self.loading.is_empty() || self.icon_loader.is_busy() || self.remote_loader.is_busy() || self.dl.loading || self.meta_pending
    }

    /// A picture of the web or of a file (results, packs), queued once per visible row.
    pub(crate) fn want_remote(&self, url: &str) {
        if url.is_empty() || self.remote_icons.is_known(url) || self.remote_loader.is_queued(url) {
            return;
        }
        self.visible_remote_reqs.borrow_mut().push(url.to_string());
    }

    /// The description opens over the panel, widened towards the plates.
    pub(crate) fn open_detail(&mut self, m: ModInfo, pack: Option<Kind>, size: Option<String>) {
        let key = if !m.sha1.is_empty() { m.sha1.clone() } else { m.filepath.clone() };
        if !self.detail_cache.contains_key(&key) && self.detail_pending.insert(key.clone()) {
            let mode = match pack {
                Some(Kind::Packs) => DetailMode::Textures,
                Some(Kind::Shaders) => DetailMode::Shaders,
                _ => DetailMode::Mods,
            };
            detail::spawn_fetch(key.clone(), m.clone(), mode, self.detail_tx.clone(), self.wake.clone());
        }
        self.menu = None;
        self.detail = Some(DetailState { key, m, pack, size, tab: None, opened_at: Instant::now() });
    }

    pub(crate) fn close_detail(&mut self) {
        self.detail = None;
        self.detail_icons.clear();
    }

    // ---------------- actions ----------------
    fn patch_mod(&mut self, path: &str, old: &str, new: Option<ModInfo>) {
        if let Some(mods) = self.contents.get_mut(path).and_then(|c| c.mods.as_mut()) {
            match new {
                Some(m) => {
                    if let Some(x) = mods.iter_mut().find(|m| m.filepath == old) {
                        *x = m;
                    }
                }
                None => mods.retain(|m| m.filepath != old),
            }
        }
    }

    pub(crate) fn toggle_mod(&mut self, m: &ModInfo) {
        if !self.busy.insert(m.filepath.clone()) {
            return;
        }
        self.menu = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let (fp, name) = (m.filepath.clone(), m.display_name.clone());
        self.spawn(move || match data::toggle_mod_disabled(&fp) {
            Ok(new) => Msg::ModChanged { path: i.path, old: fp.clone(), new: Some(new), removed: false, toast: None, busy: fp },
            Err(e) => Msg::ModChanged { path: i.path, old: fp.clone(), new: None, removed: false, toast: Some(format!("No se pudo cambiar {name}: {e}")), busy: fp },
        });
    }

    /// Asks once more in the menu, then deletes the file.
    pub(crate) fn delete_mod(&mut self, m: &ModInfo) {
        let ck = format!("mod:{}", m.filepath);
        if self.confirm.as_deref() != Some(&ck) {
            self.confirm = Some(ck);
            self.menu = Some(Menu::Mod(m.filepath.clone()));
            return;
        }
        self.menu = None;
        self.confirm = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let (fp, name, iname) = (m.filepath.clone(), m.display_name.clone(), i.name.clone());
        self.installed_sig.clear();
        self.spawn(move || match data::delete_mod_file(&fp) {
            Ok(()) => Msg::ModChanged { path: i.path, old: fp.clone(), new: None, removed: true, toast: Some(format!("{name} eliminado de {iname}")), busy: fp },
            Err(e) => Msg::ModChanged { path: i.path, old: fp.clone(), new: None, removed: false, toast: Some(format!("No se pudo eliminar: {e}")), busy: fp },
        });
    }

    pub(crate) fn install_version(&mut self, m: &ModInfo, v: String, url: String, filename: String) {
        if url.is_empty() || !self.busy.insert(m.filepath.clone()) {
            return;
        }
        self.menu = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let (fp, name, disabled, sha) = (m.filepath.clone(), m.display_name.clone(), m.is_disabled, m.sha1.clone());
        let dir = crate::comparador::mod_dir_of_path(&i.path);
        if let Some(u) = self.updates.get_mut(&i.path) {
            u.remove(&sha);
        }
        self.versions.remove(&sha);
        self.toast(format!("Actualizando {name} a {v}..."));
        self.spawn(move || {
            // kept disabled as it was
            let res = data::install_mod_version(&dir, &url, &filename, Some(&fp))
                .and_then(|fresh| if disabled && !fresh.is_disabled { data::toggle_mod_disabled(&fresh.filepath) } else { Ok(fresh) });
            match res {
                Ok(next) => Msg::ModChanged { path: i.path, old: fp.clone(), new: Some(next), removed: false, toast: Some(format!("{name} → {v}")), busy: fp },
                Err(e) => Msg::ModChanged { path: i.path, old: fp.clone(), new: None, removed: false, toast: Some(format!("No se pudo instalar {v}: {e}")), busy: fp },
            }
        });
    }

    pub(crate) fn set_shader(&mut self, name: Option<String>) {
        self.menu = None;
        self.confirm = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        if let Some(p) = self.contents.get_mut(&i.path).and_then(|c| c.packs.as_mut()) {
            p.shader_active = name.clone();
        }
        self.spawn(move || {
            let toast = match data::set_instance_shader(&i.path, name.as_deref()) {
                Ok(()) => name.map_or_else(|| "Shaders desactivados".to_string(), |n| format!("Shader activo: {}", pretty_pack(&n))),
                Err(e) => e,
            };
            Msg::Done { path: i.path, toast, reload: Reload::Nothing, busy: None }
        });
    }

    pub(crate) fn set_packs(&mut self, list: Vec<String>, msg: Option<String>) {
        self.menu = None;
        self.confirm = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        if let Some(p) = self.contents.get_mut(&i.path).and_then(|c| c.packs.as_mut()) {
            p.resourcepacks_on = list.clone();
        }
        self.spawn(move || {
            let toast = match data::set_instance_resourcepacks(&i.path, &list) {
                Ok(()) => msg.unwrap_or_default(),
                Err(e) => format!("No se pudo guardar: {e}"),
            };
            Msg::Done { path: i.path, toast, reload: Reload::Nothing, busy: None }
        });
    }

    /// Another version of a shaderpack / resourcepack: replaces the file and keeps it active.
    pub(crate) fn install_pack_version(&mut self, kind: Kind, file: &data::PackFile, v: String, url: String, filename: String) {
        if url.is_empty() || !self.busy.insert(file.name.clone()) {
            return;
        }
        self.menu = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let packs = self.packs_of(&i.path).cloned().unwrap_or_default();
        let name = file.name.clone();
        if let Some(s) = &file.sha1 {
            self.versions.remove(s);
        }
        self.spawn(move || {
            let toast = match data::install_instance_file(&i.path, kind.folder(), &url, &filename, Some(&name)) {
                Ok(fresh) => {
                    if kind == Kind::Shaders && packs.shader_active.as_deref() == Some(&name) {
                        let _ = data::set_instance_shader(&i.path, Some(&fresh));
                    }
                    if kind == Kind::Packs && packs.resourcepacks_on.contains(&name) {
                        let list: Vec<String> = packs.resourcepacks_on.iter().map(|n| if *n == name { fresh.clone() } else { n.clone() }).collect();
                        let _ = data::set_instance_resourcepacks(&i.path, &list);
                    }
                    format!("{} → {v}", pretty_pack(&name))
                }
                Err(e) => format!("No se pudo instalar {v}: {e}"),
            };
            Msg::Done { path: i.path, toast, reload: Reload::Packs, busy: Some(name) }
        });
    }

    pub(crate) fn delete_pack(&mut self, kind: Kind, name: &str) {
        let ck = format!("pack:{name}");
        if self.confirm.as_deref() != Some(&ck) {
            self.confirm = Some(ck);
            self.menu = Some(Menu::Pack(name.to_string()));
            return;
        }
        self.menu = None;
        self.confirm = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let packs = self.packs_of(&i.path).cloned().unwrap_or_default();
        let name = name.to_string();
        self.installed_sig.clear();
        self.spawn(move || {
            let toast = match data::delete_instance_file(&i.path, kind.folder(), &name) {
                Ok(()) => {
                    if kind == Kind::Shaders && packs.shader_active.as_deref() == Some(&name) {
                        let _ = data::set_instance_shader(&i.path, None);
                    }
                    if kind == Kind::Packs && packs.resourcepacks_on.contains(&name) {
                        let list: Vec<String> = packs.resourcepacks_on.iter().filter(|n| **n != name).cloned().collect();
                        let _ = data::set_instance_resourcepacks(&i.path, &list);
                    }
                    format!("{} eliminado de {}", pretty_pack(&name), i.name)
                }
                Err(e) => format!("No se pudo eliminar: {e}"),
            };
            Msg::Done { path: i.path, toast, reload: Reload::Packs, busy: None }
        });
    }

    /// Enviar a (cut) / Copiar en: a mod, pack, shader or config file into another instance.
    pub(crate) fn transfer(&mut self, copy: bool, folder: &'static str, key: &str, dest: &str) {
        self.menu = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        let Some(d) = self.inst(dest).cloned() else { return };
        let (name, label) = match folder {
            "mods" => {
                let Some(m) = self.mods_of(&i.path).and_then(|m| m.iter().find(|m| m.filepath == key)).cloned() else { return };
                let file = std::path::Path::new(&m.filepath).file_name().map_or(m.filename.clone(), |f| f.to_string_lossy().to_string());
                (file, m.display_name)
            }
            "config" => (key.to_string(), key.rsplit('/').next().unwrap_or(key).to_string()),
            _ => (key.to_string(), pretty_pack(key)),
        };
        if !copy && folder == "config" && self.cfg.as_ref().is_some_and(|c| c.inst == i.path && c.path == key) {
            self.cfg = None;
        }
        let packs = self.packs_of(&i.path).cloned().unwrap_or_default();
        // the destination is read again when it is opened
        self.contents.remove(&d.path);
        self.updates.remove(&d.path);
        self.pack_info_sig.remove(&d.path);
        self.installed_sig.retain(|k, _| !k.ends_with(&d.path));
        let reload = match folder {
            "mods" => Reload::Mods,
            "config" => Reload::Configs,
            _ => Reload::Packs,
        };
        self.spawn(move || {
            let toast = match data::transfer_instance_file(&i.path, &d.path, folder, &name, !copy) {
                Ok(()) => {
                    if !copy && folder == "shaderpacks" && packs.shader_active.as_deref() == Some(&name) {
                        let _ = data::set_instance_shader(&i.path, None);
                    }
                    if !copy && folder == "resourcepacks" && packs.resourcepacks_on.contains(&name) {
                        let list: Vec<String> = packs.resourcepacks_on.iter().filter(|n| **n != name).cloned().collect();
                        let _ = data::set_instance_resourcepacks(&i.path, &list);
                    }
                    format!("{label} {} {}", if copy { "copiado en" } else { "enviado a" }, d.name)
                }
                Err(e) => format!("No se pudo {}: {e}", if copy { "copiar" } else { "enviar" }),
            };
            Msg::Done { path: i.path, toast, reload: if copy { Reload::Nothing } else { reload }, busy: None }
        });
    }

    /// Installs a search result, with the required dependencies of a mod.
    pub(crate) fn install_project(&mut self, hit: Hit) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let Some(kind) = self.tab.kind() else { return };
        let key = format!("{}::{}", i.path, hit.project_id);
        if matches!(self.install_state.get(&key), Some((InstallState::Installing, _))) {
            return;
        }
        self.install_state.insert(key.clone(), (InstallState::Installing, Instant::now()));
        let ids = self.installed_ids(&i.path);
        let names: HashSet<String> = self
            .mods_of(&i.path)
            .map(|m| m.iter().flat_map(|m| [&m.clean_slug, &m.display_name, &m.mod_id]).map(|s| net::norm_name(s)).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let shader_loader = self.packs_of(&i.path).and_then(|p| p.shader_loader.clone());
        let title = hit.title.clone();
        self.spawn(move || {
            let t = net::Target { instance: &i.path, loader: &i.loader, mc: &i.mc_version, shader_loader: shader_loader.as_deref() };
            let result = net::install(&t, &hit, kind, &ids, &names);
            Msg::Install { path: i.path.clone(), key, kind, title, result }
        });
    }

    pub(crate) fn duplicate(&mut self) {
        let Some(i) = self.sel_inst().cloned() else { return };
        self.toast(format!("Duplicando {}...", i.name));
        self.spawn(move || Msg::Duplicated(data::duplicate_instance(&i.path)));
    }

    pub(crate) fn remove(&mut self) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let ck = format!("del:{}", i.path);
        if self.confirm.as_deref() != Some(&ck) {
            self.confirm = Some(ck);
            return;
        }
        self.confirm = None;
        if self.is_running(&i.path) {
            self.toast("Cierra el juego antes de eliminar la instancia");
            return;
        }
        self.spawn(move || Msg::Trashed(i.name.clone(), crate::minecraft::trash(&i).map(|_| ())));
    }

    pub(crate) fn export(&mut self) {
        let Some(i) = self.sel_inst().cloned() else { return };
        self.toast("Exportando configuración...");
        self.spawn(move || {
            let toast = match data::export_instance_config(&i.path) {
                Ok(out) => format!("Configuración exportada a Descargas: {}", out.rsplit(['/', '\\']).next().unwrap_or(&out)),
                Err(e) => format!("No se pudo exportar: {e}"),
            };
            Msg::Done { path: i.path, toast, reload: Reload::Nothing, busy: None }
        });
    }

    pub(crate) fn open_folder(&mut self, sub: Option<&str>) {
        let Some(i) = self.sel_inst() else { return };
        let dir = match sub {
            None => PathBuf::from(&i.path),
            Some("mods") => crate::comparador::mod_dir_of_path(&i.path),
            Some(s) => crate::minecraft::game_dir(std::path::Path::new(&i.path)).join(s),
        };
        if !dir.is_dir() {
            self.toast("La carpeta todavía no existe: créala o juega una vez");
            return;
        }
        if let Err(e) = std::process::Command::new("explorer.exe").arg(&dir).spawn() {
            self.toast(format!("No se pudo abrir la carpeta: {e}"));
        }
    }

    // ---------------- config editor ----------------
    /// True (and it says so) when leaving now would lose changes that are not saved.
    pub(crate) fn cfg_blocked(&mut self) -> bool {
        let Some(e) = &mut self.cfg else { return false };
        if e.text == e.orig {
            return false;
        }
        e.nudge_at = Some(Instant::now());
        let name = e.path.rsplit('/').next().unwrap_or(&e.path).to_string();
        self.toast(format!("Guarda o descarta los cambios de {name}"));
        true
    }

    pub(crate) fn open_cfg(&mut self, path: &str) {
        let Some(i) = self.sel_inst().cloned() else { return };
        if self.cfg.as_ref().is_some_and(|c| c.inst == i.path && c.path == path) {
            return;
        }
        if self.cfg_blocked() {
            return;
        }
        self.menu = None;
        self.close_detail();
        let rel = path.to_string();
        self.spawn(move || Msg::CfgOpened(i.path.clone(), rel.clone(), data::read_instance_config(&i.path, &rel)));
    }

    pub(crate) fn save_cfg(&mut self) {
        let Some(e) = &mut self.cfg else { return };
        if e.text == e.orig {
            return;
        }
        // a .json that no longer parses is said once; saving again keeps it as it is
        if e.path.to_lowercase().ends_with(".json") && e.warned.as_ref() != Some(&e.text)
            && let Err(err) = serde_json::from_str::<serde_json::Value>(&e.text)
        {
            e.warned = Some(e.text.clone());
            e.note = Some((format!("Este JSON no es válido ({err}). El mod podría ignorarlo o restaurarlo. Pulsa Guardar otra vez para guardarlo así."), false, None));
            return;
        }
        let mut out = if e.crlf { e.text.replace('\n', "\r\n") } else { e.text.clone() };
        if e.bom {
            out.insert(0, '\u{feff}');
        }
        let expected = (!e.overwrite).then_some(e.modified);
        let (inst, rel, text) = (e.inst.clone(), e.path.clone(), e.text.clone());
        self.spawn(move || Msg::CfgSaved(inst.clone(), rel.clone(), data::write_instance_config(&inst, &rel, &out, expected), text));
    }

    pub(crate) fn reload_cfg(&mut self) {
        let confirmed = self.confirm.as_deref() == Some("cfgreload");
        let Some(e) = &mut self.cfg else { return };
        if e.text != e.orig && !confirmed {
            e.note = Some(("Hay cambios sin guardar. Pulsa Recargar otra vez para perderlos y leer el archivo del disco.".into(), false, None));
            self.confirm = Some("cfgreload".into());
            return;
        }
        let (inst, rel) = (e.inst.clone(), e.path.clone());
        self.confirm = None;
        self.spawn(move || Msg::CfgReloaded(inst.clone(), rel.clone(), data::read_instance_config(&inst, &rel)));
    }

    /// Back to the saved text at once; the note offers to take it back.
    pub(crate) fn discard_cfg(&mut self) {
        let Some(e) = &mut self.cfg else { return };
        if e.text == e.orig {
            return;
        }
        e.undo = Some(std::mem::replace(&mut e.text, e.orig.clone()));
        e.warned = None;
        e.note = Some(("Cambios descartados.".into(), true, Some("cfgredo")));
        refresh_changed(e);
    }

    pub(crate) fn undo_discard_cfg(&mut self) {
        let Some(e) = &mut self.cfg else { return };
        if let Some(u) = e.undo.take() {
            e.text = u;
            e.note = None;
            refresh_changed(e);
        }
    }

    pub(crate) fn close_cfg(&mut self) {
        let confirmed = self.confirm.as_deref() == Some("cfgclose");
        let Some(e) = &mut self.cfg else { return };
        if e.text != e.orig && !confirmed {
            e.note = Some(("Hay cambios sin guardar. Pulsa cerrar otra vez para descartarlos.".into(), false, None));
            self.confirm = Some("cfgclose".into());
            return;
        }
        self.confirm = None;
        self.cfg = None;
    }

    pub(crate) fn delete_cfg(&mut self, path: &str) {
        let ck = format!("cfg:{path}");
        if self.confirm.as_deref() != Some(&ck) {
            self.confirm = Some(ck);
            self.menu = Some(Menu::Cfg(path.to_string()));
            return;
        }
        self.menu = None;
        self.confirm = None;
        let Some(i) = self.sel_inst().cloned() else { return };
        if self.cfg.as_ref().is_some_and(|c| c.inst == i.path && c.path == path) {
            self.cfg = None;
        }
        let rel = path.to_string();
        self.spawn(move || {
            let toast = match data::delete_instance_file(&i.path, "config", &rel) {
                Ok(()) => format!("{} eliminado de {}", rel.rsplit('/').next().unwrap_or(&rel), i.name),
                Err(e) => format!("No se pudo eliminar: {e}"),
            };
            Msg::Done { path: i.path, toast, reload: Reload::Configs, busy: None }
        });
    }

    // ---------------- frame ----------------
    pub fn set_active(&mut self, active: bool, now: Instant) -> bool {
        let changed = self.active != active;
        self.active = active;
        if changed && active {
            self.shown_at = now;
            self.last_frame = now;
            self.recents = load_recents().unwrap_or_default();
            // a list older than 20 s is read again (it may have changed in the explorer)
            let stale = self.tab == Tab::Mods
                && self.sel.as_ref().and_then(|p| self.contents.get(p)).and_then(|c| c.mods_at).is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(20));
            self.load(stale);
        } else if changed {
            self.menu = None;
            self.confirm = None;
            self.drag = None;
        }
        changed
    }

    pub fn release_caches(&mut self) -> bool {
        let had = self.logos.is_some()
            || self.vendors.is_some()
            || !self.mod_icons.is_empty()
            || !self.remote_icons.is_empty()
            || !self.detail_icons.is_empty()
            || !self.detail_cache.is_empty()
            || !self.contents.is_empty()
            || !self.meta.is_empty()
            || !self.updates.is_empty()
            || !self.installed.is_empty()
            || !self.pack_info.is_empty()
            || !self.versions.is_empty()
            || !self.issues.is_empty()
            || !self.dl.hits.is_empty();
        crate::comparador::scanner::unload_caches();
        self.icon_epoch = self.icon_loader.clear();
        while self.icon_rx.try_recv().is_ok() {}
        self.remote_epoch = self.remote_loader.clear();
        while self.remote_rx.try_recv().is_ok() {}
        if !had {
            return false;
        }
        self.logos = None;
        self.vendors = None;
        self.mod_icons.clear();
        self.visible_icon_reqs.borrow_mut().clear();
        self.visible_icon_reqs.borrow_mut().shrink_to_fit();
        self.remote_icons.clear();
        self.visible_remote_reqs.borrow_mut().clear();
        self.visible_remote_reqs.borrow_mut().shrink_to_fit();
        self.detail_icons.clear();
        self.detail_icons.shrink_to_fit();
        self.detail_cache.clear();
        self.detail_cache.shrink_to_fit();
        self.detail_pending.clear();
        self.contents.clear();
        self.meta.clear();
        self.meta_pending = false;
        self.updates.clear();
        self.updates_pending.clear();
        self.installed.clear();
        self.installed_sig.clear();
        self.pack_info.clear();
        self.pack_info_sig.clear();
        self.versions.clear();
        self.versions_pending.clear();
        self.issues.clear();
        self.dl = Download::default();
        true
    }

    pub fn poll(&mut self, ctx: &egui::Context, now: Instant) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            self.apply(msg, now);
        }
        let mut rbudget = 6;
        while rbudget > 0 {
            let Ok((epoch, url, img)) = self.remote_rx.try_recv() else { break };
            if epoch != self.remote_epoch {
                continue;
            }
            rbudget -= 1;
            self.remote_icons.insert(ctx, url, img);
            changed = true;
        }
        if rbudget == 0 {
            let _ = self.wake.send_event(());
        }
        let mut budget = 6;
        while budget > 0 {
            let Ok(IconUpdate::Loaded { epoch, key, img }) = self.icon_rx.try_recv() else { break };
            if epoch != self.icon_epoch {
                continue;
            }
            budget -= 1;
            self.mod_icons.insert(ctx, key, img);
            changed = true;
        }
        if budget == 0 {
            let _ = self.wake.send_event(());
        }
        while let Ok(upd) = self.detail_rx.try_recv() {
            self.detail_pending.remove(&upd.key);
            if self.detail_cache.len() >= 4 {
                self.detail_cache.clear();
                self.detail_icons.clear();
            }
            for src in [&upd.data.modrinth, &upd.data.curseforge].into_iter().flatten() {
                if let Some(rgba) = &src.icon {
                    let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                    let k = format!("{}:{}", upd.key, src.provider);
                    self.detail_icons.insert(k.clone(), ctx.load_texture(format!("mgr-det-{k}"), ci, egui::TextureOptions::LINEAR));
                }
            }
            self.detail_cache.insert(upd.key, upd.data);
            changed = true;
        }
        if let Some(at) = self.commit_at
            && now >= at
        {
            self.commit_at = None;
            if let Some(c) = self.cur.clone() {
                if self.sel.as_deref() != Some(&c) {
                    self.select(&c);
                } else {
                    self.actions.push(Action::Select(c));
                }
            }
            changed = true;
        }
        if let Some(at) = self.dq_at
            && now >= at
        {
            self.dq_at = None;
            self.search(false);
            changed = true;
        }
        if self.toast.as_ref().is_some_and(|(_, t)| now.saturating_duration_since(*t) > Duration::from_millis(2600)) {
            self.toast = None;
            changed = true;
        }
        if self.active && self.assets.ready() && now >= self.next_frame {
            // the scene moves on the legacy shared clock (30 fps); input repaints at once
            self.next_frame = now + Duration::from_millis(if self.reduced_motion { 500 } else { 33 });
            changed = true;
        }
        changed
    }

    pub fn deadline(&self) -> Option<Instant> {
        if !self.active {
            return None;
        }
        [Some(self.next_frame), self.commit_at, self.dq_at, self.toast.as_ref().map(|(_, t)| *t + Duration::from_millis(2600))].into_iter().flatten().min()
    }

    pub(crate) fn set_dq(&mut self, q: String) {
        self.dq = q;
        self.dq_at = Some(Instant::now() + Duration::from_millis(380));
    }

    fn apply(&mut self, msg: Msg, now: Instant) {
        match msg {
            Msg::Meta(p, m) => {
                self.meta.insert(p, m);
                self.meta_pending = false;
            }
            Msg::Mods(p, mods) => {
                self.loading.remove(&(p.clone(), "mods"));
                let c = self.contents.entry(p.clone()).or_default();
                let same = c.mods.as_ref().is_some_and(|old| mods_sig(old) == mods_sig(&mods));
                c.mods = Some(mods);
                c.mods_at = Some(now);
                if !same {
                    self.updates.remove(&p);
                }
                self.after_load(&p);
            }
            Msg::Packs(p, packs) => {
                self.loading.remove(&(p.clone(), "packs"));
                self.contents.entry(p.clone()).or_default().packs = Some(packs);
                self.after_load(&p);
            }
            Msg::Configs(p, names, files) => {
                self.loading.remove(&(p.clone(), "cfg"));
                let c = self.contents.entry(p).or_default();
                c.configs = Some(names);
                c.cfg_files = Some(files);
            }
            Msg::Updates(p, r) => {
                self.updates_pending.remove(&p);
                if let Ok(map) = r {
                    self.updates.insert(p, map);
                }
            }
            Msg::Installed(key, ids) => {
                self.installed.insert(key, ids);
            }
            Msg::PackInfo(p, info) => {
                self.pack_info.insert(p, info);
            }
            Msg::Versions(sha, v) => {
                self.versions_pending.remove(&sha);
                self.versions.insert(sha, v);
            }
            Msg::Issues(p, sig, list) => {
                if self.issues.get(&p).is_some_and(|(s, _)| *s == sig) {
                    self.issues.insert(p, (sig, list));
                }
            }
            Msg::Search(generation, key, r, more) => {
                if self.dl.key != key || generation != self.dl.generation {
                    return;
                }
                self.dl.loading = false;
                match r {
                    Ok((hits, total)) => {
                        if more {
                            self.dl.hits.extend(hits);
                        } else {
                            self.dl.hits = hits;
                        }
                        self.dl.total = total;
                    }
                    Err(e) => self.dl.error = e,
                }
            }
            Msg::Categories(key, v) => {
                if v.is_some() {
                    self.categories.insert(key, v);
                } else {
                    self.categories.remove(&key);
                }
            }
            Msg::Install { path, key, kind, title, result } => {
                let iname = self.inst(&path).map(|i| i.name.clone()).unwrap_or_default();
                match result {
                    Ok((deps, ids)) => {
                        let tab = match kind {
                            Kind::Mods => Tab::Mods,
                            Kind::Shaders => Tab::Shaders,
                            Kind::Packs => Tab::Packs,
                        };
                        let set = self.installed.entry(format!("{tab:?}:{path}")).or_default();
                        for id in &ids {
                            set.insert(id.clone());
                            self.install_state.insert(format!("{path}::{id}"), (InstallState::Done, now));
                        }
                        self.install_state.insert(key, (InstallState::Done, now));
                        let extra = match deps.len() {
                            0 => String::new(),
                            1 => " (+ 1 dependencia)".into(),
                            n => format!(" (+ {n} dependencias)"),
                        };
                        self.toast(format!("{title} instalado en {iname}{extra}"));
                        if kind == Kind::Mods {
                            self.updates.remove(&path);
                            self.reload(&path, Reload::Mods);
                        } else {
                            self.reload(&path, Reload::Packs);
                        }
                    }
                    Err(net::InstallError::Blocked(e)) => {
                        self.install_state.insert(key, (InstallState::Blocked, now));
                        self.toast(format!("{title}: {e}. Ábrelo en su página."));
                    }
                    Err(net::InstallError::Failed(e)) => {
                        self.install_state.insert(key, (InstallState::Error, now));
                        self.toast(format!("No se pudo instalar {title}: {e}"));
                    }
                }
            }
            Msg::Done { path, toast, reload, busy } => {
                if let Some(b) = busy {
                    self.busy.remove(&b);
                }
                if !toast.is_empty() {
                    self.toast(toast);
                }
                self.reload(&path, reload);
            }
            Msg::ModChanged { path, old, new, removed, toast, busy } => {
                self.busy.remove(&busy);
                if new.is_some() || removed {
                    self.patch_mod(&path, &old, new);
                }
                if let Some(t) = toast {
                    self.toast(t);
                }
            }
            Msg::Duplicated(r) => match r {
                Ok(p) => {
                    self.toast("Instancia duplicada");
                    self.sel = Some(p.clone());
                    self.cur = self.sel.clone();
                    self.actions.push(Action::Refresh(Some(p)));
                }
                Err(e) => self.toast(format!("No se pudo duplicar: {e}")),
            },
            Msg::Trashed(name, r) => match r {
                Ok(()) => {
                    self.toast(format!("{name} se movió a la papelera del launcher"));
                    self.sel = None;
                    self.actions.push(Action::Refresh(None));
                }
                Err(e) => self.toast(format!("No se pudo eliminar: {e}")),
            },
            Msg::CfgOpened(inst, rel, r) => match r {
                Ok(t) => {
                    let (text, crlf, bom) = split_text(t.text);
                    let note = self.is_running(&inst).then(|| {
                        ("El juego está abierto: muchos mods solo leen su configuración al arrancar, y algunos la reescriben al cerrarse.".to_string(), true, None)
                    });
                    self.cfg = Some(CfgEdit {
                        inst,
                        path: rel,
                        orig: text.clone(),
                        text,
                        modified: t.modified,
                        crlf,
                        bom,
                        overwrite: false,
                        warned: None,
                        undo: None,
                        note,
                        saved_at: None,
                        nudge_at: None,
                        opened_at: now,
                        changed: Vec::new(),
                    });
                }
                Err(e) => self.toast(format!("No se pudo abrir {}: {e}", rel.rsplit('/').next().unwrap_or(&rel))),
            },
            Msg::CfgSaved(inst, rel, r, text) => {
                let running = self.is_running(&inst);
                let Some(e) = self.cfg.as_mut().filter(|e| e.inst == inst && e.path == rel) else { return };
                match r {
                    Ok(m) => {
                        e.modified = m;
                        e.orig = text;
                        e.overwrite = false;
                        e.warned = None;
                        e.saved_at = Some(now);
                        e.note = running.then(|| ("Guardado. El juego está abierto: puede que no lo lea hasta reiniciarlo.".to_string(), true, None));
                        refresh_changed(e);
                        if let Some(f) = self.contents.get_mut(&inst).and_then(|c| c.cfg_files.as_mut()).and_then(|f| f.iter_mut().find(|f| f.path == rel)) {
                            f.modified = m;
                        }
                        self.toast(format!("{} guardado", rel.rsplit('/').next().unwrap_or(&rel)));
                    }
                    Err(err) if err.contains("CHANGED") => {
                        e.overwrite = true;
                        e.note = Some(("El archivo cambió en el disco desde que lo abriste (puede que el juego lo haya reescrito). Guardar otra vez lo sobrescribe con tu texto; Recargar trae lo que hay en el disco.".into(), false, None));
                    }
                    Err(err) => e.note = Some((format!("No se pudo guardar: {err}"), false, None)),
                }
            }
            Msg::CfgReloaded(inst, rel, r) => {
                let Some(e) = self.cfg.as_mut().filter(|e| e.inst == inst && e.path == rel) else { return };
                match r {
                    Ok(t) => {
                        let (text, crlf, bom) = split_text(t.text);
                        e.orig = text.clone();
                        e.text = text;
                        e.crlf = crlf;
                        e.bom = bom;
                        e.modified = t.modified;
                        e.overwrite = false;
                        e.warned = None;
                        e.note = None;
                        refresh_changed(e);
                    }
                    Err(err) => e.note = Some((format!("No se pudo leer: {err}"), false, None)),
                }
            }
        }
    }

    fn reload(&mut self, path: &str, what: Reload) {
        if self.sel_inst().is_none_or(|i| i.path != path) {
            self.contents.remove(path);
            return;
        }
        match what {
            Reload::Mods => {
                self.loading.remove(&(path.to_string(), "mods"));
                self.load_for(Tab::Mods, true);
            }
            Reload::Packs => {
                self.loading.remove(&(path.to_string(), "packs"));
                self.load_for(Tab::Packs, true);
            }
            Reload::Configs => {
                self.loading.remove(&(path.to_string(), "cfg"));
                self.load_for(Tab::Config, true);
            }
            Reload::Nothing => {}
        }
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    pub fn covers(&self, p: Pos2) -> bool {
        self.active && (self.modal_open || self.hit.iter().any(|r| r.contains(p)))
    }

    pub fn preserve_textures(&self) -> Vec<egui::TextureId> {
        if !self.active {
            return Vec::new();
        }
        self.mod_icons
            .texture_id()
            .into_iter()
            .chain(self.remote_icons.texture_id())
            .chain(self.detail_icons.values().map(egui::TextureHandle::id))
            .chain(self.logos.iter().flatten().map(egui::TextureHandle::id))
            .chain(self.vendors.iter().flatten().map(egui::TextureHandle::id))
            .collect()
    }
}

/// The editor works with plain line feeds; the file gets back the endings (and BOM) it had.
fn split_text(mut text: String) -> (String, bool, bool) {
    let bom = text.starts_with('\u{feff}');
    if bom {
        text.remove(0);
    }
    let crlf = text.contains("\r\n");
    (text.replace("\r\n", "\n").replace('\r', "\n"), crlf, bom)
}

pub(crate) fn mods_sig(mods: &[ModInfo]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for m in mods {
        for b in m.filepath.bytes().chain(m.sha1.bytes()).chain([u8::from(m.is_disabled)]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// The name to show: no extension and no Minecraft colour codes (§e...).
pub(crate) fn pretty_pack(n: &str) -> String {
    let lower = n.to_lowercase();
    let n = if lower.ends_with(".zip") { &n[..n.len() - 4] } else { n };
    let mut out = String::new();
    let mut skip = false;
    for c in n.chars() {
        if skip {
            skip = false;
        } else if c == '§' {
            skip = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// Lines of `b` that are not in `a` (typed or changed): the untouched start and end are
/// skipped, the middle is compared by its longest common subsequence (or taken whole if huge).
pub(crate) fn changed_lines(a: &[&str], b: &[&str]) -> Vec<bool> {
    let (na, nb) = (a.len(), b.len());
    let mut out = vec![false; nb];
    let mut s = 0;
    while s < na && s < nb && a[s] == b[s] {
        s += 1;
    }
    let (mut ea, mut eb) = (na, nb);
    while ea > s && eb > s && a[ea - 1] == b[eb - 1] {
        ea -= 1;
        eb -= 1;
    }
    let (ma, mb) = (ea - s, eb - s);
    if mb == 0 {
        return out;
    }
    if ma == 0 || ma * mb > 400_000 {
        for o in &mut out[s..eb] {
            *o = true;
        }
        return out;
    }
    let w = mb + 1;
    let mut t = vec![0u16; (ma + 1) * w];
    for x in (0..ma).rev() {
        for y in (0..mb).rev() {
            t[x * w + y] = if a[s + x] == b[s + y] { t[(x + 1) * w + y + 1] + 1 } else { t[(x + 1) * w + y].max(t[x * w + y + 1]) };
        }
    }
    let (mut x, mut y) = (0, 0);
    while x < ma && y < mb {
        if a[s + x] == b[s + y] {
            x += 1;
            y += 1;
        } else if t[(x + 1) * w + y] >= t[x * w + y + 1] {
            x += 1;
        } else {
            out[s + y] = true;
            y += 1;
        }
    }
    for o in &mut out[s + y..eb] {
        *o = true;
    }
    out
}

pub(crate) fn refresh_changed(e: &mut CfgEdit) {
    if e.text == e.orig {
        e.changed.clear();
        return;
    }
    let a: Vec<&str> = e.orig.split('\n').collect();
    let b: Vec<&str> = e.text.split('\n').collect();
    e.changed = changed_lines(&a, &b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_lines_marks_what_was_typed() {
        let a = ["a", "b", "c", "d"];
        assert_eq!(changed_lines(&a, &["a", "B", "c", "d"]), vec![false, true, false, false]);
        assert_eq!(changed_lines(&a, &["a", "b", "x", "c", "d"]), vec![false, false, true, false, false]);
        assert_eq!(changed_lines(&a, &a), vec![false; 4]);
        assert_eq!(changed_lines(&a, &["a"]), vec![false]);
    }

    #[test]
    fn pack_names_lose_extension_and_colours() {
        assert_eq!(pretty_pack("§eFaithful§r 32x.zip"), "Faithful 32x");
        assert_eq!(pretty_pack("Folder"), "Folder");
    }

    #[test]
    fn config_text_keeps_its_line_endings() {
        assert_eq!(split_text("\u{feff}a\r\nb".into()), ("a\nb".into(), true, true));
        assert_eq!(split_text("a\nb".into()), ("a\nb".into(), false, false));
    }
}
