//! Floating Home console and the full log view, sharing the selected instance.
mod idle;
mod dino_world;

use crate::{dock, home::Game, minecraft};
use egui::{Align2, Color32 as C, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ika-semibold".into()))
}
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use winit::window::Window;

const WHITE: C = C::from_rgb(241, 245, 249);
const MUTED: C = C::from_rgb(156, 174, 200);
const PURPLE: C = C::from_rgb(88, 32, 255);
const GREEN: C = C::from_rgb(52, 211, 153);
const PINK: C = C::from_rgb(232, 121, 249);
const RED: C = C::from_rgb(248, 110, 118);
fn detail_card_bg() -> C {
    C::from_rgba_unmultiplied(4, 4, 22, 215)
}
const MAX_LINES: usize = 8_000;
const MAX_BYTES: u64 = 512 * 1024;
const MAX_HISTORY: usize = 1024 * 1024;
const FILE: &str = "home-console.json";
const RESIZE_ANIM_SECS: f32 = 0.24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Hidden,
    Home,
    Detail,
}

pub enum Action {
    Detail,
    Select(i32),
    Launch,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    origin: Option<[f32; 2]>,
    size: [f32; 2],
    maze_size: [f32; 2],
    minimized: bool,
    volume: u8,
    maze_volume: u8,
    home_text_scale: f32,
    #[serde(alias = "text_scale")]
    detail_text_scale: f32,
    files_text_scale: f32,
    game: idle::Kind,
}

impl Default for Settings {
    fn default() -> Self {
        Self { origin: None, size: [640., 360.], maze_size: [540., 740.], minimized: false,
            volume: 45, maze_volume: 9, home_text_scale: 1.0, detail_text_scale: 1.0, files_text_scale: 1.0, game: idle::Kind::Dino }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Idle,
    Preparing,
    Loading,
    Running,
    Menu,
    World,
    Connecting,
    Playing,
    Closed,
    Failed,
    Crashed,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Self::Idle => "Listo para jugar",
            Self::Menu => "Listo",
            Self::Preparing => "Iniciando...",
            Self::Loading => "Cargando Minecraft",
            Self::Running | Self::Playing => "Jugando",
            Self::World => "Cargando el mundo",
            Self::Connecting => "Conectando",
            Self::Closed => "Sesión terminada",
            Self::Failed => "No se pudo iniciar",
            Self::Crashed => "Crasheó",
        }
    }

    fn tint(self) -> C {
        match self {
            Self::Failed | Self::Crashed => RED,
            Self::Idle | Self::Menu | Self::Closed => GREEN,
            _ => PINK,
        }
    }

    fn has_game_output(self) -> bool {
        !matches!(self, Self::Idle | Self::Preparing | Self::Failed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level { Info, Warn, Error, Launcher, Ready }

impl Level {
    fn text(self) -> &'static str {
        match self { Self::Info => "INFO", Self::Warn => "AVISO", Self::Error => "ERROR", Self::Launcher => "IKA", Self::Ready => "LISTO" }
    }
    fn tint(self) -> C {
        match self {
            Self::Info => C::from_rgb(0x58, 0x20, 0xff),
            Self::Warn => C::from_rgb(0xd9, 0x77, 0x06),
            Self::Error => C::from_rgb(0xef, 0x44, 0x44),
            Self::Launcher => C::from_rgb(0x7c, 0x3a, 0xed),
            Self::Ready => C::from_rgb(16, 185, 129),
        }
    }
}

struct Line {
    time: String,
    level: Level,
    thread: String,
    text: String,
}

fn local_utc_offset_secs() -> i64 {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (local_st, sys_st) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let local_secs = i64::from(local_st.wHour) * 3600
        + i64::from(local_st.wMinute) * 60
        + i64::from(local_st.wSecond);
    let sys_secs = i64::from(sys_st.wHour) * 3600
        + i64::from(sys_st.wMinute) * 60
        + i64::from(sys_st.wSecond);
    let mut offset = local_secs - sys_secs;
    if offset > 14 * 3600 {
        offset -= 86_400;
    } else if offset < -12 * 3600 {
        offset += 86_400;
    }
    offset
}

fn local_time_hms() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
}

fn format_hms_from_epoch_ms(ms: u64) -> String {
    let secs = (ms / 1000) as i64 + local_utc_offset_secs();
    let day_secs = secs.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        day_secs / 3600,
        (day_secs % 3600) / 60,
        day_secs % 60
    )
}

fn file_mtime_hms(meta: &std::fs::Metadata) -> String {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| format_hms_from_epoch_ms(d.as_millis() as u64))
        .unwrap_or_else(local_time_hms)
}

fn parse_xml_attr<'a>(raw: &'a str, attr: &str) -> Option<&'a str> {
    let (_, after) = raw.split_once(attr)?;
    let rest = after.strip_prefix("=\"")?;
    let (value, _) = rest.split_once('"')?;
    Some(value)
}

fn level_from_str(severity: &str) -> Option<Level> {
    match severity.to_ascii_uppercase().as_str() {
        "WARN" | "WARNING" => Some(Level::Warn),
        "ERROR" | "FATAL" => Some(Level::Error),
        "INFO" | "DEBUG" | "TRACE" => Some(Level::Info),
        _ => None,
    }
}

