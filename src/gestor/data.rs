//! Gestor de Instancia: files of an instance (shaderpacks, resourcepacks, config), duplicating it
//! or sending it to the trash, installing another version of a mod and exporting its configuration.
//! Ported from `src-tauri/src/manager.rs` of the WebView2 launcher: same files, same formats.

use crate::comparador::scanner::{self, ModInfo};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub fn game_dir(root: &Path) -> PathBuf {
    crate::minecraft::game_dir(root)
}

fn read_kv(path: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect()
}

/// Rewrites (or appends) `key=value` lines of a properties file, keeping everything else.
fn write_kv(path: &Path, sep: char, pairs: &[(&str, String)]) -> Result<(), String> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let mut done = vec![false; pairs.len()];
    let mut out: Vec<String> = old
        .lines()
        .map(|l| {
            for (i, (k, v)) in pairs.iter().enumerate() {
                if l.split_once(sep).is_some_and(|(a, _)| a.trim() == *k) {
                    done[i] = true;
                    return format!("{k}{sep}{v}");
                }
            }
            l.to_string()
        })
        .collect();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if !done[i] {
            out.push(format!("{k}{sep}{v}"));
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, out.join("\n") + "\n").map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackFile {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub description: String,
    /// pack.png of a resourcepack (a folder's own, or a copy taken out of the .zip)
    pub icon: Option<String>,
    /// SHA-1 of the .zip, to find it on Modrinth; None for folders
    pub sha1: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstancePacks {
    pub shaders: Vec<PackFile>,
    pub shader_active: Option<String>,
    /// "Iris" | "Oculus" | "OptiFine" when one is installed
    pub shader_loader: Option<String>,
    pub resourcepacks: Vec<PackFile>,
    /// Active resourcepacks, highest priority first
    pub resourcepacks_on: Vec<String>,
    pub has_hashes: bool,
}

fn shader_loader(root: &Path) -> Option<&'static str> {
    let game = game_dir(root);
    let names: Vec<String> = std::fs::read_dir(game.join("mods"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_lowercase())
                .filter(|n| n.ends_with(".jar"))
                .collect()
        })
        .unwrap_or_default();
    if names.iter().any(|n| n.contains("oculus")) {
        Some("Oculus")
    } else if names.iter().any(|n| n.contains("iris")) {
        Some("Iris")
    } else if names.iter().any(|n| n.contains("optifine")) {
        Some("OptiFine")
    } else if game.join("config").join("oculus.properties").exists() {
        Some("Oculus")
    } else if game.join("config").join("iris.properties").exists() {
        Some("Iris")
    } else if game.join("optionsshaders.txt").exists() {
        Some("OptiFine")
    } else {
        None
    }
}

fn shader_config(game: &Path, loader: &str) -> PathBuf {
    match loader {
        "Oculus" => game.join("config").join("oculus.properties"),
        "OptiFine" => game.join("optionsshaders.txt"),
        _ => game.join("config").join("iris.properties"),
    }
}

fn active_shader(game: &Path, loader: Option<&str>) -> Option<String> {
    let loader = loader?;
    let kv = read_kv(&shader_config(game, loader));
    let get = |k: &str| kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    if loader != "OptiFine" && get("enableShaders").as_deref() == Some("false") {
        return None;
    }
    let name = get("shaderPack")?;
    (!name.is_empty() && name != "OFF" && name != "(internal)").then_some(name)
}

fn text_of(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().map(text_of).collect(),
        serde_json::Value::Object(o) => {
            let mut s = o.get("text").map(text_of).unwrap_or_default();
            if let Some(extra) = o.get("extra") {
                s.push_str(&text_of(extra));
            }
            s
        }
        _ => String::new(),
    }
}

