//! `bridge/catalog.py`: the disk library (Workshop folders, MotionBGs
//! downloads, imported files) and label cleanup. Same ids, poster and clip
//! keys as the Python bridge, so the existing caches keep working.
use crate::fsx::{self, child, entries, ext, key, mtime_ns, path_str, py_tuple, resolve, Py};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const POSTERS: &str = "posters-hd";
pub const POSTER_SIZE: (u32, u32) = (464, 320);
pub const FAN_PREVIEWS: &str = "fan-previews-v3";
pub const FAN_SIZE: (u32, u32) = (1920, 1080);
pub const FAN_CACHE_LIMIT: usize = 4096;
pub const LOOPS: &str = "clips-hd-v1";
pub const CLIP_SIZE: (u32, u32) = (512, 352);
pub const CLIP_FPS: u32 = 60;
pub const CLIP_FRAMES: u32 = CLIP_FPS * 10;
pub const CLIP_EXT: &str = ".h264";
pub const LEGACY_EXTS: [&str; 2] = [".ikc", ".hapq"];
pub const CLIP_EXTRA_CACHE_BYTES: u64 = 6 * 1024 * 1024 * 1024;
pub const CLIP_FREE_BYTES: u64 = 1024 * 1024 * 1024 + (CLIP_SIZE.0 * CLIP_SIZE.1 * 3 * CLIP_FRAMES) as u64;
pub const IMAGES: [&str; 9] = [".jpg", ".jpeg", ".png", ".bmp", ".gif", ".webp", ".avif", ".tif", ".tiff"];
pub const VIDEO: [&str; 7] = [".mp4", ".webm", ".m4v", ".mov", ".wmv", ".mkv", ".avi"];
pub const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

pub fn is_image(path: &Path) -> bool {
    IMAGES.contains(&ext(path).as_str())
}
pub fn is_video(path: &Path) -> bool {
    VIDEO.contains(&ext(path).as_str())
}

pub fn repo_root() -> PathBuf {
    crate::ROOT.get().cloned().unwrap_or_default()
}

// ───────────────────────────── text ─────────────────────────────

/// `html.unescape` for the entities that appear in titles and labels.
pub fn unescape(text: &str) -> String {
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[A-Za-z][A-Za-z0-9]*);?").unwrap());
    ENTITY
        .replace_all(text, |caps: &regex::Captures| {
            let name = &caps[1];
            let whole = caps[0].to_string();
            if let Some(num) = name.strip_prefix('#') {
                let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    num.parse().ok()
                };
                return code.and_then(char::from_u32).map_or(whole, String::from);
            }
            let out = match name {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => "\u{a0}",
                "hellip" => "…",
                "mdash" => "—",
                "ndash" => "–",
                "laquo" => "«",
                "raquo" => "»",
                "copy" => "©",
                "reg" => "®",
                "trade" => "™",
                "middot" => "·",
                "rsquo" => "\u{2019}",
                "lsquo" => "\u{2018}",
                "rdquo" => "\u{201d}",
                "ldquo" => "\u{201c}",
                _ => return whole,
            };
            out.to_string()
        })
        .into_owned()
}

/// `catalog.clean`: unescaped, whitespace collapsed, at most 240 characters.
pub fn clean(text: &str) -> String {
    let joined = unescape(text).split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(240).collect()
}

static CJK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u3000-\u303f\u3040-\u30ff\u3400-\u9fff\uff00-\uffef]").unwrap());
static CJK_STRIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u3000-\u303f\u3040-\u30ff\u3400-\u9fff\uff00-\uffef]+[^A-Za-z]*").unwrap());
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\x{1F000}-\x{1FAFF}\u2190-\u21FF\u2300-\u23FF\u25A0-\u27BF\u2B00-\u2BFF\uFE0F\u200D]").unwrap()
});
static PROMO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)赞助|sponsor|bilibili|pixiv|个人主页|个人空间|三连|点击|微信|支付宝|donat|afdian|爱发电|patreon|quark").unwrap()
});

