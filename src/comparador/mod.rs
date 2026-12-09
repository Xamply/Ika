//! Comparador de Instancias — native wgpu + egui 1:1 recreation of legacy Comparador.

mod border_profiles;
pub(crate) mod detail;
mod disk_cache;
pub(crate) mod icons;
pub(crate) mod icons_svg;
mod knowledge;
mod packs;
mod panels;
pub(crate) mod scanner;
pub mod stage_gpu;

use crate::{home::CollectionArt, minecraft::Instance, theme::ActiveTheme};
use detail::{DetailData, DetailMode, DetailUpdate};
use egui::{
    Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Id, Mesh, Order, Painter,
    Pos2, Rect, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use icons::{IconRequest, IconUpdate};
use scanner::{ComparisonOutput, MatchResult, ModInfo};
use serde::{Deserialize, Serialize};
use stage_gpu::{
    CARD1_PTS, CARD1_R, CARD2_PTS, CARD2_R, COUNT_R, COUNT1_PTS, COUNT2_PTS, CUBE_BYTES,
    PANEL1_PTS, PANEL1_R, PANEL2_PTS, PANEL2_R, STAGE_H, STAGE_W, StageLayer, THUMB_R,
    THUMB1_PTS, THUMB2_PTS, offset_poly, paint_callback, sample_round_poly, themed_rgba_image,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

const ART_BANNER_BYTES: &[u8] = include_bytes!("assets/art-banner.jpg");

const OUTFIT_REGULAR: &[u8] = include_bytes!("assets/Outfit-Regular.ttf");
const OUTFIT_MEDIUM: &[u8] = include_bytes!("assets/Outfit-Medium.ttf");
const OUTFIT_SEMIBOLD: &[u8] = include_bytes!("assets/Outfit-SemiBold.ttf");
const OUTFIT_BOLD: &[u8] = include_bytes!("assets/Outfit-Bold.ttf");

/// Registers the exact Outfit font family weights (400, 500, 600, 700) used by Comparador.
pub fn install_fonts(fonts: &mut FontDefinitions) {
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    for (key, fam_name, bytes) in [
        ("outfit-400", "outfit-regular", OUTFIT_REGULAR),
        ("outfit-500", "outfit-medium", OUTFIT_MEDIUM),
        ("outfit-600", "outfit-semibold", OUTFIT_SEMIBOLD),
        ("outfit-700", "outfit-bold", OUTFIT_BOLD),
    ] {
        fonts
            .font_data
            .insert(key.to_owned(), Arc::new(FontData::from_static(bytes)));
        let mut chain = Vec::with_capacity(1 + fallback.len());
        chain.push(key.to_owned());
        chain.extend(fallback.iter().cloned());
        fonts
            .families
            .insert(FontFamily::Name(fam_name.into()), chain);
    }
}

fn qsize(size: f32) -> f32 {
    size.round().max(9.0)
}
pub(crate) fn outfit_regular(size: f32) -> FontId {
    FontId::new(qsize(size), FontFamily::Name("outfit-regular".into()))
}
pub(crate) fn outfit_medium(size: f32) -> FontId {
    FontId::new(qsize(size), FontFamily::Name("outfit-medium".into()))
}
pub(crate) fn outfit_semibold(size: f32) -> FontId {
    FontId::new(qsize(size), FontFamily::Name("outfit-semibold".into()))
}
pub(crate) fn outfit_bold(size: f32) -> FontId {
    FontId::new(qsize(size), FontFamily::Name("outfit-bold".into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompareMode {
    Mods,
    Textures,
    Shaders,
}

impl CompareMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Mods => "Mods",
            Self::Textures => "Texturas",
            Self::Shaders => "Shaders",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Self::Mods => "MODS",
            Self::Textures => "TEXTURAS",
            Self::Shaders => "SHADERS",
        }
    }
    pub fn nav_title(self) -> &'static str {
        match self {
            Self::Mods => "Comparando: Mods",
            Self::Textures => "Comparando: Texturas",
            Self::Shaders => "Comparando: Shaders",
        }
    }
    pub fn nav_sub(self) -> &'static str {
        match self {
            Self::Mods => "Texturas o Shaders",
            Self::Textures => "Texturas",
            Self::Shaders => "Shaders",
        }
    }
    pub fn equal_label(self) -> &'static str {
        match self {
            Self::Mods => "Mods iguales",
            Self::Textures => "Texturas iguales",
            Self::Shaders => "Shaders iguales",
        }
    }
    pub fn disabled_label(self) -> &'static str {
        match self {
            Self::Mods => "Mods deshabilitados",
            Self::Textures => "Texturas deshabilitadas",
            Self::Shaders => "Shaders deshabilitados",
        }
    }
    pub fn all_label(self) -> &'static str {
        match self {
            Self::Mods => "Todos los mods",
            Self::Textures => "Todas las texturas",
            Self::Shaders => "Todos los shaders",
        }
    }
    pub fn detail_mode(self) -> DetailMode {
        match self {
            Self::Mods => DetailMode::Mods,
            Self::Textures => DetailMode::Textures,
            Self::Shaders => DetailMode::Shaders,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Summary,
    Equal,
    Disabled,
    Categories,
    All,
    Versions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllSort {
    Name,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

#[derive(Clone)]
pub struct PairEntry {
    pub a: ModInfo,
    pub b: Option<ModInfo>,
    pub match_info: MatchResult,
}

#[derive(Clone)]
pub struct Derived {
    pub only1: Vec<ModInfo>,
    pub only2: Vec<ModInfo>,
    pub equal: Vec<PairEntry>,
    pub versions: Vec<PairEntry>,
}

pub struct CompareResult {
    pub pair_key: String,
    pub mods1: Vec<ModInfo>,
    pub mods2: Vec<ModInfo>,
    pub derived: Derived,
}

#[derive(Clone)]
pub struct InstEntry {
    pub instance: Instance,
    pub index: usize,
    pub icon: u32,
    pub custom_cover: u32,
}

struct ScanCacheEntry {
    mods: Vec<ModInfo>,
    pack_icons: HashMap<String, String>,
    at: Instant,
}

enum WorkerMsg {
    Compared {
        run_id: u64,
        pair_key: String,
        key_a: String,
        key_b: String,
        mods1: Vec<ModInfo>,
        mods2: Vec<ModInfo>,
        icons1: HashMap<String, String>,
        icons2: HashMap<String, String>,
        comparison: ComparisonOutput,
    },
}

#[derive(Serialize, Deserialize, Default)]
struct SavedPair {
    a: String,
    b: String,
}

fn pair_file() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("IkaNative");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("comparador-pair.json")
}

pub(crate) fn norm_path(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub(crate) fn clean_version(v: &str) -> String {
    if v.is_empty() || v.contains("${") {
        return String::new();
    }
    let bytes = v.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < bytes.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    has_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if has_dot {
                return v[start..i].to_string();
            }
        } else {
            i += 1;
        }
    }
    v.chars().take(12).collect()
}

pub(super) fn parse_size(s: &str) -> f64 {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    let mut parts = trimmed.split_whitespace();
    let num: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let unit = parts.next().unwrap_or("").to_ascii_uppercase();
    match unit.as_str() {
        "GB" => num * 1_073_741_824.0,
        "MB" => num * 1_048_576.0,
        "KB" => num * 1024.0,
        _ => num,
    }
}

pub(crate) fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or('?');
        format!("{}{}", a.to_uppercase(), b.to_uppercase())
    } else {
        name.chars().take(2).collect::<String>().to_uppercase()
    }
}

pub(super) fn format_loader(inst: &Instance) -> String {
    let loader = if inst.loader.is_empty() {
        "Vanilla"
    } else {
        inst.loader.as_str()
    };
    if loader.eq_ignore_ascii_case("vanilla") {
        return "Vanilla".to_string();
    }
    if let Some(ver) = &inst.loader_version {
        let v = ver.trim();
        if !v.is_empty() {
            return format!("{loader} {v}");
        }
    }
    loader.to_string()
}

pub(crate) fn mod_dir_of_path(path: &str) -> PathBuf {
    let game = crate::minecraft::game_dir(Path::new(path));
    let m = game.join("mods");
    if m.is_dir() { m } else { Path::new(path).join("mods") }
}

pub(super) fn mod_dir_of(inst: &Instance) -> PathBuf {
    let game = crate::minecraft::game_folder(inst);
    let m = game.join("mods");
    if m.is_dir() {
        m
    } else {
        Path::new(&inst.path).join("mods")
    }
}

pub(super) fn copy_to_clipboard(text: &str) -> bool {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem): Result<HGLOBAL, _> = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

pub(crate) fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub struct DetailModalState {
    pub mod_info: ModInfo,
    pub key: String,
    pub active_tab: Option<&'static str>,
}

pub struct Comparador {
    wake: EventLoopProxy<()>,
    tx: mpsc::Sender<WorkerMsg>,
    rx: mpsc::Receiver<WorkerMsg>,
    icon_tx: mpsc::Sender<IconUpdate>,
    icon_rx: mpsc::Receiver<IconUpdate>,
    detail_tx: mpsc::Sender<DetailUpdate>,
    detail_rx: mpsc::Receiver<DetailUpdate>,
    pending_compare: Option<(bool, Instant)>,
    more_icons_pending: bool,
    frame_seq: u64,

    pub active: bool,
    pub slide_offset: f32,
    pub opacity: f32,
    pub reduced_motion: bool,
    anim_base: Instant,
    next_anim_frame: Instant,
    pub(super) active_theme: ActiveTheme,