fn strip_formatting(s: &str) -> String {
    let mut out = String::new();
    let mut skip = false;
    for c in s.chars() {
        if skip {
            skip = false;
        } else if c == '§' {
            skip = true;
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn pack_description(mcmeta: Option<String>) -> String {
    mcmeta
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.get("pack").and_then(|p| p.get("description")).map(text_of))
        .map(|s| strip_formatting(&s))
        .unwrap_or_default()
}

fn icons_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("IkaNative").join("gestor-pack-icons")
}

fn file_stamp(path: &Path) -> (u64, u64) {
    std::fs::metadata(path)
        .map(|m| {
            let t = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            (m.len(), t)
        })
        .unwrap_or((0, 0))
}

/// Description and picture of a pack (the picture as a file that is loaded like any other image).
fn pack_meta(path: &Path, is_dir: bool) -> (String, Option<String>) {
    const MAX_ICON: u64 = 512 * 1024;
    if is_dir {
        let png = path.join("pack.png");
        let icon = std::fs::metadata(&png)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_ICON)
            .map(|_| png.to_string_lossy().to_string());
        return (pack_description(std::fs::read_to_string(path.join("pack.mcmeta")).ok()), icon);
    }
    let mut mcmeta = None;
    let mut png = None;
    if let Ok(f) = std::fs::File::open(path)
        && let Ok(mut z) = zip::ZipArchive::new(f)
    {
        if let Ok(mut e) = z.by_name("pack.mcmeta") {
            let mut s = String::new();
            if e.read_to_string(&mut s).is_ok() {
                mcmeta = Some(s);
            }
        }
        if let Ok(mut e) = z.by_name("pack.png")
            && e.size() <= MAX_ICON
        {
            let mut b = Vec::new();
            if e.read_to_end(&mut b).is_ok() {
                png = Some(b);
            }
        }
    }
    let icon = png.and_then(|bytes| {
        let dir = icons_dir();
        std::fs::create_dir_all(&dir).ok()?;
        let (size, modified) = file_stamp(path);
        let mut key: u64 = 0xcbf29ce484222325;
        for b in path.to_string_lossy().bytes() {
            key = (key ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        let file = dir.join(format!("{key:016x}_{size:x}_{modified:x}.png"));
        if !file.exists() {
            std::fs::write(&file, bytes).ok()?;
        }
        Some(file.to_string_lossy().to_string())
    });
    (pack_description(mcmeta), icon)
}

pub fn hash_file_sha1(path: &Path) -> Option<String> {
    use sha1::Digest;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = sha1::Sha1::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn list_packs(dir: &Path, with_meta: bool, with_hashes: bool) -> Vec<PackFile> {
    let mut out: Vec<PackFile> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        return None;
                    }
                    let is_dir = p.is_dir();
                    let low = name.to_lowercase();
                    let is_zip = low.ends_with(".zip") || low.ends_with(".zip.disabled");
                    let other = low.ends_with(".7z") || low.ends_with(".rar");
                    if !is_dir && !is_zip && !other {
                        return None;
                    }
                    if is_dir || other {
                        let (description, icon) = if is_dir && with_meta { pack_meta(&p, true) } else { (String::new(), None) };
                        let size = if is_dir { 0 } else { file_stamp(&p).0 };
                        return Some(PackFile { name, size, is_dir, description, icon, sha1: None });
                    }
                    let (description, icon) = if with_meta { pack_meta(&p, false) } else { (String::new(), None) };
                    let sha1 = if with_hashes { hash_file_sha1(&p) } else { None };
                    Some(PackFile { name, size: file_stamp(&p).0, is_dir, description, icon, sha1 })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// `resourcePacks:[...]` of options.txt (Minecraft's order: last entry = highest priority).
fn options_resourcepacks(game: &Path) -> Vec<String> {
    std::fs::read_to_string(game.join("options.txt"))
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("resourcePacks:"))
        .and_then(|v| serde_json::from_str::<Vec<String>>(v.trim()).ok())
        .unwrap_or_default()
}

pub fn list_instance_packs(instance_path: &str) -> InstancePacks {
    list_instance_packs_opts(instance_path, true)
}

pub fn list_instance_packs_opts(instance_path: &str, with_hashes: bool) -> InstancePacks {
    let root = Path::new(instance_path);
    let game = game_dir(root);
    let loader = shader_loader(root);
    let mut resourcepacks = list_packs(&game.join("resourcepacks"), with_hashes, with_hashes);
    if resourcepacks.is_empty() {
        resourcepacks = list_packs(&root.join("resourcepacks"), with_hashes, with_hashes);
    }
    if resourcepacks.is_empty() {
        resourcepacks = list_packs(&game.join("texturepacks"), with_hashes, with_hashes);
    }
    let mut shaders = list_packs(&game.join("shaderpacks"), false, with_hashes);
    if shaders.is_empty() {
        shaders = list_packs(&root.join("shaderpacks"), false, with_hashes);
    }
    let mut on: Vec<String> = options_resourcepacks(&game)
        .into_iter()
        .map(|e| e.strip_prefix("file/").map(str::to_string).unwrap_or(e))
        .filter(|n| resourcepacks.iter().any(|p| &p.name == n))
        .collect();
    on.reverse();
    InstancePacks {
        shaders,
        shader_active: active_shader(&game, loader),
        shader_loader: loader.map(str::to_string),
        resourcepacks,
        resourcepacks_on: on,
        has_hashes: with_hashes,
    }
}

/// Top-level names of the config folder, to tell which mods have a config file or folder.
pub fn list_instance_configs(instance_path: &str) -> Vec<String> {
    std::fs::read_dir(game_dir(Path::new(instance_path)).join("config"))
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigFile {
    /// Path inside `config/`, with forward slashes
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

const CONFIG_MAX_FILES: usize = 4000;
const CONFIG_MAX_DEPTH: u8 = 5;
const CONFIG_MAX_EDIT: u64 = 2 * 1024 * 1024;

fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

fn walk_config(dir: &Path, prefix: &str, depth: u8, out: &mut Vec<ConfigFile>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if out.len() >= CONFIG_MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if depth < CONFIG_MAX_DEPTH {
                walk_config(&e.path(), &rel, depth + 1, out);
            }
        } else if meta.is_file() {
            out.push(ConfigFile { path: rel, size: meta.len(), modified: modified_ms(&meta) });
        }
    }
}

pub fn list_instance_config_files(instance_path: &str) -> Vec<ConfigFile> {
    let mut out = Vec::new();
    walk_config(&game_dir(Path::new(instance_path)).join("config"), "", 0, &mut out);
    out.sort_by_key(|a| a.path.to_lowercase());
    out
}

/// The file `rel` (forward slashes) of the config folder; nothing outside that folder.
fn config_file_path(instance_path: &str, rel: &str) -> Result<PathBuf, String> {
    let bad = rel.is_empty() || rel.contains(['\\', ':']) || rel.split('/').any(|s| s.is_empty() || s == "." || s == "..");
    if bad {
        return Err("Ruta no válida".into());
    }
    let mut path = game_dir(Path::new(instance_path)).join("config");
    for part in rel.split('/') {
        path.push(part);
    }
    Ok(path)
}

pub struct ConfigText {
    pub text: String,
    pub modified: u64,
}

pub fn read_instance_config(instance_path: &str, rel: &str) -> Result<ConfigText, String> {
    let file = config_file_path(instance_path, rel)?;
    let meta = std::fs::metadata(&file).map_err(|_| "El archivo ya no existe en el disco.".to_string())?;
    if !meta.is_file() {
        return Err("No es un archivo.".into());
    }
    if meta.len() > CONFIG_MAX_EDIT {
        return Err("Es demasiado grande para editarlo aquí (más de 2 MB).".into());
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("No es un archivo de texto.".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "No es un archivo de texto (UTF-8).".to_string())?;
    Ok(ConfigText { text, modified: modified_ms(&meta) })
}

/// Saves an edited config file. With `expected_modified` it refuses ("CHANGED") when the file
/// changed on disk since it was read. Returns the file's new change time.
pub fn write_instance_config(instance_path: &str, rel: &str, text: &str, expected_modified: Option<u64>) -> Result<u64, String> {
    let file = config_file_path(instance_path, rel)?;
    let meta = std::fs::metadata(&file).map_err(|_| "El archivo ya no existe en el disco.".to_string())?;
    if !meta.is_file() {
        return Err("No es un archivo.".into());
    }
    if expected_modified.is_some_and(|e| modified_ms(&meta) != e) {
        return Err("CHANGED".into());
    }
    std::fs::write(&file, text.as_bytes()).map_err(|e| format!("No se pudo guardar: {e}"))?;
    Ok(std::fs::metadata(&file).map(|m| modified_ms(&m)).unwrap_or(0))
}

pub fn set_instance_shader(instance_path: &str, shader: Option<&str>) -> Result<(), String> {
    let root = Path::new(instance_path);
    let game = game_dir(root);
    let loader = shader_loader(root).unwrap_or("Iris");
    let cfg = shader_config(&game, loader);
    if loader == "OptiFine" {
        write_kv(&cfg, '=', &[("shaderPack", shader.unwrap_or("OFF").to_string())])
    } else {
        match shader {
            Some(name) => write_kv(&cfg, '=', &[("shaderPack", name.to_string()), ("enableShaders", "true".into())]),
            None => write_kv(&cfg, '=', &[("enableShaders", "false".into())]),
        }
    }
}

/// Active resourcepacks, highest priority first. Built-in entries stay below the packs.
pub fn set_instance_resourcepacks(instance_path: &str, enabled: &[String]) -> Result<(), String> {
    let game = game_dir(Path::new(instance_path));
    let mut list: Vec<String> = options_resourcepacks(&game).into_iter().filter(|e| !e.starts_with("file/")).collect();
    if !list.iter().any(|e| e == "vanilla") {
        list.insert(0, "vanilla".into());
    }
    list.extend(enabled.iter().rev().map(|n| format!("file/{n}")));
    let value = serde_json::to_string(&list).map_err(|e| e.to_string())?;
    write_kv(&game.join("options.txt"), ':', &[("resourcePacks", value)])
}

#[derive(Clone, Debug, Default)]
pub struct InstanceMeta {
    pub managed: bool,
    pub pack_type: Option<String>,
    pub notes: String,
}

pub fn instance_meta(instance_path: &str) -> InstanceMeta {
    let kv = read_kv(&Path::new(instance_path).join("instance.cfg"));
    let get = |k: &str| kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let pack_type = get("ManagedPackType").map(|t| match t.to_lowercase().as_str() {
        "modrinth" => "Modrinth".to_string(),
        "flame" | "curseforge" => "CurseForge".to_string(),
        "technic" => "Technic".to_string(),
        "atlauncher" => "ATLauncher".to_string(),
        _ => t,
    });
    InstanceMeta {
        managed: get("ManagedPack").as_deref() == Some("true"),
        pack_type,
        notes: get("notes").map(|n| n.replace("\\n", "\n")).unwrap_or_default(),
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dst = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &dst)?;
        } else {
            std::fs::copy(e.path(), &dst)?;
        }
    }
    Ok(())
}

/// Copies the instance next to the original ("Nombre (copia)") and returns the new folder.
pub fn duplicate_instance(instance_path: &str) -> Result<String, String> {
    let root = Path::new(instance_path);
    let parent = root.parent().ok_or("Ruta de instancia inválida")?;
    let folder = root.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let mut n = 1;
    let target = loop {
        let name = if n == 1 { format!("{folder} (copia)") } else { format!("{folder} (copia {n})") };
        let p = parent.join(&name);
        if !p.exists() {
            break p;
        }
        n += 1;
    };
    copy_dir(root, &target).map_err(|e| format!("No se pudo copiar la instancia: {e}"))?;
    let _ = std::fs::remove_dir_all(game_dir(&target).join("logs"));
    let _ = std::fs::remove_dir_all(game_dir(&target).join("crash-reports"));
    let kv = read_kv(&root.join("instance.cfg"));
    let name = kv.iter().find(|(k, _)| k == "name").map(|(_, v)| v.clone()).unwrap_or(folder);
    let copy_name = if n == 1 { format!("{name} (copia)") } else { format!("{name} (copia {n})") };
    write_kv(&target.join("instance.cfg"), '=', &[("name", copy_name)])?;
    Ok(target.to_string_lossy().to_string())
}

fn download_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(300)).build())
}

