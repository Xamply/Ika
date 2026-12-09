//! Cloudflare Groups service & local publish/install package engine
//! matching legacy WebView2 (`ikaGroups` in `main.js` and `share.rs`).

use super::{
    social, storage,
};
use crate::minecraft::{
    self, Instance,
    instance_catalog::{CURSEFORGE, MODRINTH, cf_key},
};
use image::ImageEncoder;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_PACK_BYTES: u64 = 50 * 1024 * 1024;
const GROUP_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
const PACKAGE_META: [&str; 3] = ["ika-manifest.json", "ika-base.json", "ika-cdn.json"];
const GAME_FILES: [&str; 6] = [
    "options.txt",
    "optionsshaders.txt",
    "optionsof.txt",
    "servers.dat",
    "servers.dat_old",
    "usercache.json",
];
const ROOT_EXTRA_FILES: [&str; 6] = [
    ".ika-cover.png",
    ".ika-cover.jpg",
    ".ika-cover.jpeg",
    ".ika-cover.webp",
    "icon.png",
    "instance.json",
];
const STAYS_HOME_DIRS: [&str; 18] = [
    "saves",
    "screenshots",
    "logs",
    "crash-reports",
    "backups",
    "simplebackups",
    "downloads",
    "cache",
    ".cache",
    ".fabric",
    ".mixin.out",
    "modernfix",
    "showdown",
    "assets",
    "libraries",
    "versions",
    "natives",
    "debug",
];
const STAYS_HOME_PATHS: [&str; 4] = [
    "journeymap/data/",
    "mods/.connector/",
    "mods/.index/",
    "config/.cache/",
];
const STAYS_HOME_FILES: [&str; 3] = [
    "usernamecache.json",
    "realms_persistence.json",
    "command_history.txt",
];
const STAYS_HOME_SUFFIXES: [&str; 5] = [".log", ".log.gz", ".tmp", ".lck", ".pid"];
const CFG_DROP: [&str; 9] = [
    "JavaPath",
    "JavaTimestamp",
    "JavaArchitecture",
    "JavaRealArchitecture",
    "OverrideJavaLocation",
    "totalTimePlayed",
    "InstanceAccountId",
    "UseAccountForInstance",
    "linkedInstances",
];
const UPDATE_REQUIRED: &str = "Esta versión de Ika ya no es compatible con el servicio. Actualiza el launcher a la última versión para seguir usando amigos, grupos y skins.";
const GROUP_RECORD: &str = "ika-group.json";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupImageRef {
    #[serde(rename = "ref")]
    pub ref_id: Option<String>,
    pub ph: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupCovers {
    pub small: Option<GroupImageRef>,
    pub large: Option<GroupImageRef>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupPackArt {
    pub icon: Option<GroupImageRef>,
    pub cover: Option<GroupImageRef>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupDelta {
    pub from: String,
    #[serde(rename = "zipSize")]
    pub zip_size: u64,
    pub sha256: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupPack {
    pub pid: String,
    pub ver: String,
    pub name: String,
    pub mc: String,
    pub loader: String,
    pub mods: u32,
    pub size: u64,
    #[serde(rename = "zipSize")]
    pub zip_size: u64,
    pub sha256: String,
    pub url: Option<String>,
    pub art: Option<GroupPackArt>,
    pub delta: Option<GroupDelta>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupRetiredPack {
    pub pid: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Group {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub owner: String,
    pub mode: String,
    pub code: Option<String>,
    #[serde(rename = "memberCount")]
    pub member_count: u64,
    pub role: Option<String>,
    pub cover: Option<GroupCovers>,
    #[serde(default)]
    pub packs: Vec<GroupPack>,
    #[serde(default)]
    pub retired: Vec<GroupRetiredPack>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct InstalledPack {
    pub ver: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct GroupsDiskState {
    pub installs: BTreeMap<String, InstalledPack>,
    pub published: BTreeMap<String, String>,
    pub verified: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Published {
    ver: String,
    manifest: BTreeMap<String, String>,
    #[serde(default)]
    stamp: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct GroupRecord {
    gid: String,
    pid: String,
    ver: String,
    manifest: BTreeMap<String, String>,
    cdn: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct CdnModEntry {
    rel: String,
    url: String,
    sha1: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    alts: Vec<String>,
}

pub(super) struct Package {
    pub(super) size: u64,
    pub(super) zip_size: u64,
    pub(super) sha256: String,
    pub(super) mods: u32,
}

static HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

fn http_agent() -> &'static ureq::Agent {
    HTTP_AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(45))
            .timeout_write(Duration::from_secs(45))
            .build()
    })
}

pub(super) fn load_disk_state() -> GroupsDiskState {
    let path = storage::native_dir().join("groups.json");
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(parsed) = serde_json::from_slice::<GroupsDiskState>(&bytes)
    {
        return parsed;
    }
    GroupsDiskState::default()
}

pub(super) fn save_disk_state(state: &GroupsDiskState) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    storage::save_native("groups.json", &bytes)
}

pub(super) fn mb_label(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round().max(1.0) as u64)
    } else if bytes > 100 * 1024 * 1024 {
        format!("{} MB", (bytes as f64 / (1024.0 * 1024.0)).round() as u64)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn pack_line(p: &GroupPack) -> String {
    let mut parts = Vec::new();
    if !p.mc.is_empty() {
        parts.push(p.mc.clone());
    }
    if !p.loader.is_empty() {
        parts.push(p.loader.clone());
    }
    if p.mods > 0 {
        parts.push(format!(
            "{} {}",
            p.mods,
            if p.mods == 1 { "mod" } else { "mods" }
        ));
    }
    if p.size > 0 {
        parts.push(mb_label(p.size));
    }
    parts.join(" · ")
}

pub(super) fn random_id(len: usize) -> String {
    use rand::Rng;
    const ABC: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| ABC[rng.gen_range(0..ABC.len())] as char)
        .collect()
}

fn explain_group(err: String, me: &str) -> String {
    let (code, detail) = err.split_once('|').unwrap_or(("", err.as_str()));
    match (code, detail) {
        ("426", _) => UPDATE_REQUIRED.into(),
        ("404", "no group") => "Ese grupo ya no existe.".into(),
        ("404", "no pack") => {
            "Esa instancia ya no está en el grupo. Pídele a su creador que la publique de nuevo.".into()
        }
        ("403", "bad code") => {
            "El código no vale para ese grupo. Puede que su creador lo haya cambiado.".into()
        }
        ("403", "not owner") => "Solo el creador del grupo puede hacer eso.".into(),
        ("403", "not open") => {
            "Este grupo es selecto: hace falta su código de invitación para entrar.".into()
        }
        ("403", "blocked") => "Esta cuenta está bloqueada en el servicio de Ika.".into(),
        ("403", "not human") => {
            "La verificación de Cloudflare no se completó. Vuelve a intentarlo.".into()
        }
        ("403", _) => format!(
            "El nombre «{}» ya pertenece a otro PC: usa otro nombre de jugador.",
            me
        ),
        ("428", _) => {
            "Tu perfil de Ika aún no está creado en este equipo. Abre Amigos primero para crearlo.".into()
        }
        ("409", "already member") => "Ya sigues a este grupo.".into(),
        ("409", "owner cannot leave") => {
            "Eres quien creó este grupo: puedes eliminarlo, no salir de él.".into()
        }
        ("409", "group limit") => {
            "Ya tienes 3 grupos creados. Borra alguno antes de crear otro.".into()
        }
        ("409", "pack limit") => "Este grupo ya tiene el máximo de instancias.".into(),
        ("409", "storage full") => {
            "Has llegado al límite de 150 MB entre tus grupos. Retira alguna instancia antes de publicar otra.".into()
        }
        ("409", "too busy") => "El grupo se estaba actualizando a la vez. Inténtalo de nuevo.".into(),
        ("400", "bad work") => "No se pudo verificar este equipo. Inténtalo de nuevo.".into(),
        ("400", "package incomplete") => {
            "La subida no llegó completa. Vuelve a publicarla.".into()
        }
        ("413", _) => "El paquete supera el tamaño máximo permitido (50 MB sin mods de CDN).".into(),
        ("429", _) => "Vas demasiado rápido. Espera un minuto e inténtalo de nuevo.".into(),
        ("0", _) => {
            "No se pudo conectar con el servicio de Ika. Revisa tu conexión a internet.".into()
        }
        _ => format!("El servicio de Ika respondió {}: {}", code, detail),
    }
}

fn proof_of_work(kind: &str, subject: &str, bits: u32) -> Result<u64, String> {
    let pubkey = social::pubkey_b64()?;
    let day = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() / 86_400_000)
        .unwrap_or(0);
    let prefix = format!("ika-pow:{kind}:{pubkey}:{subject}:{day}:");
    let base = sha2::Sha256::new_with_prefix(prefix.as_bytes());
    let zero_bits = |hash: &[u8]| -> u32 {
        let mut n = 0;
        for b in hash {
            if *b == 0 {
                n += 8;
            } else {
                return n + b.leading_zeros();
            }
        }
        n
    };
    for nonce in 0u64.. {
        let hash = base
            .clone()
            .chain_update(nonce.to_string().as_bytes())
            .finalize();
        if zero_bits(&hash) >= bits {
            return Ok(nonce);
        }
    }
    Err("No se pudo completar la verificación.".into())
}

fn call(
    username: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let me = social::name(username)?;
    let full_path = format!("{path}&name={me}");
    let mut body = body;
    if path.starts_with("/groups/create?")
        && let Some(serde_json::Value::Object(map)) = body.as_mut()
    {
        let pow = proof_of_work("group", &me, 20)?;
        map.insert("pow".into(), serde_json::Value::String(pow.to_string()));
    }
    let bytes = match &body {
        Some(v) if method == "POST" => serde_json::to_vec(v).map_err(|e| e.to_string())?,
        _ => Vec::new(),
    };
    let raw = social::signed_call_raw(method, &full_path, &bytes, "application/json", 15)
        .map_err(|e| explain_group(e, &me))?;
    serde_json::from_slice(&raw).map_err(|_| "Respuesta inválida del servicio de Ika.".into())
}

pub(super) fn fetch_mine(username: &str) -> Result<Vec<Group>, String> {
    let v = call(username, "GET", "/groups/mine?", None)?;
    Ok(serde_json::from_value(v.get("groups").cloned().unwrap_or_default()).unwrap_or_default())
}

pub(super) fn discover(username: &str, query: &str) -> Result<Vec<Group>, String> {
    let encoded: String = query
        .trim()
        .bytes()
        .flat_map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                vec![b as char]
            } else if b == b' ' {
                vec!['+']
            } else {
                format!("%{b:02X}").chars().collect()
            }
        })
        .collect();
    let v = call(username, "GET", &format!("/groups/discover?q={encoded}"), None)?;
    let mut list: Vec<Group> =
        serde_json::from_value(v.get("groups").cloned().unwrap_or_default()).unwrap_or_default();
    list.retain(|g| g.mode == "open");
    Ok(list)
}

pub(super) fn enter_code(username: &str, code: &str) -> Result<Group, String> {
    let clean: String = code
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if clean.len() != 8 {
        return Err("Un código de invitación tiene 8 letras y números.".into());
    }
    let v = call(username, "GET", &format!("/groups/code?code={clean}"), None).map_err(|e| {
        if e.contains("no existe") || e.contains("404") {
            "Ese código no es de ningún grupo. Revisa que esté bien escrito.".into()
        } else {
            e
        }
    })?;
    serde_json::from_value(v).map_err(|_| "Respuesta inválida del grupo.".into())
}

pub(super) fn create_group(
    username: &str,
    name: &str,
    desc: &str,
    mode: &str,
) -> Result<Group, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Ponle un nombre al grupo.".into());
    }
    let body = serde_json::json!({
        "name": name,
        "desc": desc.trim(),
        "mode": if mode == "invite" { "invite" } else { "open" },
    });
    let v = call(username, "POST", "/groups/create?", Some(body))?;
    serde_json::from_value(v).map_err(|_| "No se pudo leer el grupo creado.".into())
}