    pub mode: CompareMode,
    pub filter: Filter,
    pub all_sort: AllSort,
    pub selected_category: String,
    pub search_query: String,

    pub side_a: Option<String>,
    pub side_b: Option<String>,
    pair_restored: bool,
    pub(super) instances: Vec<InstEntry>,

    scans: HashMap<String, ScanCacheEntry>,
    pub result: Option<CompareResult>,
    pub weighing: bool,
    run_id: u64,

    // Interactive overlays
    pub picker_side: Option<Side>,
    pub picker_search: String,
    pub picker_opened_at: Option<Instant>,
    pub picker_reloading_until: Option<Instant>,
    pub reload_requested: bool,
    pub mode_menu_open: bool,
    pub cat_menu_open: bool,
    pub cs_cat_menu_open: bool,
    pub sort_ctx_pos: Option<Pos2>,
    pub detail_modal: Option<DetailModalState>,
    pub detail_cache: HashMap<String, DetailData>,
    detail_pending: HashSet<String>,
    pub(super) detail_icons: HashMap<String, TextureHandle>,

    // Flash timestamps for card swap/choose feedback
    flash_a: Option<Instant>,
    flash_b: Option<Instant>,

    // Toast feedback
    pub toast: Option<(String, Instant)>,

    // Textures
    cube_tex: Option<TextureHandle>,
    cube_theme: Option<ActiveTheme>,
    pub(super) art_tex: Option<TextureHandle>,
    pub(super) mod_icons: icons::ModIconAtlas,
    icon_loader: icons::IconLoader,
    icon_epoch: u64,
    visible_icon_reqs: RefCell<Vec<IconRequest>>,

    // Hit tracking
    pub stage_hit: Rect,
    pub modal_open: bool,
    pub(super) scrolling: bool,
    pub(super) scrolling_fast: bool,
    pub card1_rect: Rect,
    pub card2_rect: Rect,
    pub(super) mode_btn_rect: Rect,
    pub(super) cat_btn_rect: Rect,
    pub(super) cs_cat_btn_rect: Rect,
}

impl Comparador {
    pub fn new(wake: EventLoopProxy<()>, reduced_motion: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let (icon_tx, icon_rx) = mpsc::channel();
        let (detail_tx, detail_rx) = mpsc::channel();
        let now = Instant::now();
        Self {
            wake,
            tx,
            rx,
            icon_tx,
            icon_rx,
            detail_tx,
            detail_rx,
            pending_compare: None,
            more_icons_pending: false,
            frame_seq: 0,
            active: false,
            slide_offset: 0.0,
            opacity: 1.0,
            reduced_motion,
            anim_base: now,
            next_anim_frame: now,
            active_theme: ActiveTheme::Preset(0),
            mode: CompareMode::Mods,
            filter: Filter::Summary,
            all_sort: AllSort::Name,
            selected_category: String::new(),
            search_query: String::new(),
            side_a: None,
            side_b: None,
            pair_restored: false,
            instances: Vec::new(),
            scans: HashMap::new(),
            result: None,
            weighing: false,
            run_id: 0,
            picker_side: None,
            picker_search: String::new(),
            picker_opened_at: None,
            picker_reloading_until: None,
            reload_requested: false,
            mode_menu_open: false,
            cat_menu_open: false,
            cs_cat_menu_open: false,
            sort_ctx_pos: None,
            detail_modal: None,
            detail_cache: HashMap::new(),
            detail_pending: HashSet::new(),
            detail_icons: HashMap::new(),
            flash_a: None,
            flash_b: None,
            toast: None,
            cube_tex: None,
            cube_theme: None,
            art_tex: None,
            mod_icons: icons::ModIconAtlas::new("cmp-mod-atlas"),
            icon_loader: icons::IconLoader::new(),
            icon_epoch: 0,
            visible_icon_reqs: RefCell::new(Vec::new()),
            stage_hit: Rect::NOTHING,
            modal_open: false,
            scrolling: false,
            scrolling_fast: false,
            card1_rect: Rect::NOTHING,
            card2_rect: Rect::NOTHING,
            mode_btn_rect: Rect::NOTHING,
            cat_btn_rect: Rect::NOTHING,
            cs_cat_btn_rect: Rect::NOTHING,
        }
    }

    pub fn set_active(&mut self, active: bool, home: Option<&crate::home::Home>, now: Instant) -> bool {
        let changed = self.active != active;
        self.active = active;
        if active {
            self.sync_instances(home);
            if !self.pair_restored {
                self.restore_pair(home);
            }
            if changed {
                let has_current = self.result.as_ref().is_some_and(|r| r.pair_key == self.pair_key());
                if !has_current {
                    // No data yet for this pair: start low-priority scan right away so it's ready as we land.
                    self.pending_compare = None;
                    self.run_compare(false);
                } else if self.is_stale(now) {
                    // Already have data for this pair: silently re-verify in background AFTER the slide
                    // without ever blanking the UI or flashing "Pesando mods...".
                    self.pending_compare = Some((true, now + Duration::from_millis(500)));
                }
            }
        } else if changed {
            self.picker_side = None;
            self.mode_menu_open = false;
            self.cat_menu_open = false;
            self.cs_cat_menu_open = false;
            self.sort_ctx_pos = None;
            self.detail_modal = None;
        }
        changed
    }

    pub fn release_caches(&mut self) -> bool {
        let had = self.art_tex.is_some()
            || self.cube_tex.is_some()
            || !self.mod_icons.is_empty()
            || !self.detail_icons.is_empty()
            || !self.detail_cache.is_empty()
            || !self.scans.is_empty()
            || self.result.is_some();
        scanner::unload_caches();
        packs::unload_caches();
        self.icon_epoch = self.icon_loader.clear();
        while self.icon_rx.try_recv().is_ok() {}
        if !had {
            return false;
        }
        self.art_tex = None;
        self.cube_tex = None;
        self.cube_theme = None;
        self.mod_icons.clear();
        self.visible_icon_reqs.borrow_mut().clear();
        self.visible_icon_reqs.borrow_mut().shrink_to_fit();
        self.detail_icons.clear();
        self.detail_icons.shrink_to_fit();
        self.detail_cache.clear();
        self.detail_cache.shrink_to_fit();
        self.detail_pending.clear();
        self.detail_pending.shrink_to_fit();
        self.scans.clear();
        self.scans.shrink_to_fit();
        self.result = None;
        self.weighing = false;
        self.pending_compare = None;
        self.run_id = self.run_id.wrapping_add(1);
        true
    }

    pub fn icons_loading(&self) -> bool {
        self.icon_loader.is_busy() || self.more_icons_pending
    }

    pub fn sync_instances(&mut self, home: Option<&crate::home::Home>) {
        let Some(home) = home else {
            return;
        };
        let count = home.collection().len();
        if count == self.instances.len()
            && self.instances.iter().enumerate().all(|(i, e)| {
                home.collection_card_full(i).is_some_and(|(inst, ic, cc)| {
                    inst.path == e.instance.path
                        && inst.name == e.instance.name
                        && inst.mod_count == e.instance.mod_count
                        && ic == e.icon
                        && cc == e.custom_cover
                })
            })
        {
            return;
        }
        self.instances = (0..count)
            .filter_map(|i| {
                home.collection_card_full(i).map(|(inst, icon, custom_cover)| InstEntry {
                    instance: inst.clone(),
                    index: i,
                    icon,
                    custom_cover,
                })
            })
            .collect();
        if !self.pair_restored && !self.instances.is_empty() {
            self.restore_pair(Some(home));
            if self.active {
                self.run_compare(false);
            }
        }
    }

    fn save_pair(&self) {
        let saved = SavedPair {
            a: self.side_a.clone().unwrap_or_default(),
            b: self.side_b.clone().unwrap_or_default(),
        };
        if let Ok(json) = serde_json::to_vec_pretty(&saved) {
            let _ = std::fs::write(pair_file(), json);
        }
    }

    fn restore_pair(&mut self, home: Option<&crate::home::Home>) {
        if self.instances.is_empty() {
            return;
        }
        self.pair_restored = true;
        if let Ok(bytes) = std::fs::read(pair_file())
            && let Ok(saved) = serde_json::from_slice::<SavedPair>(&bytes)
        {
            if let Some(e) = self.find_inst(&saved.a) {
                self.side_a = Some(e.instance.path.clone());
            }
            if let Some(e) = self.find_inst(&saved.b) {
                self.side_b = Some(e.instance.path.clone());
            }
        }
        if self.side_a.is_none() {
            if let Some(inst) = home.and_then(|h| h.active_instance()) {
                self.side_a = Some(inst.path.clone());
            } else if let Some(first) = self.instances.first() {
                self.side_a = Some(first.instance.path.clone());
            }
        }
        if self.side_b.is_none() && self.instances.len() >= 2 {
            let a_norm = self.side_a.as_deref().map(norm_path).unwrap_or_default();
            if let Some(other) = self
                .instances
                .iter()
                .find(|e| norm_path(&e.instance.path) != a_norm)
            {
                self.side_b = Some(other.instance.path.clone());
            }
        }
    }

    pub(super) fn find_inst(&self, path: &str) -> Option<&InstEntry> {
        if path.is_empty() {
            return None;
        }
        let target = norm_path(path);
        self.instances
            .iter()
            .find(|e| norm_path(&e.instance.path) == target)
    }

    pub(super) fn inst_a(&self) -> Option<&InstEntry> {
        self.side_a.as_deref().and_then(|p| self.find_inst(p))
    }