fn extract_hms(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.len() >= 8 && trimmed.as_bytes().get(2) == Some(&b':') && trimmed.as_bytes().get(5) == Some(&b':') {
        return Some(&trimmed[..8]);
    }
    if let Some((_, time_part)) = trimmed.rsplit_once(' ') {
        let base = time_part.split('.').next().unwrap_or(time_part);
        if base.len() == 8 && base.as_bytes().get(2) == Some(&b':') && base.as_bytes().get(5) == Some(&b':') {
            return Some(base);
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Trace {
    At { call: String, loc: String },
    CausedBy(String),
    Suppressed(String),
    More(String),
}

fn parse_trace(raw: &str) -> Option<Trace> {
    let trimmed = raw.trim();
    if let Some(full) = trimmed.strip_prefix("at ").map(str::trim) {
        if full.ends_with(')')
            && let Some((call, loc)) = full.rsplit_once('(')
            && !call.trim().is_empty()
        {
            return Some(Trace::At {
                call: call.trim().to_owned(),
                loc: format!("({loc}"),
            });
        }
        return Some(Trace::At { call: full.to_owned(), loc: String::new() });
    }
    if trimmed.len() >= 10 && trimmed[..10].eq_ignore_ascii_case("caused by:") {
        return Some(Trace::CausedBy(trimmed[10..].trim().to_owned()));
    }
    if trimmed.len() >= 11 && trimmed[..11].eq_ignore_ascii_case("suppressed:") {
        return Some(Trace::Suppressed(trimmed[11..].trim().to_owned()));
    }
    if trimmed.starts_with("... ")
        && (trimmed.contains(" more") || trimmed.contains(" common frames omitted"))
    {
        return Some(Trace::More(trimmed.to_owned()));
    }
    None
}

fn is_stack_trace_line(raw: &str) -> bool {
    parse_trace(raw).is_some()
}

fn guess_level(raw: &str) -> Level {
    if is_stack_trace_line(raw) {
        return Level::Error;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("error")
        || lower.contains("exception")
        || lower.contains("caused by")
        || lower.contains("fatal")
    {
        Level::Error
    } else if lower.contains("warn") {
        Level::Warn
    } else {
        Level::Info
    }
}

impl Line {
    fn bytes(&self) -> usize { self.time.len() + self.thread.len() + self.text.len() }

    fn parse(raw: &str) -> Self {
        let mut raw = raw.trim();
        let mut time = "";
        let mut thread = "";
        // Modern Java: [12:30:05] [Render thread/WARN]: message, or Forge debug [26Nov2026 23:27:42.123] ...
        if let Some((first, rest)) = bracket(raw)
            && let Some(hms) = extract_hms(first)
        {
            time = hms;
            raw = rest.trim_start();
        }
        let level = if let Some((tag, rest)) = bracket(raw) {
            if tag.eq_ignore_ascii_case("Launcher") || tag.eq_ignore_ascii_case("IKA") {
                return Self {
                    time: time.into(),
                    level: Level::Launcher,
                    thread: String::new(),
                    text: rest.trim_start_matches(':').trim_start().into(),
                };
            }
            if let Some((name, severity)) = tag.rsplit_once('/')
                && let Some(parsed) = level_from_str(severity)
            {
                thread = name;
                raw = rest.trim_start_matches(':').trim_start();
                parsed
            } else if let Some(parsed) = level_from_str(tag) {
                raw = rest.trim_start_matches(':').trim_start();
                parsed
            } else if let Some((second_tag, rest2)) = bracket(rest)
                && let Some(parsed) = level_from_str(second_tag)
            {
                // External wrappers like "[authlib-injector] [WARNING] message".
                thread = tag;
                raw = rest2.trim_start_matches(':').trim_start();
                parsed
            } else {
                guess_level(raw)
            }
        } else {
            guess_level(raw)
        };
        Self { time: time.into(), level, thread: thread.into(), text: raw.into() }
    }
}

fn bracket(s: &str) -> Option<(&str, &str)> {
    let (a, b) = s.strip_prefix('[')?.split_once(']')?;
    Some((a, b.trim_start()))
}

struct XmlEvent {
    time: String,
    level: Level,
    thread: String,
    in_throwable: bool,
    lines: Vec<(bool, String)>,
}

#[derive(Default)]
struct Tail {
    path: PathBuf,
    offset: u64,
    fragment: Vec<u8>,
    lines: VecDeque<Line>,
    bytes: usize,
    total: u64,
    last_time: String,
    xml_event: Option<XmlEvent>,
}

impl Tail {
    fn push_line(&mut self, mut line: Line, fallback_time: &str) {
        if !line.time.is_empty() {
            self.last_time = line.time.clone();
        } else if !self.last_time.is_empty() {
            line.time = self.last_time.clone();
        } else {
            line.time = fallback_time.to_owned();
        }
        self.bytes += line.bytes();
        self.lines.push_back(line);
        self.total += 1;
        while self.lines.len() > MAX_LINES || self.bytes > MAX_HISTORY {
            self.bytes -= self.lines.pop_front().unwrap().bytes();
        }
    }

    fn insert_line(&mut self, at: usize, line: Line) {
        self.bytes += line.bytes();
        let idx = at.min(self.lines.len());
        self.lines.insert(idx, line);
        self.total += 1;
        while self.lines.len() > MAX_LINES || self.bytes > MAX_HISTORY {
            self.bytes -= self.lines.pop_front().unwrap().bytes();
        }
    }

    fn remove_line(&mut self, at: usize) -> Option<Line> {
        let removed = self.lines.remove(at)?;
        self.bytes = self.bytes.saturating_sub(removed.bytes());
        self.total = self.total.saturating_sub(1);
        Some(removed)
    }

    fn flush_xml_event(&mut self, fallback_time: &str) {
        let Some(event) = self.xml_event.take() else { return };
        let mut first = true;
        for (from_throwable, text) in event.lines {
            if text.trim().is_empty() {
                continue;
            }
            let thread = if first { event.thread.clone() } else { String::new() };
            let level = if from_throwable || (!first && is_stack_trace_line(&text)) {
                Level::Error
            } else {
                event.level
            };
            first = false;
            self.push_line(
                Line { time: event.time.clone(), level, thread, text },
                fallback_time,
            );
        }
    }

    fn strip_xml_tags(raw: &str) -> String {
        let mut out = raw.trim().to_owned();
        for tag in [
            "<log4j:Message>",
            "</log4j:Message>",
            "<log4j:Throwable>",
            "</log4j:Throwable>",
            "<![CDATA[",
            "]]>",
        ] {
            out = out.replace(tag, "");
        }
        out.trim().to_owned()
    }

    fn append(&mut self, raw: &[u8], fallback_time: &str) {
        let text = String::from_utf8_lossy(&raw[..raw.len().min(8_192)]);
        let raw = text.trim_end_matches('\r');
        if raw.trim().is_empty() { return; }
        let trimmed = raw.trim();

        if let Some(event) = &mut self.xml_event {
            if trimmed.starts_with("</log4j:Event>") {
                self.flush_xml_event(fallback_time);
                return;
            }
            if raw.contains("<log4j:Throwable>") {
                event.in_throwable = true;
            }
            let cleaned = Self::strip_xml_tags(raw);
            if !cleaned.is_empty() {
                event.lines.push((event.in_throwable, cleaned));
            }
            if raw.contains("</log4j:Throwable>") {
                event.in_throwable = false;
            }
            if event.lines.len() >= 64 {
                self.flush_xml_event(fallback_time);
            }
            return;
        }

        if trimmed.starts_with("<log4j:Event") {
            let time = parse_xml_attr(trimmed, "timestamp")
                .and_then(|v| v.parse::<u64>().ok())
                .map(format_hms_from_epoch_ms)
                .unwrap_or_else(|| {
                    if !self.last_time.is_empty() { self.last_time.clone() } else { fallback_time.to_owned() }
                });
            let level = parse_xml_attr(trimmed, "level")
                .and_then(level_from_str)
                .unwrap_or(Level::Info);
            let thread = parse_xml_attr(trimmed, "thread").unwrap_or("").to_owned();
            if let Some(end_idx) = trimmed.find("</log4j:Event>") {
                let inline = Self::strip_xml_tags(&trimmed[..end_idx]);
                if let Some((_, body)) = inline.split_once('>') {
                    let body = body.trim();
                    if !body.is_empty() {
                        self.push_line(Line { time, level, thread, text: body.to_owned() }, fallback_time);
                    }
                }
            } else {
                self.xml_event = Some(XmlEvent {
                    time,
                    level,
                    thread,
                    in_throwable: false,
                    lines: Vec::new(),
                });
            }
            return;
        }

        self.push_line(Line::parse(raw), fallback_time);
    }

    fn after(&self, count: u64) -> impl Iterator<Item = &Line> {
        let first = self.total - self.lines.len() as u64;
        self.lines.iter().skip(count.saturating_sub(first).min(self.lines.len() as u64) as usize)
    }

    fn read(&mut self, path: &Path, complete: bool) -> bool {
        let Ok(mut file) = File::open(path) else { return false };
        let Ok(meta) = file.metadata() else { return false };
        let fallback_time = file_mtime_hms(&meta);
        let end = meta.len();
        let reset = self.path != path || end < self.offset;
        if reset {
            let total = self.total;
            *self = Self { total, path: path.into(), ..Self::default() };
        }
        if end == self.offset {
            if complete {
                let had_fragment = !self.fragment.is_empty();
                if had_fragment {
                    let fragment = std::mem::take(&mut self.fragment);
                    self.append(&fragment, &fallback_time);
                }
                let before = self.total;
                self.flush_xml_event(&fallback_time);
                return reset || had_fragment || self.total != before;
            }
            return reset;
        }
        let start = self.offset.max(end.saturating_sub(MAX_BYTES));
        if file.seek(SeekFrom::Start(start)).is_err() {
            return false;
        }
        let mut bytes = std::mem::take(&mut self.fragment);
        if start != self.offset { bytes.clear(); }
        let prefix = bytes.len();
        if file.take(end - start).read_to_end(&mut bytes).is_err() {
            self.fragment = bytes;
            return false;
        }
        let actual_end = start + (bytes.len() - prefix) as u64;
        let skip = if start != self.offset { bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| i + 1) } else { 0 };
        self.offset = actual_end;
        let mut rest = &bytes[skip..];
        let before = self.total;
        while let Some(i) = rest.iter().position(|&b| b == b'\n') {
            self.append(&rest[..i], &fallback_time);
            rest = &rest[i + 1..];
        }
        if complete {
            self.append(rest, &fallback_time);
            self.flush_xml_event(&fallback_time);
        }
        else { self.fragment.extend_from_slice(&rest[..rest.len().min(8_192)]); }
        reset || self.total != before
    }
}

struct Instance {
    key: String,
    name: String,
    version: String,
    loader: String,
    mods: usize,
    max_mem_mb: u32,
    folder: PathBuf,
    log: PathBuf,
    report: Option<PathBuf>,
    icon: Option<PathBuf>,
}

impl Instance {
    fn new(instance: &minecraft::Instance) -> Self {
        let folder = minecraft::game_folder(instance);
        Self {
            key: instance.path.clone(), name: instance.name.clone(), version: instance.mc_version.clone(),
            loader: instance.loader.clone(), mods: instance.mod_count, max_mem_mb: instance.max_mem_mb,
            log: folder.join("logs/ika-launcher-output.log"), report: recent_report(&folder), folder,
            icon: instance.icon_path.as_deref().map(PathBuf::from),
        }
    }
}

#[derive(Default)]
struct Metrics {
    last: Option<(Instant, u64)>,
    ram: usize,
    cpu: f32,
}

impl Metrics {
    fn read(&mut self, pid: u32, now: Instant) {
        use windows::Win32::{
            Foundation::{CloseHandle, FILETIME},
            System::{
                ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
                Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
            },
        };
        unsafe {
            let Ok(proc) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else { return };
            let mut mem = PROCESS_MEMORY_COUNTERS::default();
            let size = std::mem::size_of_val(&mem) as u32;
            mem.cb = size;
            if GetProcessMemoryInfo(proc, &mut mem, size).is_ok() {
                self.ram = mem.WorkingSetSize / (1024 * 1024);
            }
            let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            if GetProcessTimes(proc, &mut creation, &mut exit, &mut kernel, &mut user).is_ok() {
                let value = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
                let ticks = value(kernel) + value(user);
                if let Some((at, last)) = self.last.replace((now, ticks)) {
                    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
                    self.cpu = ((ticks.saturating_sub(last)) as f32 / 10_000_000.
                        / (now - at).as_secs_f32().max(0.01) / cores as f32 * 100.).clamp(0., 100.);
                }
            }
            let _ = CloseHandle(proc);
        }
    }
}

#[derive(PartialEq)]
struct LogCacheKey {
    width_bits: u32,
    scale_bits: u32,
    revision: u64,
    tail_total: u64,
    clear_count: u64,
    notes_seq: u64,
    filter: String,
    levels: [bool; 3],
}

enum RowVisual {
    Standard {
        level: Level,
        time_galley: std::sync::Arc<egui::Galley>,
        pill_galley: std::sync::Arc<egui::Galley>,
        thread_galley: Option<std::sync::Arc<egui::Galley>>,
        msg_galley: std::sync::Arc<egui::Galley>,
        pill_x: f32,
        pill_w: f32,
        thread_x: f32,
        msg_x: f32,
    },
    Trace {
        badge: Option<std::sync::Arc<egui::Galley>>,
        msg_galley: std::sync::Arc<egui::Galley>,
        msg_x: f32,
        more: bool,
    },
    Ready {
        time_galley: std::sync::Arc<egui::Galley>,
        msg_galley: std::sync::Arc<egui::Galley>,
        pill_x: f32,
        pill_w: f32,
        msg_x: f32,
    },
}

struct CachedRow {
    visual: RowVisual,
    top: f32,
    height: f32,
}

struct LogCache {
    key: LogCacheKey,
    rows: Vec<CachedRow>,
    total_height: f32,
}

const MATRIX_CHARS: &[char] = &[
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M',
    'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm',
    'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
    '!', '@', '#', '$', '%', '^', '&', '*', '(', ')', '-', '_', '+', '=',
    '[', ']', '{', '}', '|', ';', ':', '<', '>', '?', '/', '\\', '~',
    '±', '×', '÷', '≠', '≈', '≤', '≥', '∞', '∑', '∏', '√', '∂', '∆', '∇',
    '∈', '∩', '∪', '⊂', '⊃', '∧', '∨', '¬', '∀', '∃', '⊕', '⊗', '≡',
    'Α', 'Β', 'Γ', 'Δ', 'Ε', 'Ζ', 'Η', 'Θ', 'Λ', 'Ξ', 'Π', 'Σ', 'Φ', 'Ψ', 'Ω',
    'α', 'β', 'γ', 'δ', 'ε', 'ζ', 'η', 'θ', 'λ', 'μ', 'π', 'σ', 'φ', 'ψ', 'ω',
    'Д', 'Ж', 'З', 'И', 'Й', 'Л', 'П', 'Ф', 'Ц', 'Ч', 'Ш', 'Щ', 'Э', 'Ю', 'Я',
    '←', '↑', '→', '↓', '↔', '↕', '─', '│', '┌', '┐', '└', '┘', '┼', '═', '║',
    '▀', '▄', '█', '▌', '▐', '░', '▒', '▓', '■', '□', '▲', '▼', '◆', '○', '●',
];

struct MatrixColumn {
    y: f32,
    speed: f32,
    trail: usize,
    seed: u64,
}

struct MatrixRain {
    cols: Vec<MatrixColumn>,
    last_tick: Option<Instant>,
    elapsed: f32,
    rng: u64,
}

impl MatrixRain {
    fn new() -> Self {
        Self {
            cols: Vec::new(),
            last_tick: None,
            elapsed: 0.0,
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn spawn_column(&mut self, rows: f32, stagger: bool) -> MatrixColumn {
        let speed = 8.5 + self.next_f32() * 10.5;
        let trail = 7 + (self.next_u64() % 14) as usize;
        let y = if stagger {
            -self.next_f32() * (rows + trail as f32)
        } else {
            -(self.next_f32() * 6.0)
        };
        let seed = self.next_u64();
        MatrixColumn { y, speed, trail, seed }
    }

    fn glyph(seed: u64, row: i32, step: u64) -> char {
        let mut h = seed
            ^ (row as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ step.wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 30;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 27;
        MATRIX_CHARS[(h as usize) % MATRIX_CHARS.len()]
    }

    fn paint(&mut self, p: &egui::Painter, rect: Rect, now: Instant) {
        let cell_w = 11.0;
        let cell_h = 14.0;
        let num_cols = ((rect.width() / cell_w).floor() as usize).max(1);
        let rows = (rect.height() / cell_h).ceil();

        let dt = self
            .last_tick
            .map_or(0.016, |prev| (now - prev).as_secs_f32().clamp(0.0, 0.05));
        self.last_tick = Some(now);
        self.elapsed += dt;

        if self.cols.len() < num_cols {
            while self.cols.len() < num_cols {
                let col = self.spawn_column(rows, true);
                self.cols.push(col);
            }
        } else if self.cols.len() > num_cols {
            self.cols.truncate(num_cols);
        }

        let x_offset = (rect.width() - num_cols as f32 * cell_w) * 0.5;
        let time_step = (self.elapsed * 9.0) as u64;
        let mut buf = [0u8; 4];

        for c in 0..num_cols {
            self.cols[c].y += self.cols[c].speed * dt;
            if self.cols[c].y - self.cols[c].trail as f32 > rows + 1.0 {
                self.cols[c] = self.spawn_column(rows, false);
            }

            let col = &self.cols[c];
            let head_row = col.y.floor() as i32;
            let cx = rect.left() + x_offset + (c as f32 + 0.5) * cell_w;

            for i in 0..=col.trail {
                let row = head_row - i as i32;
                let row_f = row as f32;
                if row_f < -1.0 || row_f > rows {
                    continue;
                }
                let cy = rect.top() + (row_f + 0.5) * cell_h;
                let step = if i == 0 {
                    time_step
                } else {
                    (time_step + (row.unsigned_abs() as u64) * 3) / 3
                };
                let ch = Self::glyph(col.seed, row, step);
                let s = ch.encode_utf8(&mut buf);

                let color = if i == 0 {
                    C::from_rgba_unmultiplied(255, 255, 255, 250)
                } else {
                    let t = 1.0 - (i as f32 / col.trail as f32);
                    let alpha = (t * t * 205.0).clamp(10.0, 220.0) as u8;
                    C::from_rgba_unmultiplied(235, 242, 255, alpha)
                };
                p.text(pos2(cx, cy), Align2::CENTER_CENTER, s, FontId::monospace(15.0), color);
            }
        }
    }
}

pub struct Console {
    settings: Settings,
    view: View,
    /// Opacity of the detailed view while it slides in (1 when settled).
    pub detail_opacity: f32,
    /// Opacity of the floating console while Home slides away.
    pub home_opacity: f32,
    instance: Option<Instance>,
    status: Status,
    milestone: Option<Status>,
    detail: String,
    tail: Tail,
    read_pending: bool,
    next_poll: Option<Instant>,
    next_game: Option<Instant>,
    last_game: Option<Instant>,
    game_frame: Duration,
    revision: u64,
    hit: Rect,
    terminal_hit: Rect,
    /// The command bar of the detailed console, blurred behind (the last painted frame).
    bar_glass: Rect,
    files_hit: Rect,
    follow: [bool; 2],
    scroll_anim: [bool; 2],
    auto_scroll: bool,
    arcade_colors: bool,
    clear_count: u64,
    filter: String,
    command: String,
    levels: [bool; 3],
    welcome_notes: Vec<Line>,
    welcome_cleared: bool,
    launch_notes: VecDeque<Line>,
    end_notes: VecDeque<Line>,
    notes: VecDeque<Line>,
    notes_seq: u64,
    log_cache: [Option<LogCache>; 2],
    pointer_owned: bool,
    volume_open: bool,
    prep_started: Option<Instant>,
    started: Option<Instant>,
    pid: Option<u32>,
    metrics: Metrics,
    game: idle::Game,
    keep_perch: bool,
    resize_anim: Option<(Vec2, Instant)>,
    icon: Option<egui::TextureHandle>,
    grass: Option<egui::TextureHandle>,
    report_text: Option<String>,
    latest_text: Option<String>,
    file_layouts: [Option<FileLayout>; 2],
    latest_total_lines: usize,
    latest_truncated: bool,
    latest_stamp: Option<(u64, Option<std::time::SystemTime>)>,
    split: f32,
    report_path: Option<PathBuf>,
    latest_path: Option<PathBuf>,
    crash_search: String,
    latest_search: String,
    audio_ready: bool,
    gfx_ready: bool,
    entered_world: bool,
    ready_in_tail: bool,
    ready_fast_settle: bool,
    ready_due_at: Option<Instant>,
    ready_cap_at: Option<Instant>,
    ready_window_until: Option<Instant>,
    processed_tail: u64,
    ready_banner: Option<(String, String)>,
    session_banner: Option<(String, String)>,
    matrix_rain: MatrixRain,
}

impl Console {
    pub fn new() -> Self {
        let mut settings = std::fs::read(super::storage::native_dir().join(FILE)).ok()
            .and_then(|raw| serde_json::from_slice::<Settings>(&raw).ok()).unwrap_or_default();
        settings.size[0] = settings.size[0].clamp(420., 1360.);
        settings.size[1] = settings.size[1].clamp(245., 940.);
        settings.maze_size[0] = settings.maze_size[0].clamp(420., 1360.);
        settings.maze_size[1] = settings.maze_size[1].clamp(245., 940.);
        settings.volume = settings.volume.min(100);
        settings.maze_volume = settings.maze_volume.min(100);
        let clamp_scale = |s: f32| if s.is_finite() { s.clamp(0.70, 1.80) } else { 1.0 };
        settings.home_text_scale = clamp_scale(settings.home_text_scale);
        settings.detail_text_scale = clamp_scale(settings.detail_text_scale);
        settings.files_text_scale = clamp_scale(settings.files_text_scale);
        let game = idle::Game::new(settings.game);
        Self {
            settings, game, keep_perch: false, resize_anim: None, view: View::Hidden, detail_opacity: 1.0, home_opacity: 1.0, instance: None, status: Status::Idle, milestone: None,
            detail: String::new(), tail: Tail::default(), read_pending: true, next_poll: None, next_game: None, last_game: None, game_frame: crate::COMPOSITOR_FRAME_INTERVAL,
            revision: 0, hit: Rect::NOTHING, terminal_hit: Rect::NOTHING, bar_glass: Rect::NOTHING, files_hit: Rect::NOTHING, follow: [true; 2], scroll_anim: [false; 2], auto_scroll: true, arcade_colors: true, clear_count: 0,
            filter: String::new(), command: String::new(), levels: [true; 3], welcome_notes: Vec::new(), welcome_cleared: false,
            launch_notes: VecDeque::new(), end_notes: VecDeque::new(), notes: VecDeque::new(), notes_seq: 0, log_cache: [None, None],
            pointer_owned: false, volume_open: false, prep_started: None, started: None, pid: None, metrics: Metrics::default(),
            icon: None, grass: None, report_text: None, latest_text: None, file_layouts: [None, None], latest_total_lines: 0, latest_truncated: false, latest_stamp: None, split: 0.5,
            report_path: None, latest_path: None, crash_search: String::new(), latest_search: String::new(),
            audio_ready: false, gfx_ready: false, entered_world: false, ready_in_tail: false, ready_fast_settle: false,
            ready_due_at: None, ready_cap_at: None, ready_window_until: None, processed_tail: 0, ready_banner: None, session_banner: None,
            matrix_rain: MatrixRain::new(),
        }
    }

    pub fn save(&self) {
        if let Ok(raw) = serde_json::to_vec(&self.settings) {
            let _ = super::storage::save_native(FILE, &raw);
        }
    }

    pub fn set_game_frame(&mut self, interval: Duration) {
        self.game_frame = interval;
    }

    pub fn step_minigame(&mut self, now: Instant) -> bool {
        if self.view != View::Home || self.settings.minimized || !self.idle() || !self.game.running() {
            return false;
        }
        if self.last_game.is_some_and(|last| now.saturating_duration_since(last) < Duration::from_millis(2)) {
            return false;
        }
        let elapsed = self.last_game.replace(now).map_or(0., |last| (now - last).as_secs_f64());
        let changed = self.game.tick(elapsed, self.volume());
        self.next_game = self.game.interval().map(|_| now + self.game_frame);
        changed
    }

    pub fn view(&self) -> View { self.view }
    pub fn contains(&self, at: Pos2) -> bool { self.hit.contains(at) }
    pub fn captured(&self) -> bool { self.pointer_owned }
    pub fn capture(&mut self, state: bool) { self.pointer_owned = state; }
    pub fn deadline(&self) -> Option<Instant> {
        let resize_due = self.resize_anim.map(|_| Instant::now() + crate::COMPOSITOR_FRAME_INTERVAL);
        let matrix_due = (self.view == View::Detail && self.detail_opacity > 0.01)
            .then(|| Instant::now() + Duration::from_millis(33));
        self.next_poll
            .into_iter()
            .chain(self.next_game)
            .chain(self.ready_due_at)
            .chain(resize_due)
            .chain(matrix_due)
            .min()
    }

    fn apply_wheel(&mut self, at: Pos2, steps: f32) -> Option<bool> {
        if steps == 0.0 {
            return None;
        }
        let target = match self.view {
            View::Hidden => return None,
            View::Home if !self.settings.minimized && !self.idle() && self.hit.contains(at) => {
                &mut self.settings.home_text_scale
            }
            View::Detail if self.files_hit.contains(at) => &mut self.settings.files_text_scale,
            View::Detail if self.terminal_hit.contains(at) || self.hit.contains(at) => {
                &mut self.settings.detail_text_scale
            }
            _ => return None,
        };
        let next = ((*target + steps.signum() * 0.08) * 100.0).round() / 100.0;
        let next = next.clamp(0.70, 1.80);
        let changed = (next - *target).abs() > f32::EPSILON;
        if changed {
            *target = next;
        }
        Some(changed)
    }

    pub fn wheel(&mut self, at: Pos2, steps: f32) -> bool {
        match self.apply_wheel(at, steps) {
            Some(changed) => {
                if changed {
                    self.save();
                }
                true
            }
            None => false,
        }
    }

    pub fn set_appearance(&mut self, auto_scroll: bool, arcade_colors: bool) {
        self.auto_scroll = auto_scroll;
        if self.arcade_colors != arcade_colors {
            self.arcade_colors = arcade_colors;
            self.log_cache = [None, None];
        }
    }

    pub fn pause_game(&mut self) -> bool {
        let changed = self.game.running() || self.volume_open;
        self.game.pause();
        self.volume_open = false;
        self.last_game = None;
        self.next_game = None;
        changed
    }

    pub fn tick(&mut self, view: View, selected: Option<(&minecraft::Instance, &Game)>, now: Instant) -> bool {
        let was_maze = self.maze_mode();
        let mut changed = view != self.view;
        if changed {
            self.view = view;
            self.hit = Rect::NOTHING;
            self.pointer_owned = false;
            self.volume_open = false;
            self.resize_anim = None;
            self.keep_perch = false;
            if view == View::Detail || self.pid.is_some() { self.read_pending = true; }
            self.next_game = None;
            self.last_game = None;
            self.game.pause();
        }
        let current = selected.map(|(inst, _)| inst.path.as_str());
        if current != self.instance.as_ref().map(|inst| inst.key.as_str()) {
            self.instance = selected.map(|(inst, _)| Instance::new(inst));
            self.tail = Tail::default();
            self.status = Status::Idle;
            self.milestone = None;
            self.detail.clear();
            self.read_pending = true;
            self.next_poll = None;
            self.prep_started = None;
            self.started = None;
            self.pid = None;
            self.follow = [self.auto_scroll; 2];
            self.clear_count = 0;
            self.welcome_notes.clear();
            self.welcome_cleared = false;
            self.launch_notes.clear();
            self.end_notes.clear();
            self.notes.clear();
            self.notes_seq = self.notes_seq.wrapping_add(1);
            self.icon = None;
            self.report_text = None;
            self.report_path = None;
            self.latest_text = None;
            self.clear_file_layouts();
            self.latest_total_lines = 0;
            self.latest_truncated = false;
            self.latest_path = None;
            self.crash_search.clear();
            self.latest_search.clear();
            self.reset_startup_markers();
            self.latest_stamp = None;
            self.revision = self.revision.wrapping_add(1);
            changed = true;
        }
        let state = selected.map_or(&Game::Idle, |(_, state)| state);
        let (status, pid, detail) = match state {
            Game::Idle => (Status::Idle, None, ""),
            Game::Preparing(message) => (Status::Preparing, None, message.as_str()),
            Game::Loading(pid) => (Status::Loading, Some(*pid), ""),
            Game::Running(pid) => (Status::Running, Some(*pid), ""),
            Game::Closed => (Status::Closed, None, ""),
            Game::Failed(message) => (Status::Failed, None, message.as_str()),
            Game::Crashed(message) => (Status::Crashed, None, message.as_str()),
        };
        if status != self.status || detail != self.detail {
            if status == Status::Preparing && self.status != Status::Preparing {
                self.tail = Tail::default();
                self.follow = [self.auto_scroll; 2];
                self.clear_count = 0;
                self.ensure_welcome();
                self.launch_notes.clear();
                self.end_notes.clear();
                self.reset_startup_markers();
                self.prep_started = Some(now);
                self.notes_seq = self.notes_seq.wrapping_add(1);
                if let Some(inst) = &self.instance {
                    self.push_launch_note(Level::Launcher, &format!("Iniciando {}...", inst.name));
                }
            }
            if status == Status::Preparing && !detail.is_empty() {
                self.push_launch_note(Level::Launcher, detail);
            } else if status == Status::Failed && !detail.is_empty() {
                self.push_launch_note(Level::Error, detail);
            }
            if status != self.status {
                self.read_pending = true;
                if matches!(status, Status::Closed | Status::Crashed) {
                    let now_hms = local_time_hms();
                    let closing = if status == Status::Crashed {
                        if detail.is_empty() {
                            "Minecraft se cerró inesperadamente.".into()
                        } else {
                            format!("Minecraft se cerró inesperadamente ({detail}).")
                        }
                    } else {
                        "Minecraft se cerró correctamente.".into()
                    };
                    self.end_notes.push_back(Line {
                        time: now_hms.clone(),
                        level: if status == Status::Crashed { Level::Error } else { Level::Info },
                        thread: String::new(),
                        text: closing,
                    });
                    if let Some(start) = self.started.take().or(self.prep_started.take()) {
                        let elapsed = now.saturating_duration_since(start);
                        self.session_banner = Some((
                            now_hms,
                            format!("Tiempo de ejecución: {}", format_session_duration(elapsed)),
                        ));
                    }
                    self.notes_seq = self.notes_seq.wrapping_add(1);
                }
                if matches!(status, Status::Closed | Status::Crashed | Status::Failed)
                    && let Some(inst) = &mut self.instance {
                    inst.report = recent_report(&inst.folder);
                    self.report_text = None;
                    self.file_layouts[0] = None;
                    self.report_path = inst.report.clone();
                }
            }
            self.status = status;
            self.detail = detail.into();
            changed = true;
        }
        if self.pid != pid {
            self.pid = pid;
            self.metrics = Metrics::default();
            if pid.is_some() {
                if let Some((instance, _)) = selected {
                    let folder = minecraft::game_folder(instance);
                    if let Some(current) = &mut self.instance && current.folder != folder {
                        current.log = folder.join("logs/ika-launcher-output.log");
                        current.report = recent_report(&folder);
                        current.folder = folder;
                        self.report_text = None;
                        self.latest_stamp = None;
                        self.latest_text = None;
                        self.file_layouts = [None, None];
                        self.latest_total_lines = 0;
                        self.latest_truncated = false;
                    }
                }
                self.started = Some(now);
                self.milestone = None;
                self.reset_startup_markers();
                self.tail = Tail::default();
                self.end_notes.clear();
                self.clear_count = 0;
            }
        }
        if view == View::Hidden { self.next_poll = None; return changed; }

        let expanded = view == View::Detail || !self.settings.minimized;
        let poll_due = self.read_pending || pid.is_some() && self.next_poll.is_none_or(|at| now >= at);
        let tracking = self.instance.is_some() && expanded && status.has_game_output();
        if let Some((log_path, report_path, latest)) = self
            .instance
            .as_ref()
            .filter(|_| poll_due && (tracking || view == View::Detail))
            .map(|inst| (inst.log.clone(), inst.report.clone(), inst.folder.join("logs/latest.log")))
        {
            if tracking {
                if self.tail.read(&log_path, pid.is_none()) {
                    changed = true;
                }
                if self.processed_tail < self.tail.total {
                    self.process_new_tail_milestones(now);
                    changed = true;
                }
                if matches!(status, Status::Closed | Status::Crashed)
                    && self.ready_banner.is_none()
                    && self.audio_ready
                    && self.gfx_ready
                {
                    self.push_ready_line(None);
                    changed = true;
                }
            }
            if view == View::Detail && let Some(pid) = pid {
                self.metrics.read(pid, now);
                changed = true;
            }
            if view == View::Detail {
                if self.report_text.is_none() {
                    self.report_path = report_path.clone();
                    self.report_text = report_path.as_ref().and_then(|path| file_excerpt_stats(path, false)).map(|ex| ex.text);
                }
                self.latest_path = Some(latest.clone());
                let stamp = latest.metadata().ok().map(|meta| (meta.len(), meta.modified().ok()));
                if stamp != self.latest_stamp {
                    self.latest_stamp = stamp;
                    self.file_layouts[1] = None;
                    if let Some(ex) = file_excerpt_stats(&latest, true) {
                        self.latest_text = Some(ex.text);
                        self.latest_total_lines = ex.total_lines;
                        self.latest_truncated = ex.truncated;
                    } else {
                        self.latest_text = None;
                        self.latest_total_lines = 0;
                        self.latest_truncated = false;
                    }
                    changed = true;
                }
            }
            self.read_pending = false;
            self.next_poll = if pid.is_some() { Some(now + Duration::from_millis(350)) } else { None };
        } else if !tracking {
            self.next_poll = None;
        }
        if tracking && self.ready_banner.is_none() && self.ready_due_at.is_some_and(|at| now >= at) {
            self.push_ready_line(None);
            changed = true;
        }
        if view == View::Detail && self.welcome_notes.is_empty() && !self.welcome_cleared && self.clear_count == 0 {
            self.ensure_welcome();
            changed = true;
        }
        if view == View::Home && !self.settings.minimized && was_maze != self.maze_mode() {
            let from_size = if self.hit.is_positive() {
                self.hit.size()
            } else {
                Vec2::from(if was_maze { self.settings.maze_size } else { self.settings.size })
            };
            self.resize_anim = Some((from_size, now));
            changed = true;
        }
        if let Some((_, started)) = self.resize_anim {
            if now.saturating_duration_since(started).as_secs_f32() >= RESIZE_ANIM_SECS {
                self.resize_anim = None;
            }
            changed = true;
        }
        let interval = (view == View::Home && expanded && self.idle())
            .then(|| self.game.interval().map(|base| if self.game.running() { self.game_frame.min(base) } else { base }))
            .flatten();
        if interval.is_some() {
            if self.next_game.is_none_or(|at| now >= at) {
                let elapsed = self.last_game.replace(now).map_or(0., |last| (now-last).as_secs_f64());
                changed |= self.game.tick(elapsed, self.volume());
                let next_step = self.game.interval().map(|base| if self.game.running() { self.game_frame.min(base) } else { base });
                self.next_game = next_step.map(|step| now + step);
            }
        } else {
            if !self.idle() {
                self.game.pause();
                self.keep_perch = false;
            }
            self.next_game = None;
            self.last_game = None;
        }
        if self.game.running() {
            self.keep_perch = false;
        }
        changed
    }

    fn reset_startup_markers(&mut self) {
        self.scroll_anim = [false; 2];
        self.audio_ready = false;
        self.gfx_ready = false;
        self.entered_world = false;
        self.ready_in_tail = false;
        self.ready_fast_settle = false;
        self.ready_due_at = None;
        self.ready_cap_at = None;
        self.ready_window_until = None;
        self.processed_tail = 0;
        self.ready_banner = None;
        self.session_banner = None;
    }

    fn remove_ready_line(&mut self) -> Option<usize> {
        let pos = self.tail.lines.iter().position(|l| l.level == Level::Ready)?;
        let first = self.tail.total.saturating_sub(self.tail.lines.len() as u64);
        if first + pos as u64 >= self.clear_count {
            self.tail.remove_line(pos);
        } else {
            return None;
        }
        self.ready_in_tail = false;
        self.ready_banner = None;
        Some(pos)
    }

    fn push_ready_line(&mut self, pos: Option<usize>) {
        if self.ready_banner.is_some() {
            return;
        }
        let bound = pos.unwrap_or(self.tail.lines.len()).min(self.tail.lines.len());
        let time = self.tail.lines
            .iter()
            .take(bound)
            .rev()
            .find(|l| !l.time.is_empty())
            .map(|l| l.time.clone())
            .unwrap_or_else(local_time_hms);
        let msg = "Minecraft está listo: entra a un mundo X)".to_owned();
        self.ready_banner = Some((time.clone(), msg.clone()));
        self.ready_in_tail = true;
        self.ready_fast_settle = false;
        self.ready_due_at = None;
        self.ready_cap_at = None;
        let idx = pos.unwrap_or(self.tail.lines.len());
        self.tail.insert_line(
            idx,
            Line {
                time,
                level: Level::Ready,
                thread: String::new(),
                text: msg,
            },
        );
        self.processed_tail = self.tail.total;
    }

    fn process_new_tail_milestones(&mut self, now: Instant) {
        let new_count = (self.tail.total - self.processed_tail) as usize;
        let start = self.tail.lines.len().saturating_sub(new_count);
        let mut pre_stop_or_world: Option<usize> = None;
        let mut trailing_startup = false;
        let mut saw_game_took = false;
        for idx in start..self.tail.lines.len() {
            let line = &self.tail.lines[idx];
            if line.level == Level::Ready {
                continue;
            }
            let t = line.text.to_ascii_lowercase();
            if t.contains("sound engine started") || t.contains("openal initialized") || t.contains("soundsystem starting up") {
                self.audio_ready = true;
            }
            if t.contains("textures-atlas")
                || t.contains("narrator library")
                || t.contains("narrator successfully")
                || (t.contains("created: ") && t.contains('x') && t.chars().any(|c| c.is_ascii_digit()))
            {
                self.gfx_ready = true;
            }
            if t.contains("game took ") && t.contains("seconds to start") {
                saw_game_took = true;
            }
            let stopping = t == "stopping!" || t.starts_with("stopping!") || t == "stopping";
            let mut entering_world = false;
            if t.contains("preparing spawn area")
                || t.contains("preparing start region")
                || t.contains("starting integrated minecraft server")
            {
                if !matches!(self.milestone, Some(Status::World | Status::Playing)) {
                    self.milestone = Some(Status::World);
                    entering_world = true;
                }
            } else if t.contains("connecting to ") && !t.contains("connecting to essential") {
                if self.milestone != Some(Status::Playing) {
                    self.milestone = Some(Status::Connecting);
                    entering_world = true;
                }
            } else if t.contains("logged in with entity id")
                || t.contains("joined the game")
                || (t.contains("loaded ") && t.contains(" advancements"))
            {
                self.milestone = Some(Status::Playing);
                entering_world = true;
            } else if (t.contains("stopping singleplayer server") || t.contains("stopping server"))
                && self.milestone == Some(Status::Playing)
            {
                self.milestone = Some(Status::Menu);
            }
            if entering_world {
                self.entered_world = true;
            }
            if pre_stop_or_world.is_none() {
                if (stopping && self.audio_ready && self.gfx_ready) || entering_world {
                    pre_stop_or_world = Some(idx);
                } else if self.audio_ready && self.gfx_ready {
                    trailing_startup = true;
                }
            }
        }
        if self.milestone.is_none() && self.audio_ready && self.gfx_ready {
            self.milestone = Some(Status::Menu);
            self.ready_window_until.get_or_insert_with(|| now + Duration::from_secs(12));
        }
        // If Ready settled before a late startup burst (e.g. ModernFix "Game took ..."),
        // relocate it below those trailing menu lines until the user leaves Menu or closes.
        if self.ready_banner.is_some()
            && !self.entered_world
            && self.milestone == Some(Status::Menu)
            && matches!(self.status, Status::Loading | Status::Running)
            && trailing_startup
            && (saw_game_took || self.ready_window_until.is_some_and(|u| now <= u))
            && let Some(removed_pos) = self.remove_ready_line()
        {
            if let Some(pos) = pre_stop_or_world.as_mut()
                && removed_pos < *pos
            {
                *pos -= 1;
            }
        }
        if let Some(pos) = pre_stop_or_world {
            if self.ready_banner.is_none() {
                self.push_ready_line(Some(pos));
            }
        } else if self.ready_banner.is_none() && self.audio_ready && self.gfx_ready {
            if saw_game_took {
                self.ready_fast_settle = true;
            }
            let cap = *self.ready_cap_at.get_or_insert_with(|| now + Duration::from_secs(6));
            if self.ready_due_at.is_none() || trailing_startup || saw_game_took {
                let delay = if self.ready_fast_settle {
                    Duration::from_millis(350)
                } else {
                    Duration::from_millis(1600)
                };
                self.ready_due_at = Some((now + delay).min(cap));
            }
        }
        self.processed_tail = self.tail.total;
    }

    fn idle(&self) -> bool {
        self.status == Status::Idle || self.status == Status::Closed && self.tail.lines.is_empty()
    }

    fn maze_mode(&self) -> bool { self.idle() && self.settings.game == idle::Kind::V }
    pub fn maze_active(&self) -> bool {
        self.view == View::Home && !self.settings.minimized && self.maze_mode()
    }

    fn body(r: Rect) -> Rect {
        Rect::from_min_max(r.min + vec2(12.,48.), r.max - vec2(12.,70.))
    }

    fn volume_rect(r: Rect) -> Rect {
        Rect::from_min_size(r.right_top() + vec2(-234.,49.), vec2(178.,42.))
    }

    pub fn dino_event(&mut self, window: &Window, pointer: Option<Pos2>, event: &winit::event::WindowEvent, keyboard_available: bool, popup: bool) -> bool {
        use idle::{DinoButton::*, VButton};
        use winit::{event::{WindowEvent, MouseButton}, keyboard::{PhysicalKey, KeyCode}};
        if self.view != View::Home || !self.idle() || self.settings.minimized {
            return false;
        }
        let allowed = || {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState,VK_CONTROL,VK_MENU,VK_LWIN,VK_RWIN};
            [VK_CONTROL,VK_MENU,VK_LWIN,VK_RWIN].into_iter().all(|key| unsafe { GetKeyState(i32::from(key.0)) >= 0 })
        };
        if self.maze_mode() {
            let WindowEvent::KeyboardInput { event, .. } = event else { return false; };
            if !event.state.is_pressed() || event.repeat || popup || !keyboard_available || !allowed() {
                return false;
            }
            let button = match event.physical_key {
                PhysicalKey::Code(KeyCode::ArrowRight | KeyCode::KeyD) => VButton::Right,
                PhysicalKey::Code(KeyCode::ArrowUp | KeyCode::KeyW) => VButton::Up,
                PhysicalKey::Code(KeyCode::ArrowLeft | KeyCode::KeyA) => VButton::Left,
                PhysicalKey::Code(KeyCode::ArrowDown | KeyCode::KeyS) => VButton::Down,
                PhysicalKey::Code(KeyCode::Space | KeyCode::Enter) => VButton::Start,
                PhysicalKey::Code(KeyCode::KeyP | KeyCode::Escape) => VButton::Pause,
                _ => return false,
            };
            let was_running = self.game.running();
            if !self.game.v_input(button, self.volume()) {
                return false;
            }
            if !was_running && self.game.running() {
                let now = Instant::now();
                self.last_game = Some(now);
                self.next_game = self.game.interval().map(|i| now + i);
            }
            return true;
        }
        let (button, pressed) = match event {
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let r = self.floating_rect(window);
                if state.is_pressed() && (popup || !allowed() || !pointer.is_some_and(|p|
                    Self::body(r).contains(p) && !(self.volume_open && Self::volume_rect(r).contains(p))))
                { return false; }
                (Mouse, state.is_pressed())
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state.is_pressed() && (event.repeat || popup || !keyboard_available || !allowed()) { return false; }
                let button = match event.physical_key {
                    PhysicalKey::Code(KeyCode::Space) => Space,
                    PhysicalKey::Code(KeyCode::ArrowUp) => Up,
                    PhysicalKey::Code(KeyCode::KeyW) => W,
                    PhysicalKey::Code(KeyCode::ArrowDown) => Down,
                    PhysicalKey::Code(KeyCode::KeyS) => S,
                    _ => return false,
                };
                (button,event.state.is_pressed())
            }
            _ => return false,
        };
        let was_running = self.game.running();
        if !self.game.dino_input(button,pressed,self.volume()) { return false; }
        if !was_running && self.game.running() {
            let now = Instant::now();
            self.last_game = Some(now);
            self.next_game = self.game.interval().map(|i| now + i);
        }
        true
    }

    fn volume(&self) -> u8 {
        if self.maze_mode() { self.settings.maze_volume } else { self.settings.volume }
    }

    fn display_status(&self) -> Status {
        if matches!(self.status, Status::Running | Status::Loading) {
            self.milestone.unwrap_or(self.status)
        } else { self.status }
    }

    fn stage(window: &Window) -> Rect {
        let dpi = crate::ui_scale(window);
        let size = window.inner_size();
        Rect::from_min_max(pos2(12., 112.), pos2(
            (size.width as f32 / dpi - 12.).max(13.),
            ((size.height as f32 - dock::reserved_height(window)) / dpi - 10.).max(113.),
        ))
    }

    fn floating_rect_at(&self, window: &Window, now: Instant) -> Rect {
        let stage = Self::stage(window);
        let target = Vec2::from(if self.maze_mode() { self.settings.maze_size } else { self.settings.size }).min(stage.size());
        let full = if let Some((from, started)) = self.resize_anim
            && !self.settings.minimized
        {
            let t = (now.saturating_duration_since(started).as_secs_f32() / RESIZE_ANIM_SECS).clamp(0.0, 1.0);
            let k = crate::titlebar::ease(t, [0.16, 1.0, 0.3, 1.0]);
            (from + (target - from) * k).min(stage.size())
        } else {
            target
        };
        let size = if self.settings.minimized { vec2(48., 48.).min(stage.size()) } else { full };
        let [x, y] = self.settings.origin.unwrap_or([stage.right() - size.x, stage.top()]);
        let origin = pos2(x, y).clamp(stage.min, stage.max - size);
        Rect::from_min_size(origin, size)
    }

    fn floating_rect(&self, window: &Window) -> Rect {
        self.floating_rect_at(window, Instant::now())
    }

    /// The rectangle blurred behind the console and its corner radius: the floating console on
    /// Inicio, or the command bar of the detailed console once it has slid in.
    pub fn glass(&self, window: &Window, view: View) -> Option<(Rect, f32)> {
        match view {
            View::Home if !self.settings.minimized => Some((self.floating_rect(window), 20.0)),
            // from the first frame of the slide, following the bar (bar_glass is where it is drawn)
            View::Detail if self.bar_glass.is_positive() && self.detail_opacity > 0.0 => Some((self.bar_glass, 12.0)),
            _ => None,
        }
    }

    pub fn minigame_running(&self) -> bool {
        self.view == View::Home && !self.settings.minimized && self.idle() && self.game.running()
    }

    pub fn minigame_perch(&self, window: &Window) -> Option<Pos2> {
        if self.view == View::Home
            && !self.settings.minimized
            && self.idle()
            && (self.game.running() || self.game.paused() || self.keep_perch)
        {
            let r = self.floating_rect(window);
            let perch_x = (r.left() + r.width() * 0.38).clamp(r.left() + 240., r.right() - 110.);
            let perch_y = r.top() - 22.0;
            Some(pos2(perch_x, perch_y))
        } else {
            None
        }
    }

    pub fn paint(&mut self, ui: &mut Ui, window: &Window, glass: bool, now: Instant) -> Option<Action> {
        match self.view {
            View::Home => {
                self.terminal_hit = Rect::NOTHING;
                self.files_hit = Rect::NOTHING;
                self.bar_glass = Rect::NOTHING;
                self.paint_home(ui, window, glass, now)
            }
            View::Detail => self.paint_detail(ui, window, glass, now),
            _ => {
                self.bar_glass = Rect::NOTHING;
                self.hit = Rect::NOTHING;
                self.terminal_hit = Rect::NOTHING;
                self.files_hit = Rect::NOTHING;
                None
            }
        }
    }

    fn paint_home(&mut self, ui: &mut Ui, window: &Window, glass: bool, now: Instant) -> Option<Action> {
        let r = self.floating_rect_at(window, now);
        if self.resize_anim.is_some() {
            ui.ctx().request_repaint();
        }
        self.hit = r;
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("floating-instance-console"));
        // Non-modal: the launcher continues to handle input outside these bounds.
        let ctx = ui.ctx().clone();
        egui::Area::new(layer.id).order(layer.order).fixed_pos(r.min)
            .default_size(r.size()).fade_in(false).movable(false).constrain(false)
            .show(&ctx, |ui| {
                ui.set_min_size(r.size());
                ui.multiply_opacity(self.home_opacity);
                let p = ui.painter().with_clip_rect(r.expand(18.));
                if self.settings.minimized {
                    p.rect(r, 14., C::from_rgb(14, 9, 32), Stroke::new(1.5, C::from_rgba_unmultiplied(168, 85, 247, 153)), egui::StrokeKind::Inside);
                    terminal_icon(&p, r.center(), C::from_rgb(192, 132, 252));
                    let tile = ui.interact(r, ui.id().with("restore"), Sense::click_and_drag())
                        ;
                    if tile.clicked() {
                        self.settings.minimized = false;
                        self.save();
                        ui.ctx().request_repaint();
                    }
                    self.move_by(window, r, &tile);
                    return None;
                }

                let fill_alpha = if glass { 204 } else { 245 };
                p.rect_filled(r, 20., C::from_rgba_unmultiplied(4, 4, 22, fill_alpha));
                let body = Self::body(r);
                let bar = Rect::from_min_size(r.min, vec2((r.width() - 90.).max(1.), 46.));
                let drag = ui.interact(bar, ui.id().with("move"), Sense::drag());
                if drag.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
                }
                self.move_by(window, r, &drag);
                terminal_icon(&p, r.min + vec2(22., 24.), WHITE);
                p.text(r.min + vec2(38., 24.), Align2::LEFT_CENTER, "Consola de la instancia", semibold(14.), WHITE);
                let minimize = icon_button(ui, r.right_top() + vec2(-24., 24.), "–", "Minimizar a cuadrado flotante");
                if minimize.clicked() {
                    self.settings.origin = Some([r.min.x, r.min.y]);
                    self.settings.minimized = true;
                    self.volume_open = false;
                    self.resize_anim = None;
                    self.keep_perch = false;
                    self.game.pause();
                    self.save();
                    ui.ctx().request_repaint();
                    return None;
                }
                if self.idle() {
                    let level = self.volume();
                    let volume = icon_button(ui, r.right_top() + vec2(-56., 24.), if level == 0 { "♩" } else { "♪" }, "Volumen de minijuegos");
                    if volume.clicked() { self.volume_open = !self.volume_open; }
                    let was_running = self.game.running();
                    let command = self.game.paint(ui, body, level);
                    if !was_running && self.game.running() {
                        let now = Instant::now();
                        self.last_game = Some(now);
                        self.next_game = self.game.interval().map(|i| now + i);
                    }
                    if let Some(kind) = command {
                        let from_size = r.size();
                        self.keep_perch = self.game.running() || self.game.paused() || self.keep_perch;
                        self.settings.game = kind;
                        self.game = idle::Game::new(kind);
                        self.volume_open = false;
                        self.resize_anim = Some((from_size, now));
                        self.save();
                        ui.ctx().request_repaint();
                    }
                    if self.volume_open {
                        let flyout = Self::volume_rect(r);
                        p.rect(flyout, 10., C::from_rgb(16, 13, 35), Stroke::new(1., C::from_rgb(81, 66, 104)), egui::StrokeKind::Inside);
                        let level = if self.maze_mode() { &mut self.settings.maze_volume } else { &mut self.settings.volume };
                        let slider = ui.put(flyout.shrink2(vec2(10., 6.)), egui::Slider::new(level, 0..=100).suffix("%"));
                        if slider.drag_stopped() || slider.changed() && !slider.dragged() { self.save(); }
                    }
                } else {
                    self.paint_log(ui, body, false);
                }
                let footer_y = r.bottom() - 25.;
                let status = self.display_status();
                status_icon(&p, pos2(r.left() + 26., footer_y), status);
                let text_pos = pos2(r.left() + 44., footer_y);
                p.text(text_pos, Align2::LEFT_CENTER, status.text(), semibold(13.5), status.tint());
                let text_w = p.layout_no_wrap(status.text().into(), semibold(13.5), status.tint()).size().x;
                let version = self.instance.as_ref().map_or("", |inst| &inst.version);
                let runtime = if version.is_empty() { "1.21.1" } else { version };
                let divider_x = text_pos.x + text_w + 14.;
                let button_left = r.right() - 228.;
                if divider_x + 150. < button_left {
                    p.line_segment([pos2(divider_x, footer_y - 7.), pos2(divider_x, footer_y + 7.)], Stroke::new(1., C::from_rgba_unmultiplied(232, 121, 249, 102)));
                    p.text(pos2(divider_x + 14., footer_y), Align2::LEFT_CENTER, format!("Runtime: {runtime}"), FontId::monospace(13.5), C::from_rgb(141, 162, 191));
                }
                let button = Rect::from_center_size(pos2(r.right() - 114., footer_y), vec2(204., 38.));
                let detail = ui.interact(button, ui.id().with("details"), Sense::click());
                let color = if detail.hovered() { C::from_rgb(108, 50, 255) } else { PURPLE };
                let shadow_rect = button.translate(vec2(0., 3.));
                p.rect_filled(shadow_rect, 19., C::from_rgba_unmultiplied(88, 32, 255, 60));
                p.rect_filled(button, 19., color);
                p.text(button.center(), Align2::CENTER_CENTER, "Abrir consola detallada", semibold(13.5), C::WHITE);
                let grip = Rect::from_center_size(r.right_bottom() - vec2(8., 8.), vec2(18., 18.));
                let resize = ui.interact(grip, ui.id().with("resize"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeNwSe);
                if resize.hovered() || resize.dragged() {
                    let at = grip.center() + vec2(1., 2.);
                    for n in [0., 4.] {
                        p.line_segment([at - vec2(7. - n, 0.), at + vec2(0., -7. + n)], Stroke::new(1., MUTED));
                    }
                }
                let delta = resize.drag_delta();
                if delta != Vec2::ZERO {
                    self.resize_anim = None;
                    let limit = (Self::stage(window).max - r.min).max(Vec2::splat(1.));
                    let size = (r.size() + delta).max(vec2(420., 245.)).min(limit);
                    self.settings.origin = Some([r.min.x, r.min.y]);
                    if self.maze_mode() { self.settings.maze_size = [size.x, size.y]; }
                    else { self.settings.size = [size.x, size.y]; }
                }
                if resize.drag_stopped() { self.save(); }
                detail.clicked().then_some(Action::Detail)
            }).inner
    }

    fn move_by(&mut self, window: &Window, r: Rect, response: &Response) {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            let stage = Self::stage(window);
            let next = (r.min + delta).clamp(stage.min, stage.max - r.size());
            self.settings.origin = Some([next.x, next.y]);
        }
        if response.drag_stopped() { self.save(); }
    }

    fn ensure_welcome(&mut self) {
        if !self.welcome_notes.is_empty() || self.welcome_cleared {
            return;
        }
        let now_hms = local_time_hms();
        self.welcome_notes.push(Line {
            time: now_hms.clone(),
            level: Level::Launcher,
            thread: String::new(),
            text: "Ika Launcher Console Terminal inicializado con soporte en tiempo real.".into(),
        });
        self.welcome_notes.push(Line {
            time: now_hms,
            level: Level::Info,
            thread: String::new(),
            text: "Listo para monitorizar registros de instancias y mods.".into(),
        });
        self.notes_seq = self.notes_seq.wrapping_add(1);
    }

    fn push_launch_note(&mut self, level: Level, text: &str) {
        if text.is_empty() {
            return;
        }
        let now_hms = local_time_hms();
        if let Some(prefix) = text.split_once('(').filter(|(_, rest)| rest.contains('%')).map(|(p, _)| p)
            && let Some(last) = self.launch_notes.back_mut()
            && last.level == level
            && last.text.starts_with(prefix)
        {
            last.time = now_hms;
            last.text = text.to_owned();
        } else {
            if self.launch_notes.len() >= 100 {
                self.launch_notes.pop_front();
            }
            self.launch_notes.push_back(Line {
                time: now_hms,
                level,
                thread: String::new(),
                text: text.to_owned(),
            });
        }
        self.notes_seq = self.notes_seq.wrapping_add(1);
    }

    fn selected_lines(&self, detail: bool) -> impl Iterator<Item = &Line> {
        let query = self.filter.trim().to_lowercase();
        self.welcome_notes
            .iter()
            .chain(self.launch_notes.iter())
            .chain(self.tail.after(if detail { self.clear_count } else { 0 }))
            .chain(self.end_notes.iter())
            .chain(self.notes.iter().filter(move |_| detail))
            .filter(move |line| !detail || (
                self.levels[match line.level { Level::Info | Level::Launcher | Level::Ready => 0, Level::Warn => 1, Level::Error => 2 }]
                    && (query.is_empty() || line.text.to_lowercase().contains(&query) || line.thread.to_lowercase().contains(&query))
            ))
    }

    fn build_log_cache(&self, ui: &Ui, row_w: f32, detail: bool, key: LogCacheKey) -> LogCache {
        let s = if detail { self.settings.detail_text_scale } else { self.settings.home_text_scale };
        let font_size = (if detail { 13.5 } else { 14. }) * s;
        let pad_x = 8.;
        let gap = 10. * s;
        let pill_w = 54. * s;
        let line_h = (22. * s).round();
        let wrap_token_text = |text: &str, size: f32, first_limit: f32, max_width: f32| -> String {
            if text.len() < 32
                || !text.chars().any(|c| matches!(c, '\\' | '/' | ':' | '.' | '-' | '_'))
            {
                return text.to_owned();
            }
            let font_id = FontId::monospace(size);
            let measure = |s: &str| -> f32 {
                ui.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font_id.clone(), WHITE)).size().x
            };
            let space_w = measure(" ");
            let mut out = String::with_capacity(text.len() + 8);
            let mut cur_x = 0.0f32;
            let mut line_limit = (first_limit - 4.).max(40.);
            let full_limit = (max_width - 4.).max(40.);
            for (idx, word) in text.split(' ').enumerate() {
                let word_w = measure(word);
                let needed = if idx > 0 && cur_x > 0.0 { space_w + word_w } else { word_w };
                if word.len() < 28 || cur_x + needed <= line_limit {
                    if idx > 0 {
                        if cur_x + needed > line_limit {
                            out.push('\n');
                            cur_x = word_w;
                            line_limit = full_limit;
                        } else {
                            out.push(' ');
                            cur_x += needed;
                        }
                    } else {
                        cur_x += word_w;
                    }
                    out.push_str(word);
                    continue;
                }
                if idx > 0 {
                    if cur_x > 0.0 && line_limit - cur_x < 60.0 {
                        out.push('\n');
                        cur_x = 0.0;
                        line_limit = full_limit;
                    } else if cur_x > 0.0 {
                        out.push(' ');
                        cur_x += space_w;
                    }
                }
                let mut seg = String::new();
                let mut start = 0;
                for (i, ch) in word.char_indices() {
                    if matches!(ch, '\\' | '/' | ':' | '.' | '-' | '_') {
                        let end = i + ch.len_utf8();
                        let piece = &word[start..end];
                        let candidate = if seg.is_empty() {
                            piece.to_owned()
                        } else {
                            format!("{seg}{piece}")
                        };
                        if !seg.is_empty() && cur_x + measure(&candidate) > line_limit {
                            out.push_str(&seg);
                            out.push('\n');
                            cur_x = 0.0;
                            line_limit = full_limit;
                            seg.clear();
                            seg.push_str(piece);
                        } else {
                            seg = candidate;
                        }
                        start = end;
                    }
                }
                if start < word.len() {
                    let tail = &word[start..];
                    let candidate = if seg.is_empty() {
                        tail.to_owned()
                    } else {
                        format!("{seg}{tail}")
                    };
                    if !seg.is_empty() && cur_x + measure(&candidate) > line_limit {
                        out.push_str(&seg);
                        out.push('\n');
                        out.push_str(tail);
                        cur_x = measure(tail);
                        line_limit = full_limit;
                    } else {
                        out.push_str(&candidate);
                        cur_x += measure(&candidate);
                    }
                } else {
                    cur_x += measure(&seg);
                    out.push_str(&seg);
                }
            }
            out
        };
        let make_job = |text: &str, leading_space: f32, size: f32, color: C, wrap_width: f32| {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                text,
                leading_space,
                egui::TextFormat {
                    font_id: FontId::monospace(size),
                    color,
                    line_height: Some(line_h),
                    valign: egui::Align::Center,
                    ..Default::default()
                },
            );
            job.wrap = egui::text::TextWrapping {
                max_width: wrap_width,
                break_anywhere: false,
                ..Default::default()
            };
            job
        };

        let mut rows = Vec::new();
        let mut y = 0.;
        for line in self.selected_lines(detail) {
            if line.level == Level::Ready {
                let time = if line.time.is_empty() { "--:--:--" } else { line.time.as_str() };
                let time_galley = ui.fonts_mut(|f| f.layout_job(make_job(time, 0., 12.5 * s, C::from_rgb(129, 140, 248), f32::INFINITY)));
                let pill_x = pad_x + time_galley.size().x + gap;
                let msg_x = pill_x + pill_w + gap;
                let msg_width = (row_w - msg_x - pad_x).max(60.);
                let mut msg_job = egui::text::LayoutJob::default();
                msg_job.append(
                    &line.text,
                    0.,
                    egui::TextFormat {
                        font_id: FontId::new(13.5 * s, FontFamily::Name("ika-mono-bold".into())),
                        color: C::from_rgb(167, 243, 208),
                        line_height: Some(line_h),
                        valign: egui::Align::Center,
                        coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
                        ..Default::default()
                    },
                );
                msg_job.wrap = egui::text::TextWrapping { max_width: msg_width, break_anywhere: false, ..Default::default() };
                let msg_galley = ui.fonts_mut(|f| f.layout_job(msg_job));
                let height = (msg_galley.size().y + 12. * s).max(32. * s);
                rows.push(CachedRow {
                    visual: RowVisual::Ready { time_galley, msg_galley, pill_x, pill_w, msg_x },
                    top: y,
                    height,
                });
                y += height;
                continue;
            }
            if line.level == Level::Error
                && let Some(trace) = parse_trace(&line.text)
            {
                let trace_line_h = (20. * s).round();
                let fmt = |size: f32, color, bold| egui::TextFormat {
                    font_id: if bold {
                        FontId::new(size * s, FontFamily::Name("ika-mono-bold".into()))
                    } else {
                        FontId::monospace(size * s)
                    },
                    color,
                    line_height: Some(trace_line_h),
                    valign: egui::Align::Center,
                    coords: if bold {
                        egui::epaint::text::VariationCoords::new([(b"wght", 700.0)])
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                };
                match trace {
                    Trace::At { call, loc } => {
                        let msg_x = 26.;
                        let msg_width = (row_w - msg_x - 8.).max(60.);
                        let wrapped_call = wrap_token_text(&call, 13. * s, (msg_width - 36. * s).max(60.), msg_width);
                        let mut job = egui::text::LayoutJob::default();
                        job.append("↳ ", 0., fmt(12.5, C::from_rgba_unmultiplied(248, 113, 113, 195), false));
                        job.append("at ", 0., fmt(12.5, C::from_rgb(248, 113, 113), true));
                        job.append(&wrapped_call, 0., fmt(13., C::from_rgb(254, 202, 202), false));
                        if !loc.is_empty() {
                            job.append(" ", 0., fmt(12.5, C::from_rgb(147, 197, 253), false));
                            job.append(&loc, 0., fmt(12.5, C::from_rgb(147, 197, 253), false));
                        }
                        job.wrap = egui::text::TextWrapping { max_width: msg_width, break_anywhere: false, ..Default::default() };
                        let msg_galley = ui.fonts_mut(|f| f.layout_job(job));
                        let height = (msg_galley.size().y + 4. * s).max(22. * s);
                        rows.push(CachedRow {
                            visual: RowVisual::Trace { badge: None, msg_galley, msg_x, more: false },
                            top: y,
                            height,
                        });
                        y += height;
                    }
                    Trace::CausedBy(msg) | Trace::Suppressed(msg) => {
                        let label = if line.text.trim_start().len() >= 10
                            && line.text.trim_start()[..10].eq_ignore_ascii_case("caused by:")
                        {
                            "CAUSED BY"
                        } else {
                            "SUPPRESSED"
                        };
                        let mut badge_job = egui::text::LayoutJob::default();
                        badge_job.append(
                            label,
                            0.,
                            egui::TextFormat {
                                font_id: FontId::new(10.5 * s, FontFamily::Name("ika-mono-bold".into())),
                                color: C::WHITE,
                                extra_letter_spacing: 0.5,
                                coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
                                ..Default::default()
                            },
                        );
                        let badge_galley = ui.fonts_mut(|f| f.layout_job(badge_job));
                        let pill_pad_x = (16. * s).ceil();
                        let pill_h = (badge_galley.size().y + 6. * s).max(19. * s);
                        let msg_x = 24. + badge_galley.size().x + pill_pad_x + 8. * s;
                        let msg_width = (row_w - msg_x - 8.).max(60.);
                        let wrapped_msg = wrap_token_text(&msg, 13.5 * s, msg_width, msg_width);
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&wrapped_msg, 0., fmt(13.5, C::from_rgb(254, 226, 226), true));
                        job.wrap = egui::text::TextWrapping { max_width: msg_width, break_anywhere: false, ..Default::default() };
                        let msg_galley = ui.fonts_mut(|f| f.layout_job(job));
                        let height = (msg_galley.size().y + 6. * s).max(pill_h + 6. * s);
                        rows.push(CachedRow {
                            visual: RowVisual::Trace { badge: Some(badge_galley), msg_galley, msg_x, more: false },
                            top: y,
                            height,
                        });
                        y += height;
                    }
                    Trace::More(msg) => {
                        let msg_x = 40.;
                        let msg_width = (row_w - msg_x - 8.).max(60.);
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&msg, 0., fmt(12.5, C::from_rgb(148, 163, 184), false));
                        job.wrap = egui::text::TextWrapping { max_width: msg_width, break_anywhere: false, ..Default::default() };
                        let msg_galley = ui.fonts_mut(|f| f.layout_job(job));
                        let height = (msg_galley.size().y + 4. * s).max(22. * s);
                        rows.push(CachedRow {
                            visual: RowVisual::Trace { badge: None, msg_galley, msg_x, more: true },
                            top: y,
                            height,
                        });
                        y += height;
                    }
                }
                continue;
            }

            let is_warn = line.level == Level::Warn;
            let is_error = line.level == Level::Error;
            let arcade = self.arcade_colors;
            let time_color = if arcade { C::from_rgb(129, 140, 248) } else { C::from_rgb(148, 163, 184) };
            let time = if line.time.is_empty() { "--:--:--" } else { line.time.as_str() };
            let time_galley = ui.fonts_mut(|f| f.layout_job(make_job(time, 0., 12.5 * s, time_color, f32::INFINITY)));

            let mut pill_job = egui::text::LayoutJob::default();
            pill_job.append(
                line.level.text(),
                0.,
                egui::TextFormat {
                    font_id: FontId::new(11.5 * s, FontFamily::Name("ika-mono-bold".into())),
                    color: C::WHITE,
                    extra_letter_spacing: 0.5,
                    coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
                    ..Default::default()
                },
            );
            let pill_galley = ui.fonts_mut(|f| f.layout_job(pill_job));

            let pill_x = pad_x + time_galley.size().x + gap;
            let thread_x = pill_x + pill_w + gap;
            let thread_galley = (!line.thread.is_empty()).then(|| {
                let thread_color = if !arcade {
                    C::from_rgb(148, 163, 184)
                } else if is_warn {
                    C::from_rgb(250, 204, 21)
                } else if is_error {
                    C::from_rgb(248, 113, 113)
                } else {
                    C::from_rgb(192, 132, 252)
                };
                ui.fonts_mut(|f| f.layout_job(make_job(&line.thread, 0., font_size, thread_color, f32::INFINITY)))
            });
            let mut start_x = thread_x + thread_galley.as_ref().map_or(0., |g| g.size().x + gap);
            start_x = start_x.min((row_w - 80.).max(0.));
            let (msg_x, leading_space, first_limit, msg_width) = if detail {
                let w = (row_w - start_x - pad_x).max(60.);
                (start_x, 0.0, w, w)
            } else {
                let full_w = (row_w - pad_x * 2.).max(60.);
                let indent = (start_x - pad_x).max(0.0);
                (pad_x, indent, (full_w - indent).max(40.), full_w)
            };
            let tint = if !arcade {
                C::from_rgb(212, 219, 230)
            } else {
                match line.level {
                    Level::Warn => C::from_rgb(253, 230, 138),
                    Level::Error => C::from_rgb(254, 226, 226),
                    Level::Launcher => C::from_rgb(226, 232, 240),
                    Level::Ready => C::from_rgb(167, 243, 208),
                    Level::Info => C::from_rgb(203, 213, 225),
                }
            };
            let clean_text = line.text.trim_start();
            let display_text = wrap_token_text(clean_text, font_size, first_limit, msg_width);
            let msg_galley = ui.fonts_mut(|f| f.layout_job(make_job(&display_text, leading_space, font_size, tint, msg_width)));
            let height = (msg_galley.size().y + 8. * s).max(30. * s);
            rows.push(CachedRow {
                visual: RowVisual::Standard {
                    level: line.level,
                    time_galley,
                    pill_galley,
                    thread_galley,
                    msg_galley,
                    pill_x,
                    pill_w,
                    thread_x,
                    msg_x,
                },
                top: y,
                height,
            });
            y += height;
        }
        LogCache { key, rows, total_height: y }
    }

    fn paint_log(&mut self, ui: &mut Ui, r: Rect, detail: bool) {
        let s = if detail { self.settings.detail_text_scale } else { self.settings.home_text_scale };
        let slot = usize::from(detail);
        let row_w = (r.width() - 10.).max(1.);
        let key = LogCacheKey {
            width_bits: row_w.to_bits(),
            scale_bits: s.to_bits(),
            revision: self.revision,
            tail_total: self.tail.total,
            clear_count: if detail { self.clear_count } else { 0 },
            notes_seq: if detail { self.notes_seq } else { 0 },
            filter: if detail { self.filter.clone() } else { String::new() },
            levels: if detail { self.levels } else { [true; 3] },
        };
        let prev_total_h = self.log_cache[slot].as_ref().map_or(0., |c| c.total_height);
        let cache_rebuilt = self.log_cache[slot].as_ref().is_none_or(|c| c.key != key);
        if cache_rebuilt {
            let built = self.build_log_cache(ui, row_w, detail, key);
            self.log_cache[slot] = Some(built);
        }

        let mut pane = ui.new_child(egui::UiBuilder::new().id_salt((self.revision, "log", slot)).max_rect(r));
        pane.set_clip_rect(r);
        pane.set_max_width(r.width());
        pane.set_max_height(r.height());

        let total_h = self.log_cache[slot].as_ref().map_or(0., |c| c.total_height);
        if cache_rebuilt {
            let scroll_id = pane.make_persistent_id("text");
            let prev_max_y = (prev_total_h - r.height()).max(0.);
            let new_max_y = (total_h - r.height()).max(0.);
            if let Some(mut st) = egui::scroll_area::State::load(pane.ctx(), scroll_id) {
                if self.auto_scroll && st.offset.y >= prev_max_y - 24. {
                    st.offset.y = new_max_y;
                } else if st.offset.y > new_max_y {
                    st.offset.y = new_max_y;
                }
                st.store(pane.ctx(), scroll_id);
            }
        }

        let sb_id = pane.id().with("sb");
        let scrollbar_vis = console_scrollbar(&mut pane, sb_id, r, self.scroll_anim[slot]);

        let ready_banner = (!self.ready_in_tail).then(|| self.ready_banner.clone()).flatten();
        let session_banner = self.session_banner.clone();
        let empty_msg = self.log_cache[slot].as_ref().is_none_or(|c| c.rows.is_empty()).then(|| {
            if !self.detail.is_empty() {
                self.detail.as_str()
            } else if self.tail.lines.is_empty() {
                "Esperando que se lance el juego..."
            } else {
                "No hay registros que coincidan."
            }
        });
        let out = egui::ScrollArea::vertical().id_salt("text").max_height(r.height())
            .auto_shrink([false, false]).scroll_bar_visibility(scrollbar_vis)
            // Opening the section shows the latest lines in place; never an
            // animated scroll through the text.
            .animated(false)
            .stick_to_bottom(self.auto_scroll).show_viewport(&mut pane, |ui, viewport| {
                let mut bottom_target = None;
                let mut last_banner = None;
                if let Some(message) = empty_msg {
                    ui.add(egui::Label::new(egui::RichText::new(message).monospace().size((if detail { 13.5 } else { 14. }) * s).color(MUTED)));
                } else if let Some(cache) = &self.log_cache[slot] {
                    let (full_rect, _) = ui.allocate_exact_size(vec2(row_w, total_h), Sense::hover());
                    let base = full_rect.min;
                    if total_h > 0. {
                        bottom_target = Some(Rect::from_min_size(
                            pos2(base.x, base.y + (total_h - 1.).max(0.)),
                            vec2(row_w, 1.),
                        ));
                    }
                    let first = cache.rows.partition_point(|row| row.top + row.height < viewport.min.y);
                    for row in &cache.rows[first..] {
                        if row.top > viewport.max.y {
                            break;
                        }
                        let row_y = base.y + row.top;
                        match &row.visual {
                            RowVisual::Standard {
                                level,
                                time_galley,
                                pill_galley,
                                thread_galley,
                                msg_galley,
                                pill_x,
                                pill_w,
                                thread_x,
                                msg_x,
                            } => {
                                if self.arcade_colors && matches!(level, Level::Warn | Level::Error) {
                                    let bg = if *level == Level::Warn {
                                        C::from_rgba_unmultiplied(217, 119, 6, 26)
                                    } else {
                                        C::from_rgba_unmultiplied(239, 68, 68, 32)
                                    };
                                    let card = Rect::from_min_size(pos2(base.x, row_y), vec2(row_w, (row.height - 2.).max(26. * s)));
                                    let p = ui.painter();
                                    p.rect_filled(card, 4., bg);
                                    p.rect_filled(Rect::from_min_size(card.min, vec2(3., card.height())), 2., level.tint());
                                }
                                let mid_y = row_y + 15. * s;
                                let p = ui.painter();
                                p.galley(pos2(base.x + 8., mid_y - time_galley.size().y * 0.5), time_galley.clone(), WHITE);
                                let pill = Rect::from_center_size(pos2(base.x + *pill_x + *pill_w * 0.5, mid_y), vec2(*pill_w, 20. * s));
                                let pill_fill = if self.arcade_colors { level.tint() } else { C::from_rgb(64, 74, 92) };
                                p.rect_filled(pill, 4., pill_fill);
                                p.galley(pill.center() - pill_galley.size() * 0.5, pill_galley.clone(), C::WHITE);
                                if let Some(thread) = thread_galley {
                                    p.galley(pos2(base.x + *thread_x, mid_y - thread.size().y * 0.5), thread.clone(), WHITE);
                                }
                                let msg_rect = Rect::from_min_size(pos2(base.x + *msg_x, row_y + 4. * s), msg_galley.size());
                                ui.put(msg_rect, egui::Label::new(msg_galley.clone()).selectable(true));
                            }
                            RowVisual::Trace { badge, msg_galley, msg_x, more } => {
                                let trace_card = Rect::from_min_size(pos2(base.x + 12., row_y), vec2((row_w - 12.).max(1.), row.height));
                                let p = ui.painter();
                                p.rect_filled(trace_card, 0., C::from_rgba_unmultiplied(239, 68, 68, 12));
                                p.rect_filled(
                                    Rect::from_min_size(trace_card.min, vec2(2., trace_card.height())),
                                    0.,
                                    C::from_rgba_unmultiplied(239, 68, 68, if *more { 70 } else { 110 }),
                                );
                                if let Some(badge_galley) = badge {
                                    let pill_w = (badge_galley.size().x + 16. * s).ceil();
                                    let pill_h = (badge_galley.size().y + 6. * s).max(19. * s);
                                    let pill_mid_y = row_y + 3. * s + 10. * s;
                                    let pill = Rect::from_center_size(pos2(base.x + 24. + pill_w * 0.5, pill_mid_y), vec2(pill_w, pill_h));
                                    p.rect_filled(pill, 3., C::from_rgb(220, 38, 38));
                                    p.galley(pill.center() - badge_galley.size() * 0.5, badge_galley.clone(), C::WHITE);
                                }
                                let msg_rect = Rect::from_min_size(pos2(base.x + *msg_x, row_y + 3. * s), msg_galley.size());
                                ui.put(msg_rect, egui::Label::new(msg_galley.clone()).selectable(true));
                            }
                            RowVisual::Ready {
                                time_galley,
                                msg_galley,
                                pill_x,
                                pill_w,
                                msg_x,
                            } => {
                                let banner = Rect::from_min_size(
                                    pos2(base.x, row_y),
                                    vec2(row_w, (row.height - 2.).max(30. * s)),
                                );
                                let p = ui.painter();
                                p.rect_filled(banner, 4., C::from_rgba_unmultiplied(16, 185, 129, 31));
                                p.rect_filled(
                                    Rect::from_min_size(banner.min, vec2(3., banner.height())),
                                    2.,
                                    C::from_rgb(16, 185, 129),
                                );
                                let mid_y = row_y + (banner.height().min(32. * s)) * 0.5;
                                p.galley(
                                    pos2(base.x + 8., mid_y - time_galley.size().y * 0.5),
                                    time_galley.clone(),
                                    WHITE,
                                );
                                let pill_rect = Rect::from_center_size(
                                    pos2(base.x + *pill_x + *pill_w * 0.5, mid_y),
                                    vec2(*pill_w, 20. * s),
                                );
                                p.rect_filled(pill_rect, 4., C::from_rgb(16, 185, 129));
                                let c = pill_rect.center();
                                p.add(egui::Shape::line(
                                    vec![
                                        c + vec2(-5. * s, 0.5 * s),
                                        c + vec2(-1.5 * s, 4. * s),
                                        c + vec2(5.5 * s, -3.5 * s),
                                    ],
                                    Stroke::new((2. * s).max(1.5), C::WHITE),
                                ));
                                let msg_rect = Rect::from_min_size(
                                    pos2(base.x + *msg_x, row_y + 5. * s),
                                    msg_galley.size(),
                                );
                                ui.put(msg_rect, egui::Label::new(msg_galley.clone()).selectable(true));
                            }
                        }
                    }
                }
                if let Some((time, text)) = ready_banner {
                    let banner_h = (32. * s).round().max(26.);
                    let (banner_rect, _) = ui.allocate_exact_size(vec2(row_w, banner_h), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(banner_rect, 4., C::from_rgba_unmultiplied(16, 185, 129, 31));
                    p.rect_filled(
                        Rect::from_min_size(banner_rect.min, vec2(3., banner_rect.height())),
                        2.,
                        C::from_rgb(16, 185, 129),
                    );
                    let mid_y = banner_rect.center().y;
                    let time_galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(time, FontId::monospace(12.5 * s), C::from_rgb(129, 140, 248))
                    });
                    let time_w = time_galley.size().x;
                    let gap = 10. * s;
                    let pill_w = 54. * s;
                    let pill_h = 20. * s;
                    p.galley(pos2(banner_rect.left() + 8., mid_y - time_galley.size().y * 0.5), time_galley, WHITE);
                    let pill_x = banner_rect.left() + 8. + time_w + gap;
                    let pill_rect = Rect::from_center_size(pos2(pill_x + pill_w * 0.5, mid_y), vec2(pill_w, pill_h));
                    p.rect_filled(pill_rect, 4., C::from_rgb(16, 185, 129));
                    let c = pill_rect.center();
                    p.add(egui::Shape::line(
                        vec![
                            c + vec2(-5. * s, 0.5 * s),
                            c + vec2(-1.5 * s, 4. * s),
                            c + vec2(5.5 * s, -3.5 * s),
                        ],
                        Stroke::new((2. * s).max(1.5), C::WHITE),
                    ));
                    let mut msg_job = egui::text::LayoutJob::default();
                    msg_job.append(
                        &text,
                        0.,
                        egui::TextFormat {
                            font_id: FontId::new(13.5 * s, FontFamily::Name("ika-mono-bold".into())),
                            color: C::from_rgb(167, 243, 208),
                            coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
                            ..Default::default()
                        },
                    );
                    let msg_max = (banner_rect.right() - (pill_rect.right() + gap) - 8.).max(60.);
                    msg_job.wrap = egui::text::TextWrapping {
                        max_width: msg_max,
                        break_anywhere: false,
                        ..Default::default()
                    };
                    let msg_galley = ui.fonts_mut(|f| f.layout_job(msg_job));
                    p.galley(
                        pos2(pill_rect.right() + gap, mid_y - msg_galley.size().y * 0.5),
                        msg_galley,
                        WHITE,
                    );
                    last_banner = Some(banner_rect);
                }
                if let Some((time, text)) = session_banner {
                    let banner_h = (32. * s).round().max(26.);
                    let (banner_rect, _) = ui.allocate_exact_size(vec2(row_w, banner_h), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(banner_rect, 4., C::from_rgba_unmultiplied(45, 212, 191, 31));
                    p.rect_filled(
                        Rect::from_min_size(banner_rect.min, vec2(3., banner_rect.height())),
                        2.,
                        C::from_rgb(13, 148, 136),
                    );
                    let mid_y = banner_rect.center().y;
                    let time_galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(time, FontId::monospace(12.5 * s), C::from_rgb(129, 140, 248))
                    });
                    let time_w = time_galley.size().x;
                    let gap = 10. * s;
                    let pill_w = 54. * s;
                    let pill_h = 20. * s;
                    p.galley(pos2(banner_rect.left() + 8., mid_y - time_galley.size().y * 0.5), time_galley, WHITE);
                    let pill_x = banner_rect.left() + 8. + time_w + gap;
                    let pill_rect = Rect::from_center_size(pos2(pill_x + pill_w * 0.5, mid_y), vec2(pill_w, pill_h));
                    p.rect_filled(pill_rect, 4., C::from_rgb(13, 148, 136));
                    let c = pill_rect.center() + vec2(0., 1. * s);
                    let icon_stroke = Stroke::new((1.5 * s).max(1.2), C::WHITE);
                    let hand_stroke = Stroke::new((1.4 * s).max(1.1), C::WHITE);
                    p.circle_stroke(c, 5.0 * s, icon_stroke);
                    p.line_segment([c + vec2(-1.8 * s, -6.8 * s), c + vec2(1.8 * s, -6.8 * s)], icon_stroke);
                    p.line_segment([c + vec2(0., -6.8 * s), c + vec2(0., -5.0 * s)], icon_stroke);
                    p.line_segment([c + vec2(3.6 * s, -3.6 * s), c + vec2(5.0 * s, -5.0 * s)], icon_stroke);
                    p.line_segment([c, c + vec2(0., -3.0 * s)], hand_stroke);
                    p.line_segment([c, c + vec2(2.2 * s, 0.)], hand_stroke);
                    let mut msg_job = egui::text::LayoutJob::default();
                    msg_job.append(
                        &text,
                        0.,
                        egui::TextFormat {
                            font_id: FontId::new(14. * s, FontFamily::Name("ika-mono-bold".into())),
                            color: C::from_rgb(94, 234, 212),
                            extra_letter_spacing: 0.2,
                            coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
                            ..Default::default()
                        },
                    );
                    let msg_max = (banner_rect.right() - (pill_rect.right() + gap) - 8.).max(60.);
                    msg_job.wrap = egui::text::TextWrapping {
                        max_width: msg_max,
                        break_anywhere: false,
                        ..Default::default()
                    };
                    let msg_galley = ui.fonts_mut(|f| f.layout_job(msg_job));
                    p.galley(
                        pos2(pill_rect.right() + gap, mid_y - msg_galley.size().y * 0.5),
                        msg_galley,
                        WHITE,
                    );
                    last_banner = Some(banner_rect);
                }
                if self.follow[slot]
                    && let Some(target) = last_banner.or(bottom_target)
                {
                    ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
                    ui.scroll_to_rect(target, Some(egui::Align::BOTTOM));
                }
            });
        self.follow[slot] = false;
        let bottom = (out.content_size.y - r.height()).max(0.);
        if self.scroll_anim[slot] {
            let user_wheel = ui.input(|i| {
                i.pointer.hover_pos().is_some_and(|p| r.contains(p)) && has_wheel_scroll(i)
            });
            if user_wheel {
                self.scroll_anim[slot] = false;
            } else {
                let dist = bottom - out.state.offset.y;
                let mut state = out.state.clone();
                if dist <= 1.0 {
                    state.offset.y = bottom;
                    state.store(ui.ctx(), out.id);
                    self.scroll_anim[slot] = false;
                    self.follow[slot] = true;
                } else {
                    let dt = ui.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.05);
                    let step = (dist * (1.0 - (-9.5 * dt).exp())).max(1.5).min(dist);
                    state.offset.y += step;
                    state.store(ui.ctx(), out.id);
                }
                ui.ctx().request_repaint();
            }
        }
        let opacity = if detail { self.detail_opacity } else { self.home_opacity };
        let want_btn = out.state.offset.y + 20. < bottom && opacity > 0.99;
        let btn_vis = ui.ctx().animate_bool_with_time(
            ui.id().with(("bottom-btn-vis", slot)),
            want_btn,
            if want_btn { 0.16 } else { 0.28 },
        );
        if btn_vis > 0.01 && opacity > 0.01 {
            let at = r.right_bottom() - vec2(26., 22.);
            let btn_rect = Rect::from_center_size(at, vec2(32., 32.));
            let mut btn_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("bottom-btn", slot))
                    .max_rect(btn_rect)
                    .layer_id(egui::LayerId::new(
                        egui::Order::Foreground,
                        ui.id().with(("bottom-btn-layer", slot)),
                    )),
            );
            let sense = if want_btn { Sense::click() } else { Sense::hover() };
            let button = btn_ui.allocate_rect(btn_rect, sense);
            let hover = ui.ctx().animate_bool_with_time(
                button.id.with("hover"),
                want_btn && button.hovered(),
                0.14,
            );
            let fade = |c: C| {
                C::from_rgba_unmultiplied(
                    c.r(),
                    c.g(),
                    c.b(),
                    (f32::from(c.a()) * btn_vis).round().clamp(0.0, 255.0) as u8,
                )
            };
            let fill = fade(lerp_color(C::from_rgb(31, 38, 57), C::from_rgb(88, 32, 255), hover));
            let chevron_color = fade(lerp_color(C::from_rgb(203, 213, 225), WHITE, hover));
            let scale = 0.72 + 0.28 * btn_vis;
            let radius = (15.5 + 1.5 * hover) * scale;
            let shift_y = hover * 1.0 * scale;
            let p = btn_ui.painter();
            p.circle_filled(at, radius, fill);
            for y in [-5., 1.] {
                p.add(egui::Shape::line(
                    vec![
                        at + vec2(-5. * scale, y * scale + shift_y),
                        at + vec2(0., (y + 5.) * scale + shift_y),
                        at + vec2(5. * scale, y * scale + shift_y),
                    ],
                    Stroke::new(1.7 * scale, chevron_color),
                ));
            }
            if want_btn && button.clicked() {
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
                self.scroll_anim[slot] = true;
                self.follow[slot] = false;
                ui.ctx().request_repaint();
            }
        }
    }

    fn paint_detail(&mut self, root: &mut Ui, window: &Window, glass: bool, now: Instant) -> Option<Action> {
        let screen = root.max_rect();
        let stage_top = 138.;
        let dock_top = screen.bottom() - 184.0 * crate::dock::scale_logical(window);
        let stage_bottom = (dock_top - 49.).max(stage_top + 360.);
        let stage = Rect::from_min_max(pos2(40., stage_top), pos2(screen.right() - 40., stage_bottom));
        if !stage.is_positive() { return None; }
        self.hit = stage;
        let ctx = root.ctx().clone();
        egui::Area::new(egui::Id::new("instance-console-detail")).order(egui::Order::Middle)
            .fixed_pos(stage.min).default_size(stage.size()).fade_in(false).movable(false).constrain(false)
            .show(&ctx, |ui| {
                ui.set_min_size(stage.size());
                ui.multiply_opacity(self.detail_opacity);

                let info_w = (screen.width() * 0.19).clamp(270., 330.);
                let info = Rect::from_min_size(stage.min, vec2(info_w, stage.height()));
                let side_w = if stage.width() >= 960. { (screen.width() * 0.34).clamp(360., 700.) } else { 0. };
                let right_inset = if side_w > 0. { side_w + 22. } else { 0. };
                let terminal = Rect::from_min_max(info.right_top() + vec2(22., 0.), stage.max - vec2(right_inset, 0.));
                self.terminal_hit = terminal;
                let info_clip = info.shrink(14.);
                let mut action = self.paint_info(ui, info, info_clip, now);
                if side_w > 0. {
                    let files_rect = Rect::from_min_size(stage.right_top() - vec2(side_w, 0.), vec2(side_w, stage.height()));
                    self.files_hit = files_rect;
                    self.paint_files(ui, files_rect);
                } else {
                    self.files_hit = Rect::NOTHING;
                }
                let p = ui.painter().clone();
                let card_bg = detail_card_bg();
                // the card stops at the command bar, which shows the blurred wallpaper
                let card_top = Rect::from_min_max(terminal.min, pos2(terminal.right(), terminal.bottom() - 46.));
                p.rect_filled(card_top, egui::CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, card_bg);
                terminal_icon(&p, terminal.min + vec2(22., 28.), C::from_rgb(241, 245, 249));
                p.text(terminal.min + vec2(46., 28.), Align2::LEFT_CENTER, "Consola", semibold(21.), C::from_rgb(238, 244, 255));
                let tight = terminal.width() < 640.;
                let row_y = terminal.top() + if tight { 52. } else { 11. };
                let bar_h = 34.;

                // Right-aligned filter chips, search & titlebar-sized action icons
                let filters_right = if tight { terminal.right() - 20. } else { terminal.right() - 84. };
                let search_w = if tight { 130. } else { 170. };
                let search_rect = Rect::from_min_max(pos2(filters_right - search_w, row_y), pos2(filters_right, row_y + bar_h));
                if search_rect.width() > 24. {
                    centered_singleline_input(ui, search_rect, "console-filter", &mut self.filter, "Filtrar...", 14.5);
                }

                let chips_end = search_rect.left() - 10.;
                let chip_w = 68.;
                let chip_gap = 8.;
                for (i, (name, tint)) in [
                    ("INFO", Level::Info.tint()),
                    ("AVISO", Level::Warn.tint()),
                    ("ERROR", Level::Error.tint()),
                ].into_iter().enumerate() {
                    let area = Rect::from_min_size(pos2(chips_end - (3 - i) as f32 * (chip_w + chip_gap), row_y), vec2(chip_w, bar_h));
                    if filter_badge(ui, area, name, self.levels[i], tint).clicked() {
                        self.levels[i] = !self.levels[i];
                    }
                }

                let act_y = row_y + bar_h * 0.5;
                if action_button(ui, pos2(terminal.right() - 56., act_y), "copy", "Copiar consola", 0.9).clicked() {
                    let text = self.selected_lines(true).map(|line| {
                        if line.thread.is_empty() {
                            format!("{} [{}] {}", line.time, line.level.text(), line.text)
                        } else {
                            format!("{} [{}] [{}] {}", line.time, line.level.text(), line.thread, line.text)
                        }
                    }).collect::<Vec<_>>().join("\n");
                    ui.ctx().copy_text(text);
                }
                if action_button(ui, pos2(terminal.right() - 24., act_y), "trash", "Limpiar consola", 0.9).clicked() {
                    self.clear_count = self.tail.total;
                    self.welcome_notes.clear();
                    self.welcome_cleared = true;
                    self.launch_notes.clear();
                    self.end_notes.clear();
                    self.notes.clear();
                    self.ready_banner = None;
                    self.session_banner = None;
                    self.notes_seq = self.notes_seq.wrapping_add(1);
                }
                let body = Rect::from_min_max(pos2(terminal.left() + 16., row_y + bar_h + 12.), terminal.max - vec2(16., 52.));
                if body.is_positive() { self.paint_log(ui, body, true); }
                // the command bar: one translucent fill over the blurred wallpaper (the glass
                // reaches under the card's edge so its rounded top corners never show), and a
                // click anywhere on it starts typing
                let bar_rect = Rect::from_min_max(terminal.left_bottom() + vec2(0., -46.), terminal.right_bottom());
                let slide = ui.ctx().layer_transform_to_global(ui.layer_id()).map_or(Vec2::ZERO, |t| t.translation);
                self.bar_glass = Rect::from_min_max(bar_rect.min - vec2(0., 12.), bar_rect.max).translate(slide);
                // the window's own colour (detail_card_bg), lighter so the blur shows through
                let tint = if glass { C::from_rgba_unmultiplied(4, 4, 22, 170) } else { card_bg };
                p.rect_filled(bar_rect, egui::CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, tint);
                let bar_click = ui.interact(bar_rect, ui.id().with("console-command-bar"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::Text);
                let prompt = bar_rect.shrink2(vec2(16., 0.));
                let response = ui.put(
                    prompt,
                    egui::TextEdit::singleline(&mut self.command)
                        .hint_text(egui::RichText::new("Comando: help, status, launch, mods, clear...").color(C::WHITE))
                        .text_color(C::WHITE)
                        .frame(egui::Frame::NONE)
                        .vertical_align(egui::Align::Center)
                        .desired_width(prompt.width()),
                );
                if bar_click.clicked() {
                    response.request_focus();
                }
                if (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    action = self.run_command().or(action);
                    response.request_focus();
                }
                action
            }).inner
    }

    fn paint_files(&mut self, ui: &mut Ui, area: Rect) {
        let y = area.top() + area.height() * self.split;
        let divider = Rect::from_center_size(pos2(area.center().x, y), vec2(area.width(), 14.));
        let grip = ui.interact(divider, ui.id().with("files-resize"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        self.split = if grip.double_clicked() { 0.5 } else { (self.split + grip.drag_delta().y / area.height()).clamp(0.22, 0.78) };
        let panels = [
            ("Crash report", self.report_text.as_deref(), self.report_path.as_deref(), "Sin crasheos registrados. Todo en orden.", Rect::from_min_max(area.min, pos2(area.right(), y - 7.))),
            ("Latest log", self.latest_text.as_deref(), self.latest_path.as_deref(), "Todavía no hay log: juega una vez.", Rect::from_min_max(pos2(area.left(), y + 7.), area.max)),
        ];
        let p = ui.painter().clone();
        let card_bg = detail_card_bg();
        let sliding = self.detail_opacity < 1.0 || ui.ctx().layer_transform_to_global(ui.layer_id()).is_some();
        for (slot, (title, text, path, empty, panel)) in panels.into_iter().enumerate() {
            p.rect_filled(panel, 12., card_bg);
            let is_crash = title == "Crash report";

            // Header row: Title on left, Date on right
            p.text(panel.min + vec2(20., 22.), Align2::LEFT_CENTER, title, semibold(21.), C::from_rgb(238, 244, 255));
            let date_str = format_file_date(path);
            p.text(pos2(panel.right() - 20., panel.top() + 22.), Align2::RIGHT_CENTER, date_str, FontId::proportional(15.), C::from_rgb(129, 140, 248));

            // Sub-header toolbar row: File name on left, Search + Actions on right
            let row_y = panel.top() + 58.;
            let search_w = (panel.width() * 0.36).clamp(155., 232.);
            let search_rect = Rect::from_min_max(pos2(panel.right() - 106. - search_w, row_y - 16.), pos2(panel.right() - 106., row_y + 16.));
            let default_name = if is_crash { "crash.txt" } else { "latest.log" };
            let filename = path.and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or(default_name);
            let name_clip = Rect::from_min_max(
                pos2(panel.left() + 20., row_y - 14.),
                pos2((search_rect.left() - 10.).max(panel.left() + 40.), row_y + 14.),
            );
            p.with_clip_rect(name_clip).text(
                pos2(panel.left() + 20., row_y),
                Align2::LEFT_CENTER,
                filename,
                FontId::monospace(14.5),
                C::from_rgb(226, 232, 240),
            );

            // Search input
            let search_val = if is_crash { &mut self.crash_search } else { &mut self.latest_search };
            let search_id = if is_crash { "crash-search" } else { "latest-search" };
            centered_singleline_input(ui, search_rect, search_id, search_val, "Buscar en el archivo...", 14.);

            // Actions
            let copy_btn = action_button(ui, pos2(panel.right() - 84., row_y), "copy", if is_crash { "Copiar crash report" } else { "Copiar latest log" }, 0.9);
            if copy_btn.clicked() {
                if let Some(t) = text {
                    ui.ctx().copy_text(t.to_string());
                }
            }
            let ext_btn = action_button(ui, pos2(panel.right() - 54., row_y), "external", "Abrir archivo con editor externo", 0.9);
            if ext_btn.clicked() {
                if let Some(p) = path {
                    open_file(p);
                }
            }
            let folder_btn = action_button(ui, pos2(panel.right() - 24., row_y), "folder", "Abrir carpeta del archivo", 0.9);
            if folder_btn.clicked() {
                if let Some(p) = path {
                    open_folder(p);
                } else if let Some(inst) = &self.instance {
                    open_folder(&inst.folder);
                }
            }

            let content_top = row_y + 26.;

            // Text area
            let inner_rect = Rect::from_min_max(pos2(panel.left() + 16., content_top), panel.max - vec2(16., 14.));
            if !inner_rect.is_positive() { continue; }

            p.rect(inner_rect, 8., C::from_rgba_unmultiplied(8, 6, 18, 180), Stroke::new(1., C::from_rgba_unmultiplied(88, 32, 255, 60)), egui::StrokeKind::Inside);

            if let Some(text) = text {
                let text_rect = inner_rect.shrink(8.);
                let mut pane = ui.new_child(egui::UiBuilder::new().id_salt((title, self.revision)).max_rect(text_rect));
                pane.set_clip_rect(text_rect);

                let sb_id = pane.id().with("sb");
                let scrollbar_vis = console_scrollbar(&mut pane, sb_id, text_rect, false);

                let layout = &mut self.file_layouts[slot];
                let scale = self.settings.files_text_scale;

                egui::ScrollArea::vertical()
                    .max_height(text_rect.height())
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(scrollbar_vis)
                    .show(&mut pane, |ui| {
                        let layout = file_galley(layout, ui, text, search_val, is_crash, scale);
                        if sliding || layout.pending.is_some() {
                            paint_visible_file(ui, &layout.galley);
                        } else {
                            ui.add(egui::Label::new(Arc::clone(&layout.galley)).selectable(true));
                        }
                    });
            } else {
                if title == "Crash report" {
                    let texture = grass_icon(&mut self.grass, ui.ctx());
                    p.image(texture, Rect::from_center_size(inner_rect.center() - vec2(0., 18.), vec2(32., 32.)), uv(), C::WHITE);
                }
                let empty_color = C::from_rgb(100, 116, 139);
                p.text(inner_rect.center() + vec2(0., if title == "Crash report" { 20. } else { 0. }), Align2::CENTER_CENTER, empty, FontId::proportional(12.), empty_color);
            }
        }
    }

    pub(super) fn clear_file_layouts(&mut self) {
        self.file_layouts = [None, None];
    }

    pub(super) fn release_detail_caches(&mut self) -> bool {
        let had = self.report_text.is_some()
            || self.latest_text.is_some()
            || self.file_layouts.iter().any(Option::is_some);
        if !had {
            return false;
        }
        self.report_text = None;
        self.latest_text = None;
        self.file_layouts = [None, None];
        self.latest_stamp = None;
        true
    }

    fn paint_info(&mut self, ui: &Ui, area: Rect, content: Rect, now: Instant) -> Option<Action> {
        let p = ui.painter().clone();
        let x = content.left();
        let y = content.top();
        let card_bg = detail_card_bg();

        // Instance Card
        let inst_card = Rect::from_min_size(area.min, vec2(area.width(), 133.));
        p.rect_filled(inst_card, 12., card_bg);

        let icon = self.icon.get_or_insert_with(|| {
            let img = self.instance.as_ref().and_then(|i| i.icon.as_deref())
                .and_then(|path| std::fs::read(path).ok()).and_then(|bytes| super::storage::rgba(&bytes, 96))
                .unwrap_or_else(grass_rgba);
            super::load_image(ui.ctx(), "console-instance-icon", &img, egui::TextureOptions::NEAREST)
        });
        // 56x56 icon box matching .cx-sprite
        let sprite_box = Rect::from_min_size(pos2(x, y + 14.), vec2(56., 56.));
        p.rect_filled(sprite_box, 8., C::from_rgb(18, 14, 36));
        p.rect_stroke(sprite_box, 8., Stroke::new(2., C::from_white_alpha(20)), egui::StrokeKind::Inside);
        p.image(icon.id(), Rect::from_center_size(sprite_box.center(), vec2(40., 40.)), uv(), C::WHITE);

        let heading = pos2(x + 68., y + 16.);
        p.text(heading, Align2::LEFT_TOP, "Instancia", semibold(16.), C::from_rgb(238, 244, 255));
        let inst_name = self.instance.as_ref().map_or("-", |i| i.name.as_str());
        p.with_clip_rect(content).text(heading + vec2(0., 22.), Align2::LEFT_TOP, inst_name, FontId::monospace(16.), C::from_rgb(248, 250, 252));
        if let Some(inst) = &self.instance {
            p.with_clip_rect(content).text(heading + vec2(0., 44.), Align2::LEFT_TOP, format!("Minecraft {} · {}", inst.version, inst.loader), FontId::proportional(11.), MUTED);
        }

        let nav_w = (area.width() - 36.) / 2.;
        let prev = nav_button(ui, Rect::from_min_size(pos2(x, y + 86.), vec2(nav_w, 32.)), "Anterior", C::from_rgb(226, 232, 240));
        let next = nav_button(ui, Rect::from_min_size(pos2(x + nav_w + 8., y + 86.), vec2(nav_w, 32.)), "Siguiente", C::from_rgb(226, 232, 240));

        // Performance Card
        let perf_card = Rect::from_min_size(area.min + vec2(0., 148.), vec2(area.width(), 192.));
        p.rect_filled(perf_card, 12., card_bg);

        let py = perf_card.top() + 14.;
        p.text(pos2(x, py), Align2::LEFT_TOP, "Rendimiento", semibold(18.), C::from_rgb(238, 244, 255));
        let uptime = self.started.filter(|_| self.pid.is_some()).map_or("--:--:--".into(), |start| {
            let seconds = (now - start).as_secs();
            format!("{:02}:{:02}:{:02}", seconds/3600, seconds/60%60, seconds%60)
        });
        p.text(pos2(content.right(), py + 6.), Align2::RIGHT_TOP, uptime, FontId::monospace(12.), C::from_rgb(226, 232, 240));

        // RAM
        let max_ram_mb = self.instance.as_ref().map_or(8192, |i| i.max_mem_mb.max(512));
        let ram_val = if self.pid.is_some() { format!("{} / {} MB", self.metrics.ram, max_ram_mb) } else { "Sin jugar".into() };
        let ram_pct = (self.metrics.ram as f32 / max_ram_mb as f32).clamp(0., 1.);
        p.text(pos2(x, py + 34.), Align2::LEFT_TOP, "RAM", FontId::monospace(11.), C::from_rgb(203, 213, 225));
        p.text(pos2(content.right(), py + 34.), Align2::RIGHT_TOP, ram_val, FontId::monospace(11.), C::from_rgb(203, 213, 225));
        let ram_track = Rect::from_min_size(pos2(x, py + 50.), vec2(content.width(), 8.));
        p.rect_filled(ram_track, 4., C::from_rgb(27, 24, 48));
        if ram_pct > 0.005 {
            p.rect_filled(Rect::from_min_size(ram_track.min, vec2(ram_track.width() * ram_pct, 8.)), 4., C::from_rgb(163, 230, 53));
        }

        // CPU
        let cpu_val = if self.pid.is_some() { format!("{:.1}%", self.metrics.cpu) } else { "–".into() };
        let cpu_pct = (self.metrics.cpu / 100.).clamp(0., 1.);
        p.text(pos2(x, py + 68.), Align2::LEFT_TOP, "CPU", FontId::monospace(11.), C::from_rgb(203, 213, 225));
        p.text(pos2(content.right(), py + 68.), Align2::RIGHT_TOP, cpu_val, FontId::monospace(11.), C::from_rgb(203, 213, 225));
        let cpu_track = Rect::from_min_size(pos2(x, py + 84.), vec2(content.width(), 8.));
        p.rect_filled(cpu_track, 4., C::from_rgb(27, 24, 48));
        if cpu_pct > 0.005 {
            p.rect_filled(Rect::from_min_size(cpu_track.min, vec2(cpu_track.width() * cpu_pct, 8.)), 4., C::from_rgb(103, 232, 249));
        }

        // Counters across launch notes, live log tail, and exit notes
        let all_session_lines = || {
            self.launch_notes
                .iter()
                .chain(self.tail.after(self.clear_count))
                .chain(self.end_notes.iter())
        };
        let errors = all_session_lines().filter(|l| l.level == Level::Error && parse_trace(&l.text).is_none()).count();
        let warnings = all_session_lines().filter(|l| l.level == Level::Warn).count();
        let total_lines = all_session_lines().filter(|l| l.level != Level::Ready).count();
        let cw = (content.width() - 12.) / 3.;
        let counters = [
            (C::from_rgb(248, 113, 113), "Errores", errors, 2),
            (C::from_rgb(251, 191, 36), "Avisos", warnings, 1),
            (C::from_rgb(203, 213, 225), "Líneas", total_lines, 0),
        ];
        for (i, (tint, label, count, filter_idx)) in counters.into_iter().enumerate() {
            let active = self.levels[filter_idx];
            let c_box = Rect::from_min_size(pos2(x + i as f32 * (cw + 6.), py + 104.), vec2(cw, 46.));
            let btn = ui.interact(c_box, ui.id().with(label), Sense::click())
                ;

            let fill = if !active {
                C::from_rgba_unmultiplied(16, 14, 30, 120)
            } else if btn.hovered() {
                C::from_rgba_unmultiplied(36, 30, 68, 220)
            } else {
                C::from_rgba_unmultiplied(22, 18, 42, 180)
            };
            let stroke_col = if !active {
                C::from_white_alpha(8)
            } else if btn.hovered() {
                C::from_white_alpha(30)
            } else {
                C::from_white_alpha(15)
            };
            p.rect(c_box, 8., fill, Stroke::new(1., stroke_col), egui::StrokeKind::Inside);

            let dot_center = pos2(c_box.left() + 14., c_box.top() + 15.);
            let shown_tint = if active { tint } else { C::from_rgb(90, 102, 122) };
            p.circle_filled(dot_center, 4.5, C::from_rgba_unmultiplied(shown_tint.r(), shown_tint.g(), shown_tint.b(), 45));
            p.circle_filled(dot_center, 2.8, shown_tint);
            p.text(
                pos2(c_box.right() - 10., c_box.top() + 15.),
                Align2::RIGHT_CENTER,
                count.to_string(),
                FontId::monospace(13.),
                if active { WHITE } else { C::from_rgb(100, 116, 139) },
            );

            p.text(
                pos2(c_box.center().x, c_box.bottom() - 12.),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.),
                if active { C::from_rgb(203, 213, 225) } else { C::from_rgb(100, 116, 139) },
            );

            if btn.clicked() && filter_idx < 3 {
                self.levels[filter_idx] = !self.levels[filter_idx];
            }
        }

        // Matrix digital rain card in the remaining space below Performance
        let matrix_top = perf_card.bottom() + 15.;
        let matrix_rect = Rect::from_min_max(pos2(area.left(), matrix_top), area.max);
        if matrix_rect.height() >= 80. && matrix_rect.width() >= 80. {
            p.rect_filled(matrix_rect, 12., card_bg);
            let inner = matrix_rect.shrink(10.);
            let mp = p.with_clip_rect(inner);
            self.matrix_rain.paint(&mp, inner, now);
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }

        if prev.clicked() { Some(Action::Select(-1)) }
        else if next.clicked() { Some(Action::Select(1)) }
        else { None }
    }

    fn run_command(&mut self) -> Option<Action> {
        let command = std::mem::take(&mut self.command);
        let message = match command.trim().to_ascii_lowercase().as_str() {
            "" => return None,
            "help" | "ayuda" => "help · status · launch · mods · logs · clear".into(),
            "status" => self.detail.lines().next().filter(|s| !s.is_empty()).unwrap_or(self.display_status().text()).into(),
            "launch" => return Some(Action::Launch),
            "mods" => self.instance.as_ref().map_or("Sin instancia seleccionada".into(), |i| format!("{} mods instalados", i.mods)),
            "logs" => {
                if let Some(i) = &self.instance {
                    let path = if i.log.is_file() { i.log.clone() } else { i.folder.join("logs/latest.log") };
                    if path.is_file() { open_file(&path); return None; }
                }
                "No hay archivo de registro todavía.".into()
            }
            "clear" | "limpiar" => {
                self.clear_count = self.tail.total;
                self.welcome_notes.clear();
                self.welcome_cleared = true;
                self.launch_notes.clear();
                self.end_notes.clear();
                self.notes.clear();
                self.ready_banner = None;
                self.session_banner = None;
                "Consola limpiada.".into()
            }
            _ => "Comando desconocido. Escribe help para ver los comandos.".into(),
        };
        if self.notes.len() == 100 { self.notes.pop_front(); }
        self.notes.push_back(Line { time: local_time_hms(), level: Level::Launcher, thread: String::new(), text: message });
        self.notes_seq += 1;
        self.follow[1] = true;
        None
    }
}


fn format_session_duration(elapsed: Duration) -> String {
    let total_sec = elapsed.as_secs().max(1);
    let hrs = total_sec / 3600;
    let mins = (total_sec % 3600) / 60;
    let secs = total_sec % 60;
    if hrs > 0 {
        format!("{hrs:02} h {mins:02} min {secs:02} s")
    } else {
        format!("{mins:02} min {secs:02} s")
    }
}

fn open_file(path: &Path) {
    let _ = std::process::Command::new("notepad.exe").arg(path).spawn();
}

fn grass_rgba() -> image::RgbaImage {
    image::load_from_memory(include_bytes!("../home/instance-grass.png")).unwrap().to_rgba8()
}

fn grass_icon(texture: &mut Option<egui::TextureHandle>, ctx: &egui::Context) -> egui::TextureId {
    texture.get_or_insert_with(|| super::load_image(ctx, "console-empty-icon", &grass_rgba(), egui::TextureOptions::NEAREST)).id()
}

fn uv() -> Rect { Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)) }