pub(super) fn act(
    username: &str,
    gid: &str,
    action: &str,
    extra: serde_json::Value,
) -> Result<Group, String> {
    let mut map = match extra {
        serde_json::Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    map.insert("gid".into(), gid.into());
    map.insert("action".into(), action.into());
    let v = call(
        username,
        "POST",
        "/groups/act?",
        Some(serde_json::Value::Object(map)),
    )?;
    serde_json::from_value(v).map_err(|_| "Respuesta inválida del grupo.".into())
}

pub(super) fn upload_pack_art(
    username: &str,
    gid: &str,
    pid: &str,
    kind: &str,
    image_path: &Path,
) -> Result<Group, String> {
    let me = social::name(username)?;
    let bytes = std::fs::read(image_path).map_err(|_| "No se pudo leer la imagen.".to_string())?;
    let img = storage::rgba(&bytes, 2048).ok_or("La imagen no es compatible.")?;
    let (tw, th) = if kind == "icon" { (96, 96) } else { (600, 120) };
    let resized =
        image::imageops::resize(&img, tw, th, image::imageops::FilterType::Lanczos3);
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .write_image(
            resized.as_raw(),
            tw,
            th,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
    let raw = social::signed_call_raw(
        "PUT",
        &format!("/groups/img?name={me}"),
        &webp,
        "application/octet-stream",
        20,
    )
    .map_err(|e| explain_group(e, &me))?;
    let uploaded: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|_| "Respuesta inválida al subir imagen.".to_string())?;
    act(
        username,
        gid,
        "art",
        serde_json::json!({
            "pid": pid,
            "kind": kind,
            "image": uploaded,
        }),
    )
}

// -----------------------------------------------------------------------------------------
// Packaging / Publishing / Installing helpers
// -----------------------------------------------------------------------------------------

pub(super) fn share_dir() -> PathBuf {
    minecraft::ika_root().join("share")
}

pub(super) fn outgoing_path(id: &str) -> PathBuf {
    share_dir().join(format!("out-{id}.zip"))
}

pub(super) fn incoming_path(id: &str) -> PathBuf {
    share_dir().join(format!("in-{id}.part"))
}

fn published_path(gid: &str, pid: &str) -> PathBuf {
    share_dir().join("published").join(format!("{gid}-{pid}.json"))
}

fn baseline_path(gid: &str, pid: &str) -> PathBuf {
    share_dir().join("published").join(format!("{gid}-{pid}.stamp"))
}

fn stays_home(rel: &str) -> bool {
    let rel = rel.to_ascii_lowercase();
    let top = rel.split('/').next().unwrap_or("");
    STAYS_HOME_DIRS.contains(&top)
        || top.starts_with("xaero")
        || STAYS_HOME_PATHS.iter().any(|p| rel.starts_with(p))
        || (!rel.contains('/') && STAYS_HOME_FILES.contains(&rel.as_str()))
        || STAYS_HOME_SUFFIXES.iter().any(|s| rel.ends_with(s))
        || rel.contains("/hs_err_pid")
}

fn collect_dir_files(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        let full = format!("{prefix}/{name}");
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if full
                .strip_prefix("minecraft/")
                .is_some_and(stays_home)
            {
                continue;
            }
            collect_dir_files(&entry.path(), &full, out);
        } else if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            if full
                .strip_prefix("minecraft/")
                .is_some_and(stays_home)
            {
                continue;
            }
            out.push((full, entry.path()));
        }
    }
}