/// `catalog.clean_we_label`: a property label without HTML, links or emoji,
/// preferring the Latin line of bilingual labels. Returns (label, promo).
pub fn clean_we_label(raw: &str) -> (String, bool) {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<a\b").unwrap());
    static IMG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<img\b").unwrap());
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*>.*?</script>|<style\b[^>]*>.*?</style>").unwrap());
    static IMG_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<img\b[^>]*>").unwrap());
    static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|<hr\s*/?>|</p>|</h\d>|</div>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://\S+").unwrap());
    static LATIN2: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]{2}").unwrap());
    let html = raw;
    let had_link = LINK.is_match(html);
    let had_img = IMG.is_match(html);
    let s = SCRIPT.replace_all(html, " ");
    let s = IMG_TAG.replace_all(&s, " ");
    let s = BREAK.replace_all(&s, "\n");
    let s = unescape(&TAG.replace_all(&s, " "));
    let mut lines = Vec::new();
    for line in s.split('\n') {
        let line = URL.replace_all(line, "");
        let line = EMOJI.replace_all(&line, "");
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            lines.push(line);
        }
    }
    let mut parts = Vec::new();
    for line in lines {
        let mut line = line;
        if CJK.is_match(&line) && LATIN2.is_match(&line) {
            let stripped = CJK_STRIP.replace_all(&line, " ");
            let trimmed = stripped.trim_matches(|c| " /:|-".contains(c));
            line = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        if !line.is_empty() {
            parts.push(line);
        }
    }
    let mut out: Vec<String> = Vec::new();
    for line in parts {
        if out.last().is_some_and(|last| CJK.is_match(last)) && !CJK.is_match(&line) {
            *out.last_mut().unwrap() = line;
        } else {
            out.push(line);
        }
    }
    let label: String = out.join(" · ").chars().take(240).collect();
    let promo = PROMO.is_match(html) && (had_link || had_img || label.is_empty());
    (label, promo)
}

pub fn unicode_title(name: &str) -> bool {
    name.chars().any(|c| c as u32 > 255)
}

/// `catalog.poster_key(name, *source)`.
pub fn poster_key(name: &str, source: &[Py]) -> String {
    let mut parts: Vec<Py> = source.iter().map(|p| match p {
        Py::S(s) => Py::S(s),
        Py::I(n) => Py::I(*n),
        Py::P(p) => Py::P(p),
    }).collect();
    parts.push(Py::S(name));
    if unicode_title(name) {
        parts.push(Py::S("title-mask-v2"));
    }
    if parts.len() == 1 { key(name) } else { key(&py_tuple(&parts)) }
}

// ───────────────────────────── Media ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Scene,
    Web,
    Preset,
    Video,
    Image,
    Unsupported,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Scene => "scene",
            Kind::Web => "web",
            Kind::Preset => "preset",
            Kind::Video => "video",
            Kind::Image => "image",
            Kind::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Media {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub source: String,
    pub id: String,
    pub preview: Option<PathBuf>,
    pub package: Option<PathBuf>,
    pub tags: Vec<String>,
    pub author: String,
    pub dependency: String,
    pub preset: Option<Map<String, Value>>,
    pub project_dir: Option<PathBuf>,
}

impl Media {
    pub fn simple(name: &str, path: PathBuf, kind: Kind, source: &str, id: &str) -> Self {
        Self {
            name: name.into(),
            path,
            kind,
            source: source.into(),
            id: id.into(),
            preview: None,
            package: None,
            tags: Vec::new(),
            author: String::new(),
            dependency: String::new(),
            preset: None,
            project_dir: None,
        }
    }

    pub fn directory(&self) -> PathBuf {
        self.project_dir.clone().unwrap_or_else(|| self.path.parent().map(Path::to_path_buf).unwrap_or_default())
    }
    pub fn scene(&self) -> bool {
        self.kind == Kind::Scene
    }
    pub fn uses_engine(&self) -> bool {
        matches!(self.kind, Kind::Scene | Kind::Web)
    }
    pub fn playable(&self) -> bool {
        matches!(self.kind, Kind::Scene | Kind::Video | Kind::Image | Kind::Web)
    }
    pub fn animated(&self) -> bool {
        matches!(self.kind, Kind::Video | Kind::Scene | Kind::Web)
            || matches!(ext(&self.path).as_str(), ".gif" | ".webp" | ".png" | ".apng")
    }

    /// Shown in the window title and the switch messages.
    pub fn title(&self) -> String {
        let label = if self.uses_engine() {
            "Wallpaper Engine".to_string()
        } else if self.kind == Kind::Image {
            "Imagen".to_string()
        } else {
            ext(&self.path).trim_start_matches('.').to_uppercase()
        };
        format!("{label} | {}", self.name)
    }

    pub fn poster_input(&self) -> Option<PathBuf> {
        self.preview.clone().or_else(|| (self.kind == Kind::Video).then(|| self.path.clone()))
    }