    pub(super) fn inst_b(&self) -> Option<&InstEntry> {
        self.side_b.as_deref().and_then(|p| self.find_inst(p))
    }

    fn scan_key(&self, inst: &Instance) -> String {
        match self.mode {
            CompareMode::Mods => norm_path(&mod_dir_of(inst).to_string_lossy()),
            CompareMode::Textures => format!("{}::textures", norm_path(&inst.path)),
            CompareMode::Shaders => format!("{}::shaders", norm_path(&inst.path)),
        }
    }

    pub(super) fn pair_key(&self) -> String {
        match (self.inst_a(), self.inst_b()) {
            (Some(a), Some(b)) => format!("{}|{}", self.scan_key(&a.instance), self.scan_key(&b.instance)),
            _ => String::new(),
        }
    }

    fn is_stale(&self, now: Instant) -> bool {
        for side in [self.inst_a(), self.inst_b()] {
            if let Some(e) = side {
                let k = self.scan_key(&e.instance);
                match self.scans.get(&k) {
                    None => return true,
                    Some(entry) if now.duration_since(entry.at) > Duration::from_secs(30) => return true,
                    _ => {}
                }
            }
        }
        false
    }

    pub(super) fn current_derived(&self) -> Option<&Derived> {
        if self.weighing {
            return None;
        }
        let r = self.result.as_ref()?;
        (r.pair_key == self.pair_key()).then_some(&r.derived)
    }

    pub(super) fn mod_count_of(&self, side: Side) -> Option<usize> {
        let entry = match side {
            Side::A => self.inst_a()?,
            Side::B => self.inst_b()?,
        };
        let key = self.scan_key(&entry.instance);
        if let Some(scanned) = self.scans.get(&key) {
            return Some(scanned.mods.len());
        }
        match self.mode {
            CompareMode::Mods => Some(entry.instance.mod_count),
            CompareMode::Textures => Some(entry.instance.resourcepack_count),
            CompareMode::Shaders => Some(entry.instance.shader_count),
        }
    }

    pub(super) fn run_compare(&mut self, force: bool) {
        self.run_id = self.run_id.wrapping_add(1);
        let run_id = self.run_id;
        let (Some(a), Some(b)) = (self.inst_a().cloned(), self.inst_b().cloned()) else {
            self.result = None;
            self.weighing = false;
            return;
        };
        let key_a = self.scan_key(&a.instance);
        let key_b = self.scan_key(&b.instance);
        let pair_key = format!("{key_a}|{key_b}");

        let cached_a = (!force)
            .then(|| self.scans.get(&key_a))
            .flatten()
            .map(|e| (e.mods.clone(), e.pack_icons.clone()));
        let cached_b = (!force)
            .then(|| self.scans.get(&key_b))
            .flatten()
            .map(|e| (e.mods.clone(), e.pack_icons.clone()));

        if cached_a.is_some()
            && cached_b.is_some()
            && self.result.as_ref().is_some_and(|r| r.pair_key == pair_key)
        {
            self.weighing = false;
            return;
        }

        // Stale-while-revalidate: keep showing existing results for the same pair while
        // re-scanning silently in the background so the UI NEVER blinks to "Pesando mods...".
        let has_same_pair = self.result.as_ref().is_some_and(|r| r.pair_key == pair_key);
        self.weighing = !has_same_pair;
        let mode = self.mode;
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let path_a = a.instance.path.clone();
        let path_b = b.instance.path.clone();
        let mods_dir_a = mod_dir_of(&a.instance).to_string_lossy().to_string();
        let mods_dir_b = mod_dir_of(&b.instance).to_string_lossy().to_string();

        std::thread::spawn(move || {
            stage_gpu::lower_thread_priority();
            let scan_one = |cached: Option<(Vec<ModInfo>, HashMap<String, String>)>,
                            inst_path: &str,
                            mods_dir: &str| {
                if let Some(c) = cached {
                    return c;
                }
                match mode {
                    CompareMode::Mods => {
                        let out = scanner::scan_mods_in_dir(mods_dir);
                        (out.mods, HashMap::new())
                    }
                    CompareMode::Textures | CompareMode::Shaders => {
                        let kind = if mode == CompareMode::Textures {
                            packs::PackKind::Textures
                        } else {
                            packs::PackKind::Shaders
                        };
                        let list = packs::scan_instance_packs(inst_path, kind);
                        let mut mods = Vec::with_capacity(list.len());
                        let mut ic = HashMap::new();
                        for (m, icon) in list {
                            if let Some(p) = icon {
                                ic.insert(icons::mod_icon_key(&m), p);
                            }
                            mods.push(m);
                        }
                        (mods, ic)
                    }
                }
            };

            let (mods1, icons1) = scan_one(cached_a, &path_a, &mods_dir_a);
            let (mods2, icons2) = scan_one(cached_b, &path_b, &mods_dir_b);
            let comparison = scanner::compare(&mods1, &mods2);
            let _ = tx.send(WorkerMsg::Compared {
                run_id,
                pair_key,
                key_a,
                key_b,
                mods1,
                mods2,
                icons1,
                icons2,
                comparison,
            });
            let _ = wake.send_event(());
            crate::resident_memory::collect_heap();
        });
    }

    fn derive(mods1: &[ModInfo], mods2: &[ModInfo], c: &ComparisonOutput) -> Derived {
        let by_path2: HashMap<&str, &ModInfo> =
            mods2.iter().map(|m| (m.filepath.as_str(), m)).collect();
        let mut pairs: Vec<PairEntry> = Vec::new();
        for m in mods1 {
            if let Some(mat) = c.matches_1_to_2.get(&m.filepath)
                && let Some(&b) = by_path2.get(mat.candidate_filepath.as_str())
            {
                pairs.push(PairEntry {
                    a: m.clone(),
                    b: Some(b.clone()),
                    match_info: mat.clone(),
                });
            }
        }
        let mut only2: Vec<ModInfo> = mods2
            .iter()
            .filter(|m| !c.matches_2_to_1.contains_key(&m.filepath))
            .cloned()
            .collect();
        let mut only1: Vec<ModInfo> = c.missing_in_2.clone();

        only1.sort_by(|x, y| x.display_name.to_lowercase().cmp(&y.display_name.to_lowercase()));
        only2.sort_by(|x, y| x.display_name.to_lowercase().cmp(&y.display_name.to_lowercase()));
        pairs.sort_by(|x, y| x.a.display_name.to_lowercase().cmp(&y.a.display_name.to_lowercase()));

        let mut versions = Vec::new();
        let mut equal = Vec::new();
        for p in pairs {
            let va = clean_version(&p.a.version);
            let vb = p
                .b
                .as_ref()
                .map(|b| clean_version(&b.version))
                .unwrap_or_default();
            if va != vb {
                versions.push(p);
            } else {
                equal.push(p);
            }
        }

        Derived {
            only1,
            only2,
            equal,
            versions,
        }
    }

    pub(super) fn request_visible_icon(&self, m: &ModInfo) {
        if self.scrolling_fast {
            return;
        }
        let key = icons::mod_icon_key(m);
        if self.mod_icons.is_known(&key) || self.icon_loader.is_queued(&key) {
            return;
        }
        let pack_icon = self.scans.values().find_map(|s| s.pack_icons.get(&key).cloned());
        self.visible_icon_reqs.borrow_mut().push(IconRequest {
            key,
            filepath: m.filepath.clone(),
            sha1: m.sha1.clone(),
            pack_icon,
        });
    }

    fn flush_icon_requests(&mut self) {
        let mut reqs = self.visible_icon_reqs.borrow_mut();
        if reqs.is_empty() {
            return;
        }
        let batch: Vec<IconRequest> = reqs
            .drain(..)
            .filter(|r| !self.mod_icons.is_known(&r.key) && !self.icon_loader.is_queued(&r.key))
            .collect();
        if !batch.is_empty() {
            self.icon_loader
                .enqueue(batch, self.icon_tx.clone(), self.wake.clone());
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, home: Option<&crate::home::Home>, now: Instant) -> bool {
        let mut changed = false;

        if self.active {
            self.sync_instances(home);
            if let Some((force, at)) = self.pending_compare
                && now >= at
                && self.slide_offset.abs() <= 1.0
            {
                self.pending_compare = None;
                self.run_compare(force);
                if self.weighing {
                    changed = true;
                }
            }
        }

        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Compared {
                    run_id,
                    pair_key,
                    key_a,
                    key_b,
                    mods1,
                    mods2,
                    icons1,
                    icons2,
                    comparison,
                } => {
                    self.scans.retain(|k, _| k == &key_a || k == &key_b);
                    self.scans.insert(
                        key_a,
                        ScanCacheEntry {
                            mods: mods1.clone(),
                            pack_icons: icons1.clone(),
                            at: now,
                        },
                    );
                    self.scans.insert(
                        key_b,
                        ScanCacheEntry {
                            mods: mods2.clone(),
                            pack_icons: icons2.clone(),
                            at: now,
                        },
                    );
                    if run_id == self.run_id {
                        let derived = Self::derive(&mods1, &mods2, &comparison);
                        let same_content = self.result.as_ref().is_some_and(|prev| {
                            prev.pair_key == pair_key
                                && prev.mods1.len() == mods1.len()
                                && prev.mods2.len() == mods2.len()
                                && prev.mods1.iter().zip(&mods1).all(|(a, b)| {
                                    a.filename == b.filename
                                        && a.version == b.version
                                        && a.is_disabled == b.is_disabled
                                })
                                && prev.mods2.iter().zip(&mods2).all(|(a, b)| {
                                    a.filename == b.filename
                                        && a.version == b.version
                                        && a.is_disabled == b.is_disabled
                                })
                        });
                        let was_weighing = self.weighing;
                        self.weighing = false;
                        if !same_content {
                            self.result = Some(CompareResult {
                                pair_key,
                                mods1,
                                mods2,
                                derived,
                            });
                            let cats = self.available_categories();
                            if self.selected_category.is_empty()
                                || !cats.iter().any(|(c, _)| c == &self.selected_category)
                            {
                                self.selected_category = cats
                                    .first()
                                    .map(|(c, _)| c.clone())
                                    .unwrap_or_else(|| "Rendimiento".to_string());
                            }
                            if self.active {
                                changed = true;
                            }
                        } else if was_weighing && self.active {
                            changed = true;
                        }
                    }
                }
            }
        }