pub(super) fn publish_stamp(root: &Path) -> String {
    const SMALL: u64 = 256 * 1024;
    let game = minecraft::game_dir(root);
    let mut files = vec![("mmc-pack.json".to_owned(), root.join("mmc-pack.json"))];
    for sub in ["patches", "jarmods"] {
        if root.join(sub).is_dir() {
            collect_dir_files(&root.join(sub), sub, &mut files);
        }
    }
    for extra in ROOT_EXTRA_FILES {
        if root.join(extra).is_file() {
            files.push((extra.to_owned(), root.join(extra)));
        }
    }
    if game.is_dir() {
        collect_dir_files(&game, "minecraft", &mut files);
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = sha2::Sha256::new();
    let cfg: Vec<String> = std::fs::read_to_string(root.join("instance.cfg"))
        .unwrap_or_default()
        .lines()
        .filter(|line| {
            !CFG_DROP
                .iter()
                .any(|key| line.split_once('=').is_some_and(|(k, _)| k.trim() == *key))
        })
        .map(str::to_owned)
        .collect();
    hasher.update(cfg.join("\n").as_bytes());
    for (rel, path) in files {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        if meta.len() <= SMALL {
            if let Ok(bytes) = std::fs::read(&path) {
                hasher.update(&bytes);
            }
        } else {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis());
            hasher.update(format!("{}:{mtime}", meta.len()).as_bytes());
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn check_pack_changed(gid: &str, pid: &str, instance_path: &Path) -> Option<bool> {
    if !instance_path.is_dir() {
        return None;
    }
    let recorded = std::fs::read_to_string(published_path(gid, pid))
        .ok()
        .and_then(|text| serde_json::from_str::<Published>(&text).ok())
        .and_then(|p| p.stamp)
        .or_else(|| std::fs::read_to_string(baseline_path(gid, pid)).ok());
    let now = publish_stamp(instance_path);
    match recorded {
        Some(stamp) => Some(now != stamp),
        None => {
            let path = baseline_path(gid, pid);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, &now);
            Some(false)
        }
    }
}

fn sha1_of_file(path: &Path) -> Option<(String, u64)> {
    use sha1::Digest;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let mut hasher = sha1::Sha1::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some((
        hasher.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        len,
    ))
}

fn cf_fingerprint(path: &Path) -> Option<u32> {
    let bytes = std::fs::read(path).ok()?;
    let data: Vec<u8> = bytes
        .into_iter()
        .filter(|b| !matches!(b, 9 | 10 | 13 | 32))
        .collect();
    const M: u32 = 0x5bd1_e995;
    let mut h: u32 = 1 ^ (data.len() as u32);
    let mut chunks = data.chunks_exact(4);
    for c in &mut chunks {
        let mut k = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        for (i, b) in rem.iter().enumerate() {
            h ^= (*b as u32) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    Some(h)
}

fn cf_cdn_url(host: &str, file_id: u64, file_name: &str) -> String {
    let high = file_id / 1000;
    let low = file_id % 1000;
    format!("https://{host}/files/{high}/{low}/{file_name}")
}

fn resolve_cdn_files(game: &Path) -> HashMap<String, CdnModEntry> {
    use rayon::prelude::*;
    let mut candidates = Vec::new();
    let Ok(dirs) = std::fs::read_dir(game) else {
        return HashMap::new();
    };
    for dir_entry in dirs.flatten() {
        let dir_name = dir_entry.file_name().to_string_lossy().to_string();
        if !dir_entry.file_type().map(|t| t.is_dir()).unwrap_or(false) || stays_home(&dir_name) {
            continue;
        }
        let mut sub_files = Vec::new();
        collect_dir_files(&dir_entry.path(), &format!("minecraft/{dir_name}"), &mut sub_files);
        for (rel, path) in sub_files {
            let lower = rel.to_ascii_lowercase();
            if lower.ends_with(".jar") || lower.ends_with(".zip") {
                candidates.push((path, rel));
            }
        }
    }
    let hash_one = |(path, rel): (PathBuf, String)| {
        let (sha1, size) = sha1_of_file(&path)?;
        Some((rel, sha1, size, path))
    };
    let hashed: Vec<(String, String, u64, PathBuf)> =
        if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(4).build() {
            pool.install(|| candidates.into_par_iter().filter_map(hash_one).collect())
        } else {
            candidates.into_iter().filter_map(hash_one).collect()
        };
    if hashed.is_empty() {
        return HashMap::new();
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(8))
        .user_agent("IkaLauncher/1.6")
        .build();

    let mut matched_urls: HashMap<String, String> = HashMap::new();
    let hashes: Vec<String> = hashed.iter().map(|(_, h, _, _)| h.clone()).collect();
    for chunk in hashes.chunks(350) {
        let body = serde_json::json!({ "hashes": chunk, "algorithm": "sha1" });
        let Ok(resp) = agent
            .post(&format!("{MODRINTH}/version_files"))
            .set("content-type", "application/json")
            .send_string(&body.to_string())
        else {
            continue;
        };
        let Ok(map) =
            serde_json::from_reader::<_, serde_json::Map<String, serde_json::Value>>(resp.into_reader())
        else {
            continue;
        };
        for (q_sha1, ver_obj) in map {
            let Some(files) = ver_obj.get("files").and_then(|f| f.as_array()) else {
                continue;
            };
            let q_lower = q_sha1.to_ascii_lowercase();
            if let Some(url) = files.iter().find_map(|f| {
                let f_sha1 = f.pointer("/hashes/sha1")?.as_str()?.to_ascii_lowercase();
                let u = f.get("url")?.as_str()?;
                (f_sha1 == q_lower && u.starts_with("https://cdn.modrinth.com/")).then(|| u.to_owned())
            }) {
                matched_urls.insert(q_lower, url);
            }
        }
    }

    let mut cf_urls: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(key) = cf_key() {
        let fp_one = |(_, sha1, _, path): &(String, String, u64, PathBuf)| {
            Some((cf_fingerprint(path)?, sha1.to_ascii_lowercase()))
        };
        let prints: Vec<(u32, String)> =
            if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(4).build() {
                pool.install(|| hashed.par_iter().filter_map(fp_one).collect())
            } else {
                hashed.iter().filter_map(fp_one).collect()
            };
        let wanted: HashMap<u32, String> = prints.iter().cloned().collect();
        for chunk in prints.chunks(500) {
            let body = serde_json::json!({ "fingerprints": chunk.iter().map(|(fp, _)| fp).collect::<Vec<_>>() });
            let Ok(resp) = agent
                .post(&format!("{}/fingerprints/432", *CURSEFORGE))
                .set("x-api-key", &key)
                .set("content-type", "application/json")
                .send_string(&body.to_string())
            else {
                continue;
            };
            let Ok(found) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader())
            else {
                continue;
            };
            for m in found
                .pointer("/data/exactMatches")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                let Some(file) = m.get("file") else {
                    continue;
                };
                let Some(fp) = file.get("fileFingerprint").and_then(|v| v.as_u64()) else {
                    continue;
                };
                let Some(sha1) = wanted.get(&(fp as u32)) else {
                    continue;
                };
                let reported = file
                    .get("hashes")
                    .and_then(|h| h.as_array())
                    .and_then(|arr| arr.iter().find(|h| h.get("algo").and_then(|a| a.as_u64()) == Some(1)))
                    .and_then(|h| h.get("value").and_then(|v| v.as_str()))
                    .map(|v| v.to_ascii_lowercase());
                if reported.as_deref() != Some(sha1.as_str()) {
                    continue;
                }
                let fid = file.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                let fname = file.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
                let mut links: Vec<String> = file
                    .get("downloadUrl")
                    .and_then(|v| v.as_str())
                    .filter(|u| !u.is_empty())
                    .map(str::to_owned)
                    .into_iter()
                    .collect();
                if fid > 0 && !fname.is_empty() {
                    for host in ["edge.forgecdn.net", "mediafilez.forgecdn.net"] {
                        let mirror = cf_cdn_url(host, fid, fname);
                        if !links.contains(&mirror) {
                            links.push(mirror);
                        }
                    }
                }
                if !links.is_empty() {
                    cf_urls.insert(sha1.clone(), links);
                }
            }
        }
    }

    let mut out = HashMap::new();
    for (rel, sha1, size, _) in hashed {
        let lower = sha1.to_ascii_lowercase();
        let mut links: Vec<String> = matched_urls.get(&lower).cloned().into_iter().collect();
        links.extend(cf_urls.get(&lower).cloned().unwrap_or_default());
        if let Some(first) = links.first().cloned() {
            out.insert(
                rel.clone(),
                CdnModEntry {
                    rel,
                    url: first,
                    sha1: lower,
                    size,
                    alts: links.into_iter().skip(1).collect(),
                },
            );
        }
    }
    out
}

fn sha256_of(reader: &mut impl Read) -> Result<String, String> {
    let mut hasher = sha2::Sha256::new();
    std::io::copy(reader, &mut hasher).map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn package_manifest(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f))
        .map_err(|_| "El paquete no es válido.".to_string())?;
    if let Ok(mut listed) = zip.by_name("ika-manifest.json") {
        let mut buf = Vec::new();
        listed.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        return serde_json::from_slice(&buf)
            .map_err(|_| "El paquete no es válido.".to_string());
    }
    let mut manifest = BTreeMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_owned();
        if entry.is_dir() || PACKAGE_META.contains(&name.as_str()) {
            continue;
        }
        manifest.insert(name, sha256_of(&mut entry)?);
    }
    Ok(manifest)
}