    pub fn poster(&self) -> String {
        if let Some(source) = self.poster_input()
            && let Some(mtime) = mtime_ns(&source)
        {
            if self.kind == Kind::Video && source != self.path {
                if let Some(own) = mtime_ns(&self.path) {
                    return poster_key(&self.name, &[Py::P(&source), Py::I(mtime as i128), Py::P(&self.path), Py::I(own as i128)]);
                }
            } else {
                return poster_key(&self.name, &[Py::P(&source), Py::I(mtime as i128)]);
            }
        }
        if self.uses_engine() {
            return poster_key(&self.name, &[Py::S(&self.id), Py::I(self.modified_ns() as i128)]);
        }
        if unicode_title(&self.name) { poster_key(&self.name, &[]) } else { String::new() }
    }

    pub fn modified_ns(&self) -> u128 {
        let media = match (&self.package, self.kind) {
            (Some(package), _) => package.clone(),
            (None, Kind::Web) => self.path.join("project.json"),
            _ => self.path.clone(),
        };
        mtime_ns(&media).unwrap_or(0)
    }

    pub fn clip_key(&self, poster: &str) -> String {
        if matches!(self.kind, Kind::Video | Kind::Web) {
            key(&py_tuple(&[Py::S("native-clip-v2"), Py::S(poster), Py::I(self.modified_ns() as i128)]))
        } else {
            poster.to_string()
        }
    }

    /// One row of `library.json` (read by src/wallpapers.rs).
    pub fn row(&self) -> Map<String, Value> {
        static RES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(4k|1440p|1080p)$").unwrap());
        let res = if self.source == "motion" {
            self.path.file_stem().and_then(|s| s.to_str()).and_then(|s| RES.find(s)).map(|m| m.as_str().to_string())
        } else {
            None
        };
        let media = self.package.clone().unwrap_or_else(|| self.path.clone());
        let size = std::fs::metadata(&media).ok().filter(|m| m.is_file()).map(|m| m.len());
        let poster = self.poster();
        let mut row = Map::new();
        row.insert("name".into(), json!(self.name));
        row.insert("kind".into(), json!(self.kind.as_str()));
        row.insert("source".into(), json!(self.source));
        row.insert("id".into(), json!(self.id));
        row.insert("clip".into(), json!(self.clip_key(&poster)));
        row.insert("poster".into(), json!(poster));
        row.insert("tags".into(), json!(self.tags));
        row.insert("author".into(), json!(self.author));
        row.insert("size_bytes".into(), size.map_or(Value::Null, |s| json!(s)));
        row.insert("resolution".into(), json!(res.unwrap_or_default()));
        row.insert("animated".into(), json!(self.animated()));
        row.insert("modified".into(), json!(self.modified_ns() as u64));
        row.insert("has_controls".into(), json!(self.has_controls()));
        row
    }

    pub fn controls(&self) -> Map<String, Value> {
        if !self.uses_engine() {
            return Map::new();
        }
        fsx::read_json(&self.path.join("project.json"))
            .and_then(|p| p.get("general")?.get("properties")?.as_object().cloned())
            .unwrap_or_default()
    }

    pub fn has_controls(&self) -> bool {
        for (key, prop) in self.controls() {
            let Some(prop) = prop.as_object() else { continue };
            if key == "schemecolor" {
                continue;
            }
            let text = prop.get("text").map(py_str).unwrap_or_default();
            let text = text.trim();
            if text.is_empty() || text.starts_with("ui_browse_") {
                continue;
            }
            if clean_we_label(text).0.is_empty() {
                continue;
            }
            let kind = prop.get("type").map(py_str).unwrap_or_default().to_lowercase();
            match kind.as_str() {
                "slider" => {
                    let (Some(min), Some(max)) = (num(prop.get("min"), 0.0), num(prop.get("max"), 100.0)) else { continue };
                    if max <= min {
                        continue;
                    }
                }
                "combo" => {
                    let has = prop.get("options").and_then(Value::as_array).is_some_and(|opts| {
                        opts.iter().any(|o| o.get("value").is_some_and(|v| v.is_string() || v.is_number()))
                    });
                    if !has {
                        continue;
                    }
                }
                "bool" | "color" | "textinput" => {}
                _ => continue,
            }
            return true;
        }
        false
    }

