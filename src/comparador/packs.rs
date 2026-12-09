//! Resource pack & shader pack scanner for Comparador (Texturas / Shaders modes).
//! Ported 1:1 from legacy `src-tauri/src/manager.rs` + `src/sections/comparador.js`.

use super::disk_cache::{DiskCache, data_dir, file_stamp};
use super::scanner::ModInfo;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackKind {
    Textures,
    Shaders,
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct CachedPack {
    sha1: Option<String>,
    meta: Option<(String, Option<String>)>,
}

static PACK_CACHE: DiskCache<CachedPack> = DiskCache::new("pack_cache");

pub fn unload_caches() {
    PACK_CACHE.unload();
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

fn pack_meta(path: &Path, is_dir: bool) -> (String, Option<String>) {
    const MAX_ICON: u64 = 512 * 1024;
    if is_dir {
        let png = path.join("pack.png");
        let icon = std::fs::metadata(&png)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_ICON)
            .map(|_| png.to_string_lossy().to_string());
        let desc = pack_description(std::fs::read_to_string(path.join("pack.mcmeta")).ok());
        return (desc, icon);
    }
    let (mcmeta, png): (Option<String>, Option<Vec<u8>>) = {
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
        (mcmeta, png)
    };
    let icon = png.and_then(|bytes| {
        let dir = data_dir().join("pack_icons");
        std::fs::create_dir_all(&dir).ok()?;
        let (size, modified) = file_stamp(path).unwrap_or((0, 0));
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

fn hash_file_sha1(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha1::new();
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

fn format_size(size: u64) -> String {
    if size == 0 {
        String::new()
    } else if size < 1_048_576 {
        format!("{} KB", (size as f64 / 1024.0).round() as u64)
    } else {
        format!("{:.1} MB", size as f64 / 1_048_576.0)
    }
}

fn scan_dir(dir: &Path, kind: PackKind) -> Vec<(ModInfo, Option<String>)> {
    let with_meta = kind == PackKind::Textures;
    let dir_cache = PACK_CACHE.load_dir(dir);
    let dir_cache_norm: std::collections::HashMap<String, _> = dir_cache
        .iter()
        .map(|(k, e)| (super::norm_path(k), e))
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut updates = Vec::new();
    let mut entries: Vec<(ModInfo, Option<String>)> = std::fs::read_dir(dir)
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
                    let is_disabled = low.ends_with(".disabled");
                    let is_zip = low.ends_with(".zip") || low.ends_with(".zip.disabled");
                    let is_other = low.ends_with(".7z") || low.ends_with(".rar");
                    if !is_dir && !is_zip && !is_other {
                        return None;
                    }
                    seen.insert(p.to_string_lossy().to_string());
                    let (size, sha1, description, icon) = if is_dir || is_other {
                        let (d, ic) = if is_dir && with_meta {
                            pack_meta(&p, true)
                        } else {
                            (String::new(), None)
                        };
                        let sz = if is_dir {
                            0
                        } else {
                            file_stamp(&p).map_or(0, |s| s.0)
                        };
                        (sz, String::new(), d, ic)
                    } else {
                        let stamp = file_stamp(&p);
                        let key_norm = super::norm_path(&p.to_string_lossy());
                        let mut known = stamp
                            .and_then(|s| {
                                dir_cache_norm
                                    .get(&key_norm)
                                    .filter(|e| (e.size, e.modified) == s)
                                    .map(|e| e.value.clone())
                            })
                            .unwrap_or_default();
                        let mut changed = false;
                        if known.sha1.is_none() {
                            known.sha1 = hash_file_sha1(&p);
                            changed = true;
                        }
                        let stale_icon = matches!(&known.meta, Some((_, Some(ic))) if !Path::new(ic).exists());
                        if with_meta && (known.meta.is_none() || stale_icon) {
                            known.meta = Some(pack_meta(&p, false));
                            changed = true;
                        }
                        if let (true, Some(s)) = (changed, stamp) {
                            updates.push((p.to_string_lossy().to_string(), s, known.clone()));
                        }
                        let (d, ic) = if with_meta {
                            known.meta.unwrap_or_default()
                        } else {
                            (String::new(), None)
                        };
                        (
                            stamp.map_or(0, |s| s.0),
                            known.sha1.unwrap_or_default(),
                            d,
                            ic,
                        )
                    };
                    let mut clean = name.as_str();
                    for suf in [".disabled", ".zip", ".jar", ".ZIP", ".JAR", ".DISABLED"] {
                        if let Some(s) = clean.strip_suffix(suf) {
                            clean = s;
                        }
                    }
                    let clean_name = clean.to_string();
                    let id: String = clean_name
                        .to_lowercase()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect();
                    let slug: String = clean_name
                        .to_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect();
                    let cat = if kind == PackKind::Textures {
                        "Textura"
                    } else {
                        "Shader"
                    };
                    let info = ModInfo {
                        filepath: p.to_string_lossy().to_string(),
                        filename: name,
                        size_str: format_size(size),
                        sha1,
                        mod_id: id.clone(),
                        canonical_id: id,
                        display_name: clean_name,
                        description: if description.is_empty() {
                            cat.to_string()
                        } else {
                            description
                        },
                        version: String::new(),
                        loaders: Vec::new(),
                        mc_versions: Vec::new(),
                        clean_slug: slug,
                        category: cat.to_string(),
                        tags: Vec::new(),
                        is_api: false,
                        is_disabled,
                        declared_dependencies: Vec::new(),
                        provides: Vec::new(),
                        equivalent_ids: Vec::new(),
                    };
                    Some((info, icon))
                })
                .collect()
        })
        .unwrap_or_default();
    let seen_norm: std::collections::HashSet<String> = seen.iter().map(|s| super::norm_path(s)).collect();
    let has_stale = dir_cache_norm.keys().any(|k| !seen_norm.contains(k));
    if !updates.is_empty() || has_stale {
        PACK_CACHE.apply_dir_updates(dir, &seen, updates);
    }
    entries.sort_by(|a, b| a.0.filename.to_lowercase().cmp(&b.0.filename.to_lowercase()));
    entries
}

pub fn scan_instance_packs(instance_path: &str, kind: PackKind) -> Vec<(ModInfo, Option<String>)> {
    let root = Path::new(instance_path);
    let game = crate::minecraft::game_dir(root);
    match kind {
        PackKind::Textures => {
            let mut list = scan_dir(&game.join("resourcepacks"), kind);
            if list.is_empty() {
                list = scan_dir(&root.join("resourcepacks"), kind);
            }
            if list.is_empty() {
                list = scan_dir(&game.join("texturepacks"), kind);
            }
            list
        }
        PackKind::Shaders => {
            let mut list = scan_dir(&game.join("shaderpacks"), kind);
            if list.is_empty() {
                list = scan_dir(&root.join("shaderpacks"), kind);
            }
            list
        }
    }
}