pub(super) fn pack_instance(root: &Path, id: &str) -> Result<Package, String> {
    std::fs::create_dir_all(share_dir()).map_err(|e| e.to_string())?;
    let out = outgoing_path(id);
    let game = minecraft::game_dir(root);
    let cdn_map = resolve_cdn_files(&game);
    let mut used_cdn: Vec<CdnModEntry> = Vec::new();

    let res = (|| -> Result<u32, String> {
        let f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::with_capacity(2 * 1024 * 1024, f));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        let cfg: Vec<String> = std::fs::read_to_string(root.join("instance.cfg"))
            .unwrap_or_default()
            .lines()
            .filter(|line| {
                !CFG_DROP
                    .iter()
                    .any(|key| line.split_once('=').is_some_and(|(k, _)| k.trim() == *key))
            })
            .map(str::to_owned)
            .collect();
        zip.start_file("instance.cfg", opts).map_err(|e| e.to_string())?;
        zip.write_all(cfg.join("\n").as_bytes())
            .map_err(|e| e.to_string())?;

        if root.join("mmc-pack.json").is_file() {
            zip.start_file("mmc-pack.json", opts).map_err(|e| e.to_string())?;
            let bytes = std::fs::read(root.join("mmc-pack.json")).map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }

        let mut all_files = Vec::new();
        for sub in ["patches", "jarmods"] {
            if root.join(sub).is_dir() {
                collect_dir_files(&root.join(sub), sub, &mut all_files);
            }
        }
        for extra in ROOT_EXTRA_FILES {
            if root.join(extra).is_file() {
                all_files.push((extra.to_owned(), root.join(extra)));
            }
        }
        if game.is_dir() {
            collect_dir_files(&game, "minecraft", &mut all_files);
        }

        let mut buf = vec![0u8; 256 * 1024];
        for (rel, path) in all_files {
            if let Some(cdn_entry) = cdn_map.get(&rel) {
                used_cdn.push(cdn_entry.clone());
                continue;
            }
            zip.start_file(&rel, opts).map_err(|e| e.to_string())?;
            let mut src = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            loop {
                let n = src.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        }

        if !used_cdn.is_empty() {
            let cdn_json = serde_json::to_vec(&used_cdn).map_err(|e| e.to_string())?;
            zip.start_file("ika-cdn.json", opts).map_err(|e| e.to_string())?;
            zip.write_all(&cdn_json).map_err(|e| e.to_string())?;
        }
        zip.finish()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(|e| e.to_string())?;

        let mods = std::fs::read_dir(game.join("mods"))
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                        n.ends_with(".jar") || n.ends_with(".jar.disabled")
                    })
                    .count() as u32
            })
            .unwrap_or(0);
        Ok(mods)
    })();

    let mods = match res {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_file(&out);
            return Err(e);
        }
    };

    let zip_size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let mut f = std::fs::File::open(&out).map_err(|e| e.to_string())?;
    let sha256 = sha256_of(&mut std::io::BufReader::new(&mut f))?;
    let cdn_size: u64 = used_cdn.iter().map(|c| c.size).sum();
    Ok(Package {
        size: zip_size + cdn_size,
        zip_size,
        sha256,
        mods,
    })
}