    /// `Media.from_path`: a Workshop folder or a loose image / video file.
    pub fn from_path(path: &Path, source: &str) -> Result<Self, String> {
        let path = resolve(path).map_err(|e| e.to_string())?;
        if path.is_dir() {
            return Self::from_folder(&path);
        }
        let e = ext(&path);
        if !path.is_file() || !(is_image(&path) || is_video(&path)) {
            return Err(format!("Formato no admitido: {}", path.display()));
        }
        static RES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)_(4k|1440p|1080p)$").unwrap());
        let file_stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let stem = if source == "motion" { RES.replace(&file_stem, "").into_owned() } else { file_stem.clone() };
        let name = if source == "motion" { title_case(&stem.replace(['-', '_'], " ")) } else { stem.clone() };
        let preview = if is_image(&path) {
            Some(path.clone())
        } else {
            [file_stem.as_str(), stem.as_str()]
                .iter()
                .flat_map(|s| [".jpg", ".png", ".jpeg", ".webp"].map(|e| path.with_file_name(format!("{s}{e}"))))
                .find(|p| p.is_file())
        };
        let kind = if IMAGES.contains(&e.as_str()) { Kind::Image } else { Kind::Video };
        let id = format!("file:{}", key(&path_str(&path).to_lowercase()));
        let mut media = Self::simple(&clean(&name), path, kind, source, &id);
        media.preview = preview;
        Ok(media)
    }

    fn from_folder(path: &Path) -> Result<Self, String> {
        let project = child(path, Some("project.json"));
        let meta = match &project {
            Some(p) => fsx::read_json(p).ok_or("project.json inválido")?,
            None => Value::Object(Map::new()),
        };
        let field = |k: &str| meta.get(k).and_then(Value::as_str);
        let folder_name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let name = clean(&meta.get("title").filter(|v| truthy(v)).map(py_str).unwrap_or_else(|| folder_name.clone()));
        let typ = meta.get("type").map(py_str).unwrap_or_default().to_lowercase();
        let list = entries(path);
        let mut preview = child(path, field("preview")).filter(|p| is_image(p));
        if preview.is_none() {
            preview = list
                .iter()
                .find(|p| p.is_file() && is_image(p) && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().starts_with("preview")))
                .cloned();
        }
        let mut target = child(path, field("file"));
        let mut package = child(path, Some("scene.pkg"));
        if package.is_none() && typ == "scene" && let Some(file) = field("file") {
            let pkg = Path::new(file).with_extension("pkg");
            package = child(path, pkg.to_str());
        }
        if package.is_none() && typ == "scene" {
            package = list.iter().find(|p| ext(p) == ".pkg" && p.is_file()).cloned();
        }
        let has_dependency = meta.get("dependency").is_some_and(truthy);
        let has_preset = meta.get("preset").is_some_and(truthy);
        let kind;
        if typ == "web" || has_dependency || has_preset {
            kind = if typ == "web" { Kind::Web } else { Kind::Preset };
            target = Some(path.to_path_buf());
        } else if package.is_some() && project.is_some() {
            kind = Kind::Scene;
            target = Some(path.to_path_buf());
        } else {
            if target.as_ref().is_none_or(|t| !is_video(t)) {
                target = list.iter().find(|p| p.is_file() && is_video(p)).cloned();
            }
            kind = if target.is_some() { Kind::Video } else { Kind::Unsupported };
            if target.is_none() {
                target = Some(path.to_path_buf());
            }
        }
        let target = target.unwrap();
        if project.is_none() && !target.is_file() {
            return Err("No es un fondo de Workshop".into());
        }
        let tags = meta
            .get("tags")
            .and_then(Value::as_array)
            .map(|t| t.iter().filter_map(Value::as_str).map(clean).collect())
            .unwrap_or_default();
        let id = if !folder_name.is_empty() && folder_name.chars().all(|c| c.is_ascii_digit() || c.is_numeric()) {
            format!("we:{folder_name}")
        } else {
            format!("path:{}", key(&path_str(path)))
        };
        let dependency = meta.get("dependency").filter(|v| truthy(v)).map(py_str).unwrap_or_default();
        Ok(Self {
            name,
            path: target,
            kind,
            source: "steam".into(),
            id,
            preview,
            package,
            tags,
            author: clean(&meta.get("author").map(py_str).unwrap_or_default()),
            dependency,
            preset: meta.get("preset").and_then(Value::as_object).cloned(),
            project_dir: (kind != Kind::Video).then(|| path.to_path_buf()),
        })
    }
}

/// Python `str()` of a JSON value (strings unquoted).
pub fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// A JSON number that is an int/float (not a bool), or DEFAULT when absent.
pub fn num(value: Option<&Value>, default: f64) -> Option<f64> {
    match value {
        None => Some(default),
        Some(Value::Number(n)) => n.as_f64(),
        _ => None,
    }
}

/// Python `str.title()`.
pub fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_cased = false;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            if prev_cased {
                out.extend(ch.to_lowercase());
            } else {
                out.extend(ch.to_uppercase());
            }
            prev_cased = true;
        } else {
            out.push(ch);
            prev_cased = false;
        }
    }
    out
}

