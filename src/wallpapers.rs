use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use rand::Rng as _;
use winit::{dpi::PhysicalPosition, window::Window};

#[path = "dock/wall_glyphs.rs"]
#[rustfmt::skip]
mod glyphs;

use crate::{
    crt::Tube,
    gpu::Params,
    titlebar::{ICON_EASE, Transition},
    wallpaper_camera::{PARALLAX_MIN_ZOOM, WallpaperCamera},
};

pub const ROWS: usize = 30;
pub const POSTER_CACHE: usize = 45;
pub const FAN_CACHE: usize = skwd::radial::SLOTS;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PosterKey([u8; 24]);

impl PosterKey {
    pub const EMPTY: Self = Self([0; 24]);

    fn new(id: &str) -> Self {
        match id.as_bytes().try_into() {
            Ok(bytes) if id.bytes().all(|b| b.is_ascii_hexdigit()) => Self(bytes),
            _ => Self::EMPTY,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        (self.0[0] != 0).then(|| std::str::from_utf8(&self.0).unwrap())
    }
}

pub const ACTIVE_LINE: usize = ROWS;
pub const SEARCH_LINE: usize = ROWS + 1;
pub const STATUS_LINE: usize = ROWS + 2;
pub const SORT_LINE: usize = ROWS + 3;
pub const DETAIL_LINE: usize = ROWS + 4;
const DETAIL_COUNT: usize = 8;
const SECOND_TITLE: usize = DETAIL_LINE + DETAIL_COUNT + 1;
const AUDIO_LINE: usize = SECOND_TITLE + ROWS;
const TRANSITION_LINE: usize = AUDIO_LINE + 1;
const FILTER_LINES: usize = TRANSITION_LINE + 1;
const BUSCAR_LINE: usize = FILTER_LINES + 10;
const PLACEHOLDER_LINE: usize = BUSCAR_LINE + 1;
const PAG_LINE: usize = PLACEHOLDER_LINE + 1;
const CARD_BADGE_LINE: usize = PAG_LINE + 1;
const BARS_LINE: usize = CARD_BADGE_LINE + 1;
const VIEW_LINE: usize = BARS_LINE + 1;
const SKWD_MODES_LINE: usize = VIEW_LINE + 1;
const SKWD_SHAPES_LINE: usize = SKWD_MODES_LINE + 7;
const SKWD_FILTERS_LINE: usize = SKWD_SHAPES_LINE + 4;
const SKWD_SEARCH_LINE: usize = SKWD_FILTERS_LINE + 4;
const SKWD_TITLE_LINE: usize = SKWD_SEARCH_LINE + 1;
const SKWD_HINT_LINE: usize = SKWD_TITLE_LINE + 1;
const SKWD_EXIT_LINE: usize = SKWD_HINT_LINE + 1;
const SKWD_GEOMETRIC_LINE: usize = SKWD_EXIT_LINE + 1;
const SKWD_WALL_LINE: usize = SKWD_GEOMETRIC_LINE + 5;
const SKWD_BADGE_LINE: usize = SKWD_WALL_LINE + 6;
const SKWD_BAR_LINE: usize = SKWD_BADGE_LINE + 3;
const SKWD_SOURCE_LINE: usize = SKWD_BAR_LINE + 9;
const SKWD_EDIT_LINE: usize = SKWD_SOURCE_LINE + 4;
const SKWD_SIZE_LINE: usize = SKWD_EDIT_LINE + 2;
const SKWD_SLICE_LINE: usize = SKWD_SIZE_LINE + 2;
const SKWD_RADIAL_LINE: usize = SKWD_SLICE_LINE + 2;
const SKWD_RADIAL_VIEWS: usize = SKWD_RADIAL_LINE + 1;
const SKWD_RADIAL_BACK: usize = SKWD_RADIAL_VIEWS + 1;
pub const LINES: usize = SKWD_RADIAL_BACK + 1;
pub const SKWD_BAR_CELLS: usize = skwd::BAR_CELLS + 1;
pub const SKWD_CARDS: usize = skwd::CARDS;
pub const SKWD_RADIAL_MODE: u32 = skwd::Mode::Radial as u32 + 1;
/// Wallpaper change effect, chosen in the window's settings.
const TRANSITIONS: [&str; 3] = ["Contagio", "Fundido", "Ninguna"];
pub const TRANSITION_FADE: usize = 1;
pub const TRANSITION_NONE: usize = 2;
const WIDTH: f32 = 1260.0;
const TOP: f32 = 179.0;
const CARD_W: f32 = 232.0;
const CARD_H: f32 = 160.0;
const X_STEP: f32 = 245.0;
const Y_STEP: f32 = 173.0;
const SCROLL_X: std::ops::Range<f32> = 1234.0..1258.0;
mod skwd;
const SOURCE_FILTERS: [(f32, f32); 4] = [
    (20.0, 100.0),
    (128.0, 226.0),
    (362.0, 136.0),
    (506.0, 133.0),
];
const TAB_X: [f32; 5] = [20.0, 221.0, 401.0, 525.0, 714.0];
const INTERVALS: [u64; 7] = [15, 30, 60, 180, 300, 600, 1800];
const ONLINE_ITEM: usize = 1_000_000;
const STEAM_TAGS: [&str; 10] = [
    "",
    "minecraft",
    "Anime",
    "Landscape",
    "Pixel art",
    "Cyberpunk",
    "Relaxing",
    "Fantasy",
    "Sci-Fi",
    "Game",
];
const STEAM_FILTER_LABELS: [&str; 10] = [
    "Todos",
    "Minecraft",
    "Anime",
    "Paisajes",
    "Pixel Art",
    "Cyberpunk",
    "Lofi / Relax",
    "Fantasía",
    "Sci-Fi",
    "Juegos",
];
const MOTION_FILTER_LABELS: [&str; 10] = [
    "Minecraft",
    "Anime",
    "Naturaleza",
    "Cyberpunk",
    "Espacio",
    "Pixel Art",
    "Fantasía",
    "Juegos",
    "Lofi / Relax",
    "Atardecer",
];

#[derive(Clone, Copy, PartialEq)]
pub enum Hit {
    Outside,
    Inside,
    Header,
    Close,
    Settings,
    Audio,
    AudioBars,
    Transition,
    ViewMode,
    SkwdMode(usize),
    SkwdRadialViews,
    SkwdRadialBack,
    SkwdShape(usize),
    SkwdVariant(usize),
    SkwdSize(i8),
    SkwdTool(skwd::Tool),
    SkwdCard(usize),
    SkwdFan(isize),
    Dim,
    Tab(usize),
    Search,
    Online,
    Local,
    Submit,
    Filter(usize),
    Sort,
    Page(bool),
    Import,
    Link,
    Folder,
    Refresh,
    Scrollbar(bool),
    Details(usize),
    CloseDetails,
    Property(usize, bool),
    PropertyPage(bool),
    ApplyProperties,
    ResetProperties,
    Apply(usize),
    Remove(usize),
    Power,
    Interval,
    AddCurrent,
    Clear,
}

pub enum Action {
    None,
    Apply(usize),
    Open(String),
    Audio,
}

#[derive(Clone, Debug)]
pub struct ContextInfo {
    pub index: usize,
    pub local_index: Option<usize>,
    pub name: String,
    pub in_list: bool,
    pub has_config: bool,
    pub steam_url: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DetailsView {
    pub index: usize,
    pub title: String,
    pub id: String,
    pub loading: bool,
    pub rows: Vec<Value>,
    pub rect: [f32; 4],
}

struct Details {
    index: usize,
    serial: Option<u64>,
    refresh_serial: Option<u64>,
    page: usize,
    rows: Vec<Value>,
}

fn value_label(row: &Value) -> String {
    let val = &row["value"];
    match field(row, "type") {
        "bool" => if val == true { "Sí" } else { "No" }.to_string(),
        "slider" => val
            .as_f64()
            .map(|num| {
                let s = format!("{num:.2}");
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            })
            .unwrap_or_default(),
        "combo" => row["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["value"] == *val)
            .map(|opt| field(opt, "label"))
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

struct Item {
    name: Box<str>,
    scene: bool,
    has_controls: bool,
    kind: Box<str>,
    source: Box<str>,
    id: Box<str>,
    poster: PosterKey,
    fan_preview: PosterKey,
    clip: PosterKey,
    tags: Box<str>,
    url: Box<str>,
    resolution: Box<str>,
    aspect: f32,
    size: u32,
    modified: u64,
    can_play: bool,
    animated: bool,
    in_list: bool,
}

fn field<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_default()
}

impl Item {
    fn new(row: &Value) -> Self {
        let kind = field(row, "kind");
        Self {
            name: field(row, "name").into(),
            scene: kind == "scene" && row["playable"].as_bool().unwrap_or(true),
            has_controls: row["has_controls"].as_bool().unwrap_or(false),
            kind: kind.into(),
            source: field(row, "source").into(),
            id: field(row, "id").into(),
            poster: PosterKey::new(field(row, "poster")),
            fan_preview: PosterKey::new(row["fan_preview"].as_str().unwrap_or_else(|| field(row, "poster"))),
            clip: PosterKey::new(row["clip"].as_str().unwrap_or_else(|| field(row, "poster"))),
            tags: row["tags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
                .into(),
            url: field(row, "url").into(),
            resolution: field(row, "resolution").into(),
            aspect: match (row["width"].as_u64(), row["height"].as_u64()) {
                (Some(w), Some(h)) if w > 0 && h > 0 => w as f32 / h as f32,
                _ => 0.0,
            },
            // Store tenths of a MiB; zero means the catalog has no size to show.
            size: row["size_bytes"].as_u64().map_or(0, |bytes| {
                ((bytes as f64 * (10.0 / 1048576.0)).round() as u32).saturating_add(1)
            }),
            modified: row["modified"].as_u64().unwrap_or(0),
            can_play: matches!(kind, "scene" | "video" | "image" | "web")
                && row["playable"].as_bool().unwrap_or(true),
            animated: row["animated"].as_bool().unwrap_or(matches!(kind, "scene" | "video" | "web")),
            in_list: false,
        }
    }

    fn origin(&self) -> u32 {
        match &*self.source {
            "steam" => 1,
            "motion" => 2,
            "imported" => 3,
            _ => 0,
        }
    }
}

const HOVER_SECONDS: f32 = 0.19;

struct SteamWatch {
    id: Box<str>,
    started: Instant,
    next_check: Instant,
}

pub struct Wallpapers {
    items: Vec<Item>,
    remote: Vec<Item>,
    folder: Option<PathBuf>,
    cache: Option<PathBuf>,
    prefs: Option<PathBuf>,
    prefs_loaded: bool,
    serial: u64,
    library_job: Option<u64>,
    library_stamp: Option<std::time::SystemTime>,
    online_job: Option<u64>,
    action_job: Option<u64>,
    details: Option<Details>,
    dirty: bool,
    next_poll: Instant,
    next_poster_poll: Instant,
    poster_keys: [PosterKey; POSTER_CACHE],
    poster_request_fan: bool,
    poster_request_dirty: bool,
    status: Box<str>,
    pending_apply: Option<usize>,
    force_apply: bool,
    steam_watch: Option<SteamWatch>,
    steam_online: bool,
    filter: usize,
    sort: usize,
    page: usize,
    more: bool,
    next_tag: Box<str>,
    submitted: String,
    link: Option<String>,
    tab: usize,
    underline: Transition<2>,
    tube: Option<Tube>,
    reduced: bool,
    search: String,
    editing: bool,
    settings: bool,
    scroll: f32,
    scroll_target: f32,
    scroll_at: Instant,
    scroll_grab: Option<f32>,
    offset: [f32; 2],
    move_grab: Option<([f64; 2], [f32; 2])>,
    pub dim: f32,
    interval: usize,
    transition: usize,
    audio_bars: bool,
    skwd: Option<skwd::Mode>,
    skwd_last: skwd::Mode,
    skwd_style: skwd::Style,
    skwd_filter: usize,
    skwd_selected: usize,
    skwd_query: String,
    skwd_wheel: f32,
    skwd_source: usize,
    skwd_sources_open: bool,
    skwd_search_open: bool,
    skwd_sort_name: bool,
    skwd_list_only: bool,
    skwd_color: Option<usize>,
    skwd_colors: HashMap<PosterKey, usize>,
    skwd_color_job: Option<mpsc::Receiver<HashMap<PosterKey, usize>>>,
    skwd_motion_enabled: bool,
    skwd_motion: Option<skwd::Motion>,
    skwd_slices: skwd::Slices,
    skwd_radial: skwd::radial::Fan,
    skwd_radial_menu: bool,
    skwd_bar: skwd::Bar,
    skwd_edit_bar: bool,
    skwd_painted: Vec<(usize, skwd::Card)>,
    skwd_from: Vec<(usize, skwd::Card)>,
    skwd_painted_mode: skwd::Mode,
    skwd_from_mode: skwd::Mode,
    rotate_at: Option<Instant>,
    loop_keys: [PosterKey; 40],
    sent_loops: Option<([PosterKey; 40], bool)>,
    next_loop_frame: Option<Instant>,
    card_zoom: Vec<(usize, Transition<1>)>,
    phase_at: Instant,
}

impl Wallpapers {
    pub fn new(now: Instant) -> Self {
        Self {
            items: Vec::new(),
            remote: Vec::new(),
            folder: None,
            cache: None,
            prefs: None,
            prefs_loaded: false,
            serial: 0,
            library_job: None,
            library_stamp: None,
            online_job: None,
            action_job: None,
            details: None,
            dirty: false,
            next_poll: now,
            next_poster_poll: now,
            poster_keys: [PosterKey::EMPTY; POSTER_CACHE],
            poster_request_fan: false,
            poster_request_dirty: false,
            status: "".into(),
            pending_apply: None,
            force_apply: false,
            steam_watch: None,
            steam_online: false,
            filter: 0,
            sort: 0,
            page: 1,
            more: false,
            next_tag: "".into(),
            submitted: String::new(),
            link: None,
            tab: 0,
            underline: Transition::new([TAB_X[0], TAB_X[1] - TAB_X[0] - 8.0], now),
            tube: None,
            reduced: crate::titlebar::reduced_motion(),
            search: String::new(),
            editing: false,
            settings: false,
            scroll: 0.0,
            scroll_target: 0.0,
            scroll_at: now,
            scroll_grab: None,
            offset: [0.0, 0.0],
            move_grab: None,
            dim: 0.0,
            interval: 2,
            transition: Self::saved_transition(),
            audio_bars: true,
            skwd: None,
            skwd_last: skwd::Mode::Slices,
            skwd_style: skwd::Style { wall: 3, ..Default::default() },
            skwd_filter: 0,
            skwd_selected: 0,
            skwd_query: String::new(),
            skwd_wheel: 0.0,
            skwd_source: 0,
            skwd_sources_open: false,
            skwd_search_open: false,
            skwd_sort_name: false,
            skwd_list_only: false,
            skwd_color: None,
            skwd_colors: HashMap::new(),
            skwd_color_job: None,
            skwd_motion_enabled: true,
            skwd_motion: None,
            skwd_slices: skwd::Slices::new(now),
            skwd_radial: skwd::radial::Fan::new(now),
            skwd_radial_menu: false,
            skwd_bar: skwd::Bar::default(),
            skwd_edit_bar: false,
            skwd_painted: Vec::new(),
            skwd_from: Vec::new(),
            skwd_painted_mode: skwd::Mode::Slices,
            skwd_from_mode: skwd::Mode::Slices,
            rotate_at: None,
            loop_keys: [PosterKey::EMPTY; 40],
            sent_loops: None,
            next_loop_frame: None,
            card_zoom: Vec::new(),
            phase_at: now,
        }
    }

    pub fn ensure_catalog(&mut self, folder: Option<&Path>) {
        if self.folder.is_none() {
            self.folder = folder.map(Path::to_owned);
        }
        if self.cache.is_none() {
            self.cache = std::env::var_os("IKA_WALLPAPER_CACHE")
                .map(|dir| PathBuf::from(dir).join("posters-hd"));
        }
        if self.prefs.is_none() {
            self.prefs = std::env::var_os("IKA_WALLPAPER_PREFS").map(PathBuf::from);
        }
        if self.items.is_empty() {
            self.reload_library();
        }
    }

    pub fn open(&mut self, folder: Option<&Path>, active: &str, now: Instant) -> crate::Result<()> {
        if !self.prefs_loaded {
            self.ensure_catalog(folder);
            self.reload_library();
            self.prefs_loaded = true;
            if let Some(prefs) = self.prefs.as_deref().and_then(Self::read_json) {
                self.interval =
                    (prefs["interval"].as_u64().unwrap_or(2) as usize).min(INTERVALS.len() - 1);
                self.transition =
                    (prefs["transition"].as_u64().unwrap_or(0) as usize).min(TRANSITIONS.len() - 1);
                if let Some(ids) = prefs["list"].as_array() {
                    for item in &mut self.items {
                        item.in_list =
                            item.can_play && ids.iter().any(|id| id.as_str() == Some(&item.id));
                    }
                }
                if prefs["enabled"].as_bool() == Some(true) && self.items.iter().any(|i| i.in_list)
                {
                    self.rotate_at = Some(now + self.interval());
                }
            }
            if self.items.is_empty() {
                self.items.push(Item::new(&json!({"name": active})));
            }
        } else {
            self.reload_library();
        }
        if self.online() && self.remote.is_empty() && self.online_job.is_none() {
            self.query();
        }
        self.offset = [0.0, 0.0];
        self.move_grab = None;
        self.tube = Some(Tube::new(self.reduced));
        Ok(())
    }

    /// Read at startup too: the first wallpaper change can happen before the
    /// window has ever been opened.
    fn saved_transition() -> usize {
        std::env::var_os("IKA_WALLPAPER_PREFS")
            .and_then(|path| Self::read_json(Path::new(&path)))
            .and_then(|prefs| prefs["transition"].as_u64())
            .map_or(0, |n| (n as usize).min(TRANSITIONS.len() - 1))
    }

    pub fn transition(&self) -> usize {
        self.transition
    }

    pub fn audio_bars(&self) -> bool {
        self.audio_bars
    }

    pub fn in_skwd(&self) -> bool {
        self.skwd.is_some()
    }

    pub fn skwd_step(&mut self, step: i32) {
        let total = self.filtered("").count();
        if self.skwd == Some(skwd::Mode::Radial) {
            self.skwd_fan_step(step as isize, total, Instant::now());
            return;
        }
        let next = self.skwd_selected.saturating_add_signed(step as isize).min(total.saturating_sub(1));
        self.skwd_select(next, step.signum() as f32);
    }

    fn skwd_fan_step(&mut self, step: isize, total: usize, now: Instant) {
        if total > 1 && step != 0 {
            let selected = self.skwd_selected.min(total - 1);
            self.skwd_selected = skwd::radial::ordinal(selected, step, total).unwrap();
            if self.skwd_fx_on() {
                self.skwd_radial.travel(step, now);
            } else {
                self.skwd_radial.reset(now);
            }
        }
    }

    fn skwd_select(&mut self, next: usize, direction: f32) {
        if next != self.skwd_selected {
            if self.skwd == Some(skwd::Mode::Slices) {
                self.skwd_motion = None;
                self.skwd_from.clear();
                let now = Instant::now();
                if self.skwd_fx_on() {
                    self.skwd_slices.select(next, self.skwd_style.slice_wobble, now);
                } else {
                    self.skwd_slices.reset(next, now);
                }
            } else {
                self.skwd_retarget(skwd::Movement::Travel(direction));
            }
            self.skwd_selected = next;
        }
    }

    fn skwd_retarget(&mut self, movement: skwd::Movement) {
        if self.skwd_fx_on() && let Some(mode) = self.skwd {
            if matches!(movement, skwd::Movement::Travel(_) | skwd::Movement::Layout | skwd::Movement::Filter) {
                self.skwd_from.clone_from(&self.skwd_painted);
                self.skwd_from_mode = self.skwd_painted_mode;
            } else {
                self.skwd_from.clear();
            }
            self.skwd_motion = Some(skwd::Motion::new(Instant::now(), mode, movement));
        }
    }

    fn skwd_fx_on(&self) -> bool {
        self.skwd_motion_enabled && !self.reduced
    }

    fn skwd_refilter(&mut self) {
        self.skwd_selected = 0;
        self.skwd_slices.reset(0, Instant::now());
        self.skwd_radial.reset(Instant::now());
        if self.skwd != Some(skwd::Mode::Radial) {
            self.skwd_retarget(skwd::Movement::Filter);
        }
    }

    fn skwd_set_mode(&mut self, mode: skwd::Mode, now: Instant) {
        self.skwd_radial_menu = false;
        if self.skwd == Some(mode) { return; }
        if self.in_fan() { self.stop_fan_requests(); }
        self.skwd_last = mode;
        self.skwd = Some(mode);
        self.skwd_wheel = 0.0;
        if mode == skwd::Mode::Slices {
            self.skwd_selected = 0;
            self.skwd_slices.reset(0, now);
        }
        if mode == skwd::Mode::Radial {
            self.skwd_sources_open = false;
            self.skwd_search_open = false;
            self.skwd_edit_bar = false;
            self.editing = false;
            self.skwd_radial.reset(now);
            self.skwd_motion = None;
            self.skwd_from.clear();
        } else {
            self.skwd_retarget(if mode == skwd::Mode::Slices { skwd::Movement::Reveal } else { skwd::Movement::Layout });
        }
    }

    pub fn skwd_cycle_mode(&mut self, step: i32) {
        let Some(mode) = self.skwd else { return };
        let next = (mode.index() as i32 + step).rem_euclid(skwd::Mode::ALL.len() as i32) as usize;
        self.skwd_set_mode(skwd::Mode::ALL[next], Instant::now());
    }

    pub fn skwd_cycle_shape(&mut self) {
        if self.skwd == Some(skwd::Mode::Geometric) {
            self.skwd_style.shape = (self.skwd_style.shape + 1) % skwd::SHAPES.len();
            self.skwd_retarget(skwd::Movement::Filter);
        }
    }

    pub fn skwd_cycle_variant(&mut self) {
        if let Some(mode) = self.skwd && !mode.variants().is_empty() {
            self.skwd_variant((self.skwd_style.variant(mode) + 1) % mode.variants().len());
        }
    }

    fn skwd_variant(&mut self, variant: usize) {
        if self.skwd.is_some_and(|mode| self.skwd_style.variant(mode) == variant) { return; }
        match self.skwd {
            Some(skwd::Mode::Slices) => {
                self.skwd_style.slice_wobble = variant != 0;
                self.skwd_slices.reset(self.skwd_selected, Instant::now());
            }
            Some(skwd::Mode::Geometric) => self.skwd_style.geometric = variant,
            Some(skwd::Mode::Wall) => self.skwd_style.wall = variant,
            _ => {}
        }
        self.skwd_retarget(skwd::Movement::Layout);
    }

    fn skwd_read_colors(&mut self) {
        if self.skwd_color_job.is_some() { return; }
        let Some(cache) = self.cache.clone() else { return };
        let keys: Vec<_> = self.items.iter().map(|item| item.poster)
            .filter(|key| key.as_str().is_some() && !self.skwd_colors.contains_key(key)).collect();
        if keys.is_empty() { return; }
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new().name("skwd-colors".into()).spawn(move || {
            let mut found = HashMap::new();
            for key in keys {
                if let Ok(image) = image::open(cache.join(format!("{}.png", key.as_str().unwrap()))) {
                    let rgb = image.into_rgb8();
                    let mut votes = [0.0; 13];
                    // The poster footer contains the formatted title, not art.
                    let art_rows = rgb.height() * 8 / 9;
                    for y in (0..art_rows).step_by(6) {
                        for x in (0..rgb.width()).step_by(6) {
                            let [r,g,b] = rgb.get_pixel(x, y).0.map(f32::from);
                            let max = r.max(g).max(b);
                            let span = max - r.min(g).min(b);
                            if span < 22.0 {
                                votes[12] += 0.16;
                            } else {
                                let hue = if max == r { (g-b)/span }
                                    else if max == g { (b-r)/span + 2.0 }
                                    else { (r-g)/span + 4.0 };
                                let bin = ((hue * 2.0).round() as i32).rem_euclid(12) as usize;
                                votes[bin] += (span / 255.0).sqrt();
                            }
                        }
                    }
                    if let Some(index) = (0..13).max_by(|&a,&b| votes[a].total_cmp(&votes[b])) {
                        found.insert(key, index);
                    }
                }
            }
            let _ = tx.send(found);
        }).is_ok() {
            self.skwd_color_job = Some(rx);
        }
    }

    fn skwd_tool(&mut self, tool: skwd::Tool) {
        use skwd::Tool::*;
        if tool != Sources { self.skwd_sources_open = false; }
        match tool {
            Type(i) if i != self.skwd_filter => { self.skwd_filter = i; self.skwd_refilter(); }
            Type(_) => {}
            Forms => {
                if self.skwd == Some(skwd::Mode::Geometric) { self.skwd_cycle_shape(); }
                else {
                    self.skwd_last = skwd::Mode::Geometric;
                    self.skwd = Some(self.skwd_last);
                    self.skwd_retarget(skwd::Movement::Layout);
                }
            }
            Sources => self.skwd_sources_open = !self.skwd_sources_open,
            Source(i) if i != self.skwd_source => { self.skwd_source = i; self.skwd_refilter(); }
            Source(_) => {}
            Sort => { self.skwd_sort_name = !self.skwd_sort_name; self.skwd_refilter(); }
            Random => {
                let total = self.filtered("").count();
                if total > 1 {
                    let step = rand::thread_rng().gen_range(1..total);
                    if self.skwd == Some(skwd::Mode::Radial) {
                        self.skwd_fan_step(step as isize, total, Instant::now());
                    } else {
                        self.skwd_select((self.skwd_selected + step) % total, 1.0);
                    }
                }
            }
            List => { self.skwd_list_only = !self.skwd_list_only; self.skwd_refilter(); }
            Color(i) => {
                self.skwd_color = (self.skwd_color != Some(i)).then_some(i);
                if self.skwd_color.is_some() { self.skwd_read_colors(); }
                self.skwd_refilter();
            }
            Search => { self.skwd_search_open = true; self.editing = true; }
            Clear => {
                self.skwd_filter = 0;
                self.skwd_source = 0;
                self.skwd_color = None;
                self.skwd_list_only = false;
                self.skwd_search_open = false;
                self.skwd_query.clear();
                self.skwd_refilter();
            }
            Motion => {
                self.skwd_motion_enabled = !self.skwd_motion_enabled;
                if !self.skwd_motion_enabled {
                    self.skwd_motion = None;
                    self.skwd_from.clear();
                    self.skwd_slices.reset(self.skwd_selected, Instant::now());
                    self.skwd_radial.reset(Instant::now());
                    self.skwd_bar.snap();
                }
                else if self.skwd != Some(skwd::Mode::Radial) { self.skwd_retarget(skwd::Movement::Reveal); }
            }
            Edit => self.skwd_edit_bar = !self.skwd_edit_bar,
            Exit => self.leave_skwd(),
        }
    }

    pub fn skwd_apply(&self) -> Option<usize> {
        self.skwd?;
        self.filtered("").nth(self.skwd_selected).map(|(index, _)| index)
    }

    pub fn leave_skwd(&mut self) {
        if self.in_fan() { self.stop_fan_requests(); }
        self.skwd_radial_menu = false;
        self.skwd = None;
        self.skwd_motion = None;
        self.skwd_painted.clear();
        self.skwd_from.clear();
        self.skwd_slices.reset(0, Instant::now());
        self.skwd_edit_bar = false;
        self.skwd_bar.finish(false);
        self.skwd_bar.snap();
        self.skwd_sources_open = false;
        self.editing = false;
        self.card_zoom.clear();
    }

    pub fn skwd_back(&mut self) {
        if self.skwd_radial_menu {
            self.skwd_radial_menu = false;
        } else {
            self.leave_skwd();
        }
    }

    fn read_json(path: &Path) -> Option<Value> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    fn reload_library(&mut self) {
        let Some(path) = self.folder.as_ref().map(|f| f.join("library.json")) else { return };
        let stamp = path.metadata().and_then(|metadata| metadata.modified()).ok();
        let Some(data) = Self::read_json(&path) else { return };
        let Some(rows) = data.as_array() else { return };
        self.library_stamp = stamp;
        let old = std::mem::take(&mut self.items);
        self.items = rows.iter().map(Item::new).collect();
        // The bridge only appends entries and keeps existing indices stable.
        for (item, previous) in self.items.iter_mut().zip(old) {
            item.in_list = previous.in_list && item.can_play;
        }
    }

    fn save_prefs(&self) {
        let Some(path) = &self.prefs else { return };
        let list = self
            .items
            .iter()
            .filter(|i| i.in_list)
            .map(|i| &*i.id)
            .collect::<Vec<_>>();
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let data = json!({
            "interval": self.interval,
            "enabled": self.rotate_at.is_some(),
            "list": list,
            "transition": self.transition,
        });
        if std::fs::write(&tmp, data.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    fn request(&mut self, channel: &str, mut data: Value) -> Option<u64> {
        let folder = self.folder.as_ref()?;
        self.serial += 1;
        data["serial"] = json!(self.serial);
        let tmp = folder.join(format!("{channel}.tmp"));
        if std::fs::write(&tmp, data.to_string())
            .and_then(|_| std::fs::rename(tmp, folder.join(format!("{channel}.request"))))
            .is_ok()
        {
            Some(self.serial)
        } else {
            self.status = "No se pudo contactar al puente".into();
            None
        }
    }

    fn online(&self) -> bool {
        self.tab == 2 || (self.tab == 1 && self.steam_online)
    }

    fn query(&mut self) {
        self.reset_scroll();
        self.more = false;
        self.remote.clear();
        if self.folder.is_none() {
            self.status = "Abre el launcher desde ika-bridge.exe".into();
            return;
        }
        self.status = "Cargando catálogo…".into();
        self.online_job = self.request(
            "online",
            json!({
                "source": if self.tab == 2 { "motion" } else { "steam" },
                "q": self.submitted, "tag": self.filter, "page": self.page, "sort": self.sort,
                "next_tag": &*self.next_tag
            }),
        );
    }

    pub fn submit(&mut self) {
        self.editing = false;
        if let Some(url) = self.link.take() {
            if !url.is_empty() && self.action_job.is_none() {
                self.status = "Descargando enlace…".into();
                self.action_job = self.request("action", json!({"kind": "url", "url": url.trim()}));
            }
        } else if self.online() {
            self.submitted.clone_from(&self.search);
            self.page = 1;
            self.next_tag = "".into();
            self.query();
        }
    }

    pub fn poll(&mut self, now: Instant, idle: bool) -> Option<(usize, bool)> {
        if now < self.next_poll
            || (!self.visible()
                && self.action_job.is_none()
                && self.pending_apply.is_none()
                && self.steam_watch.is_none())
        {
            return None;
        }
        self.next_poll = now + Duration::from_millis(120);
        if let Some(job) = &self.skwd_color_job {
            match job.try_recv() {
                Ok(colors) => {
                    self.skwd_color_job = None;
                    self.skwd_colors.extend(colors);
                    if self.skwd_color.is_some() { self.skwd_refilter(); }
                    self.dirty = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.skwd_color_job = None;
                    self.dirty = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut reload = false;
        let mut refresh_library = false;
        if let Some(watch) = &mut self.steam_watch {
            if now.saturating_duration_since(watch.started) > Duration::from_secs(300) {
                self.steam_watch = None;
            } else if now >= watch.next_check && self.library_job.is_none() {
                watch.next_check = now + Duration::from_secs(2);
                refresh_library = true;
            }
        }
        if let Some(folder) = &self.folder {
            // The initial scan can finish after Wallpapers has already opened.
            if self.visible()
                && let Ok(stamp) = folder.join("library.json").metadata().and_then(|meta| meta.modified())
                && self.library_stamp != Some(stamp)
            {
                reload = true;
                self.dirty = true;
            }
            if let Some(details) = &mut self.details
                && let Some(id) = details.serial.or(details.refresh_serial)
                && let Some(data) = Self::read_json(&folder.join("properties.json"))
                && data["serial"].as_u64() == Some(id)
            {
                let was_initial = details.serial.is_some();
                details.serial = None;
                self.status = field(&data, "error").into();
                if let Some(rows) = data["rows"].as_array()
                    && (was_initial || details.rows != *rows)
                {
                    details.rows.clone_from(rows);
                    self.dirty = true;
                    if data["apply"].as_bool() == Some(true) {
                        self.pending_apply = Some(details.index);
                        self.force_apply = true;
                    }
                } else if was_initial {
                    self.dirty = true;
                }
            }
            if let Some(id) = self.online_job
                && let Some(data) = Self::read_json(&folder.join("online.json"))
                && data["serial"].as_u64() == Some(id)
            {
                self.online_job = None;
                self.dirty = true;
                self.more = data["more"].as_bool().unwrap_or(false);
                if let tag = field(&data, "next_tag")
                    && !tag.is_empty()
                {
                    self.next_tag = tag.into();
                }
                self.status = field(&data, "error").into();
                self.remote = data["rows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(Item::new)
                    .collect();
            }
            if let Some(id) = self.action_job
                && let Some(data) = Self::read_json(&folder.join("action.json"))
                && data["serial"].as_u64() == Some(id)
            {
                self.action_job = None;
                self.dirty = true;
                self.status = field(&data, "error").into();
                if let Some(index) = data["index"].as_u64() {
                    self.pending_apply = Some(index as usize);
                    self.force_apply = false;
                    reload = true;
                } else if data["deleted"].as_bool() == Some(true) {
                    refresh_library = true;
                }
            }
            if let Some(id) = self.library_job
                && let Some(data) = Self::read_json(&folder.join("library-ready.json"))
                && data["serial"].as_u64() == Some(id)
            {
                self.library_job = None;
                self.dirty = true;
                reload = true;
            }
        }
        if refresh_library {
            self.library_job = self.request("library", json!({}));
        }
        if reload {
            self.reload_library();
        }
        if let Some(watch) = &self.steam_watch
            && let Some((index, local)) = self
                .items
                .iter()
                .enumerate()
                .find(|(_, local)| local.id.strip_prefix("we:") == Some(&*watch.id))
        {
            if local.can_play {
                self.steam_watch = None;
                self.status = "Fondo descargado y aplicado".into();
                self.pending_apply = Some(index);
                self.force_apply = false;
                self.dirty = true;
            } else {
                self.steam_watch = None;
                self.status = "Descargado (requiere W. Engine)".into();
                self.dirty = true;
            }
        }
        if idle {
            self.pending_apply
                .take()
                .map(|index| (index, std::mem::take(&mut self.force_apply)))
        } else {
            None
        }
    }

    pub fn visible(&self) -> bool {
        self.tube.is_some()
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn details_view(&self, window: &Window) -> Option<DetailsView> {
        let detail = self.details.as_ref()?;
        let item = self.items.get(detail.index)?;
        let id = item
            .id
            .strip_prefix("we:")
            .unwrap_or(&item.id)
            .to_string();
        Some(DetailsView {
            index: detail.index,
            title: item.name.to_string(),
            id,
            loading: detail.serial.is_some() && detail.rows.is_empty(),
            rows: detail.rows.clone(),
            rect: self.rect(window),
        })
    }

    pub fn close_details(&mut self) {
        if self.details.take().is_some() {
            self.dirty = true;
        }
    }

    pub fn set_detail_value(&mut self, row_index: usize, value: Value) {
        let Some(detail) = &mut self.details else { return };
        let Some(row) = detail.rows.get_mut(row_index) else { return };
        if row["value"] == value {
            return;
        }
        row["value"] = value;
        let values = detail
            .rows
            .iter()
            .filter(|r| !matches!(field(r, "type"), "group" | "text"))
            .map(|r| (field(r, "key").to_owned(), r["value"].clone()))
            .collect::<serde_json::Map<_, _>>();
        let index = detail.index;
        let serial = self.request("properties", json!({"index": index, "values": values}));
        if let Some(detail) = &mut self.details {
            detail.serial = serial;
            detail.refresh_serial = None;
        }
    }

    /// While a slider is dragged. The bridge sends it to the running engine
    /// without saving, reloading or answering; the release commits it with
    /// set_detail_value, so the row keeps its saved value until then.
    pub fn preview_detail_value(&mut self, row_index: usize, value: Value) {
        let Some(detail) = &self.details else { return };
        let Some(row) = detail.rows.get(row_index) else { return };
        let key = field(row, "key").to_owned();
        let mut values = detail
            .rows
            .iter()
            .filter(|r| !matches!(field(r, "type"), "group" | "text"))
            .map(|r| (field(r, "key").to_owned(), r["value"].clone()))
            .collect::<serde_json::Map<_, _>>();
        values.insert(key, value);
        let index = detail.index;
        self.request("properties", json!({"index": index, "values": values, "live": true}));
    }

    pub fn reset_details(&mut self) {
        let Some(detail) = &mut self.details else { return };
        for row in &mut detail.rows {
            if !matches!(field(row, "type"), "group" | "text") {
                row["value"] = row["default"].clone();
            }
        }
        let values = detail
            .rows
            .iter()
            .filter(|r| !matches!(field(r, "type"), "group" | "text"))
            .map(|r| (field(r, "key").to_owned(), r["value"].clone()))
            .collect::<serde_json::Map<_, _>>();
        let index = detail.index;
        let serial = self.request("properties", json!({"index": index, "values": values}));
        if let Some(detail) = &mut self.details {
            detail.serial = serial;
            detail.refresh_serial = None;
        }
    }

    pub fn item_id(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(|item| item.id.as_ref())
    }

    /// Reads cached poster or frame pixels `(bytes, is_bgra)` for `Tema según el fondo`.
    pub fn sample_poster_pixels(&mut self, index: usize) -> Option<(Vec<u8>, bool)> {
        let id = self.items.get(index)?.poster.as_str()?;
        let cache = self.cache.as_deref()?;
        let png = cache.join(format!("{id}.png"));
        if let Ok(img) = image::open(&png) {
            return Some((img.into_rgba8().into_raw(), false));
        }
        if let Some(frames_dir) = cache.parent().map(|p| p.join("frames-v1")) {
            let ikf = frames_dir.join(format!("{id}.ikf"));
            if let Ok(frame) = crate::frame_cache::CachedFrame::read(&ikf) {
                let bgra = frame.format == wgpu::TextureFormat::Bgra8Unorm;
                return Some((frame.pixels, bgra));
            }
        }
        self.request("thumbs", serde_json::json!({"posters": [id]}));
        None
    }

    pub fn covers(&self, window: &Window, pos: PhysicalPosition<f64>) -> bool {
        if !self.visible() {
            return false;
        }
        if self.in_skwd() {
            return self.skwd_canvas(window).point([pos.x as f32, pos.y as f32]).is_some();
        }
        let [l, t, s, h] = self.rect(window);
        let x = (pos.x as f32 - l) / s;
        let y = (pos.y as f32 - t) / s;
        (0.0..WIDTH).contains(&x) && (0.0..h).contains(&y)
    }
    pub fn scrolling(&self, now: Instant) -> bool {
        let _ = now;
        self.scroll_grab.is_some()
            || (!self.reduced && (self.scroll_target - self.scroll).abs() > 0.25)
    }

    pub fn fast_scrolling(&self) -> bool {
        self.scroll_grab.is_some()
            || (!self.reduced && (self.scroll_target - self.scroll).abs() > Y_STEP)
    }

    pub fn motion_animating(&self, now: Instant) -> bool {
        if self.in_skwd() {
            return self.skwd_motion.is_some()
                || (self.skwd == Some(skwd::Mode::Slices) && self.skwd_slices.animating())
                || (self.skwd == Some(skwd::Mode::Radial) && self.skwd_radial.animating())
                || self.skwd_bar.animating()
                || self.card_zoom.iter().any(|(_, zoom)| zoom.running(now, HOVER_SECONDS));
        }
        self.tube.as_ref().is_some_and(|tube| {
            tube.animating(now, 0.90)
                || self.scroll_grab.is_some()
                || (!self.reduced
                    && (self.underline.running(now, 0.32)
                        || (self.scroll_target - self.scroll).abs() > 0.25
                        || self.card_zoom.iter().any(|(_, zoom)| zoom.running(now, HOVER_SECONDS))))
        })
    }

    pub fn animating(&self, now: Instant) -> bool {
        if self.in_skwd() {
            return self.motion_animating(now);
        }
        self.tube.as_ref().is_some_and(|tube| {
            tube.animating(now, 0.90)
                || (!self.reduced
                    && (self.tab == 0
                        || self.underline.running(now, 0.32)
                        || (self.scroll_target - self.scroll).abs() > 0.25
                        || self.card_zoom.iter().any(|(_, zoom)| zoom.running(now, HOVER_SECONDS))))
        })
    }

    pub fn presented(&mut self, now: Instant) {
        if let Some(tube) = &mut self.tube {
            tube.presented(now);
        }
    }

    pub fn sync(&mut self, now: Instant) -> bool {
        if self.tube.as_ref().is_some_and(|tube| tube.finished(now) || (self.in_skwd() && tube.closing())) {
            self.leave_skwd();
            self.tube = None;
            self.remote = Vec::new();
            self.online_job = None;
            self.poster_keys.fill(PosterKey::EMPTY);
            self.loop_keys.fill(PosterKey::EMPTY);
            self.poster_request_dirty = false;
            self.offset = [0.0, 0.0];
            self.move_grab = None;
            return true;
        }
        false
    }

    pub fn close(&mut self, now: Instant) {
        // Skwd has no tube animation; sync removes it without painting a closing legacy panel.
        self.end_scroll();
        self.end_move();
        if let Some(tube) = &mut self.tube {
            tube.close(now);
        }
        self.editing = false;
        self.settings = false;
        self.link = None;
        self.details = None;
    }

    fn base_rect(window: &Window) -> ([f32; 4], f32, f32) {
        let s = window.inner_size();
        let (w, h) = (s.width as f32, s.height as f32);
        let limit = h - crate::dock::reserved_height(window);
        let scale = crate::ui_scale(window)
            .min(w / 1326.0)
            .min(limit / 540.0)
            .max(f32::EPSILON);
        let height = (h * 0.92 / scale).min(900.0).min(limit / scale);
        (
            [
                (w - WIDTH * scale) * 0.5,
                ((h - height * scale) * 0.5).min(limit - height * scale),
                scale,
                height,
            ],
            w,
            limit,
        )
    }

    fn clamp_offset(base: [f32; 4], w: f32, limit: f32, offset: [f32; 2]) -> [f32; 2] {
        let [base_x, base_y, scale, height] = base;
        let max_x = (w - WIDTH * scale).max(0.0);
        let max_y = (limit - height * scale).max(0.0);
        let x = (base_x + offset[0]).clamp(0.0, max_x);
        let y = (base_y + offset[1]).clamp(0.0, max_y);
        [x - base_x, y - base_y]
    }

    fn rect(&self, window: &Window) -> [f32; 4] {
        let (mut rect, w, limit) = Self::base_rect(window);
        let offset = Self::clamp_offset(rect, w, limit, self.offset);
        rect[0] += offset[0];
        rect[1] += offset[1];
        rect
    }

    fn skwd_canvas(&self, window: &Window) -> skwd::Canvas {
        let size = window.inner_size();
        if self.skwd == Some(skwd::Mode::Radial) {
            return skwd::Canvas::new([size.width as f32, size.height as f32], 0.0, 0.0);
        }
        skwd::Canvas::new(
            [size.width as f32, size.height as f32],
            116.0 * crate::ui_scale(window),
            crate::dock::reserved_height(window),
        )
    }

    fn skwd_hit(&self, mode: skwd::Mode, window: &Window, pos: PhysicalPosition<f64>, now: Instant) -> Hit {
        let canvas = self.skwd_canvas(window);
        let [width, height] = canvas.size;
        let Some([x, y]) = canvas.point([pos.x as f32, pos.y as f32]) else { return Hit::Inside };
        if mode == skwd::Mode::Radial {
            use skwd::radial::{Hub, hub_at, menu_at};
            if let Some(half) = hub_at(canvas.size, [x, y]) {
                return match half {
                    Hub::Views => Hit::SkwdRadialViews,
                    Hub::Back => Hit::SkwdRadialBack,
                };
            }
            if self.skwd_radial_menu {
                return menu_at(canvas.size, [x, y], skwd::Mode::ALL.len())
                    .map_or(Hit::Inside, Hit::SkwdMode);
            }
            return if self.filtered("").len() == 0 { Hit::Inside } else {
                self.skwd_radial.hit(canvas.size, [x, y]).map_or(Hit::Inside, Hit::SkwdFan)
            };
        }
        if let Some(tool) = skwd::tool_at(&self.skwd_bar, width, x, y, self.skwd_sources_open, self.skwd_search_open) {
            return Hit::SkwdTool(tool);
        }
        if (height - skwd::BAR_Y..height - skwd::BAR_Y + 38.0).contains(&y) {
            for i in 0..skwd::Mode::ALL.len() {
                let left = skwd::mode_left(width) + (skwd::MODE_W + skwd::MODE_GAP) * i as f32;
                if (left..left + skwd::MODE_W).contains(&x) { return Hit::SkwdMode(i); }
            }
        }
        if (height - 46.0..height - 16.0).contains(&y) {
            let left = width * 0.5 + 248.0;
            if (left..left + 91.0).contains(&x) { return Hit::SkwdSize(-1); }
            if (left + 96.0..left + 187.0).contains(&x) { return Hit::SkwdSize(1); }
        }
        if mode == skwd::Mode::Geometric && (height - 182.0..height - 148.0).contains(&y) {
            for i in 0..skwd::SHAPES.len() {
                let left = width * 0.5 - 244.0 + 124.0 * i as f32;
                if (left..left + 116.0).contains(&x) { return Hit::SkwdShape(i); }
            }
        }
        if (height - 142.0..height - 108.0).contains(&y) {
            let variants = mode.variants();
            let left = (width - skwd::VARIANT_STEP * variants.len() as f32 + 6.0) * 0.5;
            for i in 0..variants.len() {
                let x0 = left + skwd::VARIANT_STEP * i as f32;
                if (x0..x0 + skwd::VARIANT_W).contains(&x) { return Hit::SkwdVariant(i); }
            }
        }
        let count = self.filtered("").count();
        let selected = self.skwd_selected.min(count.saturating_sub(1));
        let first = mode.range(self.skwd_style, selected, count).0;
        let filter = self.skwd_motion.filter(|motion| matches!(motion.movement, skwd::Movement::Filter));
        self.skwd_layout(mode, [width, height], count, selected, now).iter().rev()
            .find(|(_, card)| {
                let cut = filter.map_or(0.0, |motion| skwd::reel(mode, *card, canvas.size, motion.progress(now), false));
                card.pose[3].fract() > 0.075 && card.contains_cut(x, y, cut)
            })
            .map_or(Hit::Inside, |(_, card)| Hit::SkwdCard(first + card.slot()))
    }

    fn skwd_layout(&self, mode: skwd::Mode, size: [f32; 2], count: usize, selected: usize, now: Instant) -> Vec<(usize, skwd::Card)> {
        let mut aspects = [0.0; ROWS];
        let mut indices = [0; ROWS];
        for (slot, (index, item)) in self.visible_items("", 0.0).enumerate() {
            aspects[slot] = item.aspect;
            indices[slot] = index;
        }
        let layout = if mode == skwd::Mode::Slices {
            self.skwd_slices.layout(self.skwd_style, size, count, selected)
        } else {
            skwd::layout(mode, self.skwd_style, size, count, selected, &aspects)
        };
        layout.into_iter()
            .enumerate().map(|(ordinal, mut card)| {
                self.skwd_style.resize(mode, &mut card);
                let index = indices[card.slot()];
                let card = self.skwd_motion.map_or(card, |motion| {
                    let hero = mode == skwd::Mode::Sandy && card.rect[1] < size[1] * 0.60;
                    let from = self.skwd_from.iter().find(|(id, old)| {
                        *id == index && (mode != self.skwd_from_mode || mode != skwd::Mode::Sandy || (old.rect[1] < size[1] * 0.60) == hero)
                    }).map(|(_, old)| *old);
                    if hero && from.is_none() && matches!(motion.movement, skwd::Movement::Travel(_)) {
                        card // The shader assembles the incoming image in place.
                    } else {
                        skwd::move_card(card, from, mode, motion.movement, motion.progress(now), ordinal)
                    }
                });
                (index, card)
            }).collect()
    }

    fn filtered<'a>(&'a self, query: &'a str) -> std::vec::IntoIter<(usize, &'a Item)> {
        if self.in_skwd() {
            let query = self.skwd_query.to_lowercase();
            let mut library: Vec<_> = self.items.iter().enumerate().filter(|(_, i)| {
                i.can_play && match self.skwd_filter {
                    1 => &*i.kind == "image",
                    2 => &*i.kind == "video",
                    3 => matches!(&*i.kind, "scene" | "web"),
                    _ => true,
                } && (self.skwd_source == 0 || i.source.as_ref() == skwd::SOURCE_KEYS[self.skwd_source])
                    && (!self.skwd_list_only || i.in_list)
                    && self.skwd_color.is_none_or(|hue| self.skwd_colors.get(&i.poster) == Some(&hue))
                    && (query.is_empty() || i.name.to_lowercase().contains(&query) || i.tags.contains(&query))
            }).collect();
            if self.skwd_sort_name {
                library.sort_by_cached_key(|(index, i)| (i.name.to_lowercase(), *index));
            } else {
                library.sort_by(|(ai, a), (bi, b)| b.modified.cmp(&a.modified).then(ai.cmp(bi)));
            }
            return library.into_iter();
        }
        let online = self.online();
        let items = if online { &self.remote } else { &self.items };
        let mut list: Vec<(usize, &'a Item)> = items
            .iter()
            .enumerate()
            .map(move |(n, i)| (n + if online { ONLINE_ITEM } else { 0 }, i))
            .filter(move |(_, i)| {
                if online {
                    true
                } else {
                    match self.tab {
                        0 | 1 => {
                            let source = ["", "steam", "motion", "imported"][self.filter.min(3)];
                            i.can_play
                                && (if self.tab == 0 {
                                    source.is_empty() || &*i.source == source
                                } else {
                                    &*i.source == "steam"
                                        && (self.filter == 0
                                            || i.tags.contains(
                                                &STEAM_TAGS[self.filter].to_ascii_lowercase(),
                                            ))
                                })
                                && (query.is_empty()
                                    || i.name.to_lowercase().contains(query)
                                    || i.tags.contains(query))
                        }
                        3 => i.in_list,
                        _ => false,
                    }
                }
            })
            .collect();
        if !online && self.tab == 0 {
            list.sort_by(|(ai, a), (bi, b)| {
                b.modified
                    .cmp(&a.modified)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    .then_with(|| ai.cmp(bi))
            });
        }
        list.into_iter()
    }

    fn top(&self) -> f32 {
        if self.tab == 3 { TOP } else { 206.0 }
    }

    fn item_window(&self, height: f32, count: usize) -> (usize, usize) {
        if let Some(mode) = self.skwd {
            return mode.range(self.skwd_style, self.skwd_selected.min(count.saturating_sub(1)), count);
        }
        let offset = self.offset(height, count);
        let first = (offset / Y_STEP) as usize * 5;
        // Same slots as WGSL (+6px bottom row margin), including partial rows at either clip edge.
        let shown = ((height - 40.0 - self.top() + offset % Y_STEP + 6.0).max(0.0) / Y_STEP)
            .ceil() as usize * 5;
        (first, shown.min(ROWS))
    }

    fn window_items<'a>(&'a self, query: &'a str, height: f32)
        -> (impl Iterator<Item = (usize, &'a Item)>, usize)
    {
        let items = self.filtered(query);
        let (first, shown) = self.item_window(height, items.len());
        (items.skip(first), shown)
    }

    fn visible_items<'a>(
        &'a self,
        query: &'a str,
        height: f32,
    ) -> impl Iterator<Item = (usize, &'a Item)> {
        let (items, shown) = self.window_items(query, height);
        items.take(shown)
    }

    fn prefetch_items<'a>(
        &'a self,
        query: &'a str,
        height: f32,
    ) -> impl Iterator<Item = (usize, &'a Item)> {
        let (items, shown) = self.window_items(query, height);
        // Include lookahead thumbnails so scrolling doesn't expose blank cards.
        items.take((shown + 10).min(POSTER_CACHE))
    }

    pub fn in_fan(&self) -> bool {
        self.skwd == Some(skwd::Mode::Radial)
    }

    fn stop_fan_requests(&mut self) {
        self.request("fan-previews", json!({"posters": []}));
    }

    pub fn posters(
        &mut self,
        window: &Window,
        now: Instant,
    ) -> Option<(&Path, &[PosterKey; POSTER_CACHE], [PosterKey; ROWS])> {
        let tube = self.tube.as_ref()?;
        if tube.closing() || self.cache.is_none() {
            return None;
        }
        let awaiting_present = tube.awaiting_present();
        let mut keys = [PosterKey::EMPTY; POSTER_CACHE];
        let mut loops = [PosterKey::EMPTY; 40];
        let query = self.search.to_lowercase();
        let items = self.filtered(&query);
        let count = items.len();
        let selected = self.skwd_selected.min(count.saturating_sub(1));
        let fan = self.in_fan();
        let mut visible = [PosterKey::EMPTY; ROWS];
        if fan {
            // Load the center first, then alternate sides. Short libraries
            // reuse each image in multiple sectors without duplicate uploads.
            let mut unique = 0;
            for n in 0..FAN_CACHE {
                let step = if n % 2 == 0 { -(n as isize / 2) } else { n.div_ceil(2) as isize };
                if let Some(ordinal) = skwd::radial::ordinal(selected, step, count) {
                    let key = items.as_slice()[ordinal].1.fan_preview;
                    if key != PosterKey::EMPTY && !keys[..unique].contains(&key) {
                        keys[unique] = key;
                        unique += 1;
                    }
                }
            }
        } else {
            let skwd_slot = self.skwd.map(|mode| mode.focus_slot(self.skwd_style, selected, count));
            for (slot, (index, item)) in self.prefetch_items(&query, self.rect(window)[3]).enumerate() {
                keys[slot] = item.poster;
                if !self.reduced && skwd_slot.is_none_or(|focus| slot == focus) {
                    loops[slot] = self.loop_key(index, item);
                }
            }
            let shown = self.visible_items(&query, self.rect(window)[3]).count();
            visible[..shown].copy_from_slice(&loops[..shown]);
            if self.in_skwd() && self.skwd_motion.is_some() {
                // Hold the outgoing posters through the whole reel, behind the new visible set.
                let mut slot = shown;
                for (index, _) in &self.skwd_from {
                    let Some(item) = self.items.get(*index) else { continue };
                    if keys[..slot].contains(&item.poster) { continue; }
                    if slot == POSTER_CACHE { break; }
                    keys[slot] = item.poster;
                    slot += 1;
                }
            }
        }
        self.loop_keys = loops;
        if keys != self.poster_keys || self.poster_request_fan != fan {
            self.poster_keys = keys;
            self.poster_request_fan = fan;
            self.poster_request_dirty = true;
        }
        let poll = now >= self.next_poster_poll;
        if poll {
            self.next_poster_poll = now + Duration::from_millis(80);
            if self.poster_request_dirty {
                // Coalesce requests to the producer while the thumb is moving (producer takes up to 30).
                let ids: Vec<_> = keys.iter().filter_map(PosterKey::as_str).take(ROWS).collect();
                let channel = if fan { "fan-previews" } else { "thumbs" };
                self.poster_request_dirty = self.request(channel, json!({"posters": ids})).is_none();
            }
        }
        (!awaiting_present).then(|| (self.cache.as_deref().unwrap(), &self.poster_keys, visible))
    }

    pub fn clip_tick(&self, now: Instant) -> u64 {
        crate::catalog_clips::clock(self.phase_at, now)
    }

    fn loop_key(&self, index: usize, item: &Item) -> PosterKey {
        if index >= ONLINE_ITEM
            && let Some(local) = self.local_target(index)
            && self.items[local].animated && self.items[local].clip != PosterKey::EMPTY
        {
            return self.items[local].clip;
        }
        if item.animated { item.clip } else { PosterKey::EMPTY }
    }

    pub fn sync_loop_requests(&mut self, now: Instant, visible: bool, idle: bool) -> bool {
        let open = visible && !self.in_fan() && !self.reduced
            && self.tube.as_ref().is_some_and(|tube| !tube.closing());
        if !open && self.sent_loops.is_none() {
            return false;
        }
        let keys = if open { self.loop_keys } else { [PosterKey::EMPTY; 40] };
        let capture = open && idle && !self.scrolling(now) && !self.dragging();
        if self.sent_loops == Some((keys, capture)) {
            return false;
        }
        let ids = keys.iter().filter_map(PosterKey::as_str).collect::<Vec<_>>();
        if self.request("loops", json!({"posters": ids, "capture": capture})).is_none() {
            return false;
        }
        self.sent_loops = open.then_some((keys, capture));
        true
    }

    pub fn catalog_deadline(&self, gpu: &crate::gpu::Gpu) -> Option<Instant> {
        let tube = self.tube.as_ref()?;
        if tube.closing() || tube.awaiting_present() { return None; }
        gpu.catalog_art_deadline(self.in_fan())
            .into_iter()
            .chain(self.next_loop_frame)
            .chain(self.poster_request_dirty.then_some(self.next_poster_poll))
            .min()
    }

    fn max_scroll(&self, height: f32, count: usize) -> f32 {
        (count.div_ceil(5) as f32 * Y_STEP - (height - 40.0 - self.top())).max(0.0)
    }

    fn offset(&self, height: f32, count: usize) -> f32 {
        self.scroll.clamp(0.0, self.max_scroll(height, count))
    }

    fn scroll_geometry(&self, height: f32, count: usize) -> Option<[f32; 4]> {
        let max = self.max_scroll(height, count);
        if max <= 0.0 {
            return None;
        }
        let (start, end, viewport) = (self.top() + 10.0, height - 50.0, height - 40.0 - self.top());
        let track = end - start;
        let thumb = (track * viewport / (viewport + max)).clamp(28.0_f32.min(track), track);
        let y = start + (track - thumb) * (self.offset(height, count) / max);
        Some([start, end, y, thumb])
    }

    fn reset_scroll(&mut self) {
        self.scroll = 0.0;
        self.scroll_target = 0.0;
    }

    fn step_scroll(&mut self, now: Instant, height: f32, count: usize) {
        let max = self.max_scroll(height, count);
        self.scroll_target = self.scroll_target.clamp(0.0, max);
        self.scroll = self.scroll.clamp(0.0, max);
        if self.reduced || self.scroll_grab.is_some() {
            self.scroll = self.scroll_target;
        } else {
            let diff = self.scroll_target - self.scroll;
            if diff.abs() <= 0.25 {
                self.scroll = self.scroll_target;
            } else {
                let dt = now
                    .saturating_duration_since(self.scroll_at)
                    .as_secs_f32()
                    .clamp(0.0, 0.05);
                let alpha = 1.0 - (-dt * 16.0).exp();
                self.scroll += diff * alpha;
            }
        }
        self.scroll_at = now;
    }

    fn scroll_axis(&self, rect: [f32; 4], pos: PhysicalPosition<f64>) -> f32 {
        let [_, t, s, _] = rect;
        (pos.y as f32 - t) / s
    }

    pub fn start_scroll(&mut self, window: &Window, pos: PhysicalPosition<f64>, now: Instant) {
        let rect = self.rect(window);
        let height = rect[3];
        let axis = self.scroll_axis(rect, pos);
        let count = self.filtered(&self.search.to_lowercase()).count();
        if let Some([start, end, thumb, length]) = self.scroll_geometry(height, count) {
            if (thumb..thumb + length).contains(&axis) {
                self.scroll_grab = Some(axis - thumb);
            } else {
                let pitch = Y_STEP;
                let step = (end - start - pitch).max(pitch) * if axis < thumb { -1.0 } else { 1.0 };
                let max = self.max_scroll(height, count);
                self.scroll_target = (self.scroll_target.clamp(0.0, max) + step).clamp(0.0, max);
                if self.reduced {
                    self.scroll = self.scroll_target;
                } else {
                    self.scroll_at = now;
                }
            }
        }
    }

    pub fn drag_scroll(&mut self, window: &Window, pos: PhysicalPosition<f64>) -> bool {
        let Some(grab) = self.scroll_grab else {
            return false;
        };
        let rect = self.rect(window);
        let height = rect[3];
        let count = self.filtered(&self.search.to_lowercase()).count();
        if let Some([start, end, _, length]) = self.scroll_geometry(height, count) {
            let travel = end - start - length;
            if travel > 0.0 {
                let fraction = ((self.scroll_axis(rect, pos) - start - grab) / travel).clamp(0.0, 1.0);
                self.scroll = fraction * self.max_scroll(height, count);
                self.scroll_target = self.scroll;
            }
        }
        true
    }

    pub fn end_scroll(&mut self) {
        self.scroll_grab = None;
    }

    pub fn start_move(&mut self, window: &Window, pos: PhysicalPosition<f64>) {
        self.editing = false;
        self.settings = false;
        let (base, w, limit) = Self::base_rect(window);
        self.offset = Self::clamp_offset(base, w, limit, self.offset);
        self.move_grab = Some(([pos.x, pos.y], self.offset));
    }

    pub fn drag_move(&mut self, window: &Window, pos: PhysicalPosition<f64>) -> bool {
        let Some((start, origin)) = self.move_grab else {
            return false;
        };
        let (base, w, limit) = Self::base_rect(window);
        let next = [origin[0] + (pos.x - start[0]) as f32, origin[1] + (pos.y - start[1]) as f32];
        self.offset = Self::clamp_offset(base, w, limit, next);
        true
    }

    pub fn end_move(&mut self) {
        self.move_grab = None;
    }

    pub fn start_skwd_bar(&mut self, window: &Window, pos: PhysicalPosition<f64>, hit: Hit) -> bool {
        let Hit::SkwdTool(tool) = hit else { return false };
        if !self.skwd_edit_bar { return false; }
        let canvas = self.skwd_canvas(window);
        let Some([x, y]) = canvas.point([pos.x as f32, pos.y as f32]) else { return false };
        self.skwd_bar.begin(tool, canvas.size[0], x, y)
    }

    pub fn drag_skwd_bar(&mut self, window: &Window, pos: PhysicalPosition<f64>) -> bool {
        if self.skwd_bar.lifted().is_none() { return false; }
        let canvas = self.skwd_canvas(window);
        let animate = self.skwd_fx_on();
        self.skwd_bar.drag_to(canvas.size[0], pos.x as f32 / canvas.rect[2],
            (pos.y as f32 - canvas.rect[1]) / canvas.rect[2], animate)
    }

    pub fn end_skwd_bar(&mut self) -> bool {
        let animate = self.skwd_fx_on();
        self.skwd_bar.finish(animate)
    }

    pub fn dragging(&self) -> bool {
        self.scroll_grab.is_some() || self.move_grab.is_some() || self.skwd_bar.lifted().is_some()
    }

    pub fn scroll(&mut self, window: &Window, delta: f32, now: Instant) {
        if self.dragging() {
            return;
        }
        if let Some(mode) = self.skwd {
            let steps = skwd::wheel_steps(&mut self.skwd_wheel, delta / (80.0 * crate::ui_scale(window)));
            if steps != 0 {
                self.skwd_step(steps.saturating_mul(self.skwd_style.wheel_stride(mode)));
            }
            return;
        }
        let count = self.detail_count(self.rect(window)[3]);
        if let Some(detail) = &mut self.details {
            if delta > 0.0 {
                detail.page = (detail.page + 1).min(detail.rows.len().saturating_sub(1) / count);
            } else if delta < 0.0 {
                detail.page = detail.page.saturating_sub(1);
            }
            return;
        }
        let query = self.search.to_lowercase();
        let [_, _, scale, height] = self.rect(window);
        let count = self.filtered(&query).count();
        let max = self.max_scroll(height, count);
        let was_idle = (self.scroll_target - self.scroll).abs() <= 0.25;
        self.scroll_target = (self.scroll_target.clamp(0.0, max) + delta / scale).clamp(0.0, max);
        if self.reduced {
            self.scroll = self.scroll_target;
        } else if was_idle {
            self.scroll_at = now;
        }
    }

    pub fn hit(
        &self,
        window: &Window,
        pos: PhysicalPosition<f64>,
        now: Instant,
        audio: bool,
    ) -> Hit {
        if let Some(mode) = self.skwd {
            return self.skwd_hit(mode, window, pos, now);
        }
        if self
            .tube
            .as_ref()
            .is_some_and(|tube| tube.closing() || tube.opening_before(now, 0.42))
        {
            return Hit::Inside;
        }
        let [l, t, s, h] = self.rect(window);
        let x = (pos.x as f32 - l) / s;
        let y = (pos.y as f32 - t) / s;
        if !(0.0..WIDTH).contains(&x) || !(0.0..h).contains(&y) {
            return Hit::Outside;
        }
        if (1204.0..1241.0).contains(&x) && (14.0..48.0).contains(&y) {
            return Hit::Close;
        }
        if (20.0..54.0).contains(&x) && (14.0..48.0).contains(&y) {
            return Hit::Settings;
        }
        if self.settings && (20.0..304.0).contains(&x) {
            let top = if audio { 192.0 } else { 148.0 };
            if (51.0..top + 137.0).contains(&y) {
                if (36.0..288.0).contains(&x) {
                    for (row, hit) in [(148.0, Hit::Audio), (top, Hit::Transition),
                        (top + 44.0, Hit::AudioBars), (top + 88.0, Hit::ViewMode)] {
                        if (hit != Hit::Audio || audio) && (row..row + 34.0).contains(&y) {
                            return hit;
                        }
                    }
                }
                return if y >= 112.0 && y < 145.0 { Hit::Dim } else { Hit::Inside };
            }
        }
        if y < 59.0 {
            return Hit::Header;
        }
        if let Some(detail) = &self.details {
            if (1195.0..1230.0).contains(&x) && (208.0..242.0).contains(&y) {
                return Hit::CloseDetails;
            }
            if (897.0..1239.0).contains(&x) && y >= 198.0 && y < h - 44.0 {
                if (h - 85.0..h - 49.0).contains(&y) {
                    return match x {
                        908.0..980.0 if detail.page > 0 => Hit::PropertyPage(false),
                        981.0..1030.0
                            if (detail.page + 1) * self.detail_count(h) < detail.rows.len() =>
                        {
                            Hit::PropertyPage(true)
                        }
                        1032.0..1126.0 => Hit::ResetProperties,
                        1130.0..1227.0 => Hit::ApplyProperties,
                        _ => Hit::Inside,
                    };
                }
                let ix = ((y - 262.0) / 39.0).floor();
                if ix >= 0.0 && (ix as usize) < self.detail_count(h) {
                    let count = self.detail_count(h);
                    let page = detail.page.min(detail.rows.len().saturating_sub(1) / count);
                    let i = page * count + ix as usize;
                    if let Some(row) = detail.rows.get(i)
                        && !matches!(field(row, "type"), "group" | "text")
                        && (1140.0..1227.0).contains(&x)
                    {
                        return Hit::Property(i, x >= 1184.0);
                    }
                }
                return Hit::Inside;
            }
        }
        if (61.0..103.0).contains(&y) {
            if let Some(i) = TAB_X.windows(2).position(|b| x >= b[0] && x < b[1] - 8.0) {
                return Hit::Tab(i);
            }
        }
        if self.tab == 0 && (108.0..146.0).contains(&y) {
            return match x {
                20.0..1047.0 => Hit::Search,
                1057.0..1095.0 => Hit::Import,
                1105.0..1143.0 if self.link.is_some() => Hit::Submit,
                1105.0..1143.0 => Hit::Link,
                1153.0..1191.0 => Hit::Folder,
                1201.0..1239.0 => Hit::Refresh,
                _ => Hit::Inside,
            };
        }
        if (114.0..150.0).contains(&y) {
            return match self.tab {
                1 if (20.0..524.0).contains(&x) => Hit::Search,
                1 if self.steam_online && (532.0..632.0).contains(&x) => Hit::Submit,
                1 if (640.0..781.0).contains(&x) => Hit::Local,
                1 if (789.0..1032.0).contains(&x) => Hit::Online,
                1 if self.steam_online && (1040.0..1232.0).contains(&x) => Hit::Sort,
                2 if (20.0..1122.0).contains(&x) => Hit::Search,
                2 if (1130.0..1232.0).contains(&x) => Hit::Submit,
                3 if (20.0..218.0).contains(&x) => Hit::Power,
                3 if (302.0..421.0).contains(&x) => Hit::Interval,
                3 if (448.0..630.0).contains(&x) => Hit::AddCurrent,
                3 if (641.0..761.0).contains(&x) => Hit::Clear,
                _ => Hit::Inside,
            };
        }
        if self.tab == 0 && (166.0..192.0).contains(&y) {
            if let Some(i) = SOURCE_FILTERS
                .iter()
                .position(|&(l, w)| (l..l + w).contains(&x))
            {
                return Hit::Filter(i);
            }
        } else if matches!(self.tab, 1 | 2) && (158.0..190.0).contains(&y) && x >= 20.0 {
            let col = ((x - 20.0) / 122.0) as usize;
            if col < 10 && (x - 20.0) % 122.0 < 114.0 {
                return Hit::Filter(col);
            }
        }
        if self.online() && y >= h - 37.0 {
            if self.page > 1 && (1016.0..1078.0).contains(&x) {
                return Hit::Page(false);
            }
            if self.more && (1178.0..1240.0).contains(&x) {
                return Hit::Page(true);
            }
        }
        if x < 20.0 || y < self.top() || y >= h - 40.0 {
            return Hit::Inside;
        }
        let query = self.search.to_lowercase();
        let count = self.filtered(&query).count();
        if SCROLL_X.contains(&x)
            && let Some([start, end, thumb, length]) = self.scroll_geometry(h, count)
            && (start..end).contains(&y)
        {
            return Hit::Scrollbar((thumb..thumb + length).contains(&y));
        }
        let yy = y - self.top() + self.offset(h, count);
        let gx = x - 20.0;
        let col = (gx / X_STEP) as usize;
        if col >= 5 || gx % X_STEP >= CARD_W || yy % Y_STEP >= CARD_H {
            return Hit::Inside;
        }
        let row = (yy / Y_STEP) as usize;
        if let Some((i, item)) = self.filtered(&query).nth(row * 5 + col) {
            if self.tab == 3 && item.in_list
                && (198.0..222.0).contains(&(gx % X_STEP))
                && (77.0..103.0).contains(&(yy % Y_STEP))
            {
                Hit::Remove(i)
            } else {
                Hit::Apply(i)
            }
        } else {
            Hit::Inside
        }
    }

    pub fn dim_at(&mut self, window: &Window, x: f64) {
        let [l, _, s, _] = self.rect(window);
        self.dim = (((x as f32 - l) / s - 36.0) / 252.0).clamp(0.0, 1.0) * 0.95;
    }

    pub fn local_target(&self, index: usize) -> Option<usize> {
        if index < ONLINE_ITEM {
            return self
                .items
                .get(index)
                .filter(|item| item.can_play)
                .map(|_| index);
        }
        if self.tab == 1 {
            let item = self.remote.get(index - ONLINE_ITEM)?;
            return self.items.iter().position(|local| {
                local.can_play && local.id.strip_prefix("we:") == Some(&item.id)
            });
        }
        None
    }

    pub fn context_info(&self, index: usize) -> Option<ContextInfo> {
        let item = if index < ONLINE_ITEM {
            self.items.get(index)?
        } else {
            self.remote.get(index - ONLINE_ITEM)?
        };
        let local_index = if index < ONLINE_ITEM {
            Some(index)
        } else if self.tab == 1 {
            self.items
                .iter()
                .position(|local| local.id.strip_prefix("we:") == Some(&item.id))
        } else {
            None
        };
        let metadata = local_index.and_then(|i| self.items.get(i)).unwrap_or(item);
        let steam_url = metadata
            .id
            .strip_prefix("we:")
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .map(|id| format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"))
            .or_else(|| {
                (index >= ONLINE_ITEM && self.tab == 1 && !item.url.is_empty())
                    .then(|| item.url.to_string())
            });
        Some(ContextInfo {
            index,
            local_index,
            name: item.name.to_string(),
            in_list: local_index
                .and_then(|i| self.items.get(i))
                .is_some_and(|i| i.in_list),
            has_config: local_index.is_some() && metadata.has_controls,
            steam_url,
        })
    }

    pub fn toggle_playlist(&mut self, local_index: usize) {
        if let Some(item) = self.items.get_mut(local_index) {
            item.in_list = !item.in_list;
            if !self.items.iter().any(|i| i.in_list) {
                self.rotate_at = None;
            }
            self.save_prefs();
        }
    }

    pub fn open_details(&mut self, local_index: usize) {
        self.settings = false;
        let serial = self.request("properties", json!({"index": local_index}));
        self.details = Some(Details {
            index: local_index,
            serial,
            refresh_serial: serial,
            page: 0,
            rows: Vec::new(),
        });
        self.dirty = true;
    }

    pub fn delete_from_disk(&mut self, local_index: usize) {
        if self.action_job.is_none() {
            if let Some(item) = self.items.get_mut(local_index) {
                item.in_list = false;
            }
            if !self.items.iter().any(|i| i.in_list) {
                self.rotate_at = None;
            }
            self.save_prefs();
            if self.details.as_ref().is_some_and(|d| d.index == local_index) {
                self.details = None;
            }
            self.status = "Borrando fondo…".into();
            self.action_job = self.request("action", json!({"kind": "delete", "index": local_index}));
        }
    }

    pub fn activate(&mut self, hit: Hit, active: usize, now: Instant) -> Action {
        if self.tube.as_ref().is_some_and(Tube::closing) {
            return Action::None;
        }
        self.editing = matches!(hit, Hit::Search | Hit::SkwdTool(skwd::Tool::Search));
        if !matches!(hit, Hit::SkwdTool(_)) { self.skwd_sources_open = false; }
        if !matches!(hit, Hit::Settings | Hit::Dim | Hit::Inside | Hit::Audio | Hit::AudioBars | Hit::Transition | Hit::ViewMode) {
            self.settings = false;
        }
        match hit {
            Hit::Close | Hit::Outside => self.close(now),
            Hit::Settings => self.settings = !self.settings,
            Hit::Audio => return Action::Audio,
            Hit::AudioBars => self.audio_bars = !self.audio_bars,
            Hit::ViewMode => {
                self.end_scroll();
                self.card_zoom.clear();
                self.settings = false;
                self.details = None;
                self.skwd = Some(self.skwd_last);
                self.skwd_wheel = 0.0;
                let selected = if self.skwd_last == skwd::Mode::Slices { 0 } else {
                    self.filtered("").position(|(i, _)| i == active).unwrap_or(0)
                };
                self.skwd_selected = selected;
                self.skwd_slices.reset(selected, now);
                self.skwd_radial.reset(now);
                if self.skwd_last != skwd::Mode::Radial { self.skwd_retarget(skwd::Movement::Reveal); }
            }
            Hit::SkwdMode(i) => {
                self.skwd_set_mode(skwd::Mode::ALL[i], now);
            }
            Hit::SkwdRadialViews => self.skwd_radial_menu = !self.skwd_radial_menu,
            Hit::SkwdRadialBack => self.leave_skwd(),
            Hit::Inside if self.skwd_radial_menu => self.skwd_radial_menu = false,
            Hit::SkwdShape(i) if self.skwd_style.shape != i => {
                self.skwd_style.shape = i;
                self.skwd_retarget(skwd::Movement::Filter);
            }
            Hit::SkwdVariant(i) => self.skwd_variant(i),
            Hit::SkwdSize(step) => {
                if let Some(mode) = self.skwd {
                    let value = &mut self.skwd_style.size_step[mode.index()];
                    let next = (*value + step).clamp(-3, 2);
                    if *value != next {
                        *value = next;
                        self.skwd_retarget(skwd::Movement::Layout);
                    }
                }
            }
            Hit::SkwdTool(tool) => self.skwd_tool(tool),
            Hit::SkwdFan(step) => {
                let count = self.filtered("").len();
                if step == 0 || count == 1 {
                    if let Some(target) = self.skwd_apply() { return Action::Apply(target); }
                } else {
                    self.skwd_fan_step(step, count, now);
                }
            }
            Hit::SkwdCard(index) => {
                if self.skwd_selected == index {
                    if let Some(target) = self.skwd_apply() { return Action::Apply(target); }
                } else {
                    self.skwd_select(index, if index > self.skwd_selected { 1.0 } else { -1.0 });
                }
            }
            Hit::Transition => {
                self.transition = (self.transition + 1) % TRANSITIONS.len();
                self.save_prefs();
                self.dirty = true;
            }
            Hit::Tab(tab) => {
                self.tab = tab;
                self.details = None;
                self.link = None;
                self.filter = 0;
                self.page = 1;
                self.search.clear();
                self.submitted.clear();
                self.next_tag = "".into();
                self.status = "".into();
                self.reset_scroll();
                self.online_job = None;
                self.dirty = true;
                self.remote.clear();
                if self.online() {
                    self.query();
                }
                let end = [TAB_X[tab], TAB_X[tab + 1] - TAB_X[tab] - 8.0];
                if self.reduced {
                    self.underline = Transition::new(end, now);
                } else {
                    self.underline.set(end, now, 0.32, ICON_EASE);
                }
            }
            Hit::Apply(i) => {
                if let Some(index) = self.local_target(i) {
                    return Action::Apply(index);
                }
                if i >= ONLINE_ITEM {
                    let Some(item) = self.remote.get(i - ONLINE_ITEM) else {
                        return Action::None;
                    };
                    if self.tab == 1 {
                        let id = item.id.to_string();
                        let url = item.url.to_string();
                        self.watch_steam(&id, now);
                        return Action::Open(url);
                    }
                    if self.action_job.is_none() {
                        let id = item.id.to_string();
                        self.status = "Descargando fondo…".into();
                        self.action_job =
                            self.request("action", json!({"kind": "download", "id": id}));
                    }
                    return Action::None;
                }
                self.status = "Requiere Wallpaper Engine".into();
                if let Some(item) = self.items.get(i)
                    && let Some(id) = item
                        .id
                        .strip_prefix("we:")
                        .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
                {
                    return Action::Open(format!(
                        "https://steamcommunity.com/sharedfiles/filedetails/?id={id}"
                    ));
                }
            }
            Hit::Details(i) => {
                let serial = self.request("properties", json!({"index": i}));
                self.details = Some(Details {
                    index: i,
                    serial,
                    refresh_serial: serial,
                    page: 0,
                    rows: Vec::new(),
                });
            }
            Hit::CloseDetails => self.details = None,
            Hit::Property(i, up) => {
                if let Some(detail) = &mut self.details
                    && detail.serial.is_none()
                    && let Some(row) = detail.rows.get_mut(i)
                {
                    let old = &row["value"];
                    row["value"] = match field(row, "type") {
                        "bool" => json!(old != true),
                        "slider" => {
                            let val = old.as_f64().unwrap_or_default();
                            let delta =
                                row["step"].as_f64().unwrap_or(1.0) * if up { 1.0 } else { -1.0 };
                            let next = (val + delta).clamp(
                                row["min"].as_f64().unwrap_or(0.0),
                                row["max"].as_f64().unwrap_or(100.0),
                            );
                            json!(next)
                        }
                        "combo" => {
                            let options = row["options"].as_array().unwrap();
                            let n = options.iter().position(|o| o["value"] == *old).unwrap_or(0);
                            options[(n + if up { 1 } else { options.len() - 1 }) % options.len()]["value"].clone()
                        }
                        _ => old.clone(),
                    };
                }
            }
            Hit::ResetProperties => {
                if let Some(detail) = &mut self.details {
                    for row in &mut detail.rows {
                        row["value"] = row["default"].clone();
                    }
                }
            }
            Hit::ApplyProperties => {
                if let Some(detail) = &self.details {
                    let values = detail
                        .rows
                        .iter()
                        .map(|r| (field(r, "key").to_owned(), r["value"].clone()))
                        .collect::<serde_json::Map<_, _>>();
                    let serial = self.request(
                        "properties",
                        json!({"index": detail.index, "values": values}),
                    );
                    if let Some(detail) = &mut self.details {
                        detail.serial = serial;
                    }
                }
            }
            Hit::PropertyPage(next) => {
                if let Some(detail) = &mut self.details {
                    detail.page = if next {
                        detail.page + 1
                    } else {
                        detail.page.saturating_sub(1)
                    };
                }
            }
            Hit::Online | Hit::Local => {
                let online = hit == Hit::Online;
                if self.steam_online != online {
                    self.steam_online = online;
                    self.details = None;
                    self.reset_scroll();
                    self.filter = 0;
                    self.page = 1;
                    self.search.clear();
                    self.submitted.clear();
                    self.next_tag = "".into();
                    self.remote.clear();
                    self.status = "".into();
                    self.online_job = None;
                self.dirty = true;
                    if online {
                        self.query();
                    } else {
                        self.library_job = self.request("library", json!({}));
                    }
                }
            }
            Hit::Submit => self.submit(),
            Hit::Filter(i) => {
                self.filter = i;
                self.reset_scroll();
                self.page = 1;
                if self.online() {
                    if self.tab == 2 {
                        self.search.clear();
                        self.submitted.clear();
                        self.next_tag = "".into();
                    }
                    self.query();
                }
            }
            Hit::Sort => {
                self.sort = (self.sort + 1) % 4;
                self.page = 1;
                self.query();
            }
            Hit::Page(next) => {
                self.page = if next {
                    self.page + 1
                } else {
                    self.page.saturating_sub(1).max(1)
                };
                self.query();
            }
            Hit::Import if self.action_job.is_none() => {
                self.status = "Elige un archivo…".into();
                self.action_job = self.request("action", json!({"kind": "import"}));
            }
            Hit::Link if self.action_job.is_none() => {
                self.link = Some(String::new());
                self.editing = true;
            }
            Hit::Folder if self.action_job.is_none() => {
                self.status = "".into();
                self.action_job = self.request("action", json!({"kind": "folder"}));
            }
            Hit::Refresh => {
                self.status = "".into();
                self.library_job = self.request("library", json!({}));
            }
            Hit::Remove(i) => {
                if let Some(item) = self.items.get_mut(i) { item.in_list = false; }
                if !self.items.iter().any(|item| item.in_list) { self.rotate_at = None; }
                self.save_prefs();
            }
            Hit::AddCurrent => {
                if let Some(item) = self.items.get_mut(active).filter(|item| item.can_play) {
                    item.in_list = true;
                }
                self.save_prefs();
            }
            Hit::Clear => {
                for i in &mut self.items {
                    i.in_list = false;
                }
                self.rotate_at = None;
                self.save_prefs();
            }
            Hit::Power => {
                if self.rotate_at.is_some() {
                    self.rotate_at = None;
                } else if self.items.iter().any(|i| i.in_list) {
                    self.rotate_at = Some(now + self.interval());
                }
                self.save_prefs();
            }
            Hit::Interval => {
                self.interval = (self.interval + 1) % INTERVALS.len();
                self.applied(now);
                self.save_prefs();
            }
            _ => (),
        }
        Action::None
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(INTERVALS[self.interval])
    }
    pub fn deadline(&self) -> Option<Instant> {
        let watch_at = self
            .steam_watch
            .as_ref()
            .map(|w| w.next_check.max(self.next_poll));
        let colors_at = (self.in_skwd() && self.skwd_color_job.is_some()).then_some(self.next_poll);
        [self.rotate_at, watch_at, colors_at].into_iter().flatten().min()
    }

    pub fn watch_steam(&mut self, id: &str, now: Instant) {
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            self.steam_watch = Some(SteamWatch {
                id: id.into(),
                started: now,
                next_check: now + Duration::from_secs(2),
            });
            self.status = "Abriendo en Steam… suscríbete".into();
            self.dirty = true;
        }
    }

    pub fn on_focus(&mut self, now: Instant) {
        if let Some(watch) = &mut self.steam_watch {
            watch.next_check = now;
            self.next_poll = now;
        }
    }

    pub fn applied(&mut self, now: Instant) {
        if self.rotate_at.is_some() {
            self.rotate_at = Some(now + self.interval());
        }
    }

    pub fn playback_error(&mut self) {
        self.status = "No se pudo reproducir el fondo".into();
    }

    pub fn rotate(&mut self, active: usize, now: Instant) -> Option<usize> {
        if now < self.rotate_at? {
            return None;
        }
        self.applied(now);
        let items = &self.items;
        if items.is_empty() {
            return None;
        }
        let start = (active + 1) % items.len();
        (0..items.len())
            .map(|i| (start + i) % items.len())
            .find(|&i| items[i].in_list && i != active)
    }

    pub fn key_text(&mut self, text: &str) {
        if self.editing {
            if self.in_skwd() {
                let capacity = 64usize.saturating_sub(self.skwd_query.chars().count());
                self.skwd_query.extend(text.chars().filter(|c| !c.is_control()).take(capacity));
                self.skwd_refilter();
            } else if let Some(url) = &mut self.link {
                let capacity = 2048usize.saturating_sub(url.chars().count());
                url.extend(text.chars().filter(|c| !c.is_control()).take(capacity));
            } else {
                let capacity = 64usize.saturating_sub(self.search.chars().count());
                self.search
                    .extend(text.chars().filter(|c| !c.is_control()).take(capacity));
            }
            self.reset_scroll();
        }
    }

    pub fn backspace(&mut self) {
        if self.editing {
            if self.in_skwd() {
                self.skwd_query.pop();
                self.skwd_refilter();
            } else if let Some(url) = &mut self.link {
                url.pop();
            } else {
                self.search.pop();
            }
            self.reset_scroll();
        }
    }
    pub fn editing(&self) -> bool {
        self.editing
    }

    pub fn blur_editing(&mut self) {
        self.editing = false;
    }

    fn detail_count(&self, height: f32) -> usize {
        (((height - 85.0 - 262.0) / 39.0).floor() as usize).clamp(1, DETAIL_COUNT)
    }
    pub fn uniforms(
        &mut self,
        p: &mut Params,
        window: &Window,
        now: Instant,
        hover: Hit,
        active: usize,
        switching: bool,
        audio: Option<bool>,
        gpu: &crate::gpu::Gpu,
        camera: &WallpaperCamera,
    ) {
        p.wall_state[3] = self.dim;
        self.next_loop_frame = None;
        let Some(tube) = &self.tube else {
            return;
        };
        let rect = self.rect(window);
        let tube_closing = tube.closing();
        let frame = tube.frame(now);
        p.wall_rect = rect;
        p.wall_crt = frame.layers;
        let [header, tabs, workspace] = frame.content;
        p.wall_fade = [frame.backdrop, header, tabs, workspace];
        if self.in_fan() {
            self.skwd_fan_uniforms(p, gpu, self.skwd_canvas(window), hover, now, camera);
            return;
        }
        let h = match hover {
            Hit::Close => 1,
            Hit::Settings => 2,
            Hit::Audio => 29,
            Hit::Transition => 3_000_000,
            Hit::AudioBars => 3_000_001,
            Hit::ViewMode => 3_000_002,
            Hit::Tab(i) => 4 + i as u32,
            Hit::Power => 9,
            Hit::Interval => 10,
            Hit::AddCurrent => 11,
            Hit::Clear => 12,
            Hit::Online => 13,
            Hit::Local => 14,
            Hit::Submit => 15,
            Hit::Sort => 16,
            Hit::Page(false) => 17,
            Hit::Page(true) => 18,
            Hit::Import => 19,
            Hit::Folder => 20,
            Hit::Refresh => 21,
            Hit::Filter(i) => 22 + i as u32,
            Hit::Link => 3,
            Hit::CloseDetails => 2_000_001,
            Hit::ResetProperties => 2_000_002,
            Hit::ApplyProperties => 2_000_003,
            Hit::PropertyPage(false) => 2_000_004,
            Hit::PropertyPage(true) => 2_000_005,
            Hit::Property(i, next) => 2_000_010 + i as u32 * 2 + u32::from(next),
            Hit::Details(i) => 32 + i as u32,
            Hit::Apply(i) | Hit::Remove(i) => 32 + i as u32,
            _ => 0,
        };
        let flags = u32::from(self.editing)
            | (u32::from(self.settings) << 1)
            | (u32::from(self.rotate_at.is_some()) << 2)
            | (u32::from(switching) << 3)
            | (u32::from(self.steam_online) << 4)
            | (u32::from(self.online()) << 5)
            | (u32::from(self.link.is_some()) << 6);
        if !self.reduced {
            p.home_phase[0] = now.duration_since(self.phase_at).as_secs_f32().rem_euclid(10.0);
        }
        p.wall_ui = [self.tab as u32, h, flags, INTERVALS[self.interval] as u32];
        p.wall_catalog = [
            self.filter as u32,
            self.page as u32,
            u32::from(self.more),
            self.top() as u32,
        ];
        let query = self.search.to_lowercase();
        let count = self.filtered(&query).count();
        let skwd_slot = if let Some(mode) = self.skwd {
            let selected = self.skwd_selected.min(count.saturating_sub(1));
            if self.skwd_selected != selected && mode == skwd::Mode::Slices {
                self.skwd_slices.reset(selected, now);
            }
            self.skwd_selected = selected;
            let canvas = self.skwd_canvas(window);
            p.wall_rect = canvas.rect;
            self.skwd_uniforms(p, gpu, mode, canvas.size, count, hover, switching, now);
            Some(p.skwd_meta[2] as usize)
        } else {
            self.step_scroll(now, rect[3], count);
            None
        };
        let scroll = self.offset(rect[3], count);
        let underline = self.underline.sample(now, 0.32, ICON_EASE);
        let title_width = 200;
        p.wall_grid = [scroll % Y_STEP, 0.0, underline[0], underline[1]];
        p.wall_state[0] = self.items.len() as f32;
        p.wall_state[1] = self.items.iter().filter(|i| i.in_list).count() as f32;
        p.wall_state[2] = count as f32;
        if self.tab == 0 {
            p.wall_sources[0] = self.items.len() as u32;
            for item in &self.items {
                let source = item.origin() as usize;
                if source != 0 {
                    p.wall_sources[source] += 1;
                }
            }
        }
        if skwd_slot.is_none() && let Some([_, _, y, length]) = self.scroll_geometry(rect[3], count) {
            p.wall_scrollbar = [
                y,
                length,
                u32::from(hover == Hit::Scrollbar(true)) as f32,
                u32::from(self.scroll_grab.is_some()) as f32,
            ];
        }
        let hovered_card = match hover {
            Hit::SkwdCard(ordinal) if self.skwd_fx_on() => self.filtered(&query).nth(ordinal).map(|(index, _)| index),
            Hit::Apply(index) | Hit::Details(index) | Hit::Remove(index)
                if !switching && !self.reduced && !self.dragging() => Some(index),
            _ => None,
        };
        self.card_zoom.retain_mut(|(index, motion)| {
            if Some(*index) != hovered_card {
                motion.set([0.0], now, HOVER_SECONDS, ICON_EASE);
            }
            Some(*index) == hovered_card || motion.running(now, HOVER_SECONDS)
        });
        if let Some(index) = hovered_card {
            if let Some((_, motion)) = self.card_zoom.iter_mut().find(|(i, _)| *i == index) {
                motion.set([1.0], now, HOVER_SECONDS, ICON_EASE);
            } else {
                let mut motion = Transition::new([0.0], now);
                motion.set([1.0], now, HOVER_SECONDS, ICON_EASE);
                self.card_zoom.push((index, motion));
            }
        }
        p.wall_glows = [ROWS as u32; 4];
        let mut wants_clip = false;
        for (slot, (index, item)) in self.visible_items(&query, rect[3]).enumerate() {
            let local = if index < ONLINE_ITEM {
                Some(index)
            } else if self.tab == 1 {
                self.items
                    .iter()
                    .position(|i| i.can_play && i.id.strip_prefix("we:") == Some(&item.id))
            } else {
                None
            };
            let metadata = local.map_or(item, |i| &self.items[i]);
            let resolution = match &*item.resolution {
                "4k" | "4K" => 1,
                "1440p" => 2,
                "1080p" => 3,
                _ => 0,
            };
            let flags = u32::from(local == Some(active))
                | (u32::from(metadata.scene) << 1)
                | (u32::from(item.in_list) << 2)
                | (u32::from(item.can_play) << 3)
                | (u32::from(&*metadata.kind == "video") << 4)
                | (u32::from(&*metadata.kind == "web") << 5)
                | (u32::from(index >= ONLINE_ITEM && self.tab == 2) << 6)
                | (u32::from(index >= ONLINE_ITEM && self.tab == 1 && local.is_some()) << 10)
                | (u32::from(item.name.chars().any(|ch| ch > 'ÿ')) << 11)
                | (metadata.origin() << 12)
                | (resolution << 14);
            let animated = !self.reduced && skwd_slot.is_none_or(|focus| slot == focus);
            let layer = animated.then(|| gpu.catalog_loop_layer(self.loop_key(index, item))).flatten();
            wants_clip |= animated && self.loop_key(index, item) != PosterKey::EMPTY;
            if local == Some(active) {
                p.wall_glows[0] = slot as u32;
            }
            if h == 32 + index as u32 {
                p.wall_glows[1] = slot as u32;
            }
            let (first, second) = split_title(&item.name, title_width);
            let n = write_line(p, slot, first, title_width);
            let line = SECOND_TITLE + slot;
            if let Some((_, motion)) = self.card_zoom.iter().find(|(i, _)| *i == index) {
                p.wall_rows[line][0] = motion.sample(now, HOVER_SECONDS, ICON_EASE)[0].to_bits();
            }
            if !second.is_empty() {
                p.wall_rows[line][2] = write_line(p, line, second, title_width);
            }
            let poster = if let Some(layer) = gpu.poster_layer(item.poster) {
                4 + layer
            } else {
                match &*item.id {
                    "we:3608457742" => 1,
                    "we:3635457818" => 2,
                    "we:3003524837" => 3,
                    _ => 0,
                }
            };
            p.wall_rows[slot] = [poster, flags | (layer.unwrap_or(0) << 16), n, index as u32];
            p.wall_sizes[slot / 4][slot % 4] = metadata.size;
            p.wall_grid[1] = (slot + 1) as f32;
        }
        if wants_clip {
            p.wall_glows[2] = gpu.catalog_clip_frame().unwrap_or(0) as u32;
            if !tube_closing {
                self.next_loop_frame = Some(crate::catalog_clips::deadline(self.phase_at, self.clip_tick(now) + 1));
            }
        }
        if skwd_slot.is_some() { return; }
        let active_name = self.items.get(active).map_or("—", |i| &i.name);
        p.wall_rows[ACTIVE_LINE][2] = write_line(p, ACTIVE_LINE, active_name, 252);
        if let Some(playing) = audio {
            let label = if playing {
                "Silenciar sonido"
            } else {
                "Activar sonido"
            };
            p.wall_rows[AUDIO_LINE] = [
                u32::from(playing),
                0,
                write_line(p, AUDIO_LINE, label, 196),
                0,
            ];
        }
        let transition = format!("Transición: {}", TRANSITIONS[self.transition]);
        p.wall_rows[TRANSITION_LINE][2] = write_line(p, TRANSITION_LINE, &transition, 224);
        let bars = if self.audio_bars { "Barras de sonido: Sí" } else { "Barras de sonido: No" };
        p.wall_rows[BARS_LINE] = [u32::from(self.audio_bars), 0, write_line(p, BARS_LINE, bars, 208), 0];
        p.wall_rows[VIEW_LINE][2] = write_line(p, VIEW_LINE, "Abrir selector Skwd", 208);
        p.wall_rows[SEARCH_LINE][2] = write_line(
            p,
            SEARCH_LINE,
            self.link.as_deref().unwrap_or(&self.search),
            252,
        );
        let status = if self.action_job.is_some() && self.status.is_empty() {
            "Procesando fondo…"
        } else {
            &self.status
        };
        p.wall_rows[STATUS_LINE][2] = write_line(p, STATUS_LINE, status, 252);
        p.wall_rows[SORT_LINE][2] = write_line(
            p,
            SORT_LINE,
            [
                "Mejor valorados",
                "Tendencias",
                "Más suscritos",
                "Más recientes",
            ][self.sort],
            150,
        );
        if matches!(self.tab, 1 | 2) {
            let labels = if self.tab == 1 {
                &STEAM_FILTER_LABELS
            } else {
                &MOTION_FILTER_LABELS
            };
            for (i, label) in labels.iter().enumerate() {
                p.wall_rows[FILTER_LINES + i][2] = write_line(p, FILTER_LINES + i, label, 102);
            }
            p.wall_rows[BUSCAR_LINE][2] = write_line(p, BUSCAR_LINE, "Buscar", 88);
        }
        let placeholder = match self.tab {
            0 if self.link.is_some() => "https://...mp4",
            1 if self.steam_online => "Buscar en Workshop",
            2 => "Buscar en MotionBGs",
            _ => "",
        };
        if !placeholder.is_empty() {
            p.wall_rows[PLACEHOLDER_LINE][2] = write_line(p, PLACEHOLDER_LINE, placeholder, 240);
        }
        if self.online() {
            p.wall_rows[PAG_LINE][2] = write_line(p, PAG_LINE, "Página", 60);
        }
        let card_badge = match self.tab {
            1 if self.steam_online => "Instalado",
            2 => "Descargar",
            _ => "",
        };
        if !card_badge.is_empty() {
            p.wall_rows[CARD_BADGE_LINE][2] = write_line(p, CARD_BADGE_LINE, card_badge, 72);
        }
        // Details panel is rendered in egui on top of Wallpapers.
        p.wall_details[0] = 0;
    }

    fn skwd_fan_uniforms(&mut self, p: &mut Params, gpu: &crate::gpu::Gpu, canvas: skwd::Canvas, hover: Hit, now: Instant, camera: &WallpaperCamera) {
        use skwd::radial as fan;

        let items = self.filtered("");
        let count = items.len();
        let selected = self.skwd_selected.min(count.saturating_sub(1));
        let rows = std::array::from_fn::<_, FAN_CACHE, _>(|slot| {
            fan::ordinal(selected, fan::offset(slot), count)
                .map_or([0; 4], |ordinal| {
                    let item = items.as_slice()[ordinal].1;
                    let layer = gpu.fan_preview_layer(item.fan_preview).map_or(0, |layer| layer + 1);
                    let framing = if matches!(item.kind.as_ref(), "scene" | "web") {
                        camera.saved_framing(&item.id)
                    } else { None };
                    framing.map_or([layer, 0, 0, 0], |f| {
                        [layer, f.zoom.to_bits(), f.pan[0].to_bits(), f.pan[1].to_bits()]
                    })
                })
        });
        if selected != self.skwd_selected {
            self.skwd_radial.reset(now);
        }
        self.skwd_selected = selected;
        self.skwd_radial.tick(now);
        p.wall_rect = canvas.rect;
        let hot_sector = match hover {
            Hit::SkwdFan(step) => (fan::FOCUS_SLOT as isize + step) as u32,
            _ => u32::MAX,
        };
        let hot_control = match hover {
            Hit::SkwdMode(i) => 10 + i as u32,
            Hit::SkwdRadialViews => 70,
            Hit::SkwdRadialBack => 71,
            _ => 0,
        };
        p.skwd_meta = [SKWD_RADIAL_MODE, 0, fan::FOCUS_SLOT as u32, hot_sector];
        let default_zoom = if self.reduced { 1.0 } else { PARALLAX_MIN_ZOOM };
        p.skwd_chrome = [if count == 0 { 0 } else { FAN_CACHE as u32 }, 0, hot_control, default_zoom.to_bits()];
        p.skwd_poses[0] = [0.0, canvas.size[1], fan::HUB_RADIUS, f32::from(self.skwd_radial_menu)];
        p.skwd_poses[1] = fan::menu_rect(canvas.size, skwd::Mode::ALL.len());
        for (slot, row) in rows.into_iter().enumerate() {
            p.skwd_rects[slot] = self.skwd_radial.wedge(fan::offset(slot));
            p.wall_rows[slot] = row;
        }
        self.skwd_painted.clear();
        self.skwd_painted_mode = skwd::Mode::Radial;
        for (i, label) in skwd::Mode::LABELS[..7].iter().enumerate() {
            let line = SKWD_MODES_LINE + i;
            p.wall_rows[line][2] = write_line(p, line, label, 74);
        }
        for (line, label) in [
            (SKWD_RADIAL_LINE, skwd::Mode::LABELS[7]),
            (SKWD_RADIAL_VIEWS, "Vistas"),
            (SKWD_RADIAL_BACK, "Volver"),
        ] {
            p.wall_rows[line][2] = write_line(p, line, label, 96);
        }
    }

    fn skwd_uniforms(&mut self, p: &mut Params, gpu: &crate::gpu::Gpu, mode: skwd::Mode, size: [f32; 2], count: usize, hover: Hit, switching: bool, now: Instant) {
        self.skwd_bar.tick(now);
        if mode == skwd::Mode::Slices { self.skwd_slices.tick(now); }
        if let Some(motion) = &mut self.skwd_motion {
            motion.tick(now);
        }
        if self.skwd_motion.is_some_and(|motion| motion.finished(now)) {
            self.skwd_motion = None;
            self.skwd_from.clear();
        }
        let (first, _) = mode.range(self.skwd_style, self.skwd_selected, count);
        let cards = self.skwd_layout(mode, size, count, self.skwd_selected, now);
        let hot_card = match hover {
            Hit::SkwdCard(i) if i >= first && i < count => (i - first) as u32,
            _ => u32::MAX,
        };
        p.skwd_meta = [mode.index() as u32 + 1, 0,
            mode.focus_slot(self.skwd_style, self.skwd_selected, count) as u32, hot_card];
        let hot = match hover {
            Hit::SkwdMode(i) => 10 + i as u32,
            Hit::SkwdShape(i) => 20 + i as u32,
            Hit::SkwdVariant(i) => 50 + i as u32,
            Hit::SkwdSize(-1) => 60,
            Hit::SkwdSize(_) => 61,
            _ => 0,
        };
        p.skwd_chrome = [self.skwd_style.shape as u32, self.skwd_filter as u32, hot,
            u32::from(self.editing) | ((self.skwd_style.variant(mode) as u32) << 1)];
        let filter = self.skwd_motion.filter(|m| matches!(m.movement, skwd::Movement::Filter));
        let mut i = 0;
        if let Some(motion) = self.skwd_motion {
            for (index, old) in &self.skwd_from {
                let kept = cards.iter().any(|(id, card)| {
                    id == index && (self.skwd_from_mode != mode || mode != skwd::Mode::Sandy
                        || (old.rect[1] < size[1] * 0.60) == (card.rect[1] < size[1] * 0.60))
                });
                let mut card = *old;
                let mut cut = 0.0;
                let t = motion.progress(now);
                match motion.movement {
                    skwd::Movement::Filter => cut = skwd::reel(self.skwd_from_mode, card, size, t, true),
                    skwd::Movement::Travel(direction) if !kept => {
                        let axis = usize::from(mode == skwd::Mode::Wall);
                        card.rect[axis] -= direction * t * (card.rect[2 + axis] * 2.0 + 12.0);
                        card.pose[3] = card.slot() as f32 + card.pose[3].fract() * (1.0 - t.clamp(0.0, 1.0));
                    }
                    skwd::Movement::Layout if !kept => {
                        card.pose[3] = card.slot() as f32 + card.pose[3].fract() * (1.0 - t.clamp(0.0, 1.0));
                    }
                    _ => continue,
                }
                if cut <= -1.0 || card.pose[3].fract() <= 0.001 { continue; }
                let Some(item) = self.items.get(*index) else { continue; };
                let poster = gpu.poster_layer(item.poster).map_or_else(|| match &*item.id {
                    "we:3608457742" => 1,
                    "we:3635457818" => 2,
                    "we:3003524837" => 3,
                    _ => 0,
                }, |layer| 4 + layer);
                let flags = (u32::from(item.scene) << 1)
                    | (u32::from(&*item.kind == "video") << 4)
                    | (u32::from(&*item.kind == "web") << 5);
                p.skwd_rects[i] = card.rect;
                p.skwd_poses[i] = card.pose;
                p.skwd_art[i] = [poster, flags, self.skwd_from_mode.index() as u32 + 1, cut.to_bits()];
                i += 1;
            }
        }
        for (_, card) in &cards {
            p.skwd_rects[i] = card.rect;
            p.skwd_poses[i] = card.pose;
            p.skwd_art[i][0] = card.selection.to_bits();
            p.skwd_art[i][1] = card.bend.to_bits();
            if let Some(motion) = filter {
                p.skwd_art[i][3] = skwd::reel(mode, *card, size, motion.progress(now), false).to_bits();
            }
            i += 1;
        }
        p.skwd_meta[1] = i as u32;
        self.skwd_painted = cards;
        self.skwd_painted_mode = mode;
        p.skwd_fx = [self.skwd_motion.map_or(1.0, |motion| motion.progress(now)),
            f32::from(self.skwd_sources_open), f32::from(self.skwd_search_open),
            f32::from(matches!(self.skwd_motion, Some(skwd::Motion { movement: skwd::Movement::Travel(_), .. })))];
        for (start, labels) in [(SKWD_MODES_LINE, &skwd::Mode::LABELS[..7]),
            (SKWD_SHAPES_LINE, skwd::SHAPES.as_slice()), (SKWD_FILTERS_LINE, skwd::FILTERS.as_slice()),
            (SKWD_GEOMETRIC_LINE, skwd::Mode::Geometric.variants()),
            (SKWD_SLICE_LINE, skwd::Mode::Slices.variants()),
            (SKWD_WALL_LINE, skwd::Mode::Wall.variants()), (SKWD_BADGE_LINE, &["IMG", "VID", "WE"])]
        {
            for (i, label) in labels.iter().enumerate() {
                p.wall_rows[start + i][2] = write_line(p, start + i, label, 96);
            }
        }
        p.wall_rows[SKWD_RADIAL_LINE][2] = write_line(p, SKWD_RADIAL_LINE, skwd::Mode::LABELS[7], 96);
        let search = if self.skwd_query.is_empty() { "Buscar fondos" } else { &self.skwd_query };
        p.wall_rows[SKWD_SEARCH_LINE][2] = write_line(p, SKWD_SEARCH_LINE, search, 245);
        let title = if switching { "Aplicando fondo..." } else {
            self.filtered("").nth(self.skwd_selected).map_or(
                if self.skwd_color.is_some() && self.skwd_color_job.is_some() { "Leyendo miniaturas..." }
                else if self.skwd_color.is_some() { "Sin miniaturas de ese color" }
                else { "No hay fondos" }, |(_, item)| &*item.name)
        };
        p.wall_rows[SKWD_TITLE_LINE][2] = write_line(p, SKWD_TITLE_LINE, title, 440);
        p.wall_rows[SKWD_TITLE_LINE][0] = u32::from(!switching && title.chars().any(|c| c > 'ÿ'));
        let hint = if self.skwd_edit_bar { "Arrastra los filtros · Listo para terminar" }
            else if mode.variants().is_empty() { "M Vista · Enter Aplicar · Esc" }
            else { "M Vista · V Diseño · Esc Volver" };
        p.wall_rows[SKWD_HINT_LINE][2] = write_line(p, SKWD_HINT_LINE, hint, 300);
        p.wall_rows[SKWD_EXIT_LINE][2] = write_line(p, SKWD_EXIT_LINE, "Volver", 65);
        for (i, label) in ["Tamaño -", "Tamaño +"].into_iter().enumerate() {
            p.wall_rows[SKWD_SIZE_LINE + i][2] = write_line(p, SKWD_SIZE_LINE + i, label, 73);
        }
        self.skwd_toolbar_uniforms(p, size[0], mode, hover);
    }

    fn skwd_toolbar_uniforms(&self, p: &mut Params, width: f32, mode: skwd::Mode, hover: Hit) {
        use skwd::Tool::*;
        let labels = ["Forma", skwd::SOURCES[self.skwd_source],
            if self.skwd_sort_name { "A-Z" } else { "Reciente" }, "Azar", "Mi lista",
            "X", "Limpiar", "FX", "Buscar"];
        for (i, text) in labels.into_iter().enumerate() {
            p.wall_rows[SKWD_BAR_LINE + i][2] = write_line(p, SKWD_BAR_LINE + i, text, 154);
        }
        for (i, text) in skwd::SOURCES.into_iter().enumerate() {
            p.wall_rows[SKWD_SOURCE_LINE + i][2] = write_line(p, SKWD_SOURCE_LINE + i, text, 154);
        }
        for (i, label) in ["Editar", "Listo"].into_iter().enumerate() {
            p.wall_rows[SKWD_EDIT_LINE + i][2] = write_line(p, SKWD_EDIT_LINE + i, label, 68);
        }
        p.skwd_bar[0] = [skwd::TOOL_TOP, skwd::TOOL_H, skwd::TOOL_LEAN,
            ((self.skwd_source as u32) | ((self.skwd_bar.lifted().map_or(0, |i| i as u32 + 1)) << 16) | match hover {
                Hit::SkwdTool(Source(i)) => ((i + 1) as u32) << 8, _ => 0,
            }) as f32];
        for (i, cell) in self.skwd_bar.cells(width).iter().enumerate() {
            let (label, active) = match cell.tool {
                Type(i) => (SKWD_FILTERS_LINE + i, self.skwd_filter == i),
                Forms => (SKWD_BAR_LINE, mode == skwd::Mode::Geometric),
                Sources => (SKWD_BAR_LINE + 1, self.skwd_source != 0 || self.skwd_sources_open),
                Sort => (SKWD_BAR_LINE + 2, self.skwd_sort_name),
                Random => (SKWD_BAR_LINE + 3, false),
                List => (SKWD_BAR_LINE + 4, self.skwd_list_only),
                Color(i) => (i, self.skwd_color == Some(i)),
                Search => (SKWD_BAR_LINE + 8, self.skwd_search_open),
                Clear => (SKWD_BAR_LINE + 6, false),
                Motion => (SKWD_BAR_LINE + 7, self.skwd_motion_enabled && !self.reduced),
                Edit => (SKWD_EDIT_LINE + usize::from(self.skwd_edit_bar), self.skwd_edit_bar),
                Exit => (SKWD_EXIT_LINE, false),
                Source(_) => unreachable!(),
            };
            let flags = u32::from(active) | (u32::from(hover == Hit::SkwdTool(cell.tool)) << 1)
                | (u32::from(matches!(cell.tool, Color(_))) << 2)
                | (u32::from(matches!(cell.tool, Search)) << 3)
                | (u32::from(matches!(cell.tool, Sources)) << 4)
                | (u32::from(self.skwd_edit_bar && !matches!(cell.tool, Edit | Exit | Color(_))) << 5);
            p.skwd_bar[i + 1] = [cell.x, cell.width, flags as f32, label as f32];
        }
    }
}

pub fn steam_desktop_url(url: &str) -> Option<String> {
    let id = url.strip_prefix("https://steamcommunity.com/sharedfiles/filedetails/?id=")?;
    let digits = id.split('&').next().unwrap_or("");
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("steam://url/CommunityFilePage/{digits}"))
}

fn glyph_code(c: char) -> u8 {
    if (' '..='ÿ').contains(&c) {
        c as u8
    } else {
        b'?'
    }
}

fn advance(c: u8) -> u32 {
    u32::from(glyphs::ADVANCE[(c - 32) as usize])
}

fn split_title(text: &str, limit: u32) -> (&str, &str) {
    let mut width = 0;
    let mut word = 0;
    for (count, (i, c)) in text.char_indices().enumerate() {
        width += advance(glyph_code(c));
        if c.is_whitespace() {
            word = i;
        }
        if width > limit || count == 32 {
            let cut = if word > 0 { word } else { i };
            return (text[..cut].trim_end(), text[cut..].trim_start());
        }
    }
    (text, "")
}

fn write_line(p: &mut Params, line: usize, text: &str, limit: u32) -> u32 {
    let (mut count, mut width) = (0, 0);
    let mut run = [0; 32];
    for c in text.chars() {
        let code = glyph_code(c);
        let w = advance(code);
        if count == run.len() || width + w > limit {
            let dots = advance(b'.') * 3;
            while count > run.len() - 3 || width + dots > limit {
                count -= 1;
                width -= advance(run[count]);
            }
            run[count..count + 3].fill(b'.');
            count += 3;
            break;
        }
        run[count] = code;
        count += 1;
        width += w;
    }
    let mut x = 0;
    for (i, &code) in run.iter().take(count).enumerate() {
        let (a, b, shift) = (line * 2 + i / 16, i / 4 % 4, (i % 4) * 8);
        p.wall_words[a][b] |= u32::from(code) << shift;
        p.wall_advances[a][b] |= x << shift;
        x += advance(code);
    }
    count as u32 | (x << 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_offset_stays_inside_window_bounds() {
        let base = [330.0, 30.0, 1.0, 860.0];
        let [w, limit] = [1920.0, 920.0];
        assert_eq!(Wallpapers::clamp_offset(base, w, limit, [0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(Wallpapers::clamp_offset(base, w, limit, [-500.0, -100.0]), [-330.0, -30.0]);
        assert_eq!(Wallpapers::clamp_offset(base, w, limit, [500.0, 100.0]), [330.0, 30.0]);
    }

    #[test]
    fn downloaded_catalog_sorts_newest_first_and_skips_unplayable_items() {
        let mut w = Wallpapers::new(Instant::now());
        w.items = vec![
            Item::new(&json!({"name": "Alpha", "kind": "video", "source": "steam", "modified": 100})),
            Item::new(&json!({"name": "Unplayable", "kind": "web", "source": "steam", "playable": false, "modified": 999})),
            Item::new(&json!({"name": "WebPage", "kind": "web", "source": "steam", "playable": true, "modified": 400})),
            Item::new(&json!({"name": "Gamma", "kind": "scene", "source": "steam", "modified": 500})),
            Item::new(&json!({"name": "Beta", "kind": "video", "source": "motion", "modified": 300})),
        ];
        let names: Vec<_> = w.filtered("").map(|(i, item)| (i, &*item.name)).collect();
        assert_eq!(names, vec![(3, "Gamma"), (2, "WebPage"), (4, "Beta"), (0, "Alpha")]);
    }

    #[test]
    fn steam_desktop_url_converts_workshop_links() {
        assert_eq!(
            steam_desktop_url("https://steamcommunity.com/sharedfiles/filedetails/?id=3816848610"),
            Some("steam://url/CommunityFilePage/3816848610".into())
        );
        assert_eq!(
            steam_desktop_url("https://steamcommunity.com/sharedfiles/filedetails/?id=12345&searchtext=chisa"),
            Some("steam://url/CommunityFilePage/12345".into())
        );
        assert_eq!(steam_desktop_url("https://example.com/?id=123"), None);
        assert_eq!(steam_desktop_url("https://steamcommunity.com/sharedfiles/filedetails/?id=abc"), None);
    }

    #[test]
    fn steam_watch_applies_newly_downloaded_wallpaper() {
        let now = Instant::now();
        let mut w = Wallpapers::new(now);
        w.watch_steam("3816848610", now);
        w.items = vec![Item::new(&json!({
            "id": "we:3816848610",
            "name": "Chisa",
            "kind": "video",
            "source": "steam",
            "playable": true,
        }))];
        let applied = w.poll(now + Duration::from_secs(3), true);
        assert_eq!(applied, Some((0, false)));
        assert!(w.steam_watch.is_none());
    }
}