fn build_delta_zip(gid: &str, pid: &str, full_id: &str) -> Result<Option<(String, String, u64, String)>, String> {
    let Some(prev) = std::fs::read_to_string(published_path(gid, pid))
        .ok()
        .and_then(|t| serde_json::from_str::<Published>(&t).ok())
    else {
        return Ok(None);
    };
    let delta_id = format!("{full_id}d");
    let full = outgoing_path(full_id);
    let manifest = package_manifest(&full)?;
    let out = outgoing_path(&delta_id);
    let build = (|| -> Result<(), String> {
        let mut src = zip::ZipArchive::new(std::io::BufReader::new(
            std::fs::File::open(&full).map_err(|e| e.to_string())?,
        ))
        .map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(
            std::fs::File::create(&out).map_err(|e| e.to_string())?,
        ));
        for i in 0..src.len() {
            let entry = src.by_index_raw(i).map_err(|e| e.to_string())?;
            let name = entry.name().to_owned();
            let describes = PACKAGE_META.contains(&name.as_str())
                || name == "mmc-pack.json"
                || name == "instance.cfg";
            let changed = manifest
                .get(&name)
                .is_some_and(|sha| prev.manifest.get(&name) != Some(sha));
            if describes || changed {
                zip.raw_copy_file(entry).map_err(|e| e.to_string())?;
            }
        }
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("ika-manifest.json", opts)
            .map_err(|e| e.to_string())?;
        zip.write_all(&serde_json::to_vec(&manifest).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        zip.finish()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = build {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let mut f = std::fs::File::open(&out).map_err(|e| e.to_string())?;
    let sha = sha256_of(&mut std::io::BufReader::new(&mut f))?;
    Ok(Some((prev.ver, delta_id, size, sha)))
}

fn upload_zip(
    username: &str,
    gid: &str,
    kind: &str,
    id: &str,
    url: Option<&str>,
    progress: &dyn Fn(&str),
) -> Result<u32, String> {
    let me = social::name(username)?;
    let path = outgoing_path(id);
    let total = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if let Some(u) = url.filter(|u| u.starts_with("https://")) {
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        progress(&format!(
            "{} 50%",
            if kind == "delta" { "Subiendo cambios" } else { "Subiendo" }
        ));
        return match http_agent()
            .put(u)
            .set("content-length", &total.to_string())
            .send_bytes(&bytes)
        {
            Ok(_) => {
                progress(&format!(
                    "{} 100%",
                    if kind == "delta" { "Subiendo cambios" } else { "Subiendo" }
                ));
                Ok(1)
            }
            Err(ureq::Error::Status(403, _)) => Err("ika-link-expired".into()),
            Err(ureq::Error::Status(code, _)) => Err(format!(
                "El almacenamiento respondió {code} al subir la instancia."
            )),
            Err(e) => Err(explain_group(format!("0|{e}"), &me)),
        };
    }

    let chunks = total.div_ceil(GROUP_CHUNK_BYTES).max(1) as u32;
    let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut sent = 0u64;
    for index in 0..chunks {
        let mut buf = Vec::with_capacity(GROUP_CHUNK_BYTES as usize);
        (&mut file)
            .take(GROUP_CHUNK_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        let chunk_path = format!("/groups/chunk?name={me}&gid={gid}&kind={kind}&i={index}");
        social::signed_call_raw("PUT", &chunk_path, &buf, "application/octet-stream", 30)
            .map_err(|e| explain_group(e, &me))?;
        sent += buf.len() as u64;
        let pct = ((sent as f64 / total.max(1) as f64) * 100.0).round().min(100.0) as u32;
        progress(&format!(
            "{} {pct}%",
            if kind == "delta" { "Subiendo cambios" } else { "Subiendo" }
        ));
    }
    Ok(chunks)
}

pub(super) fn publish_instance(
    username: &str,
    gid: &str,
    inst: &Instance,
    existing: Option<&GroupPack>,
    progress: impl Fn(&str),
) -> Result<(Group, String, String, bool), String> {
    let full_id = format!("grp{}", random_id(12));
    progress("Empaquetando…");
    let root = Path::new(&inst.path);
    let pkg = pack_instance(root, &full_id)?;
    let mut delta_id_cleanup: Option<String> = None;

    let res = (|| -> Result<(Group, String, String, bool), String> {
        if pkg.zip_size > MAX_PACK_BYTES {
            return Err(format!(
                "«{}» pesa {} sin contar los mods de Modrinth y CurseForge, y el máximo es 50 MB.",
                inst.name,
                mb_label(pkg.zip_size)
            ));
        }
        let pid = existing.map_or_else(|| random_id(10), |p| p.pid.clone());
        let ver = random_id(8);
        let delta = if let Some(prev) = existing
            && !prev.ver.is_empty()
        {
            match build_delta_zip(gid, &pid, &full_id)? {
                Some((from, d_id, size, sha)) if from == prev.ver => {
                    delta_id_cleanup = Some(d_id.clone());
                    Some((from, d_id, size, sha))
                }
                _ => None,
            }
        } else {
            None
        };

        progress("Subiendo 0%");
        let mut links = call(
            username,
            "POST",
            "/groups/act?",
            Some(serde_json::json!({ "gid": gid, "action": "upload" })),
        )?;
        let do_upload = |kind: &str, id: &str, links_val: &mut serde_json::Value| -> Result<u32, String> {
            let direct = links_val.get("direct").and_then(|v| v.as_bool()).unwrap_or(false);
            let direct_url = direct
                .then(|| links_val.get(kind).and_then(|v| v.as_str()).map(str::to_owned))
                .flatten();
            match upload_zip(username, gid, kind, id, direct_url.as_deref(), &progress) {
                Ok(n) => Ok(n),
                Err(e) if e.contains("ika-link-expired") => {
                    *links_val = call(
                        username,
                        "POST",
                        "/groups/act?",
                        Some(serde_json::json!({ "gid": gid, "action": "upload" })),
                    )?;
                    let d2 = links_val.get("direct").and_then(|v| v.as_bool()).unwrap_or(false);
                    let u2 = d2
                        .then(|| links_val.get(kind).and_then(|v| v.as_str()).map(str::to_owned))
                        .flatten();
                    upload_zip(username, gid, kind, id, u2.as_deref(), &progress)
                }
                Err(e) => Err(e),
            }
        };

        let chunks = do_upload("full", &full_id, &mut links)?;
        let mut body = serde_json::json!({
            "gid": gid,
            "action": "publish",
            "pid": pid,
            "ver": ver,
            "chunks": chunks,
            "zipSize": pkg.zip_size,
            "sha256": pkg.sha256,
            "meta": {
                "name": if inst.name.is_empty() {
                    Path::new(&inst.path)
                        .file_name()
                        .map_or_else(|| "Instancia".into(), |f| f.to_string_lossy().into_owned())
                } else {
                    inst.name.clone()
                },
                "mc": inst.mc_version,
                "loader": inst.loader,
                "mods": pkg.mods,
                "size": pkg.size,
            }
        });
        if let Some((from, ref d_id, d_size, ref d_sha)) = delta {
            let d_chunks = do_upload("delta", d_id, &mut links)?;
            body["delta"] = serde_json::json!({
                "from": from,
                "chunks": d_chunks,
                "zipSize": d_size,
                "sha256": d_sha,
            });
        }
        let updated = act(username, gid, "publish", body)?;
        let manifest = package_manifest(&outgoing_path(&full_id))?;
        let pub_rec = Published {
            ver: ver.clone(),
            manifest,
            stamp: Some(publish_stamp(root)),
        };
        let ppath = published_path(gid, &pid);
        if let Some(parent) = ppath.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&ppath, serde_json::to_vec(&pub_rec).unwrap_or_default());

        // Auto-upload instance icon/cover if missing on the published pack.
        let need_art = updated
            .packs
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| {
                let no_icon = p.art.as_ref().and_then(|a| a.icon.as_ref()).is_none();
                let no_cov = p.art.as_ref().and_then(|a| a.cover.as_ref()).is_none();
                (no_icon, no_cov)
            })
            .unwrap_or((false, false));
        let mut final_group = updated;
        if need_art.0
            && let Some(icon_p) = &inst.icon_path
            && let Ok(g) = upload_pack_art(username, gid, &pid, "icon", Path::new(icon_p))
        {
            final_group = g;
        }
        if need_art.1 {
            let cov = minecraft::instances::cover_path(inst);
            if cov.is_file()
                && let Ok(g) = upload_pack_art(username, gid, &pid, "cover", &cov)
            {
                final_group = g;
            }
        }
        Ok((final_group, pid, inst.path.clone(), existing.is_some()))
    })();

    let _ = std::fs::remove_file(outgoing_path(&full_id));
    if let Some(d_id) = delta_id_cleanup {
        let _ = std::fs::remove_file(outgoing_path(&d_id));
    }
    res
}

fn free_instance_dir(wanted: &str) -> (String, PathBuf) {
    let folder_of = |name: &str| -> String {
        let clean: String = name
            .chars()
            .filter(|c| {
                !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                    && !c.is_control()
            })
            .collect();
        let clean = clean.trim().trim_end_matches('.').trim().to_owned();
        if clean.is_empty() {
            "Instancia de grupo".into()
        } else {
            clean
        }
    };
    let base = if wanted.trim().is_empty() {
        "Instancia de grupo"
    } else {
        wanted.trim()
    };
    let taken: HashSet<String> = minecraft::discover()
        .into_iter()
        .flat_map(|i| {
            let folder = Path::new(&i.path)
                .file_name()
                .map(|f| f.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            [i.name.to_lowercase(), folder]
        })
        .collect();
    let root = minecraft::instances_root();
    let free = |n: &str| {
        let f = folder_of(n);
        !taken.contains(&n.to_lowercase())
            && !taken.contains(&f.to_lowercase())
            && !root.join(&f).exists()
    };
    let name = std::iter::once(base.to_owned())
        .chain((2..).map(|n| format!("{base} ({n})")))
        .find(|n| free(n))
        .unwrap_or_else(|| base.to_owned());
    let folder = folder_of(&name);
    (name, root.join(folder))
}

fn package_dest(target: &Path, path: &str) -> Option<PathBuf> {
    let mut parts = path
        .split('/')
        .filter(|c| !c.is_empty() && *c != "." && *c != "..");
    let first = parts.next()?;
    let dest = match first {
        "instance.cfg" => target.join("instance.cfg"),
        "mmc-pack.json" => target.join("mmc-pack.json"),
        "patches" => parts.fold(target.join("patches"), |p, c| p.join(c)),
        "jarmods" => parts.fold(target.join("jarmods"), |p, c| p.join(c)),
        "minecraft" => parts.fold(target.join(".minecraft"), |p, c| p.join(c)),
        _ => return None,
    };
    Some(dest)
}

fn download_package_file(
    me: &str,
    path: &str,
    direct_url: Option<&str>,
    total: u64,
    dest: &Path,
    progress: &dyn Fn(&str),
) -> Result<String, String> {
    let bytes_stream = if let Some(u) = direct_url.filter(|u| u.starts_with("https://")) {
        match http_agent().get(u).call() {
            Ok(r) => r.into_reader(),
            Err(ureq::Error::Status(403, _)) => return Err("ika-link-expired".into()),
            Err(ureq::Error::Status(404, _)) => return Err(explain_group("404|no pack".into(), me)),
            Err(e) => return Err(explain_group(format!("0|{e}"), me)),
        }
    } else {
        let raw = social::signed_call_raw("GET", path, &[], "", 90)
            .map_err(|e| explain_group(e, me))?;
        let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
        out.write_all(&raw).map_err(|e| e.to_string())?;
        let digest: String = sha2::Sha256::digest(&raw)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        return Ok(digest);
    };

    let mut reader = bytes_stream;
    let mut out = std::io::BufWriter::with_capacity(
        512 * 1024,
        std::fs::File::create(dest).map_err(|e| e.to_string())?,
    );
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut last_pct = 999u32;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Se cortó la descarga: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("No se pudo guardar lo descargado: {e}"))?;
        got += n as u64;
        let pct = ((got as f64 / total.max(1) as f64) * 100.0).round().min(100.0) as u32;
        if pct != last_pct && (pct % 5 == 0 || got >= total) {
            last_pct = pct;
            progress(&format!("Descargando {pct}%"));
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn download_cdn_entries(
    target: &Path,
    entries: &[CdnModEntry],
    progress: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    use rayon::prelude::*;
    if entries.is_empty() {
        return Ok(());
    }
    let total_bytes: u64 = entries.iter().map(|e| e.size).sum();
    let done_bytes = AtomicU64::new(0);
    let errors = Mutex::new(Vec::<String>::new());
    let last_pct = Mutex::new(999u32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(12)
        .build()
        .map_err(|e| e.to_string())?;

    pool.install(|| {
        entries.par_iter().for_each_init(
            || {
                ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(12))
                    .timeout_read(Duration::from_secs(45))
                    .user_agent("IkaLauncher/1.6")
                    .build()
            },
            |agent, item| {
                let Some(dest) = package_dest(target, &item.rel) else {
                    return;
                };
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut ok = false;
                let mut last_err = String::new();
                let links = std::iter::once(&item.url).chain(item.alts.iter());
                for url in links {
                    match agent.get(url).call() {
                        Ok(resp) => {
                            let mut bytes = Vec::with_capacity(item.size as usize);
                            if let Err(e) = resp.into_reader().read_to_end(&mut bytes) {
                                last_err = format!("{url}: {e}");
                                continue;
                            }
                            let got_sha1: String = {
                                use sha1::Digest;
                                let mut h = sha1::Sha1::new();
                                h.update(&bytes);
                                h.finalize().iter().map(|b| format!("{b:02x}")).collect()
                            };
                            if !got_sha1.eq_ignore_ascii_case(&item.sha1) {
                                last_err = format!("{}: SHA-1 no coincide", item.rel);
                                continue;
                            }
                            if let Err(e) = std::fs::write(&dest, &bytes) {
                                last_err = format!("{}: {e}", dest.display());
                                continue;
                            }
                            ok = true;
                            break;
                        }
                        Err(e) => last_err = format!("{url}: {e}"),
                    }
                }
                if !ok {
                    errors
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(last_err);
                    return;
                }
                let cur = done_bytes.fetch_add(item.size, Ordering::SeqCst) + item.size;
                let pct = ((cur as f64 / total_bytes.max(1) as f64) * 100.0)
                    .round()
                    .min(100.0) as u32;
                let mut lp = last_pct.lock().unwrap_or_else(|e| e.into_inner());
                if pct != *lp && (pct % 5 == 0 || cur >= total_bytes) {
                    *lp = pct;
                    progress(&format!("Descargando mods {pct}%"));
                }
            },
        );
    });

    let errs = errors.into_inner().unwrap_or_default();
    if !errs.is_empty() {
        return Err(format!(
            "No se pudieron descargar {} mod(s) desde el CDN:\n{}",
            errs.len(),
            errs.into_iter().take(2).collect::<Vec<_>>().join("\n")
        ));
    }
    Ok(())
}

pub(super) fn install_pack(
    username: &str,
    gid: &str,
    pack: &GroupPack,
    existing_path: Option<&str>,
    progress: impl Fn(&str) + Sync,
) -> Result<(String, String, bool), String> {
    let me = social::name(username)?;
    std::fs::create_dir_all(share_dir()).map_err(|e| e.to_string())?;
    let id = format!("grp{}", random_id(12));
    let part = incoming_path(&id);

    let (kind, size, sha, direct) = if let Some(existing) = existing_path
        && Path::new(existing).is_dir()
        && let Some(delta) = &pack.delta
    {
        let rec: GroupRecord = std::fs::read(Path::new(existing).join(GROUP_RECORD))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if rec.ver == delta.from {
            ("delta", delta.zip_size, delta.sha256.clone(), delta.url.as_deref())
        } else {
            ("full", pack.zip_size, pack.sha256.clone(), pack.url.as_deref())
        }
    } else {
        ("full", pack.zip_size, pack.sha256.clone(), pack.url.as_deref())
    };

    let res = (|| -> Result<(String, String, bool), String> {
        progress("Descargando 0%");
        let path = format!(
            "/groups/pack?name={me}&gid={gid}&pid={}&ver={}&kind={kind}",
            pack.pid, pack.ver
        );
        let digest = download_package_file(&me, &path, direct, size, &part, &progress)?;
        if !digest.eq_ignore_ascii_case(&sha) {
            return Err("La instancia llegó incompleta o dañada. Inténtalo de nuevo.".into());
        }
        let is_update = existing_path.is_some_and(|p| Path::new(p).is_dir());
        let (inst_name, target) = if let Some(ex) = existing_path
            && Path::new(ex).is_dir()
        {
            (pack.name.clone(), PathBuf::from(ex))
        } else {
            free_instance_dir(&pack.name)
        };
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;

        let old: GroupRecord = std::fs::read(target.join(GROUP_RECORD))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let player_files: Vec<String> = GAME_FILES.iter().map(|f| format!("minecraft/{f}")).collect();
        let manifest = package_manifest(&part)?;
        let mut cdn_entries: Vec<CdnModEntry> = Vec::new();
        {
            let mut zip = zip::ZipArchive::new(std::io::BufReader::new(
                std::fs::File::open(&part).map_err(|e| e.to_string())?,
            ))
            .map_err(|e| e.to_string())?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
                let rel = entry.name().to_owned();
                if entry.is_dir() {
                    continue;
                }
                if rel == "ika-cdn.json" {
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                    cdn_entries = serde_json::from_slice(&buf).unwrap_or_default();
                    continue;
                }
                let Some(dest) = package_dest(&target, &rel) else {
                    continue;
                };
                if is_update && (rel == "instance.cfg" || (player_files.contains(&rel) && dest.exists())) {
                    continue;
                }
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let mut out = std::io::BufWriter::new(
                    std::fs::File::create(&dest).map_err(|e| e.to_string())?,
                );
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())?;
            }
        }
        if is_update {
            let new_cdn_paths: std::collections::HashSet<&str> =
                cdn_entries.iter().map(|c| c.rel.as_str()).collect();
            for path in old
                .manifest
                .keys()
                .filter(|p| !manifest.contains_key(*p) && !player_files.contains(*p))
            {
                if let Some(dest) = package_dest(&target, path) {
                    let _ = std::fs::remove_file(dest);
                }
            }
            for path in old
                .cdn
                .keys()
                .filter(|p| !new_cdn_paths.contains(p.as_str()) && !manifest.contains_key(*p) && !player_files.contains(*p))
            {
                if let Some(dest) = package_dest(&target, path) {
                    let _ = std::fs::remove_file(dest);
                }
            }
        }
        if !is_update && !inst_name.is_empty() {
            let cfg_path = target.join("instance.cfg");
            let mut lines: Vec<String> = std::fs::read_to_string(&cfg_path)
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.starts_with("name="))
                .map(str::to_owned)
                .collect();
            lines.insert(0, format!("name={inst_name}"));
            let _ = std::fs::write(&cfg_path, lines.join("\n"));
        }

        download_cdn_entries(&target, &cdn_entries, &progress)?;

        let rec = GroupRecord {
            gid: gid.to_owned(),
            pid: pack.pid.clone(),
            ver: pack.ver.clone(),
            manifest,
            cdn: cdn_entries
                .into_iter()
                .map(|c| (c.rel, c.sha1))
                .collect(),
        };
        let _ = std::fs::write(
            target.join(GROUP_RECORD),
            serde_json::to_vec(&rec).unwrap_or_default(),
        );
        Ok((
            target.to_string_lossy().into_owned(),
            inst_name,
            is_update,
        ))
    })();
    let _ = std::fs::remove_file(&part);
    res
}

/// Unpacks a received friend-shared zip (verifying SHA-256 and downloading CDN-deduped mods)
/// into a fresh instance directory and returns `(installed_path, instance_name)`.
pub(super) fn install_shared_zip(
    part: &Path,
    expected_sha256: &str,
    wanted_name: &str,
    progress: impl Fn(&str) + Sync,
) -> Result<(String, String), String> {
    if !expected_sha256.is_empty() {
        let mut f = std::fs::File::open(part).map_err(|e| e.to_string())?;
        let digest = sha256_of(&mut std::io::BufReader::new(&mut f))?;
        if !digest.eq_ignore_ascii_case(expected_sha256) {
            return Err("La instancia llegó incompleta o dañada. Inténtalo de nuevo.".into());
        }
    }
    progress("Instalando instancia…");
    let (inst_name, target) = free_instance_dir(wanted_name);
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let mut cdn_entries: Vec<CdnModEntry> = Vec::new();
    {
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(
            std::fs::File::open(part).map_err(|e| e.to_string())?,
        ))
        .map_err(|_| "El paquete recibido no es válido.".to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let rel = entry.name().to_owned();
            if entry.is_dir() {
                continue;
            }
            if rel == "ika-cdn.json" {
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                cdn_entries = serde_json::from_slice(&buf).unwrap_or_default();
                continue;
            }
            let Some(dest) = package_dest(&target, &rel) else {
                continue;
            };
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = std::io::BufWriter::new(
                std::fs::File::create(&dest).map_err(|e| e.to_string())?,
            );
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    if !inst_name.is_empty() {
        let cfg_path = target.join("instance.cfg");
        let mut lines: Vec<String> = std::fs::read_to_string(&cfg_path)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.starts_with("name="))
            .map(str::to_owned)
            .collect();
        lines.insert(0, format!("name={inst_name}"));
        let _ = std::fs::write(&cfg_path, lines.join("
"));
    }
    if !cdn_entries.is_empty() {
        download_cdn_entries(&target, &cdn_entries, &progress)?;
    }
    Ok((target.to_string_lossy().into_owned(), inst_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_json_contract_and_safety_helpers() {
        let raw = r#"{
            "id": "abc123def0",
            "name": "Los modpacks de Faally",
            "desc": "Pack survival",
            "owner": "faally",
            "mode": "open",
            "memberCount": 14,
            "role": "member",
            "packs": [{
                "pid": "pack000001",
                "ver": "ver00001",
                "name": "Ika Survival",
                "mc": "1.20.1",
                "loader": "Forge",
                "mods": 42,
                "size": 10485760,
                "zipSize": 2097152,
                "sha256": "deadbeef",
                "art": { "icon": { "ref": "img:abcdef01" } }
            }]
        }"#;
        let g: Group = serde_json::from_str(raw).unwrap();
        assert_eq!(g.member_count, 14);
        assert_eq!(g.packs.len(), 1);
        assert_eq!(g.packs[0].zip_size, 2_097_152);
        assert_eq!(
            pack_line(&g.packs[0]),
            "1.20.1 · Forge · 42 mods · 10.0 MB"
        );
        assert!(stays_home("saves/world/level.dat"));
        assert!(stays_home("logs/latest.log"));
        assert!(!stays_home("config/sodium-options.json"));
        let root = Path::new("C:/tmp/inst");
        assert!(package_dest(root, "minecraft/mods/mod.jar").is_some());
        assert!(package_dest(root, "../../Windows/System32/bad.dll").is_none());
    }
}