// ───────────────────────────── discovery ─────────────────────────────

pub fn steam_roots(engine: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = vec![
        engine.ancestors().nth(3).map(Path::to_path_buf).unwrap_or_default(),
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
        PathBuf::from(r"D:\SteamLibrary"),
        PathBuf::from(r"E:\SteamLibrary"),
    ];
    if let Some(steam) = registry_steam_path() {
        roots.push(steam);
    }
    static VDF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).unwrap());
    for steam in roots.clone() {
        if let Ok(bytes) = std::fs::read(steam.join("steamapps/libraryfolders.vdf"))
            && let Ok(text) = String::from_utf8(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes).to_vec())
        {
            for caps in VDF.captures_iter(&text) {
                roots.push(PathBuf::from(caps[1].replace("\\\\", "\\")));
            }
        }
    }
    dedup(roots.iter().map(|p| fsx::resolve_lossy(p)))
}

fn registry_steam_path() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            crate::win::wide(r"Software\Valve\Steam").as_ptr(),
            crate::win::wide("SteamPath").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

fn dedup(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

pub fn steam_dirs(engine: &Path) -> Vec<PathBuf> {
    let root = repo_root();
    let mut dirs: Vec<PathBuf> = steam_roots(engine).iter().map(|p| p.join("steamapps/workshop/content/431960")).collect();
    dirs.push(root.join("tools/steamcmd/steamapps/workshop/content/431960"));
    dirs.push(root.join("tools/depotdownloader/downloads/431960"));
    dirs.push(root.join("media"));
    dedup(dirs.iter().map(|p| fsx::resolve_lossy(p)))
}

/// `catalog.discover`: every playable wallpaper, newest first.
pub fn discover(engine: &Path) -> Vec<Media> {
    let mut found: HashMap<String, Media> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut insert = |found: &mut HashMap<String, Media>, item: Media| {
        if !found.contains_key(&item.id) {
            order.push(item.id.clone());
        }
        found.insert(item.id.clone(), item);
    };
    for root in steam_dirs(engine) {
        for path in entries(&root) {
            if !path.is_dir() {
                continue;
            }
            let Ok(item) = Media::from_path(&path, "imported") else { continue };
            let better = match found.get(&item.id) {
                None => true,
                Some(prev) => (item.playable(), item.preview.is_some()) > (prev.playable(), prev.preview.is_some()),
            };
            if better {
                insert(&mut found, item);
            }
        }
    }
    let downloads = fsx::downloads();
    for (source, root) in [("motion", downloads.clone()), ("imported", downloads.join("imported"))] {
        for path in entries(&root) {
            let ok = if source == "motion" { is_video(&path) } else { is_image(&path) || is_video(&path) };
            if !ok {
                continue;
            }
            if let Ok(item) = Media::from_path(&path, source) {
                insert(&mut found, item);
            }
        }
    }
    let ids: Vec<String> = found.keys().cloned().collect();
    for id in ids {
        let item = found[&id].clone();
        if item.kind != Kind::Preset {
            continue;
        }
        let Some(base) = found.get(&format!("we:{}", item.dependency)).cloned() else { continue };
        if !(base.scene() && base.package.is_some()) {
            continue;
        }
        let mut preset = Map::new();
        for (name, value) in item.preset.clone().unwrap_or_default() {
            let mut value = value;
            if let Some(s) = value.as_str()
                && (s.starts_with("files/") || s.starts_with("files\\"))
            {
                let Some(file) = child(&item.path, Some(s)) else { continue };
                value = json!(fsx::posix(&file));
            }
            if value.is_boolean() || value.is_number() || value.is_string() {
                preset.insert(name, value);
            }
        }
        let mut scene = item.clone();
        scene.path = base.path.clone();
        scene.package = base.package.clone();
        scene.kind = Kind::Scene;
        scene.preset = Some(preset);
        found.insert(id, scene);
    }
    let mut items: Vec<Media> = found.into_values().filter(Media::playable).collect();
    items.sort_by(|a, b| {
        b.modified_ns()
            .cmp(&a.modified_ns())
            .then_with(|| casefold(&a.name).cmp(&casefold(&b.name)))
            .then_with(|| path_str(&a.path).cmp(&path_str(&b.path)))
    });
    items
}

pub fn casefold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(clean("  a&amp;b \n c "), "a&b c");
        assert_eq!(clean_we_label("<b>Brillo</b><br>亮度").0, "Brillo · 亮度");
        assert_eq!(clean_we_label("亮度 Brightness").0, "Brightness");
        assert_eq!(title_case("my cool-video 4k"), "My Cool-Video 4K");
    }
}