struct FileExcerpt {
    text: String,
    total_lines: usize,
    truncated: bool,
}

fn count_file_lines(file: &mut File) -> usize {
    use std::io::BufRead;
    if file.seek(SeekFrom::Start(0)).is_err() {
        return 0;
    }
    let mut reader = std::io::BufReader::new(file);
    let mut count = 0usize;
    let mut saw_nonempty_tail = false;
    loop {
        let Ok(buf) = reader.fill_buf() else { break };
        if buf.is_empty() {
            break;
        }
        count += buf.iter().filter(|&&b| b == b'\n').count();
        saw_nonempty_tail = buf.last() != Some(&b'\n');
        let n = buf.len();
        reader.consume(n);
    }
    count + usize::from(saw_nonempty_tail)
}

fn file_excerpt_stats(path: &Path, tail: bool) -> Option<FileExcerpt> {
    const CAP: u64 = 128 * 1024;
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let total_lines = count_file_lines(&mut file);
    let start = if tail { len.saturating_sub(CAP) } else { 0 };
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut data = Vec::new();
    file.take(CAP).read_to_end(&mut data).ok()?;
    let offset = if start > 0 { data.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1) } else { 0 };
    (offset < data.len()).then(|| FileExcerpt {
        text: String::from_utf8_lossy(&data[offset..]).into_owned(),
        total_lines,
        truncated: if tail { start > 0 } else { len > CAP },
    })
}