        // Upload at most 6 mod icons per frame (1 while sliding) so texture uploads never hitch FPS.
        let icon_budget = if self.active && self.slide_offset.abs() > 1.0 { 1 } else { 6 };
        let mut uploaded = 0usize;
        self.more_icons_pending = false;
        while uploaded < icon_budget {
            let Ok(IconUpdate::Loaded { epoch, key, img }) = self.icon_rx.try_recv() else {
                break;
            };
            if epoch != self.icon_epoch {
                continue;
            }
            self.mod_icons.insert(ctx, key, img);
            uploaded += 1;
            if self.active {
                changed = true;
            }
        }
        if uploaded == icon_budget {
            self.more_icons_pending = true;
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
                    let k = format!("{}:{}", upd.key, src.provider);
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    self.detail_icons.insert(
                        k,
                        ctx.load_texture(
                            format!("cmp-det-{}-{}", upd.key, src.provider),
                            ci,
                            TextureOptions::LINEAR,
                        ),
                    );
                }
            }
            self.detail_cache.insert(upd.key, upd.data);
            changed = true;
        }

        if let Some((_, until)) = &self.toast
            && now >= *until
        {
            self.toast = None;
            changed = true;
        }
        if let Some(until) = self.picker_reloading_until
            && now >= until
        {
            self.picker_reloading_until = None;
            changed = true;
        }

        if self.active && !self.reduced_motion && now >= self.next_anim_frame {
            self.next_anim_frame = now + Duration::from_millis(33);
            changed = true;
        }

        changed
    }

    pub fn deadline(&self) -> Option<Instant> {
        if !self.active {
            return None;
        }
        let pending = self.pending_compare.map(|(_, at)| at);
        let base = if self.reduced_motion {
            self.toast.as_ref().map(|(_, t)| *t)
        } else {
            Some(self.next_anim_frame)
        };
        match (base, pending) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn take_reload_request(&mut self) -> bool {
        std::mem::take(&mut self.reload_requested)
    }

    pub fn covers(&self, pos: Pos2) -> bool {
        self.active && (self.modal_open || self.stage_hit.contains(pos))
    }

    pub fn preserve_textures(&self, art: Option<CollectionArt>) -> Vec<egui::TextureId> {
        let mut out = Vec::new();
        if !self.active {
            return out;
        }
        if let Some(a) = art {
            out.push(a.id);
        }
        if let Some(t) = &self.cube_tex {
            out.push(t.id());
        }
        if let Some(id) = self.mod_icons.texture_id() {
            out.push(id);
        }
        for t in self.detail_icons.values() {
            out.push(t.id());
        }
        out
    }

    pub(super) fn anim_time(&self, now: Instant) -> f32 {
        if self.reduced_motion {
            3.2
        } else {
            3.2 + now.saturating_duration_since(self.anim_base).as_secs_f32()
        }
    }

    pub(super) fn choose_side(&mut self, side: Side, path: String, now: Instant) {
        let target = norm_path(&path);
        match side {
            Side::A => {
                if self.side_b.as_deref().is_some_and(|b| norm_path(b) == target) {
                    self.side_b = self.side_a.clone();
                }
                self.side_a = Some(path);
                self.flash_a = Some(now);
            }
            Side::B => {
                if self.side_a.as_deref().is_some_and(|a| norm_path(a) == target) {
                    self.side_a = self.side_b.clone();
                }
                self.side_b = Some(path);
                self.flash_b = Some(now);
            }
        }
        self.picker_side = None;
        self.save_pair();
        self.run_compare(false);
    }

    pub(super) fn swap_sides(&mut self, now: Instant) {
        std::mem::swap(&mut self.side_a, &mut self.side_b);
        self.flash_a = Some(now);
        self.flash_b = Some(now);
        self.save_pair();
        self.run_compare(false);
    }

    pub(super) fn set_mode(&mut self, mode: CompareMode) {
        if self.mode == mode {
            self.mode_menu_open = false;
            return;
        }
        self.mode = mode;
        self.mode_menu_open = false;
        self.result = None;
        self.filter = Filter::Summary;
        self.search_query.clear();
        self.run_compare(true);
    }

    pub(super) fn goto(&mut self, f: Filter) {
        self.mode_menu_open = false;
        self.cat_menu_open = false;
        self.cs_cat_menu_open = false;
        self.sort_ctx_pos = None;
        if self.filter == f {
            return;
        }
        self.filter = f;
        self.search_query.clear();
    }

    pub(super) fn open_detail(&mut self, m: ModInfo) {
        let key = if !m.sha1.is_empty() {
            m.sha1.clone()
        } else if !m.filepath.is_empty() {
            m.filepath.clone()
        } else {
            m.display_name.clone()
        };
        if !self.detail_cache.contains_key(&key) && self.detail_pending.insert(key.clone()) {
            detail::spawn_fetch(
                key.clone(),
                m.clone(),
                self.mode.detail_mode(),
                self.detail_tx.clone(),
                self.wake.clone(),
            );
        }
        self.detail_modal = Some(DetailModalState {
            mod_info: m,
            key,
            active_tab: None,
        });
    }

    pub(super) fn show_toast(&mut self, msg: impl Into<String>, now: Instant) {
        self.toast = Some((msg.into(), now + Duration::from_millis(2400)));
    }

    pub(super) fn available_categories(&self) -> Vec<(String, usize)> {
        let Some(res) = &self.result else {
            return Vec::new();
        };
        let mut counts: HashMap<String, usize> = HashMap::new();
        for m in res.mods1.iter().chain(res.mods2.iter()) {
            let cat = if m.category.is_empty() {
                "Otros"
            } else {
                m.category.as_str()
            };
            *counts.entry(cat.to_string()).or_insert(0) += 1;
        }
        const PREFERRED: &[&str] = &[
            "Rendimiento",
            "Graficos",
            "Calidad de vida",
            "UI",
            "Interfaz",
            "Mundo",
            "Estructuras",
            "Contenido",
            "Combate",
            "Construccion",
            "Audio",
            "Dependencias",
            "Utilidades",
            "Otros",
        ];
        let mut keys: Vec<(String, usize)> = counts.into_iter().collect();
        keys.sort_by(|(a, ca), (b, cb)| {
            let ia = PREFERRED.iter().position(|p| p == a);
            let ib = PREFERRED.iter().position(|p| p == b);
            match (ia, ib) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => cb.cmp(ca).then_with(|| a.cmp(b)),
            }
        });
        keys
    }

    pub(super) fn ensure_assets(&mut self, ctx: &egui::Context, theme: ActiveTheme) {
        if self.art_tex.is_none()
            && let Ok(img) = image::load_from_memory(ART_BANNER_BYTES)
        {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            self.art_tex = Some(ctx.load_texture("cmp-art-banner", ci, TextureOptions::LINEAR));
        }
        if (self.cube_tex.is_none() || self.cube_theme != Some(theme))
            && let Ok(img) = image::load_from_memory(CUBE_BYTES)
        {
            let base = img.to_rgba8();
            let themed = themed_rgba_image(&base, theme);
            let size = [themed.width() as usize, themed.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, themed.as_raw());
            self.cube_tex = Some(ctx.load_texture("cmp-orb-cube", ci, TextureOptions::LINEAR));
            self.cube_theme = Some(theme);
        }
    }

    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        window: &Window,
        collection_art: Option<CollectionArt>,
        active_theme: ActiveTheme,
        now: Instant,
    ) {
        if !self.active {
            self.stage_hit = Rect::NOTHING;
            self.modal_open = false;
            return;
        }
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let frame_seq = self.frame_seq;
        let paint_opacity = self.opacity.clamp(0.01, 1.0);
        self.scrolling = false;
        self.scrolling_fast = false;
        self.active_theme = active_theme;
        self.ensure_assets(ctx, active_theme);

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.detail_modal.is_some() {
                self.detail_modal = None;
                self.detail_icons.clear();
            } else if self.sort_ctx_pos.is_some() {
                self.sort_ctx_pos = None;
            } else if self.picker_side.is_some() {
                self.picker_side = None;
            } else if self.mode_menu_open || self.cat_menu_open || self.cs_cat_menu_open {
                self.mode_menu_open = false;
                self.cat_menu_open = false;
                self.cs_cat_menu_open = false;
            }
        }

        let size = window.inner_size();
        let dpi = crate::ui_scale(window);
        let win_w = size.width as f32 / dpi;
        let win_h = size.height as f32 / dpi;

        // Legacy layout: .custom-titlebar (52px) + .view-cmp-container padding-top (46px) = 98px.
        // Keeps the plasma orb & cards completely clear of the centered titlebar notch.
        let pad_top = 98.0_f32;
        let pad_x = 28.0_f32;
        let pad_bottom = (crate::dock::reserved_height(window) / dpi + 22.0).max(176.0);
        // Lay out at fixed x = 0 so ScrollAreas never thrash/flicker during section slides;
        // comparador_slide() moves the entire comparador-section layer on the GPU via set_transform_layer.
        let view_rect = Rect::from_min_max(
            pos2(pad_x, pad_top),
            pos2(
                (win_w - pad_x).max(pad_x + 400.0),
                (win_h - pad_bottom).max(pad_top + 420.0),
            ),
        );
        self.stage_hit = Rect::from_min_max(
            pos2(0.0, pad_top),
            pos2(
                win_w,
                (win_h - crate::dock::reserved_height(window) / dpi).max(pad_top + 100.0),
            ),
        );
        self.scrolling = false;
        self.scrolling_fast = false;
        self.active_theme = active_theme;
        self.modal_open = self.detail_modal.is_some()
            || self.picker_side.is_some()
            || self.mode_menu_open
            || self.cat_menu_open
            || self.cs_cat_menu_open
            || self.sort_ctx_pos.is_some();

        let area_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(win_w, win_h));
        let avail_w = view_rect.width();
        let ks = (avail_w / STAGE_W).clamp(0.4, 1.6);
        let stage_w = STAGE_W * ks;
        let stage_h = STAGE_H * ks;
        let stage_x = view_rect.left() + (avail_w - stage_w) * 0.5;
        let stage_y = view_rect.top();
        let stage_rect = Rect::from_min_size(pos2(stage_x, stage_y), vec2(stage_w, stage_h));
        let gpu_stage_rect = stage_rect.translate(vec2(self.slide_offset, 0.0));
        let dock_scale_logical = crate::dock::scale_logical(window);

        // Static non-sliding backdrop vignette masked cleanly below the titlebar notch & above the dock
        egui::Area::new(Id::new("comparador-backdrop"))
            .order(Order::Background)
            .fixed_pos(area_rect.min)
            .default_size(area_rect.size())
            .interactable(false)
            .fade_in(false)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(area_rect.size());
                ui.painter().add(paint_callback(
                    area_rect,
                    StageLayer::Backdrop,
                    gpu_stage_rect,
                    self.anim_time(now),
                    paint_opacity,
                    active_theme,
                    dock_scale_logical,
                    frame_seq,
                ));
            });

        egui::Area::new(Id::new("comparador-section"))
            .order(Order::Middle)
            .fixed_pos(area_rect.min)
            .default_size(area_rect.size())
            .fade_in(false)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(area_rect.size());
                ui.multiply_opacity(paint_opacity);

                self.paint_header_stage(ui, stage_rect, gpu_stage_rect, ks, dock_scale_logical, frame_seq, paint_opacity, collection_art, active_theme, now);

                let main_top = stage_rect.bottom() + 14.0;
                let main_rect = Rect::from_min_max(
                    pos2(view_rect.left(), main_top),
                    pos2(view_rect.right(), view_rect.bottom()),
                );
                panels::paint_main(self, ui, main_rect, stage_rect, ks, collection_art, now);
            });

        panels::paint_overlays(self, ctx, area_rect, collection_art, now);
        self.flush_icon_requests();
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_header_stage(
        &mut self,
        ui: &mut Ui,
        stage_rect: Rect,
        gpu_stage_rect: Rect,
        ks: f32,
        dock_top_y: f32,
        frame_seq: u64,
        paint_opacity: f32,
        collection_art: Option<CollectionArt>,
        theme: ActiveTheme,
        now: Instant,
    ) {
        let t = self.anim_time(now);
        let p = ui.painter().clone();
        let to_pos = |x: f32, y: f32| pos2(stage_rect.left() + x * ks, stage_rect.top() + y * ks);

        p.add(paint_callback(stage_rect, StageLayer::Base, gpu_stage_rect, t, paint_opacity, theme, dock_top_y, frame_seq));

        let fill_dark = Color32::from_rgb(4, 4, 22);
        let card1_poly = poly_to_screen(&sample_round_poly(&CARD1_PTS, &CARD1_R, 24), stage_rect.min, ks);
        let card2_poly = poly_to_screen(&sample_round_poly(&CARD2_PTS, &CARD2_R, 24), stage_rect.min, ks);
        let panel1_poly = poly_to_screen(&sample_round_poly(&PANEL1_PTS, &PANEL1_R, 20), stage_rect.min, ks);
        let panel2_poly = poly_to_screen(&sample_round_poly(&PANEL2_PTS, &PANEL2_R, 20), stage_rect.min, ks);

        for (pts, r, off, col) in [
            (CARD1_PTS, CARD1_R, 9.5, Color32::from_rgba_unmultiplied(60, 120, 255, 26)),
            (CARD2_PTS, CARD2_R, 9.5, Color32::from_rgba_unmultiplied(154, 75, 255, 26)),
            (PANEL1_PTS, PANEL1_R, 6.0, Color32::from_rgba_unmultiplied(47, 98, 255, 36)),
            (PANEL2_PTS, PANEL2_R, 6.0, Color32::from_rgba_unmultiplied(106, 60, 255, 36)),
        ] {
            let op = offset_poly(&pts, off);
            let or = [r[0] + off, r[1] + off, r[2] + off, r[3] + off];
            let outline = poly_to_screen(&sample_round_poly(&op, &or, 20), stage_rect.min, ks);
            p.add(Shape::closed_line(outline, Stroke::new(1.0 * ks.max(0.75), col)));
        }

        paint_h_fade_line(&p, to_pos(290.0, 172.5), to_pos(760.0, 172.5), 1.0, Color32::from_rgba_unmultiplied(42, 109, 255, 140));
        paint_h_fade_line(&p, to_pos(873.0, 172.5), to_pos(1343.0, 172.5), 1.0, Color32::from_rgba_unmultiplied(138, 75, 255, 128));
        p.line_segment([to_pos(240.0, 252.5), to_pos(790.0, 252.5)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(35, 80, 200, 51)));
        p.line_segment([to_pos(843.0, 252.5), to_pos(1393.0, 252.5)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(74, 48, 192, 51)));
        // Keep subtle rail behind right panel very faint (blurred in legacy backdrop-filter)
        paint_h_fade_line(&p, to_pos(1444.0, 256.5), to_pos(1633.0, 256.5), 1.0, Color32::from_rgba_unmultiplied(138, 75, 255, 28));

        p.add(Shape::convex_polygon(card1_poly, fill_dark, Stroke::NONE));
        p.add(Shape::convex_polygon(card2_poly, fill_dark, Stroke::NONE));
        p.add(Shape::convex_polygon(panel1_poly, fill_dark, Stroke::NONE));
        p.add(Shape::convex_polygon(panel2_poly, fill_dark, Stroke::NONE));

        paint_v_fade_line(&p, to_pos(542.5, 192.0), to_pos(535.0, 231.0), 1.1 * ks.max(0.8), Color32::from_rgba_unmultiplied(80, 120, 224, 140));
        paint_v_fade_line(&p, to_pos(1090.5, 192.0), to_pos(1098.0, 231.0), 1.1 * ks.max(0.8), Color32::from_rgba_unmultiplied(122, 82, 230, 128));

        let inst_a = self.inst_a().cloned();
        let inst_b = self.inst_b().cloned();
        self.paint_card_thumb(&p, stage_rect.min, ks, &THUMB1_PTS, inst_a.as_ref(), collection_art, Color32::from_rgba_unmultiplied(208, 112, 255, 130), Color32::from_rgba_unmultiplied(243, 196, 255, 190));
        self.paint_card_thumb(&p, stage_rect.min, ks, &THUMB2_PTS, inst_b.as_ref(), collection_art, Color32::from_rgba_unmultiplied(138, 120, 255, 125), Color32::from_rgba_unmultiplied(214, 204, 255, 155));

        let c1_poly = poly_to_screen(&sample_round_poly(&COUNT1_PTS, &COUNT_R, 16), stage_rect.min, ks);
        let c2_poly = poly_to_screen(&sample_round_poly(&COUNT2_PTS, &COUNT_R, 16), stage_rect.min, ks);
        p.add(Shape::convex_polygon(c1_poly.clone(), Color32::from_rgba_unmultiplied(4, 4, 22, 155), Stroke::NONE));
        p.add(Shape::closed_line(c1_poly, Stroke::new(1.0 * ks.max(0.75), Color32::from_rgba_unmultiplied(74, 124, 224, 98))));
        p.add(Shape::convex_polygon(c2_poly.clone(), Color32::from_rgba_unmultiplied(4, 4, 22, 155), Stroke::NONE));
        p.add(Shape::closed_line(c2_poly, Stroke::new(1.0 * ks.max(0.75), Color32::from_rgba_unmultiplied(154, 98, 255, 98))));

        let discs: [(f32, f32, Color32, Color32, Color32, usize); 4] = [
            (331.0, 211.0, Color32::from_rgb(12, 26, 76), Color32::from_rgba_unmultiplied(63, 124, 255, 140), Color32::from_rgb(166, 208, 244), 0),
            (600.0, 211.0, Color32::from_rgb(12, 26, 76), Color32::from_rgba_unmultiplied(63, 124, 255, 140), Color32::from_rgb(47, 220, 244), 1),
            (908.0, 211.0, Color32::from_rgb(28, 9, 54), Color32::from_rgba_unmultiplied(176, 72, 240, 140), Color32::from_rgb(228, 90, 232), 2),
            (1143.0, 211.0, Color32::from_rgb(28, 9, 54), Color32::from_rgba_unmultiplied(176, 72, 240, 140), Color32::from_rgb(251, 207, 232), 3),
        ];
        for (cx, cy, fill, rim, glyph_col, kind) in discs {
            let ctr = to_pos(cx, cy);
            p.circle_filled(ctr, 21.0 * ks, Color32::from_rgba_unmultiplied(rim.r(), rim.g(), rim.b(), 18));
            p.circle_filled(ctr, 18.0 * ks, fill);
            p.circle_stroke(ctr, 18.0 * ks, Stroke::new(1.0 * ks.max(0.75), rim));
            let ic_sz = 18.0 * ks;
            let sw = 1.65 * ks.max(0.75);
            match kind {
                0 => icons_svg::chain(&p, ctr, ic_sz, glyph_col, sw),
                1 | 2 => icons_svg::cube(&p, ctr, ic_sz, glyph_col, sw),
                _ => icons_svg::disabled(&p, ctr, ic_sz, glyph_col, sw),
            }
        }

        p.add(paint_callback(stage_rect, StageLayer::Borders, gpu_stage_rect, t, paint_opacity, theme, dock_top_y, frame_seq));

        let flash1 = self.flash_a.is_some_and(|st| now.duration_since(st) < Duration::from_millis(600));
        let flash2 = self.flash_b.is_some_and(|st| now.duration_since(st) < Duration::from_millis(600));
        self.paint_card_text(&p, stage_rect.min, ks, Side::A, inst_a.as_ref(), flash1);
        self.paint_card_text(&p, stage_rect.min, ks, Side::B, inst_b.as_ref(), flash2);

        let d = self.current_derived();
        let fmt_v = |opt: Option<usize>| -> String {
            match opt {
                Some(n) => n.to_string(),
                None if self.weighing => "…".to_string(),
                None => "–".to_string(),
            }
        };
        let dis_count = self.result.as_ref().map(|r| {
            r.mods1.iter().filter(|m| m.is_disabled).count()
                + r.mods2.iter().filter(|m| m.is_disabled).count()
        });
        let eq_s = fmt_v(d.map(|x| x.equal.len()));
        let o1_s = fmt_v(d.map(|x| x.only1.len()));
        let o2_s = fmt_v(d.map(|x| x.only2.len()));
        let dis_s = fmt_v(d.and(dis_count));
        let eq_lbl = self.mode.equal_label().to_uppercase();
        let dis_lbl = self.mode.disabled_label().to_uppercase();

        paint_glow_text(&p, to_pos(368.0, 191.5), Align2::LEFT_TOP, &eq_s, outfit_bold(18.3 * ks), Color32::from_rgb(160, 208, 255), Color32::from_rgba_unmultiplied(150, 200, 255, 55));
        p.text(to_pos(367.0, 215.5), Align2::LEFT_TOP, &eq_lbl, outfit_medium(9.2 * ks), Color32::from_rgb(108, 136, 188));

        paint_glow_text(&p, to_pos(637.0, 191.5), Align2::LEFT_TOP, &o1_s, outfit_bold(18.3 * ks), Color32::from_rgb(61, 236, 250), Color32::from_rgba_unmultiplied(54, 233, 248, 80));
        p.text(to_pos(637.0, 215.5), Align2::LEFT_TOP, "ÚNICOS EN INSTANCIA 1", outfit_medium(9.2 * ks), Color32::from_rgb(45, 180, 222));

        paint_glow_text(&p, to_pos(944.0, 191.5), Align2::LEFT_TOP, &o2_s, outfit_bold(18.3 * ks), Color32::from_rgb(242, 92, 246), Color32::from_rgba_unmultiplied(240, 87, 244, 80));
        p.text(to_pos(944.0, 215.5), Align2::LEFT_TOP, "ÚNICOS EN INSTANCIA 2", outfit_medium(9.2 * ks), Color32::from_rgb(189, 80, 204));

        paint_glow_text(&p, to_pos(1182.0, 191.5), Align2::LEFT_TOP, &dis_s, outfit_bold(18.3 * ks), Color32::from_rgb(242, 92, 246), Color32::from_rgba_unmultiplied(240, 87, 244, 80));
        p.text(to_pos(1181.0, 215.5), Align2::LEFT_TOP, &dis_lbl, outfit_medium(9.4 * ks), Color32::from_rgb(189, 80, 204));

        p.add(paint_callback(stage_rect, StageLayer::OrbLight, gpu_stage_rect, t, paint_opacity, theme, dock_top_y, frame_seq));

        let ray_c = to_pos(816.5, 68.0);
        let ray_sw = 0.7 * ks.max(0.6);
        for (i, [rx, ry]) in [[760.0, 30.0], [875.0, 27.0], [756.0, 106.0], [880.0, 108.0], [752.0, 60.0], [881.0, 60.0]].iter().enumerate() {
            let end = to_pos(*rx, *ry);
            let a = (0.16 + 0.10 * (t * 0.7 + i as f32 * 1.1).sin()).clamp(0.0, 1.0);
            let segs = 12_usize;
            for s_idx in 0..segs {
                let u0 = s_idx as f32 / segs as f32;
                let u1 = (s_idx + 1) as f32 / segs as f32;
                let um = 0.5 * (u0 + u1);
                let stop = if um < 0.45 {
                    um / 0.45
                } else {
                    (1.0 - um) / 0.55
                }
                .clamp(0.0, 1.0);
                let alpha = (255.0 * 0.55 * a * stop).round() as u8;
                if alpha == 0 {
                    continue;
                }
                let p0 = ray_c.lerp(end, u0);
                let p1 = ray_c.lerp(end, u1);
                p.line_segment([p0, p1], Stroke::new(ray_sw, Color32::from_rgba_unmultiplied(130, 160, 255, alpha)));
            }
        }

        let bob = (-0.1 + 2.7 * (TAU * t / 4.2).cos()) * ks;
        if let Some(cube) = &self.cube_tex {
            let cube_rect = Rect::from_min_size(
                pos2(stage_rect.left() + 787.5 * ks, stage_rect.top() + 36.0 * ks + bob),
                vec2(58.0 * ks, 65.0 * ks),
            );
            let cc = cube_rect.center();
            for (r, a) in [(34.0, 10_u8), (25.0, 16), (17.0, 22)] {
                p.circle_filled(cc, r * ks, Color32::from_rgba_unmultiplied(110, 140, 255, a));
            }
            p.image(cube.id(), cube_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }

        let total_str = fmt_v(d.map(|x| x.only1.len() + x.only2.len()));
        paint_glow_text(
            &p,
            to_pos(816.5, 105.5),
            Align2::CENTER_TOP,
            "DIFERENCIAS TOTALES",
            outfit_semibold(11.7 * ks),
            Color32::from_rgb(228, 212, 248),
            Color32::from_rgba_unmultiplied(190, 160, 255, 75),
        );
        let pulse = 0.5 - 0.5 * (TAU * t / 3.6).cos();
        let g_r = (170.0 + 10.0 * pulse).round() as u8;
        let g_g = (180.0 - 10.0 * pulse).round() as u8;
        let glow_alpha = (115.0 + 102.0 * pulse).round() as u8;
        paint_glow_text(
            &p,
            to_pos(816.5, 123.0),
            Align2::CENTER_TOP,
            &total_str,
            outfit_bold(32.8 * ks),
            Color32::from_rgb(248, 244, 255),
            Color32::from_rgba_unmultiplied(g_r, g_g, 255, glow_alpha),
        );
        p.text(
            to_pos(816.5, 162.0),
            Align2::CENTER_TOP,
            self.mode.unit(),
            outfit_medium(9.9 * ks),
            Color32::from_rgb(140, 143, 216),
        );

        let r_card1 = Rect::from_min_size(to_pos(24.0, 31.0), vec2(522.0 * ks, 96.0 * ks));
        let r_card2 = Rect::from_min_size(to_pos(1087.0, 31.0), vec2(522.0 * ks, 96.0 * ks));
        let r_orb = Rect::from_min_size(to_pos(728.5, 22.0), vec2(176.0 * ks, 176.0 * ks));
        let r_eq = Rect::from_min_size(to_pos(258.0, 180.5), vec2(280.0 * ks, 63.0 * ks));
        let r_o1 = Rect::from_min_size(to_pos(538.0, 180.5), vec2(259.0 * ks, 63.0 * ks));
        let r_o2 = Rect::from_min_size(to_pos(836.0, 180.5), vec2(258.0 * ks, 63.0 * ks));
        let r_dis = Rect::from_min_size(to_pos(1094.0, 180.5), vec2(281.0 * ks, 63.0 * ks));
        self.card1_rect = r_card1;
        self.card2_rect = r_card2;

        let sense = if self.detail_modal.is_some() {
            Sense::hover()
        } else {
            Sense::click()
        };

        let resp_c1 = ui.interact(r_card1, Id::new("cmp-hit-card1"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp_c1.hovered() || self.picker_side == Some(Side::A) {
            let poly = poly_to_screen(&sample_round_poly(&CARD1_PTS, &CARD1_R, 20), stage_rect.min, ks);
            p.add(Shape::convex_polygon(poly, Color32::from_rgba_unmultiplied(140, 170, 255, 18), Stroke::NONE));
        }
        if resp_c1.clicked() {
            if self.picker_side == Some(Side::A) {
                self.picker_side = None;
            } else {
                self.picker_side = Some(Side::A);
                self.picker_search.clear();
                self.picker_opened_at = Some(now);
            }
        }

        let resp_c2 = ui.interact(r_card2, Id::new("cmp-hit-card2"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp_c2.hovered() || self.picker_side == Some(Side::B) {
            let poly = poly_to_screen(&sample_round_poly(&CARD2_PTS, &CARD2_R, 20), stage_rect.min, ks);
            p.add(Shape::convex_polygon(poly, Color32::from_rgba_unmultiplied(180, 120, 255, 18), Stroke::NONE));
        }
        if resp_c2.clicked() {
            if self.picker_side == Some(Side::B) {
                self.picker_side = None;
            } else {
                self.picker_side = Some(Side::B);
                self.picker_search.clear();
                self.picker_opened_at = Some(now);
            }
        }

        let resp_orb = ui.interact(r_orb, Id::new("cmp-hit-orb"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp_orb.hovered() {
            p.circle_filled(r_orb.center(), r_orb.width() * 0.45, Color32::from_rgba_unmultiplied(160, 150, 255, 22));
        }
        if resp_orb.clicked() {
            self.swap_sides(now);
        }

        // Exact slanted half-panel shapes matching PANEL1/PANEL2 outer bevels & diagonal dividers
        const DIV1_TOP_X: f32 = 544.71;
        const DIV1_BOT_X: f32 = 532.60;
        const DIV2_TOP_X: f32 = 1088.29;
        const DIV2_BOT_X: f32 = 1100.40;
        let kpi_shapes: [(&str, Rect, [[f32; 2]; 4], [f32; 4], Filter); 4] = [
            (
                "cmp-hit-eq",
                r_eq,
                [[301.0, 180.5], [DIV1_TOP_X, 180.5], [DIV1_BOT_X, 243.5], [258.0, 243.5]],
                [6.0, 4.0, 4.0, 10.0],
                Filter::Equal,
            ),
            (
                "cmp-hit-o1",
                r_o1,
                [[DIV1_TOP_X, 180.5], [734.0, 180.5], [797.0, 243.5], [DIV1_BOT_X, 243.5]],
                [4.0, 6.0, 9.0, 4.0],
                Filter::Summary,
            ),
            (
                "cmp-hit-o2",
                r_o2,
                [[899.0, 180.5], [DIV2_TOP_X, 180.5], [DIV2_BOT_X, 243.5], [836.0, 243.5]],
                [6.0, 4.0, 4.0, 9.0],
                Filter::Summary,
            ),
            (
                "cmp-hit-dis",
                r_dis,
                [[DIV2_TOP_X, 180.5], [1332.0, 180.5], [1375.0, 243.5], [DIV2_BOT_X, 243.5]],
                [4.0, 6.0, 10.0, 4.0],
                Filter::Disabled,
            ),
        ];
        for (id_str, rect, raw_pts, radii, target_filter) in kpi_shapes {
            let inset_pts = offset_poly(&raw_pts, -2.5);
            let poly = poly_to_screen(&sample_round_poly(&inset_pts, &radii, 16), stage_rect.min, ks);
            let r = ui.interact(rect, Id::new(id_str), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
            let is_act = self.filter == target_filter && target_filter != Filter::Summary;
            if is_act || r.hovered() {
                let alpha = if is_act { 30 } else { 18 };
                p.add(Shape::convex_polygon(
                    poly,
                    Color32::from_rgba_unmultiplied(140, 145, 255, alpha),
                    Stroke::NONE,
                ));
            }
            if r.clicked() {
                self.goto(target_filter);
            }
        }
    }

    fn paint_card_thumb(
        &self,
        p: &Painter,
        origin: Pos2,
        ks: f32,
        pts: &[[f32; 2]; 4],
        entry: Option<&InstEntry>,
        collection_art: Option<CollectionArt>,
        glow_col: Color32,
        rim_col: Color32,
    ) {
        let poly = poly_to_screen(&sample_round_poly(pts, &THUMB_R, 16), origin, ks);
        p.add(Shape::closed_line(poly.clone(), Stroke::new(3.0 * ks.max(0.75), glow_col)));

        let tint = if entry.is_some() {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(90)
        };
        let bounds = Rect::from_min_max(
            pos2(origin.x + (pts[3][0] - 2.0) * ks, origin.y + (pts[0][1] - 2.0) * ks),
            pos2(origin.x + (pts[1][0] + 2.0) * ks, origin.y + (pts[2][1] + 2.0) * ks),
        );
        if let (Some(e), Some(art)) = (entry, collection_art) {
            let uv = art.cover_uv(e.index, e.custom_cover);
            paint_textured_poly(p, art.id, bounds, uv, &poly, tint);
        } else if let Some(art) = &self.art_tex {
            paint_textured_poly(
                p,
                art.id(),
                bounds,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                &poly,
                tint,
            );
        } else {
            p.add(Shape::convex_polygon(poly.clone(), Color32::from_rgb(20, 18, 48), Stroke::NONE));
        }
        p.add(Shape::closed_line(poly, Stroke::new(0.95 * ks.max(0.75), rim_col)));
    }

    fn paint_card_text(
        &self,
        p: &Painter,
        origin: Pos2,
        ks: f32,
        side: Side,
        entry: Option<&InstEntry>,
        flash: bool,
    ) {
        let to_pos = |x: f32, y: f32| pos2(origin.x + x * ks, origin.y + y * ks);
        let (kicker_x, name_x, chips_x, count_x, kicker, kicker_col, kicker_glow, count_lbl_col) = match side {
            Side::A => (
                163.0,
                162.0,
                160.5,
                444.0,
                "INSTANCIA 1",
                Color32::from_rgb(34, 196, 234),
                Color32::from_rgba_unmultiplied(30, 190, 227, 90),
                Color32::from_rgb(130, 162, 222),
            ),
            Side::B => (
                1225.5,
                1224.5,
                1223.0,
                1506.5,
                "INSTANCIA 2",
                Color32::from_rgb(220, 92, 232),
                Color32::from_rgba_unmultiplied(209, 85, 224, 90),
                Color32::from_rgb(166, 136, 226),
            ),
        };

        paint_glow_text(p, to_pos(kicker_x, 47.5), Align2::LEFT_TOP, kicker, outfit_bold(9.3 * ks), kicker_col, kicker_glow);

        let name_text = entry.map_or("Elige una instancia", |e| e.instance.name.as_str());
        let name_col = if entry.is_some() {
            if flash { Color32::WHITE } else { Color32::from_rgb(227, 230, 239) }
        } else {
            Color32::from_rgb(138, 147, 196)
        };
        let name_clip = Rect::from_min_size(to_pos(name_x, 61.0), vec2(270.0 * ks, 26.0 * ks));
        p.with_clip_rect(name_clip).text(
            to_pos(name_x, 63.5),
            Align2::LEFT_TOP,
            name_text,
            outfit_medium(14.7 * ks),
            name_col,
        );

        let mut cx = chips_x;
        let cy = 90.5;
        let chip_h = 21.0;
        let (chip_main_bg, chip_main_fg, chip_bg, chip_fg) = match side {
            Side::A => (
                Color32::from_rgb(3, 34, 118),
                Color32::from_rgb(169, 200, 238),
                Color32::from_rgb(2, 26, 98),
                Color32::from_rgb(176, 193, 226),
            ),
            Side::B => (
                Color32::from_rgb(34, 7, 126),
                Color32::from_rgb(210, 200, 238),
                Color32::from_rgb(28, 10, 112),
                Color32::from_rgb(210, 200, 238),
            ),
        };
        let chips_clip = Rect::from_min_size(to_pos(chips_x, cy - 2.0), vec2(276.0 * ks, (chip_h + 4.0) * ks));
        let cp = p.with_clip_rect(chips_clip);
        let chips: Vec<(String, bool)> = if let Some(e) = entry {
            let badge = if e.instance.mod_count > 0 { "MODPACK" } else { "VANILLA" };
            let loader = format_loader(&e.instance);
            let mc = if e.instance.mc_version.is_empty() {
                "?".to_string()
            } else {
                e.instance.mc_version.clone()
            };
            vec![(badge.to_string(), true), (loader, false), (mc, false)]
        } else {
            vec![("Toca para elegir".to_string(), true)]
        };
        for (label, is_main) in chips {
            let fg = if is_main { chip_main_fg } else { chip_fg };
            let bg = if is_main { chip_main_bg } else { chip_bg };
            let galley = cp.layout_no_wrap(label, outfit_medium(10.3 * ks), fg);
            let w_stage = galley.size().x / ks + 20.0;
            let r = Rect::from_min_size(to_pos(cx, cy), vec2(w_stage * ks, chip_h * ks));
            cp.rect_filled(r, (chip_h * 0.5) * ks, bg);
            cp.galley(pos2(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5), galley, fg);
            cx += w_stage + 8.0;
        }

        let count_str = match self.mod_count_of(side) {
            Some(n) => n.to_string(),
            None if self.weighing && entry.is_some() => "…".to_string(),
            None => "–".to_string(),
        };
        paint_glow_text(
            &p,
            to_pos(count_x + 38.5, 62.5),
            Align2::CENTER_TOP,
            &count_str,
            outfit_bold(21.4 * ks),
            Color32::WHITE,
            Color32::from_rgba_unmultiplied(255, 255, 255, 50),
        );
        p.text(
            to_pos(count_x + 38.5, 87.5),
            Align2::CENTER_TOP,
            self.mode.unit(),
            outfit_medium(9.9 * ks),
            count_lbl_col,
        );
    }
}

pub(super) fn poly_to_screen(pts: &[[f32; 2]], origin: Pos2, ks: f32) -> Vec<Pos2> {
    pts.iter()
        .map(|[x, y]| pos2(origin.x + x * ks, origin.y + y * ks))
        .collect()
}

pub(crate) fn paint_textured_poly(
    p: &Painter,
    tex: egui::TextureId,
    bounds: Rect,
    uv: Rect,
    poly: &[Pos2],
    tint: Color32,
) {
    if poly.len() < 3 || !bounds.is_positive() {
        return;
    }
    let mut mesh = Mesh::with_texture(tex);
    let center = poly.iter().fold(Vec2::ZERO, |acc, &pt| acc + pt.to_vec2()) / poly.len() as f32;
    let map_uv = |pt: Pos2| {
        let fx = ((pt.x - bounds.left()) / bounds.width()).clamp(0.0, 1.0);
        let fy = ((pt.y - bounds.top()) / bounds.height()).clamp(0.0, 1.0);
        pos2(uv.left() + uv.width() * fx, uv.top() + uv.height() * fy)
    };
    let c_pos = center.to_pos2();
    mesh.vertices.push(egui::epaint::Vertex { pos: c_pos, uv: map_uv(c_pos), color: tint });
    for &pt in poly {
        mesh.vertices.push(egui::epaint::Vertex { pos: pt, uv: map_uv(pt), color: tint });
    }
    let n = poly.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

pub(super) fn paint_glow_text(
    p: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    glow: Color32,
) {
    let g_soft = Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), glow.a() / 2);
    for [dx, dy] in [[-1.5, 0.0], [1.5, 0.0], [0.0, -1.5], [0.0, 1.5]] {
        p.text(pos + vec2(dx, dy), align, text, font.clone(), g_soft);
    }
    p.text(pos, align, text, font, color);
}

pub(crate) fn rounded_rect_pts(r: Rect, tl: f32, tr: f32, br: f32, bl: f32) -> Vec<Pos2> {
    let hw = r.width() * 0.5;
    let hh = r.height() * 0.5;
    let max_r = hw.min(hh);
    let (tl, tr, br, bl) = (tl.min(max_r), tr.min(max_r), br.min(max_r), bl.min(max_r));
    let mut pts = Vec::with_capacity(36);
    let arc = |pts: &mut Vec<Pos2>, center: Pos2, rad: f32, a0: f32, a1: f32| {
        if rad <= 0.5 {
            pts.push(center);
            return;
        }
        let steps = (rad * 1.25).ceil().clamp(16.0, 48.0) as usize;
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push(pos2(center.x + rad * a.cos(), center.y + rad * a.sin()));
        }
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    arc(&mut pts, pos2(r.left() + tl, r.top() + tl), tl, PI, PI + FRAC_PI_2);
    arc(&mut pts, pos2(r.right() - tr, r.top() + tr), tr, -FRAC_PI_2, 0.0);
    arc(&mut pts, pos2(r.right() - br, r.bottom() - br), br, 0.0, FRAC_PI_2);
    arc(&mut pts, pos2(r.left() + bl, r.bottom() - bl), bl, FRAC_PI_2, PI);
    pts
}

pub(crate) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

pub(super) fn paint_v_gradient(p: &Painter, r: Rect, radius: f32, top: Color32, bot: Color32) {
    paint_v_gradient_corners(p, r, radius, radius, radius, radius, top, bot);
}

pub(crate) fn paint_v_gradient_corners(
    p: &Painter,
    r: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
    top: Color32,
    bot: Color32,
) {
    if !r.is_positive() {
        return;
    }
    let pts = rounded_rect_pts(r, tl, tr, br, bl);
    let mut mesh = Mesh::default();
    let c = r.center();
    let cc = lerp_color(top, bot, 0.5);
    mesh.colored_vertex(c, cc);
    for &pt in &pts {
        let fy = ((pt.y - r.top()) / r.height()).clamp(0.0, 1.0);
        mesh.colored_vertex(pt, lerp_color(top, bot, fy));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

pub(crate) fn paint_h_gradient_corners(
    p: &Painter,
    r: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
    left: Color32,
    right: Color32,
) {
    if !r.is_positive() {
        return;
    }
    let pts = rounded_rect_pts(r, tl, tr, br, bl);
    let mut mesh = Mesh::default();
    let c = r.center();
    let cc = lerp_color(left, right, 0.5);
    mesh.colored_vertex(c, cc);
    for &pt in &pts {
        let fx = ((pt.x - r.left()) / r.width()).clamp(0.0, 1.0);
        mesh.colored_vertex(pt, lerp_color(left, right, fx));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

#[derive(Clone, Copy)]
pub(super) enum TopGlowMode {
    Default,
    Mirrored,
    Smooth,
}

fn subdivided_rounded_rect_pts(r: Rect, tl: f32, tr: f32, br: f32, bl: f32, edge_subs: usize) -> Vec<Pos2> {
    let corners = rounded_rect_pts(r, tl, tr, br, bl);
    let mut out = Vec::with_capacity(corners.len() + 4 * edge_subs);
    for i in 0..corners.len() {
        let a = corners[i];
        let b = corners[(i + 1) % corners.len()];
        out.push(a);
        if a.distance(b) > 4.0 {
            for s in 1..edge_subs {
                out.push(a.lerp(b, s as f32 / edge_subs as f32));
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_top_radial_glow(
    p: &Painter,
    r: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
    tint: Color32,
    max_alpha: u8,
    mode: TopGlowMode,
) {
    if !r.is_positive() || max_alpha == 0 {
        return;
    }
    let cx = r.center().x;
    let cy = r.top();
    let glow_c = pos2(cx, cy);
    let rx = (r.width() * 0.72).max(1.0);
    let ry = (r.height() * 0.42).max(1.0);
    let glow_at = |pt: Pos2| -> Color32 {
        let d = ((pt.x - cx) / rx).hypot((pt.y - cy) / ry);
        let a = if d < 0.48 {
            1.0 - (1.0 - 0.36) * (d / 0.48)
        } else if d < 1.0 {
            0.36 * (1.0 - (d - 0.48) / 0.52)
        } else {
            0.0
        };
        Color32::from_rgba_unmultiplied(
            tint.r(),
            tint.g(),
            tint.b(),
            (f32::from(max_alpha) * a).round() as u8,
        )
    };
    let perim = match mode {
        TopGlowMode::Smooth => subdivided_rounded_rect_pts(r, tl, tr, br, bl, 16),
        TopGlowMode::Default | TopGlowMode::Mirrored => rounded_rect_pts(r, tl, tr, br, bl),
    };
    let n = perim.len() as u32;
    if n < 3 {
        return;
    }
    let rings: &[f32] = match mode {
        TopGlowMode::Smooth => &[0.14, 0.28, 0.44, 0.62, 0.80, 1.0],
        TopGlowMode::Default | TopGlowMode::Mirrored => &[0.48, 1.0],
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(glow_c, glow_at(glow_c));
    for &f in rings {
        for &pt in &perim {
            let v = glow_c.lerp(pt, f);
            mesh.colored_vertex(v, glow_at(v));
        }
    }
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.add_triangle(0, 1 + i, 1 + next);
        let flip = match mode {
            TopGlowMode::Default => false,
            TopGlowMode::Mirrored => true,
            TopGlowMode::Smooth => (perim[i as usize].x + perim[next as usize].x) * 0.5 < cx,
        };
        for r_idx in 0..(rings.len() as u32 - 1) {
            let i0 = 1 + r_idx * n + i;
            let i1 = 1 + r_idx * n + next;
            let o0 = 1 + (r_idx + 1) * n + i;
            let o1 = 1 + (r_idx + 1) * n + next;
            if flip {
                mesh.add_triangle(i0, o0, i1);
                mesh.add_triangle(i1, o0, o1);
            } else {
                mesh.add_triangle(i0, o0, o1);
                mesh.add_triangle(i0, o1, i1);
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

pub(super) fn paint_h_fade_line(p: &Painter, a: Pos2, b: Pos2, width: f32, col: Color32) {
    let segs = 12;
    for i in 0..segs {
        let t0 = i as f32 / segs as f32;
        let t1 = (i + 1) as f32 / segs as f32;
        let tm = (t0 + t1) * 0.5;
        let env = (tm / 0.15).min((1.0 - tm) / 0.15).clamp(0.0, 1.0);
        let c = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (col.a() as f32 * env) as u8);
        let p0 = pos2(a.x + (b.x - a.x) * t0, a.y + (b.y - a.y) * t0);
        let p1 = pos2(a.x + (b.x - a.x) * t1, a.y + (b.y - a.y) * t1);
        p.line_segment([p0, p1], Stroke::new(width, c));
    }
}

pub(super) fn paint_v_fade_line(p: &Painter, a: Pos2, b: Pos2, width: f32, col: Color32) {
    let segs = 8;
    for i in 0..segs {
        let t0 = i as f32 / segs as f32;
        let t1 = (i + 1) as f32 / segs as f32;
        let tm = (t0 + t1) * 0.5;
        let env = (1.0 - (tm * 2.0 - 1.0).abs()).clamp(0.0, 1.0);
        let c = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (col.a() as f32 * env) as u8);
        let p0 = pos2(a.x + (b.x - a.x) * t0, a.y + (b.y - a.y) * t0);
        let p1 = pos2(a.x + (b.x - a.x) * t1, a.y + (b.y - a.y) * t1);
        p.line_segment([p0, p1], Stroke::new(width, c));
    }
}