/// Downloads a file of Modrinth or CurseForge into `dir` through a `.part` file.
fn download_content_file(dir: &Path, url: &str, filename: &str) -> Result<PathBuf, String> {
    const SOURCES: [&str; 3] = ["https://cdn.modrinth.com/", "https://edge.forgecdn.net/", "https://mediafilez.forgecdn.net/"];
    if !SOURCES.iter().any(|s| url.starts_with(s)) {
        return Err("Solo se descargan archivos de Modrinth o CurseForge".into());
    }
    if filename.is_empty() || filename.contains(['/', '\\']) || filename.starts_with('.') {
        return Err("Nombre de archivo inválido".into());
    }
    let target = dir.join(filename);
    let part = dir.join(format!("{filename}.part"));
    let agent = download_agent();
    let resp = agent
        .get(url)
        .set("User-Agent", "IkaLauncher/1.6")
        .call()
        .map_err(|e| format!("Descarga fallida: {e}"))?;
    let mut reader = resp.into_reader();
    let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    if let Err(e) = std::io::copy(&mut reader, &mut f) {
        drop(f);
        let _ = std::fs::remove_file(&part);
        return Err(format!("Descarga interrumpida: {e}"));
    }
    f.flush().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Another version of a mod: downloads it and removes the file it replaces.
pub fn install_mod_version(mods_dir: &Path, url: &str, filename: &str, replace: Option<&str>) -> Result<ModInfo, String> {
    if !filename.to_lowercase().ends_with(".jar") {
        return Err("Nombre de archivo inválido".into());
    }
    if !mods_dir.is_dir() {
        return Err("No existe la carpeta de mods".into());
    }
    let target = download_content_file(mods_dir, url, filename)?;
    if let Some(old) = replace.map(PathBuf::from)
        && old != target
        && old.starts_with(mods_dir)
    {
        let _ = std::fs::remove_file(old);
    }
    let mut m = scanner::parse_mod_file(&target);
    scanner::apply_user_categories(std::slice::from_mut(&mut m));
    Ok(m)
}

/// New content (or another version of it) into "mods", "shaderpacks" or "resourcepacks".
/// Returns the name of the installed file.
pub fn install_instance_file(instance_path: &str, folder: &str, url: &str, filename: &str, replace: Option<&str>) -> Result<String, String> {
    let ext = match folder {
        "mods" => ".jar",
        "shaderpacks" | "resourcepacks" => ".zip",
        _ => return Err("Carpeta no válida".into()),
    };
    if !filename.to_lowercase().ends_with(ext) {
        return Err(format!("Solo se pueden instalar archivos {ext}"));
    }
    let dir = game_dir(Path::new(instance_path)).join(folder);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = download_content_file(&dir, url, filename)?;
    if let Some(old) = replace.filter(|n| !n.contains(['/', '\\']) && *n != filename) {
        let old = dir.join(old);
        if old.is_file() {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(target.file_name().map_or_else(|| filename.to_string(), |n| n.to_string_lossy().to_string()))
}

fn pack_path(instance_path: &str, folder: &str, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err("Nombre no válido".into());
    }
    let root = Path::new(instance_path);
    let game = game_dir(root);
    let mut p = game.join(folder).join(name);
    if !p.exists() {
        let alt = root.join(folder).join(name);
        if alt.exists() {
            p = alt;
        } else if folder == "resourcepacks" {
            let tex = game.join("texturepacks").join(name);
            if tex.exists() {
                p = tex;
            }
        }
    }
    Ok(p)
}

pub fn delete_instance_file(instance_path: &str, folder: &str, name: &str) -> Result<(), String> {
    let target = match folder {
        "config" => config_file_path(instance_path, name)?,
        "shaderpacks" | "resourcepacks" => pack_path(instance_path, folder, name)?,
        _ => return Err("Carpeta no válida".into()),
    };
    let done = if target.is_dir() {
        std::fs::remove_dir_all(&target)
    } else if target.is_file() {
        std::fs::remove_file(&target)
    } else {
        return Err("El archivo ya no existe en el disco.".into());
    };
    done.map_err(|e| format!("Error al eliminar: {e}"))
}

/// Copies (or moves) a mod, resourcepack, shaderpack or config file into another instance.
pub fn transfer_instance_file(src: &str, dest: &str, folder: &str, name: &str, move_file: bool) -> Result<(), String> {
    if crate::comparador::norm_path(src) == crate::comparador::norm_path(dest) {
        return Err("La instancia de destino es la misma que la de origen.".into());
    }
    let (from, to) = match folder {
        "config" => (config_file_path(src, name)?, config_file_path(dest, name)?),
        "mods" | "shaderpacks" | "resourcepacks" => {
            let from = if folder == "mods" {
                crate::comparador::mod_dir_of_path(src).join(name)
            } else {
                pack_path(src, folder, name)?
            };
            if name.contains(['/', '\\']) {
                return Err("Nombre de archivo no válido.".into());
            }
            let to = if folder == "mods" {
                crate::comparador::mod_dir_of_path(dest).join(name)
            } else {
                game_dir(Path::new(dest)).join(folder).join(name)
            };
            (from, to)
        }
        _ => return Err("Carpeta no válida.".into()),
    };
    if !from.exists() {
        return Err("El archivo ya no existe en el disco.".into());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("No se pudo crear la carpeta destino: {e}"))?;
    }
    if from.is_dir() {
        if to.exists() {
            let _ = std::fs::remove_dir_all(&to);
        }
        copy_dir(&from, &to).map_err(|e| format!("Error al copiar carpeta: {e}"))?;
        if move_file {
            std::fs::remove_dir_all(&from).map_err(|e| format!("Se copió, pero no se pudo mover la carpeta original: {e}"))?;
        }
    } else {
        std::fs::copy(&from, &to).map_err(|e| format!("Error al copiar el archivo: {e}"))?;
        if move_file {
            std::fs::remove_file(&from).map_err(|e| format!("Se copió, pero no se pudo mover el archivo original: {e}"))?;
        }
    }
    Ok(())
}

pub fn toggle_mod_disabled(file_path: &str) -> Result<ModInfo, String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err("El archivo no existe en la ruta especificada.".into());
    }
    let name = path.file_name().and_then(|s| s.to_str()).ok_or("Nombre de archivo no válido.")?;
    let parent = path.parent().ok_or("No se pudo determinar el directorio contenedor.")?;
    let next = if name.to_lowercase().ends_with(".disabled") {
        parent.join(&name[..name.len() - 9])
    } else {
        parent.join(format!("{name}.disabled"))
    };
    std::fs::rename(path, &next).map_err(|e| format!("Error al renombrar mod: {e}"))?;
    let mut m = scanner::parse_mod_file(&next);
    scanner::apply_user_categories(std::slice::from_mut(&mut m));
    Ok(m)
}