fn recent_report(folder: &Path) -> Option<PathBuf> {
    folder.join("crash-reports").read_dir().ok()?.filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("txt")))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .max_by_key(|(date, _)| *date).map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn file_layout_chunks_preserve_wrapping_and_line_breaks() {
        let text = "[INFO] Mundo iniciado 🐈 (Unicode) y listo para jugar.\n\n[WARN] Esta es una línea más larga.\n".repeat(150);
        let mut job = format_file_log(&text, "", false, 1.0);
        job.wrap.max_width = 190.0;
        assert!(job.text.len() > FileLayoutPending::CHUNK_BYTES);
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let full = ui.fonts_mut(|fonts| fonts.layout_job(job.clone()));
            let mut pending = FileLayoutPending { job: Arc::new(job.clone()), start: 0, chunks: Vec::new() };
            let (first, finished) = pending.step(ui);
            assert!(!finished);
            assert!(first.rows.len() < full.rows.len());
            let partial = loop {
                let (galley, finished) = pending.step(ui);
                if finished { break galley; }
            };
            assert_eq!(partial.text(), full.text());
            assert_eq!(partial.rows.len(), full.rows.len());
            for (row, expected) in partial.rows.iter().zip(&full.rows) {
                assert_eq!(row.ends_with_newline, expected.ends_with_newline);
                assert_eq!(row.glyphs.len(), expected.glyphs.len());
                assert!(row.glyphs.iter().zip(&expected.glyphs).all(|(a, b)| a.chr == b.chr));
            }
        });
    }

    #[test]
    fn incremental_logs_keep_utf8_and_never_restore_cleared_lines() {
        let dir = std::env::temp_dir().join(format!("ika-console-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("output.log");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"[12:10:15] [Render thread/WARN]: Atenci\xc3").unwrap();
        let mut tail = Tail::default();
        tail.read(&path, false);
        assert!(tail.lines.is_empty());
        file.write_all(b"\xb3n\r\n").unwrap();
        assert!(tail.read(&path, false));
        assert_eq!(tail.lines[0].text, "Atención");
        assert_eq!(tail.lines[0].thread, "Render thread");
        assert_eq!(tail.lines[0].level, Level::Warn);
        let cleared = tail.total;
        file.write_all(b"[Worker/ERROR]: final").unwrap();
        assert!(!tail.read(&path, false));
        assert!(tail.read(&path, true));
        assert_eq!(tail.after(cleared).map(|line| line.text.as_str()).collect::<Vec<_>>(), ["final"]);
        drop(file);
        let latest = dir.join("latest.log");
        std::fs::write(&latest, "A different log\n").unwrap();
        assert!(tail.read(&latest, true));
        assert_eq!(tail.after(cleared).next().unwrap().text, "A different log");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&latest).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn every_log_line_has_left_timestamp_and_separated_info_pills() {
        let mut tail = Tail::default();
        tail.append(br#"<log4j:Event logger="net.minecraft.Main" timestamp="1700000000000" level="INFO" thread="main">"#, "01:02:03");
        tail.append(br#"  <log4j:Message><![CDATA[Hola mundo]]></log4j:Message>"#, "01:02:03");
        tail.append(br#"</log4j:Event>"#, "01:02:03");
        tail.append(br#"<log4j:Event logger="net.minecraft.Main" timestamp="1700000001000" level="WARN" thread="Render">"#, "01:02:03");
        tail.append(br#"  <log4j:Message><![CDATA[Cuidado]]></log4j:Message>"#, "01:02:03");
        tail.append(br#"</log4j:Event>"#, "01:02:03");
        assert_eq!(tail.lines.len(), 2);
        assert_eq!(tail.lines[0].time, format_hms_from_epoch_ms(1_700_000_000_000));
        assert_eq!(tail.lines[0].level, Level::Info);
        assert_eq!(tail.lines[0].thread, "main");
        assert_eq!(tail.lines[0].text, "Hola mundo");
        assert_eq!(tail.lines[1].time, format_hms_from_epoch_ms(1_700_000_001_000));
        assert_eq!(tail.lines[1].level, Level::Warn);
        assert_eq!(tail.lines[1].text, "Cuidado");

        let mut console = Console::new();
        console.settings.detail_text_scale = 1.0;
        console.settings.home_text_scale = 1.0;
        console.tail = tail;
        console.notes.push_back(Line {
            time: "22:23:49".into(),
            level: Level::Launcher,
            thread: String::new(),
            text: "Ika Launcher Console Terminal inicializado.".into(),
        });
        let ctx = egui::Context::default();
        crate::profile::windows_ui::install_fonts(&ctx);
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(600., 300.)), true);
        });
        let mut pills: Vec<Rect> = Vec::new();
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Rect(rect) = &clipped.shape
                && matches!(rect.fill, c if c == Level::Info.tint() || c == Level::Warn.tint() || c == Level::Launcher.tint())
                && (rect.rect.height() - 20.0).abs() < 0.5
            {
                pills.push(rect.rect);
            }
        }
        assert_eq!(pills.len(), 3);
        for pair in pills.windows(2) {
            assert!(pair[1].top() >= pair[0].bottom() + 8.0, "pills must be clearly separated: {pair:?}");
        }
    }

    #[test]
    fn wrapped_message_lines_align_under_message_start_without_splitting_numbers() {
        let mut console = Console::new();
        console.settings.detail_text_scale = 1.0;
        console.settings.home_text_scale = 1.0;
        console.tail.lines.push_back(Line {
            time: "11:36:58".into(),
            level: Level::Warn,
            thread: "Server thread".into(),
            text: "Could not equip item '1 artifacts:flame_pendant' on spawned entity 'class_1613['Skeleton'/13906, l='ServerLevel[New World]', x=-40.50, y=-10.00, z=225.50]'".into(),
        });
        console.tail.total = 1;
        let ctx = egui::Context::default();
        crate::profile::windows_ui::install_fonts(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(780., 300.)), true);
        });
        let row = &console.log_cache[1].as_ref().unwrap().rows[0];
        let RowVisual::Standard { msg_galley, msg_x, .. } = &row.visual else {
            panic!("expected standard row");
        };
        assert!(msg_galley.rows.len() >= 2, "expected wrapped message");
        assert!(*msg_x > 200.0);
        // Second visual row inside msg_galley starts at local x = 0 (directly under 'Could'),
        // and word wrapping does not split '-10.00' mid-number.
        assert_eq!(msg_galley.rows[1].pos.x, 0.0);
        assert!(!msg_galley.rows[0].text().ends_with("-1"));

        // In the smaller floating Home console (detail = false), long lines wrap back to the left edge.
        console.tail.lines.push_back(Line {
            time: "23:28:21".into(),
            level: Level::Info,
            thread: "Render thread".into(),
            text: "Mixin annotation @Lcom/llamalad7/mixinextras/injector/wrapoperation/WrapOperation;(at={@Lorg/spongepowered/asm/mixin/injection/At;(args={}, value=\"INVOKE\")})".into(),
        });
        console.tail.total = 2;
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(580., 300.)), false);
        });
        let home_row = &console.log_cache[0].as_ref().unwrap().rows[1];
        let RowVisual::Standard { msg_galley: home_galley, msg_x: home_x, .. } = &home_row.visual else {
            panic!("expected standard home row");
        };
        assert_eq!(*home_x, 8.0);
        assert!(home_galley.rows.len() >= 2);
        assert!(home_galley.rows[0].glyphs[0].pos.x > 180.0);
        assert!(home_galley.rows[1].glyphs[0].pos.x < 5.0);
    }

    #[test]
    fn ready_banner_pill_matches_info_pill_width_and_uses_vector_check() {
        let mut console = Console::new();
        console.settings.detail_text_scale = 1.0;
        console.settings.home_text_scale = 1.0;
        console.tail.lines.push_back(Line {
            time: "22:47:04".into(),
            level: Level::Info,
            thread: "Render thread".into(),
            text: "Created atlas".into(),
        });
        console.tail.total = 1;
        console.ready_banner = Some(("22:47:06".into(), "Minecraft está listo: entra a un mundo X)".into()));
        console.session_banner = Some(("22:50:40".into(), "Tiempo de ejecución: 03 min 34 s".into()));
        let ctx = egui::Context::default();
        crate::profile::windows_ui::install_fonts(&ctx);
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(780., 300.)), true);
        });
        let info_pill = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == Level::Info.tint() => Some(r.rect),
            _ => None,
        }).unwrap();
        let ready_pill = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == C::from_rgb(16, 185, 129) && r.rect.width() > 10.0 => Some(r.rect),
            _ => None,
        }).unwrap();
        let session_pill = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == C::from_rgb(13, 148, 136) && r.rect.width() > 10.0 => Some(r.rect),
            _ => None,
        }).unwrap();
        assert_eq!(ready_pill.width(), info_pill.width());
        assert_eq!(ready_pill.height(), info_pill.height());
        assert_eq!(session_pill.width(), info_pill.width());
        assert_eq!(session_pill.height(), info_pill.height());
        assert!((ready_pill.left() - info_pill.left()).abs() < 0.5);
        assert!((session_pill.left() - info_pill.left()).abs() < 0.5);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Path(p) if p.points.len() == 3)));

        // Floating Home console shows the same banners and keeps its own scale separate from Detail.
        let home_output = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(620., 260.)), false);
        });
        assert!(home_output.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Rect(r) if r.fill == C::from_rgb(16, 185, 129))));
        assert!(home_output.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Rect(r) if r.fill == C::from_rgb(13, 148, 136))));

        // Scaling detail_text_scale scales Detailed banners/pills without affecting Home scale.
        console.settings.detail_text_scale = 1.5;
        let scaled = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(900., 300.)), true);
        });
        let scaled_info = scaled.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == Level::Info.tint() => Some(r.rect),
            _ => None,
        }).unwrap();
        let scaled_ready = scaled.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == C::from_rgb(16, 185, 129) && r.rect.width() > 10.0 => Some(r.rect),
            _ => None,
        }).unwrap();
        assert!(scaled_ready.width() > ready_pill.width() + 20.0);
        assert!((scaled_ready.width() - scaled_info.width()).abs() < 0.5);
    }

    #[test]
    fn launcher_ika_tag_parses_and_tracks_launch_stages_and_clear() {
        let parsed = Line::parse("[22:23:49] [Launcher] Iniciando Keo...");
        assert_eq!(parsed.time, "22:23:49");
        assert_eq!(parsed.level, Level::Launcher);
        assert_eq!(parsed.text, "Iniciando Keo...");

        let mut console = Console::new();
        let inst = crate::minecraft::Instance {
            name: "Keo".into(),
            path: "C:/nonexistent/Keo".into(),
            mod_count: 0,
            mc_version: "1.21.1".into(),
            loader: "Fabric".into(),
            loader_version: None,
            icon_path: None,
            java_version: None,
            java_vendor: "",
            total_time_played: None,
            shader_count: 0,
            resourcepack_count: 0,
            max_mem_mb: 4096,
        };
        let now = Instant::now();
        let prep = Game::Preparing("Leyendo versiones...".into());
        console.tick(View::Home, Some((&inst, &prep)), now);
        let prep2 = Game::Preparing("Descargando librerías (50%)".into());
        console.tick(View::Home, Some((&inst, &prep2)), now);
        let prep3 = Game::Preparing("Descargando librerías (100%)".into());
        console.tick(View::Home, Some((&inst, &prep3)), now);
        let loading = Game::Loading(1234);
        console.tick(View::Detail, Some((&inst, &loading)), now);

        let lines: Vec<_> = console.selected_lines(true).map(|l| (l.level, l.text.as_str())).collect();
        assert_eq!(lines[0], (Level::Launcher, "Ika Launcher Console Terminal inicializado con soporte en tiempo real."));
        assert_eq!(lines[1], (Level::Info, "Listo para monitorizar registros de instancias y mods."));
        assert_eq!(lines[2], (Level::Launcher, "Iniciando Keo..."));
        assert_eq!(lines[3], (Level::Launcher, "Leyendo versiones..."));
        assert_eq!(lines[4], (Level::Launcher, "Descargando librerías (100%)"));

        let closed_at = now + Duration::from_secs(3 * 60 + 19);
        console.tick(View::Hidden, Some((&inst, &Game::Closed)), closed_at);
        let closed_lines: Vec<_> = console.selected_lines(true).map(|l| (l.level, l.text.as_str())).collect();
        assert_eq!(closed_lines.last().copied(), Some((Level::Info, "Minecraft se cerró correctamente.")));
        assert_eq!(
            console.session_banner.as_ref().map(|(_, text)| text.as_str()),
            Some("Tiempo de ejecución: 03 min 19 s")
        );

        console.command = "clear".into();
        console.run_command();
        let after_clear: Vec<_> = console.selected_lines(true).map(|l| (l.level, l.text.as_str())).collect();
        assert_eq!(after_clear, [(Level::Launcher, "Consola limpiada.")]);
        assert!(console.session_banner.is_none());
    }

    #[test]
    fn idle_instance_shows_welcome_in_console_and_keeps_latest_log_in_side_panel() {
        let dir = std::env::temp_dir().join(format!("ika-console-idle-{}", std::process::id()));
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("latest.log"), "[10:00:00] [main/INFO]: Old session log\n").unwrap();
        let inst = crate::minecraft::Instance {
            name: "OldInst".into(),
            path: dir.to_string_lossy().into_owned(),
            mod_count: 0,
            mc_version: "1.21.1".into(),
            loader: "Fabric".into(),
            loader_version: None,
            icon_path: None,
            java_version: None,
            java_vendor: "",
            total_time_played: None,
            shader_count: 0,
            resourcepack_count: 0,
            max_mem_mb: 4096,
        };
        let mut console = Console::new();
        console.tick(View::Detail, Some((&inst, &Game::Idle)), Instant::now());
        let lines: Vec<_> = console.selected_lines(true).map(|l| (l.level, l.text.as_str())).collect();
        assert_eq!(
            lines,
            [
                (Level::Launcher, "Ika Launcher Console Terminal inicializado con soporte en tiempo real."),
                (Level::Info, "Listo para monitorizar registros de instancias y mods."),
            ]
        );
        assert!(console.latest_text.as_deref().is_some_and(|t| t.contains("Old session log")));
        assert_eq!(console.latest_total_lines, 1);
        assert!(!console.latest_truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scroll_to_bottom_button_reaches_last_line_when_clicked() {
        let mut console = Console::new();
        console.settings.detail_text_scale = 1.0;
        for i in 0..80 {
            console.tail.lines.push_back(Line {
                time: "00:30:00".into(),
                level: Level::Info,
                thread: "Render thread".into(),
                text: format!("Line {i}"),
            });
        }
        console.tail.total = 80;
        console.follow[1] = false;

        let ctx = egui::Context::default();
        crate::profile::windows_ui::install_fonts(&ctx);
        let log_rect = Rect::from_min_size(pos2(200., 180.), vec2(600., 260.));

        // Scroll to top by injecting wheel up after initial layout.
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            console.paint_log(ui, log_rect, true);
        });
        let mut wheel_up = egui::RawInput::default();
        wheel_up.events.push(egui::Event::PointerMoved(log_rect.center()));
        wheel_up.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., 2000.),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        });
        let out = ctx.run_ui(wheel_up, |ui| {
            console.paint_log(ui, log_rect, true);
        });
        // Button appears away from bottom.
        let btn_center = log_rect.right_bottom() - vec2(26., 22.);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Circle(c) if (c.center - btn_center).length() < 1.0)));

        // Click the button -> starts smooth scroll animation (no instant teleport), reaching bottom in subsequent frames.
        let mut click = egui::RawInput::default();
        click.events.push(egui::Event::PointerMoved(btn_center));
        click.events.push(egui::Event::PointerButton {
            pos: btn_center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run_ui(click, |ui| {
            console.paint_log(ui, log_rect, true);
        });
        let mut release = egui::RawInput {
            predicted_dt: 1.0 / 60.0,
            ..Default::default()
        };
        release.events.push(egui::Event::PointerMoved(btn_center));
        release.events.push(egui::Event::PointerButton {
            pos: btn_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mid = ctx.run_ui(release, |ui| {
            console.paint_log(ui, log_rect, true);
        });
        assert!(console.scroll_anim[1], "clicking the scroll-to-bottom button must start smooth scroll animation");
        // Smooth scroll does not teleport to bottom on the click frame itself.
        assert!(!console.follow[1]);
        assert!(mid.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Circle(c) if (c.center - btn_center).length() < 1.0 && c.stroke == Stroke::NONE)));
        for _ in 0..80 {
            if console.follow[1] {
                break;
            }
            let frame = egui::RawInput {
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            let _ = ctx.run_ui(frame, |ui| {
                console.paint_log(ui, log_rect, true);
            });
        }
        assert!(console.follow[1], "smooth scroll animation must reach bottom and enable follow");
        let mut disappeared = false;
        for _ in 0..35 {
            let frame = egui::RawInput {
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            let after = ctx.run_ui(frame, |ui| {
                console.paint_log(ui, log_rect, true);
            });
            if !after.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Circle(c) if (c.center - btn_center).length() < 1.0)) {
                disappeared = true;
                break;
            }
        }
        assert!(disappeared, "scroll-to-bottom button must fade out once at the last line");
    }

    #[test]
    fn parses_external_warnings_xml_stacktraces_and_waits_for_audio_and_atlases() {
        let auth = Line::parse("[authlib-injector] [WARNING] You are using HTTP protocol");
        assert_eq!(auth.level, Level::Warn);
        assert_eq!(auth.thread, "authlib-injector");
        assert_eq!(auth.text, "You are using HTTP protocol");

        let jul = Line::parse("WARNING: Creating MineSkinClient without API key");
        assert_eq!(jul.level, Level::Warn);

        let forge_debug = Line::parse("[26Nov2026 23:27:42.123] [main/ERROR]: FML failed");
        assert_eq!(forge_debug.time, "23:27:42");
        assert_eq!(forge_debug.level, Level::Error);
        assert_eq!(forge_debug.thread, "main");
        assert_eq!(forge_debug.text, "FML failed");

        let mut tail = Tail::default();
        tail.append(br#"<log4j:Event logger="net.minecraft.Main" timestamp="1795750070000" level="WARN" thread="Render thread">"#, "23:27:50");
        tail.append(br#"  <log4j:Message><![CDATA[Failed to parse]]></log4j:Message>"#, "23:27:50");
        tail.append(br#"  <log4j:Throwable><![CDATA[java.lang.RuntimeException: bad"#, "23:27:50");
        tail.append(br#"    at com.example.Mod.init(Mod.java:42)"#, "23:27:50");
        tail.append(br#"Caused by: java.io.IOException: missing]]></log4j:Throwable>"#, "23:27:50");
        tail.append(br#"</log4j:Event>"#, "23:27:50");
        assert_eq!(tail.lines[0].level, Level::Warn);
        assert_eq!(tail.lines[1].level, Level::Error);
        assert_eq!(tail.lines[2].level, Level::Error);
        assert_eq!(tail.lines[3].level, Level::Error);

        // Indented long path wraps cleanly on row 1 and XML throwables render as indented trace cascade.
        let mut vis_console = Console::new();
        vis_console.settings.detail_text_scale = 1.0;
        vis_console.settings.home_text_scale = 1.0;
        vis_console.settings.files_text_scale = 1.0;
        vis_console.tail.append(b"    C:\\Users\\Aly\\AppData\\Roaming\\IkaLauncher\\libraries\\de\\oceanlabs\\mcp\\mcp_config\\1.20.1-20230612.114412\\mcp_config-1.20.1-20230612.114412-mappings-merged.txt Validated: 3cfe626ce201d90a54486de5f3ce1b05ac04b9a1", "23:50:57");
        vis_console.tail.append(br#"  <log4j:Event logger="net.minecraftforge.fml.VersionChecker" timestamp="1795751481971" level="WARN" thread="Forge Version Check">"#, "23:51:21");
        vis_console.tail.append(br#"    <log4j:Message><![CDATA[Failed to process update information]]></log4j:Message>"#, "23:51:21");
        vis_console.tail.append(br#"    <log4j:Throwable><![CDATA[com.google.gson.JsonSyntaxException: bad json"#, "23:51:21");
        vis_console.tail.append(br#"	at MC-BOOTSTRAP/com.google.gson@2.10/com.google.gson.Gson.fromJson(Gson.java:1226)"#, "23:51:21");
        vis_console.tail.append(br#"Caused by: java.lang.IllegalStateException: Expected BEGIN_OBJECT"#, "23:51:21");
        vis_console.tail.append(br#"	... 6 more]]></log4j:Throwable>"#, "23:51:21");
        vis_console.tail.append(br#"  </log4j:Event>"#, "23:51:21");
        let ctx = egui::Context::default();
        crate::profile::windows_ui::install_fonts(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            vis_console.paint_log(ui, Rect::from_min_size(pos2(0., 0.), vec2(780., 360.)), true);
        });
        let rows = &vis_console.log_cache[1].as_ref().unwrap().rows;
        let RowVisual::Standard { msg_galley: path_galley, .. } = &rows[0].visual else {
            panic!("expected standard row for path");
        };
        assert!(!path_galley.rows[0].text().trim().is_empty(), "row 1 must not be left blank next to INFO pill");
        assert!(matches!(rows[2].visual, RowVisual::Standard { level: Level::Error, .. }));
        assert!(matches!(rows[3].visual, RowVisual::Trace { badge: None, more: false, .. }));
        assert!(matches!(rows[4].visual, RowVisual::Trace { badge: Some(_), more: false, .. }));
        assert!(matches!(rows[5].visual, RowVisual::Trace { badge: None, more: true, .. }));
        if let RowVisual::Trace { badge: Some(badge_galley), msg_x, .. } = &rows[4].visual {
            let pill_w = (badge_galley.size().x + 16.0).ceil();
            assert!(*msg_x > 24.0 + pill_w);
            assert!(rows[4].height >= badge_galley.size().y + 10.0);
        }
        // Ctrl+wheel zooms each console area independently.
        vis_console.view = View::Detail;
        vis_console.hit = Rect::from_min_size(pos2(0., 0.), vec2(1100., 360.));
        vis_console.terminal_hit = Rect::from_min_size(pos2(0., 0.), vec2(780., 360.));
        vis_console.files_hit = Rect::from_min_size(pos2(800., 0.), vec2(300., 360.));
        assert_eq!(vis_console.apply_wheel(pos2(100., 100.), 1.0), Some(true));
        assert!((vis_console.settings.detail_text_scale - 1.08).abs() < 0.001);
        assert!((vis_console.settings.home_text_scale - 1.0).abs() < 0.001);
        assert!((vis_console.settings.files_text_scale - 1.0).abs() < 0.001);
        assert_eq!(vis_console.apply_wheel(pos2(850., 100.), 1.0), Some(true));
        assert!((vis_console.settings.files_text_scale - 1.08).abs() < 0.001);
        assert!((vis_console.settings.detail_text_scale - 1.08).abs() < 0.001);

        vis_console.view = View::Home;
        vis_console.status = Status::Running;
        vis_console.settings.minimized = false;
        vis_console.hit = Rect::from_min_size(pos2(20., 20.), vec2(500., 300.));
        assert_eq!(vis_console.apply_wheel(pos2(100., 100.), -1.0), Some(true));
        assert!((vis_console.settings.home_text_scale - 0.92).abs() < 0.001);
        assert!((vis_console.settings.detail_text_scale - 1.08).abs() < 0.001);
        assert_eq!(vis_console.apply_wheel(pos2(900., 900.), 1.0), None);

        let dir = std::env::temp_dir().join(format!("ika-console-ready-{}", std::process::id()));
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let output_log = logs.join("ika-launcher-output.log");
        std::fs::write(
            &output_log,
            "[23:28:12] [Render thread/INFO]: Sound engine started\n",
        )
        .unwrap();
        let inst = crate::minecraft::Instance {
            name: "CESAR".into(),
            path: dir.to_string_lossy().into_owned(),
            mod_count: 10,
            mc_version: "1.20.1".into(),
            loader: "Forge".into(),
            loader_version: None,
            icon_path: None,
            java_version: None,
            java_vendor: "",
            total_time_played: None,
            shader_count: 0,
            resourcepack_count: 0,
            max_mem_mb: 6144,
        };
        let mut console = Console::new();
        let state = Game::Loading(std::process::id());
        let t0 = Instant::now();
        console.tick(View::Detail, Some((&inst, &state)), t0);
        // Sound alone must not trigger the ready banner before atlases/graphics finish.
        assert!(console.ready_banner.is_none());

        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&output_log).unwrap();
        writeln!(f, "[23:28:16] [Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas").unwrap();
        console.read_pending = true;
        console.tick(View::Detail, Some((&inst, &state)), t0 + Duration::from_millis(100));
        // Still waits briefly so trailing startup lines (Realms / "Game took ...") settle first.
        assert!(console.ready_banner.is_none());

        writeln!(f, "[23:28:17] [Realms Notification Availability checker #1/INFO]: Could not authorize you against Realms server").unwrap();
        console.read_pending = true;
        console.tick(View::Detail, Some((&inst, &state)), t0 + Duration::from_millis(300));
        assert!(console.ready_banner.is_none());

        // Even if Ready settled after a 2s pause, a late "Game took ..." moves Ready below it.
        console.tick(View::Detail, Some((&inst, &state)), t0 + Duration::from_millis(2000));
        assert_eq!(console.ready_banner.as_ref().map(|(t, _)| t.as_str()), Some("23:28:17"));

        writeln!(f, "[23:28:19] [Render thread/WARN]: Game took 25.829 seconds to start").unwrap();
        console.read_pending = true;
        console.tick(View::Detail, Some((&inst, &state)), t0 + Duration::from_millis(4000));
        assert!(console.ready_banner.is_none());

        // Once trailing startup output goes quiet, Ready becomes the last message in console.
        console.tick(View::Detail, Some((&inst, &state)), t0 + Duration::from_millis(4400));
        assert_eq!(
            console.ready_banner.as_ref().map(|(t, _)| t.as_str()),
            Some("23:28:19")
        );
        let texts_open: Vec<_> = console.selected_lines(true).map(|l| l.text.as_str()).collect();
        assert_eq!(texts_open.iter().filter(|t| t.contains("Minecraft está listo")).count(), 1);
        assert_eq!(texts_open.last().copied(), Some("Minecraft está listo: entra a un mundo X)"));

        writeln!(f, "[23:28:25] [Render thread/INFO]: Stopping!").unwrap();
        console.read_pending = true;
        console.tick(View::Detail, Some((&inst, &Game::Closed)), t0 + Duration::from_secs(15));
        let texts: Vec<_> = console.selected_lines(true).map(|l| l.text.as_str()).collect();
        let atlas_idx = texts.iter().position(|t| t.contains("blocks.png-atlas")).unwrap();
        let game_took_idx = texts.iter().position(|t| t.contains("Game took 25.829 seconds to start")).unwrap();
        let ready_idx = texts.iter().position(|t| t.contains("Minecraft está listo")).unwrap();
        let stop_idx = texts.iter().position(|t| *t == "Stopping!").unwrap();
        let closed_idx = texts.iter().position(|t| *t == "Minecraft se cerró correctamente.").unwrap();
        assert!(atlas_idx < game_took_idx && game_took_idx < ready_idx && ready_idx < stop_idx && stop_idx < closed_idx, "unexpected order: {texts:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn terminal_icon(p: &Painter, at: Pos2, color: C) {
    p.add(egui::Shape::line(vec![at+vec2(-5.,-5.),at,at+vec2(-5.,5.)],Stroke::new(1.45,color)));
    p.line_segment([at+vec2(2.,5.),at+vec2(7.,5.)],Stroke::new(1.45,color));
}

fn status_icon(p: &Painter, at: Pos2, status: Status) {
    let color = status.tint();
    let glow = C::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 45);
    p.circle_stroke(at, 10.5, Stroke::new(2.5, glow));
    p.circle_stroke(at, 9., Stroke::new(1.8, color));
    if color == GREEN {
        p.add(egui::Shape::line(vec![at+vec2(-4.,0.),at+vec2(-1.,3.),at+vec2(5.,-3.)],Stroke::new(1.8,color)));
    } else if color == RED {
        p.line_segment([at+vec2(0.,-4.),at+vec2(0.,1.)],Stroke::new(1.8,color));
        p.circle_filled(at+vec2(0.,4.),1.,color);
    } else {
        p.add(egui::Shape::convex_polygon(vec![at+vec2(-3.,-5.),at+vec2(5.,0.),at+vec2(-3.,5.)],color,Stroke::NONE));
    }
}

fn icon_button(ui: &Ui, at: Pos2, glyph: &str, title: &str) -> Response {
    let r = Rect::from_center_size(at, vec2(30., 29.));
    let response = ui.interact(r, ui.id().with(title), Sense::click());
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(r, 7., C::from_white_alpha(22));
    }
    let icon_color = if response.hovered() { WHITE } else { C::from_rgb(180, 192, 212) };
    if glyph == "–" {
        p.line_segment([at + vec2(-6., 0.), at + vec2(6., 0.)], Stroke::new(1.8, icon_color));
    } else if matches!(glyph, "♪" | "♩") {
        let sound = Stroke::new(1.4, icon_color);
        let body = vec![
            at + vec2(-6., -3.),
            at + vec2(-3., -3.),
            at + vec2(1., -6.),
            at + vec2(1., 6.),
            at + vec2(-3., 3.),
            at + vec2(-6., 3.),
        ];
        p.add(egui::Shape::convex_polygon(body, icon_color, Stroke::NONE));
        if glyph == "♪" {
            p.add(egui::Shape::line(vec![at + vec2(4., -3.), at + vec2(5.5, 0.), at + vec2(4., 3.)], sound));
            p.add(egui::Shape::line(vec![at + vec2(7., -6.), at + vec2(9.5, 0.), at + vec2(7., 6.)], sound));
        } else {
            p.line_segment([at + vec2(4., -3.), at + vec2(9., 3.)], sound);
            p.line_segment([at + vec2(4., 3.), at + vec2(9., -3.)], sound);
        }
    } else {
        p.text(at, Align2::CENTER_CENTER, glyph, FontId::proportional(16.), icon_color);
    }
    response
}

#[derive(Clone, Default)]
struct ScrollBarActivity {
    last_active: Option<f64>,
    dragging: bool,
}

fn lerp_color(a: C, b: C, t: f32) -> C {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    C::from_rgba_unmultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

fn has_wheel_scroll(i: &egui::InputState) -> bool {
    i.smooth_scroll_delta.y.abs() > 0.1
        || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { delta, .. } if delta.y.abs() > 0.1))
}

fn console_scrollbar(
    ui: &mut Ui,
    id: egui::Id,
    area: Rect,
    force_active: bool,
) -> egui::scroll_area::ScrollBarVisibility {
    let mut state = ui.ctx().data(|d| d.get_temp::<ScrollBarActivity>(id)).unwrap_or_default();
    let now = ui.input(|i| i.time);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let wheel_active = pointer.is_some_and(|p| area.contains(p)) && ui.input(has_wheel_scroll);
    let bar_strip = Rect::from_min_max(pos2((area.right() - 20.).max(area.left()), area.top()), area.right_bottom());
    let bar_hovered = pointer.is_some_and(|p| bar_strip.contains(p));
    let recently_visible = state.last_active.is_some_and(|t| (now - t) < 1.35);
    let dragging = primary_down && (state.dragging || (bar_hovered && recently_visible));
    if force_active || wheel_active || dragging || (bar_hovered && recently_visible) {
        state.last_active = Some(now);
    }
    state.dragging = dragging;
    ui.ctx().data_mut(|d| d.insert_temp(id, state.clone()));

    let elapsed = state.last_active.map_or(99.0, |t| (now - t).max(0.0));
    let target_vis = force_active || elapsed < 1.05;
    let alpha = ui.ctx().animate_bool_with_time(
        id.with("vis"),
        target_vis,
        if target_vis { 0.08 } else { 0.30 },
    );
    if target_vis {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    } else if alpha > 0.0 {
        ui.ctx().request_repaint();
    }

    let vis = if target_vis || alpha > 0.01 { alpha } else { 0.0 };
    let style = ui.style_mut();
    style.spacing.scroll.bar_width = 11.;
    style.spacing.scroll.floating_width = 9.;
    style.spacing.scroll.handle_min_length = (area.height() * 0.25).clamp(28., 54.);
    style.spacing.scroll.floating = true;
    style.spacing.scroll.foreground_color = true;
    style.visuals.extreme_bg_color = C::TRANSPARENT;
    for (widget, mul) in [
        (&mut style.visuals.widgets.inactive, 0.85),
        (&mut style.visuals.widgets.hovered, 1.0),
        (&mut style.visuals.widgets.active, 1.0),
    ] {
        widget.bg_fill = C::TRANSPARENT;
        widget.weak_bg_fill = C::TRANSPARENT;
        widget.bg_stroke = Stroke::NONE;
        widget.corner_radius = egui::CornerRadius::same(6);
        let a = (255.0 * vis * mul).round().clamp(0.0, 255.0) as u8;
        widget.fg_stroke.color = C::from_rgba_unmultiplied(88, 32, 255, a);
    }
    if vis > 0.01 {
        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
    } else {
        egui::scroll_area::ScrollBarVisibility::AlwaysHidden
    }
}

fn nav_button(ui: &Ui, r: Rect, name: &str, tint: C) -> Response {
    let response = ui.interact(r, ui.id().with(name), Sense::click());
    let fill = if response.hovered() { C::from_rgba_unmultiplied(42, 36, 76, 230) } else { C::from_rgba_unmultiplied(26, 22, 48, 200) };
    let stroke = Stroke::new(1., if response.hovered() { C::from_white_alpha(35) } else { C::from_white_alpha(18) });
    ui.painter().rect(r, 8., fill, stroke, egui::StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, name, FontId::monospace(12.), tint);
    response
}

fn filter_badge(ui: &Ui, area: Rect, name: &str, active: bool, tint: C) -> Response {
    let response = ui.interact(area, ui.id().with(name), Sense::click());
    let hovered = response.hovered();
    let (fill, stroke, text_color) = if active {
        let solid = if hovered {
            C::from_rgb(
                tint.r().saturating_add(24),
                tint.g().saturating_add(24),
                tint.b().saturating_add(24),
            )
        } else {
            tint
        };
        (solid, Stroke::NONE, C::WHITE)
    } else {
        (
            if hovered {
                C::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 26)
            } else {
                C::from_rgba_unmultiplied(12, 10, 26, 160)
            },
            Stroke::new(1., C::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), if hovered { 130 } else { 75 })),
            if hovered { C::from_rgb(203, 213, 225) } else { C::from_rgb(100, 116, 139) },
        )
    };
    ui.painter().rect(area, 5., fill, stroke, egui::StrokeKind::Inside);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        name,
        0.,
        egui::TextFormat {
            font_id: FontId::new(14., FontFamily::Name("ika-mono-bold".into())),
            color: text_color,
            extra_letter_spacing: 0.5,
            coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0)]),
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(area.center() - galley.size() * 0.5, galley, C::WHITE);
    response
}

fn centered_singleline_input(ui: &mut Ui, rect: Rect, id_key: &str, value: &mut String, hint: &str, font_size: f32) -> Response {
    ui.painter().rect_filled(
        rect,
        6.,
        C::from_rgba_unmultiplied(6, 5, 16, 215),
    );
    let icon_pad = 28.;
    let icon_zone = Rect::from_min_max(rect.min, pos2((rect.left() + icon_pad).min(rect.right()), rect.bottom()));
    let icon_hit = ui
        .interact(icon_zone, ui.id().with(("icon", id_key)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::Text);

    let text_rect = Rect::from_min_max(
        pos2((rect.left() + icon_pad).min(rect.right()), rect.top()),
        pos2((rect.right() - 8.).max(rect.left() + icon_pad + 4.), rect.bottom()),
    );
    let pad_y = ((rect.height() - font_size * 1.2) * 0.5).round().clamp(3., 14.) as i8;
    let resp = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .id_salt(id_key)
            .font(FontId::proportional(font_size))
            .hint_text(
                egui::RichText::new(hint)
                    .font(FontId::proportional(font_size))
                    .color(C::from_rgb(100, 116, 139)),
            )
            .text_color(WHITE)
            .vertical_align(egui::Align::Center)
            .margin(egui::Margin::symmetric(0, pad_y))
            .frame(egui::Frame::NONE)
            .desired_width(text_rect.width()),
    );
    if icon_hit.clicked() {
        resp.request_focus();
    }
    let focused = resp.has_focus();
    let icon_col = if focused { C::from_rgb(196, 181, 253) } else { C::from_rgb(100, 116, 139) };
    crate::search_icon::draw(ui.painter(), pos2(rect.left() + 14., rect.center().y), 13.5, icon_col);

    if focused {
        let secs_10 = ui.input(|i| (i.time as f32).rem_euclid(10.0));
        super::appearance_ui::paint_card_god_border(
            ui.painter(),
            rect,
            6.0,
            1.6,
            secs_10,
            crate::theme::ActiveTheme::Preset(0),
        );
        ui.ctx().request_repaint();
    }
    resp
}

#[inline]
fn svg_pt(center: Pos2, s: f32, x: f32, y: f32) -> Pos2 {
    center + vec2((x - 12.) * s, (y - 12.) * s)
}

fn svg_arc(pts: &mut Vec<Pos2>, center: Pos2, s: f32, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
    for i in 0..=4 {
        let a = a0 + (a1 - a0) * (i as f32 / 4.0);
        pts.push(svg_pt(center, s, cx + r * a.cos(), cy + r * a.sin()));
    }
}

pub(super) fn copy_icon(p: &Painter, at: Pos2, color: C, sc: f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let s = (20. * sc) / 24.;
    let st = Stroke::new((2. * s).max(1.3), color);
    // Legacy SVG: <path d="M8 8V7a3 3 0 0 1 3-3h6a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3h-1"/>
    let mut back = vec![svg_pt(at, s, 8., 8.)];
    svg_arc(&mut back, at, s, 11., 7., 3., PI, PI + FRAC_PI_2);
    svg_arc(&mut back, at, s, 17., 7., 3., -FRAC_PI_2, 0.0);
    svg_arc(&mut back, at, s, 17., 13., 3., 0.0, FRAC_PI_2);
    back.push(svg_pt(at, s, 16., 16.));
    p.add(egui::Shape::line(back, st));
    // Legacy SVG: <rect x="4" y="8" width="12" height="12" rx="3"/>
    p.rect_stroke(
        Rect::from_min_size(svg_pt(at, s, 4., 8.), vec2(12. * s, 12. * s)),
        3. * s,
        st,
        egui::StrokeKind::Middle,
    );
}

fn trash_icon(p: &Painter, at: Pos2, color: C, sc: f32) {
    let s = (20. * sc) / 24.;
    let st = Stroke::new((2. * s).max(1.3), color);
    // Legacy SVG: <path d="M3 6h18M8 6V4h8v2M19 6l-1 14H6L5 6"/>
    p.line_segment([svg_pt(at, s, 3., 6.), svg_pt(at, s, 21., 6.)], st);
    p.add(egui::Shape::line(vec![
        svg_pt(at, s, 8., 6.), svg_pt(at, s, 8., 4.), svg_pt(at, s, 16., 4.), svg_pt(at, s, 16., 6.),
    ], st));
    p.add(egui::Shape::line(vec![
        svg_pt(at, s, 19., 6.), svg_pt(at, s, 18., 20.), svg_pt(at, s, 6., 20.), svg_pt(at, s, 5., 6.),
    ], st));
}

fn external_icon(p: &Painter, at: Pos2, color: C, sc: f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let s = (20. * sc) / 24.;
    let st = Stroke::new((2. * s).max(1.3), color);
    // Legacy SVG: <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>
    let mut box_pts = vec![svg_pt(at, s, 18., 13.)];
    svg_arc(&mut box_pts, at, s, 16., 19., 2., 0.0, FRAC_PI_2);
    svg_arc(&mut box_pts, at, s, 5., 19., 2., FRAC_PI_2, PI);
    svg_arc(&mut box_pts, at, s, 5., 8., 2., PI, PI + FRAC_PI_2);
    box_pts.push(svg_pt(at, s, 11., 6.));
    p.add(egui::Shape::line(box_pts, st));
    p.add(egui::Shape::line(vec![
        svg_pt(at, s, 15., 3.), svg_pt(at, s, 21., 3.), svg_pt(at, s, 21., 9.),
    ], st));
    p.line_segment([svg_pt(at, s, 10., 14.), svg_pt(at, s, 21., 3.)], st);
}

fn folder_icon(p: &Painter, at: Pos2, color: C, sc: f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let s = (20. * sc) / 24.;
    let st = Stroke::new((2. * s).max(1.3), color);
    // Legacy SVG: <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/>
    let mut pts = Vec::new();
    svg_arc(&mut pts, at, s, 20., 19., 2., 0.0, FRAC_PI_2);
    svg_arc(&mut pts, at, s, 4., 19., 2., FRAC_PI_2, PI);
    svg_arc(&mut pts, at, s, 4., 5., 2., PI, PI + FRAC_PI_2);
    pts.push(svg_pt(at, s, 9., 3.));
    pts.push(svg_pt(at, s, 11., 6.));
    svg_arc(&mut pts, at, s, 20., 8., 2., -FRAC_PI_2, 0.0);
    p.add(egui::Shape::closed_line(pts, st));
}

fn open_folder(path: &Path) {
    let folder = if path.is_file() { path.parent().unwrap_or(path) } else { path };
    let _ = std::process::Command::new("explorer.exe").arg(folder).spawn();
}

fn format_file_date(path: Option<&Path>) -> String {
    let months = [
        "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio",
        "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre"
    ];
    let time = path.and_then(|p| p.metadata().ok()).and_then(|m| m.modified().ok())
        .unwrap_or_else(std::time::SystemTime::now);

    let tz_offset_secs = local_utc_offset_secs();
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let local_st = unsafe { GetLocalTime() };

    let dur = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = (dur.as_secs() as i64 + tz_offset_secs).max(0) as u64;
    let days = secs / 86400;
    let mut y = 1970;
    let mut d = days as i64;
    loop {
        let leap = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 1 } else { 0 };
        let diy = 365 + leap;
        if d < diy {
            let dims = [31, 28 + leap, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (m, &dim) in dims.iter().enumerate() {
                if d < dim as i64 {
                    return format!("{} {}, {}", months[m], d + 1, y);
                }
                d -= dim as i64;
            }
            break;
        }
        d -= diy;
        y += 1;
    }
    format!("{} {}, {}", months[(local_st.wMonth as usize).clamp(1, 12) - 1], local_st.wDay, local_st.wYear)
}

fn has_upper_word(line: &str, word: &str) -> bool {
    let bytes = line.as_bytes();
    let w = word.as_bytes();
    line.match_indices(word).any(|(idx, _)| {
        let prev_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let next_idx = idx + w.len();
        let next_ok = next_idx >= bytes.len() || !bytes[next_idx].is_ascii_alphanumeric();
        prev_ok && next_ok
    })
}

struct FileLayout {
    width: f32,
    pixels_per_point: f32,
    scale: f32,
    query: String,
    galley: Arc<egui::Galley>,
    pending: Option<FileLayoutPending>,
}

struct FileLayoutPending {
    job: Arc<egui::text::LayoutJob>,
    start: usize,
    chunks: Vec<Arc<egui::Galley>>,
}

impl FileLayoutPending {
    const CHUNK_BYTES: usize = 8 * 1024;

    fn step(&mut self, ui: &Ui) -> (Arc<egui::Galley>, bool) {
        let text = &self.job.text;
        let target = self.start.saturating_add(Self::CHUNK_BYTES).min(text.len());
        // Cut between paragraphs so wrapping and selection match the full job.
        // Search bytes for a newline: target can be inside a UTF-8 character.
        let end = text.as_bytes()[target..].iter().position(|&b| b == b'\n')
            .map_or(text.len(), |offset| target + offset);
        let finished = end >= text.len().saturating_sub(1);
        let end = if finished { text.len() } else { end };
        let mut chunk = egui::text::LayoutJob {
            text: text[self.start..end].into(),
            wrap: self.job.wrap.clone(),
            round_output_to_gui: false,
            ..Default::default()
        };
        let first = self.job.sections.partition_point(|s| s.byte_range.end <= self.start);
        for section in self.job.sections[first..].iter().take_while(|s| s.byte_range.start < end) {
            chunk.sections.push(egui::text::LayoutSection {
                leading_space: section.leading_space,
                byte_range: section.byte_range.start.max(self.start) - self.start
                    ..section.byte_range.end.min(end) - self.start,
                format: section.format.clone(),
            });
        }
        self.chunks.push(ui.fonts_mut(|fonts| fonts.layout_job(chunk)));
        self.start = end + 1;
        let galley = egui::Galley::concat(Arc::clone(&self.job), &self.chunks, ui.pixels_per_point());
        (Arc::new(galley), finished)
    }
}

fn paint_visible_file(ui: &mut Ui, galley: &egui::Galley) {
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    let clip = ui.clip_rect().translate(-rect.min.to_vec2());
    let start = galley.rows.partition_point(|row| row.rect().bottom() < clip.top());
    let end = galley.rows.partition_point(|row| row.pos.y <= clip.bottom());
    let Some(rows) = galley.rows.get(start..end).filter(|rows| !rows.is_empty()) else {
        return;
    };
    // Egui applies slide and fade to every glyph in a text shape before it
    // clips. Keep the full height for scrolling, but paint only visible rows
    // while the panel moves or the full layout is still being built.
    let mut visible = galley.clone();
    visible.rows = rows.to_vec();
    visible.num_vertices = rows.iter().map(|row| row.visuals.mesh.vertices.len()).sum();
    visible.num_indices = rows.iter().map(|row| row.visuals.mesh.indices.len()).sum();
    ui.painter().galley(rect.min, Arc::new(visible), ui.visuals().text_color());
}

fn file_galley<'a>(
    cached: &'a mut Option<FileLayout>,
    ui: &Ui,
    text: &str,
    search: &str,
    is_crash: bool,
    scale: f32,
) -> &'a FileLayout {
    let width = ui.available_width();
    let pixels_per_point = ui.pixels_per_point();
    let query = search.trim();
    // The Console slides and animates even when the log and query don't move.
    // Keep the shaped text across repaints and when switching back from Home.
    if cached.as_ref().is_none_or(|layout| {
        layout.width != width || layout.pixels_per_point != pixels_per_point
            || layout.scale != scale || layout.query != query
    }) {
        let mut job = format_file_log(text, query, is_crash, scale);
        job.wrap.max_width = width;
        let (galley, pending) = if job.text.len() <= FileLayoutPending::CHUNK_BYTES {
            (ui.fonts_mut(|fonts| fonts.layout_job(job)), None)
        } else {
            let mut pending = FileLayoutPending { job: Arc::new(job), start: 0, chunks: Vec::new() };
            let (galley, finished) = pending.step(ui);
            (galley, (!finished).then_some(pending))
        };
        *cached = Some(FileLayout { width, pixels_per_point, scale, query: query.into(), galley, pending });
    } else if let Some(layout) = cached
        && let Some(pending) = &mut layout.pending
    {
        let (galley, finished) = pending.step(ui);
        layout.galley = galley;
        if finished {
            layout.pending = None;
        }
    }
    let layout = cached.as_ref().unwrap();
    if layout.pending.is_some() {
        ui.ctx().request_repaint();
    }
    layout
}

fn format_file_log(text: &str, search: &str, is_crash: bool, scale: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let query = search.trim().to_lowercase();
    let has_query = !query.is_empty();

    let format = |color, bg| egui::TextFormat {
        font_id: FontId::monospace(12.5 * scale),
        color,
        background: bg,
        line_height: Some((19. * scale).round()),
        ..Default::default()
    };

    let mut count = 0;
    for line in text.lines() {
        if has_query && !line.to_lowercase().contains(&query) {
            continue;
        }
        count += 1;
        let trimmed = line.trim_start();
        let color = if is_crash {
            if trimmed.starts_with("----") || trimmed.contains("Crash Report") || (trimmed.starts_with("-- ") && trimmed.ends_with(" --")) {
                C::from_rgb(103, 232, 249)
            } else if trimmed.starts_with("//") || trimmed.starts_with("at ") {
                C::from_rgb(148, 163, 184)
            } else if trimmed.starts_with("Description:") {
                C::from_rgb(254, 202, 202)
            } else if trimmed.starts_with("Time:") {
                C::from_rgb(241, 245, 249)
            } else if trimmed.starts_with("Caused by:") || line.contains("Exception") || line.contains("Error executing task") {
                C::from_rgb(248, 113, 113)
            } else {
                C::from_rgb(203, 213, 225)
            }
        } else if line.contains("/ERROR]")
            || line.contains("/FATAL]")
            || has_upper_word(line, "ERROR")
            || line.contains("Exception")
            || trimmed.starts_with("Caused by:")
            || trimmed.contains("Error executing task")
        {
            C::from_rgb(248, 113, 113)
        } else if line.contains("/WARN]") || has_upper_word(line, "WARN") {
            C::from_rgb(252, 211, 77)
        } else if trimmed.starts_with("at ") {
            C::from_rgb(148, 163, 184)
        } else {
            C::from_rgb(203, 213, 225)
        };

        let bg = if has_query {
            C::from_rgba_unmultiplied(234, 179, 8, 45)
        } else {
            C::TRANSPARENT
        };

        job.append(line, 0., format(color, bg));
        job.append("\n", 0., format(color, C::TRANSPARENT));
    }

    if count == 0 && has_query {
        job.append("No se encontraron coincidencias.", 0., format(MUTED, C::TRANSPARENT));
    }

    job
}

fn action_button(ui: &Ui, at: Pos2, kind: &str, title: &str, sc: f32) -> Response {
    let r = Rect::from_center_size(at, vec2(26. * sc, 26. * sc));
    let response = ui.interact(r, ui.id().with(title), Sense::click())
        ;
    if response.hovered() {
        ui.painter().rect_filled(r, 6., C::from_white_alpha(18));
    }
    let color = if response.hovered() { WHITE } else { MUTED };
    match kind {
        "copy" => copy_icon(ui.painter(), at, color, sc),
        "trash" => trash_icon(ui.painter(), at, color, sc),
        "external" => external_icon(ui.painter(), at, color, sc),
        "folder" => folder_icon(ui.painter(), at, color, sc),
        _ => {}
    }
    response
}