pub fn delete_mod_file(file_path: &str) -> Result<(), String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err("El archivo ya no existe en el disco.".into());
    }
    std::fs::remove_file(path).map_err(|e| format!("Error al eliminar el mod: {e}"))
}

fn zip_dir(z: &mut zip::ZipWriter<std::fs::File>, dir: &Path, prefix: &str) -> Result<(), String> {
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
        if p.is_dir() {
            zip_dir(z, &p, &name)?;
        } else if let Ok(bytes) = std::fs::read(&p) {
            z.start_file(name, opts).map_err(|e| e.to_string())?;
            z.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Zips options, shader settings, servers, the config folder and the mod list into Downloads.
pub fn export_instance_config(instance_path: &str) -> Result<String, String> {
    let root = Path::new(instance_path);
    let game = game_dir(root);
    let folder = root.file_name().map_or_else(|| "instancia".to_string(), |f| f.to_string_lossy().to_string());
    let downloads = std::env::var("USERPROFILE").map_or_else(|_| root.to_path_buf(), |h| PathBuf::from(h).join("Downloads"));
    std::fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
    let out = downloads.join(format!("{folder} - configuracion.zip"));
    let file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut z = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for name in ["options.txt", "optionsshaders.txt", "servers.dat"] {
        if let Ok(bytes) = std::fs::read(game.join(name)) {
            z.start_file(name, opts).map_err(|e| e.to_string())?;
            z.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    if game.join("config").is_dir() {
        zip_dir(&mut z, &game.join("config"), "config")?;
    }
    let mods: Vec<String> = std::fs::read_dir(game.join("mods"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".jar") || n.ends_with(".disabled"))
                .collect()
        })
        .unwrap_or_default();
    z.start_file("mods.txt", opts).map_err(|e| e.to_string())?;
    z.write_all(mods.join("\n").as_bytes()).map_err(|e| e.to_string())?;
    z.finish().map_err(|e| e.to_string())?;
    Ok(out.to_string_lossy().to_string())
}

/// Java major of the instance: the configured runtime, else what its Minecraft version needs.
pub fn java_major(java_version: Option<&str>, mc_version: &str) -> String {
    if let Some(v) = java_version {
        let v = v.trim_start_matches("1.");
        let digits: String = v.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            return digits;
        }
    }
    let mut parts = mc_version.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).skip(1);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    if minor > 20 || (minor == 20 && patch >= 5) {
        "21"
    } else if minor >= 18 {
        "17"
    } else if minor == 17 {
        "16"
    } else {
        "8"
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resourcepacks_keep_minecraft_order() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join(".minecraft");
        std::fs::create_dir_all(game.join("resourcepacks")).unwrap();
        for n in ["a.zip", "b.zip"] {
            std::fs::write(game.join("resourcepacks").join(n), b"PK").unwrap();
        }
        std::fs::write(game.join("options.txt"), "lang:es_es\nresourcePacks:[\"vanilla\",\"file/a.zip\",\"file/b.zip\"]\n").unwrap();
        let path = dir.path().to_string_lossy().to_string();
        let p = list_instance_packs(&path);
        assert_eq!(p.resourcepacks_on, vec!["b.zip", "a.zip"]);
        set_instance_resourcepacks(&path, &["a.zip".into()]).unwrap();
        let text = std::fs::read_to_string(game.join("options.txt")).unwrap();
        assert!(text.contains("lang:es_es"));
        assert!(text.contains("resourcePacks:[\"vanilla\",\"file/a.zip\"]"));
    }

    #[test]
    fn config_paths_stay_inside_config() {
        assert!(config_file_path("C:/x", "../options.txt").is_err());
        assert!(config_file_path("C:/x", "a\\b").is_err());
        assert!(config_file_path("C:/x", "sodium-options.json").is_ok());
    }

    #[test]
    fn java_major_from_minecraft() {
        assert_eq!(java_major(None, "1.20.4"), "17");
        assert_eq!(java_major(None, "1.21.1"), "21");
        assert_eq!(java_major(Some("1.8.0_51"), "1.12.2"), "8");
        assert_eq!(java_major(None, "1.12.2"), "8");
    }
}
