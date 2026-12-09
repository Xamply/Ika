//! Modrinth and CurseForge for the Gestor: search with filters, the versions of a file, updates,
//! what is already installed and the installation of a project with its required dependencies.
//! The same requests as `src/sections/manager.js` of the WebView2 launcher.

use super::data;
use crate::comparador::scanner::ModInfo;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const MR: &str = "https://api.modrinth.com/v2";
pub const PAGE: usize = 20;

fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .user_agent(concat!("IkaLauncher/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()
    })
}

fn get(url: &str) -> Result<Value, String> {
    let r = agent().get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("Modrinth respondió {code}"),
        other => other.to_string(),
    })?;
    serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string())
}

fn post(url: &str, body: Value) -> Result<Value, String> {
    let r = agent()
        .post(url)
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(|e| e.to_string())?;
    serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string())
}

fn cf(path: &str, params: &[(&str, String)]) -> Result<Value, String> {
    let key = crate::minecraft::instance_catalog::cf_key()?;
    let mut url = format!("{}{path}", *crate::minecraft::instance_catalog::CURSEFORGE);
    if !params.is_empty() {
        url.push('?');
        url.push_str(&params.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&"));
    }
    let r = agent()
        .get(&url)
        .set("x-api-key", &key)
        .set("Accept", "application/json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("CurseForge respondió {code}"),
            other => other.to_string(),
        })?;
    serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string())
}

pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Packs,
    Shaders,
    Mods,
}

impl Kind {
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Packs => "resourcepacks",
            Kind::Shaders => "shaderpacks",
            Kind::Mods => "mods",
        }
    }
    pub fn project_type(self) -> &'static str {
        match self {
            Kind::Packs => "resourcepack",
            Kind::Shaders => "shader",
            Kind::Mods => "mod",
        }
    }
    pub fn cf_class(self) -> u32 {
        match self {
            Kind::Mods => 6,
            Kind::Packs => 12,
            Kind::Shaders => 6552,
        }
    }
}

pub fn loader_key(l: &str) -> Option<&'static str> {
    match l.to_lowercase().as_str() {
        "forge" => Some("forge"),
        "neoforge" => Some("neoforge"),
        "fabric" => Some("fabric"),
        "quilt" => Some("quilt"),
        _ => None,
    }
}

/// Modrinth loaders accepted for this instance's mods (NeoForge 1.20.1 still runs Forge mods).
pub fn mod_loaders(loader: &str, mc: &str) -> Option<Vec<&'static str>> {
    let l = loader_key(loader)?;
    Some(if l == "neoforge" && mc.starts_with("1.20.1") {
        vec!["neoforge", "forge"]
    } else if l == "quilt" {
        vec!["quilt", "fabric"]
    } else {
        vec![l]
    })
}

pub fn shader_loaders(shader_loader: Option<&str>) -> Option<Vec<&'static str>> {
    match shader_loader {
        Some("OptiFine") => Some(vec!["optifine"]),
        Some(_) => Some(vec!["iris"]),
        None => None,
    }
}

fn cf_loader(loader: &str, kind: Kind) -> u32 {
    if kind != Kind::Mods {
        return 0;
    }
    match loader_key(loader) {
        Some("forge") => 1,
        Some("fabric") => 4,
        Some("quilt") => 5,
        Some("neoforge") => 6,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub project_id: String,
    pub cf: Option<u64>,
    pub title: String,
    pub author: String,
    pub description: String,
    pub icon_url: String,
    pub downloads: u64,
    pub slug: String,
    pub website: String,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Debug)]
pub struct Filters {
    pub sort: String,
    pub cats: Vec<String>,
    pub env: Vec<String>,
}

pub struct Query<'a> {
    pub kind: Kind,
    pub curseforge: bool,
    pub text: &'a str,
    pub mc: &'a str,
    pub loader: &'a str,
    pub shader_loader: Option<&'a str>,
    pub filters: &'a Filters,
    pub offset: usize,
}

pub fn search(q: &Query) -> Result<(Vec<Hit>, usize), String> {
    if q.curseforge {
        return search_cf(q);
    }
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{}", q.kind.project_type())]];
    if !q.mc.is_empty() {
        facets.push(vec![format!("versions:{}", q.mc)]);
    }
    let loaders = match q.kind {
        Kind::Mods => mod_loaders(q.loader, q.mc),
        Kind::Shaders => shader_loaders(q.shader_loader),
        Kind::Packs => None,
    };
    if let Some(l) = loaders {
        facets.push(l.iter().map(|x| format!("categories:{x}")).collect());
    }
    for tag in &q.filters.cats {
        facets.push(vec![format!("categories:{tag}")]);
    }
    for side in &q.filters.env {
        facets.push(vec![format!("{side}_side:required"), format!("{side}_side:optional")]);
    }
    let index = if !q.filters.sort.is_empty() {
        q.filters.sort.as_str()
    } else if q.text.trim().is_empty() {
        "downloads"
    } else {
        "relevance"
    };
    let url = format!(
        "{MR}/search?query={}&limit={PAGE}&offset={}&index={index}&facets={}",
        enc(q.text.trim()),
        q.offset,
        enc(&serde_json::to_string(&facets).unwrap_or_default())
    );
    let data = get(&url)?;
    let hits = data["hits"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|h| Hit {
                    project_id: h["project_id"].as_str().unwrap_or("").into(),
                    cf: None,
                    title: h["title"].as_str().unwrap_or("").into(),
                    author: h["author"].as_str().unwrap_or("").into(),
                    description: h["description"].as_str().unwrap_or("").into(),
                    icon_url: h["icon_url"].as_str().unwrap_or("").into(),
                    downloads: h["downloads"].as_u64().unwrap_or(0),
                    slug: h["slug"].as_str().unwrap_or("").into(),
                    website: String::new(),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((hits, data["total_hits"].as_u64().unwrap_or(0) as usize))
}

fn search_cf(q: &Query) -> Result<(Vec<Hit>, usize), String> {
    let f = q.filters;
    let sort = if !f.sort.is_empty() {
        f.sort.clone()
    } else if q.text.trim().is_empty() {
        "6".into()
    } else {
        "2".into()
    };
    let mut params = vec![
        ("gameId", "432".to_string()),
        ("classId", q.kind.cf_class().to_string()),
        ("searchFilter", q.text.trim().to_string()),
        ("sortOrder", if sort == "4" { "asc" } else { "desc" }.to_string()),
        ("sortField", sort),
        ("pageSize", PAGE.to_string()),
        ("index", q.offset.to_string()),
    ];
    if f.cats.len() == 1 {
        params.push(("categoryId", f.cats[0].clone()));
    } else if !f.cats.is_empty() {
        params.push(("categoryIds", format!("[{}]", f.cats.iter().take(10).cloned().collect::<Vec<_>>().join(","))));
    }
    if !q.mc.is_empty() {
        params.push(("gameVersion", q.mc.to_string()));
    }
    let l = cf_loader(q.loader, q.kind);
    if l > 0 {
        params.push(("modLoaderType", l.to_string()));
    }
    let data = cf("/mods/search", &params)?;
    let hits: Vec<Hit> = data["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|p| {
                    let id = p["id"].as_u64().unwrap_or(0);
                    Hit {
                        project_id: format!("cf:{id}"),
                        cf: Some(id),
                        title: p["name"].as_str().unwrap_or("").into(),
                        author: p["authors"][0]["name"].as_str().unwrap_or("").into(),
                        description: p["summary"].as_str().unwrap_or("").into(),
                        icon_url: p["logo"]["thumbnailUrl"].as_str().or(p["logo"]["url"].as_str()).unwrap_or("").into(),
                        downloads: p["downloadCount"].as_f64().unwrap_or(0.0) as u64,
                        slug: p["slug"].as_str().unwrap_or("").into(),
                        website: p["links"]["websiteUrl"].as_str().unwrap_or("").into(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let total = data["pagination"]["totalCount"].as_u64().map_or(hits.len(), |n| n as usize).min(10_000);
    Ok((hits, total))
}

/// Spanish names of Modrinth's tags (MR_TAG_ES of the WebView2 launcher).
pub fn pretty_tag(name: &str) -> String {
    let es = match name {
        "adventure" => "Aventura", "cursed" => "Raros", "decoration" => "Decoración", "economy" => "Economía",
        "equipment" => "Equipamiento", "food" => "Comida", "game-mechanics" => "Mecánicas", "library" => "Librerías",
        "magic" => "Magia", "management" => "Gestión", "minigame" => "Minijuegos", "mobs" => "Criaturas",
        "optimization" => "Optimización", "social" => "Social", "storage" => "Almacenamiento", "technology" => "Tecnología",
        "transportation" => "Transporte", "utility" => "Utilidades", "worldgen" => "Generación de mundo", "combat" => "Combate",
        "modded" => "Para mods", "realistic" => "Realista", "simplistic" => "Simple", "themed" => "Temático",
        "tweaks" => "Ajustes", "vanilla-like" => "Estilo vanilla", "cartoon" => "Caricatura", "fantasy" => "Fantasía",
        "semi-realistic" => "Semirrealista", "audio" => "Audio", "blocks" => "Bloques", "entities" => "Entidades",
        "environment" => "Entorno", "fonts" => "Fuentes", "gui" => "Interfaz", "items" => "Objetos", "locale" => "Idiomas",
        "models" => "Modelos", "atmosphere" => "Atmósfera", "bloom" => "Bloom", "colored-lighting" => "Luz de colores",
        "foliage" => "Vegetación", "path-tracing" => "Path tracing", "pbr" => "PBR", "reflections" => "Reflejos",
        "shadows" => "Sombras", "potato" => "Mínimo", "low" => "Bajo", "medium" => "Medio", "high" => "Alto",
        "screenshot" => "Para capturas",
        _ => "",
    };
    if !es.is_empty() {
        return es.into();
    }
    let s = name.replace('-', " ");
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// Category sections of a source for a layer: (title, [(value, label)]).
pub fn categories(kind: Kind, curseforge: bool) -> Result<Vec<(String, Vec<(String, String)>)>, String> {
    if curseforge {
        let data = cf("/categories", &[("gameId", "432".into()), ("classId", kind.cf_class().to_string())])?;
        let mut items: Vec<(String, String)> = data["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|c| c["parentCategoryId"].as_u64() == Some(u64::from(kind.cf_class())))
                    .map(|c| (c["id"].as_u64().unwrap_or(0).to_string(), c["name"].as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default();
        items.sort_by(|a, b| a.1.cmp(&b.1));
        return Ok(vec![("Categorías".into(), items)]);
    }
    let tags = get(&format!("{MR}/tag/category"))?;
    let tags = tags.as_array().cloned().unwrap_or_default();
    Ok([("categories", "Categorías"), ("features", "Características"), ("performance impact", "Rendimiento"), ("resolutions", "Resolución")]
        .into_iter()
        .map(|(header, title)| {
            let items = tags
                .iter()
                .filter(|t| t["project_type"].as_str() == Some(kind.project_type()) && t["header"].as_str() == Some(header))
                .map(|t| {
                    let n = t["name"].as_str().unwrap_or("").to_string();
                    let label = pretty_tag(&n);
                    (n, label)
                })
                .collect::<Vec<_>>();
            (title.to_string(), items)
        })
        .filter(|(_, items)| !items.is_empty())
        .collect())
}

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub url: String,
    pub filename: String,
}

fn primary_file(v: &Value) -> Option<&Value> {
    let files = v["files"].as_array()?;
    files.iter().find(|f| f["primary"].as_bool() == Some(true)).or(files.first())
}

/// Latest compatible version of every mod in one request (by file hash).
pub fn mod_updates(mods: &[ModInfo], loader: &str, mc: &str) -> Result<HashMap<String, Update>, String> {
    let Some(loaders) = mod_loaders(loader, mc) else { return Ok(HashMap::new()) };
    let hashes: Vec<&str> = mods.iter().map(|m| m.sha1.as_str()).filter(|h| !h.is_empty()).collect();
    if hashes.is_empty() || mc.is_empty() {
        return Ok(HashMap::new());
    }
    let data = post(&format!("{MR}/version_files/update"), json!({ "hashes": hashes, "algorithm": "sha1", "loaders": loaders, "game_versions": [mc] }))?;
    let mut out = HashMap::new();
    for m in mods {
        let Some(v) = data.get(&m.sha1) else { continue };
        if let Some(f) = primary_file(v)
            && f["hashes"]["sha1"].as_str() != Some(m.sha1.as_str())
        {
            out.insert(
                m.sha1.clone(),
                Update {
                    version: v["version_number"].as_str().unwrap_or("").into(),
                    url: f["url"].as_str().unwrap_or("").into(),
                    filename: f["filename"].as_str().unwrap_or("").into(),
                },
            );
        }
    }
    Ok(out)
}

/// Modrinth project ids of these files (to mark search results as installed).
pub fn installed_projects(hashes: &[String]) -> Result<HashSet<String>, String> {
    if hashes.is_empty() {
        return Ok(HashSet::new());
    }
    let data = post(&format!("{MR}/version_files"), json!({ "hashes": hashes, "algorithm": "sha1" }))?;
    Ok(data
        .as_object()
        .map(|o| o.values().filter_map(|v| v["project_id"].as_str().map(str::to_string)).collect())
        .unwrap_or_default())
}

#[derive(Clone, Debug)]
pub struct Version {
    pub v: String,
    pub url: Option<String>,
    pub filename: Option<String>,
    pub current: bool,
}

/// Versions of a file on Modrinth (found by its hash), compatible ones first; None when it is not there.
pub fn versions(sha1: &str, kind: Kind, loader: &str, mc: &str) -> Option<Vec<Version>> {
    let cur = get(&format!("{MR}/version_file/{sha1}?algorithm=sha1")).ok()?;
    let pid = cur["project_id"].as_str()?;
    let mut params = Vec::new();
    if kind == Kind::Mods
        && let Some(l) = mod_loaders(loader, mc)
    {
        params.push(format!("loaders={}", enc(&serde_json::to_string(&l).unwrap_or_default())));
    }
    if !mc.is_empty() {
        params.push(format!("game_versions={}", enc(&format!("[\"{mc}\"]"))));
    }
    let mut list = get(&format!("{MR}/project/{pid}/version?{}", params.join("&"))).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    if list.is_empty() && kind != Kind::Mods {
        list = get(&format!("{MR}/project/{pid}/version")).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    }
    let cur_id = cur["id"].as_str().unwrap_or("");
    let mut out: Vec<Version> = list
        .iter()
        .take(15)
        .map(|v| {
            let f = primary_file(v);
            Version {
                v: v["version_number"].as_str().unwrap_or("").into(),
                url: f.and_then(|f| f["url"].as_str()).map(str::to_string),
                filename: f.and_then(|f| f["filename"].as_str()).map(str::to_string),
                current: f.and_then(|f| f["hashes"]["sha1"].as_str()) == Some(sha1) || v["id"].as_str() == Some(cur_id),
            }
        })
        .collect();
    if !out.iter().any(|v| v.current) {
        out.push(Version { v: cur["version_number"].as_str().unwrap_or("").into(), url: None, filename: None, current: true });
    }
    Some(out)
}

#[derive(Clone, Debug, Default)]
pub struct PackInfo {
    pub icons: HashMap<String, String>,
    pub updates: HashMap<String, Update>,
}

/// Icons and newer versions of shaderpacks and resourcepacks. Packs often leave Minecraft versions
/// untagged, so a version only counts as an update when it was published after the installed one.
pub fn pack_info(packs: &data::InstancePacks, mc: &str) -> Result<PackInfo, String> {
    let shaders: Vec<String> = packs.shaders.iter().filter_map(|f| f.sha1.clone()).collect();
    let rps: Vec<String> = packs.resourcepacks.iter().filter_map(|f| f.sha1.clone()).collect();
    let hashes: Vec<String> = shaders.iter().chain(&rps).cloned().collect();
    let mut out = PackInfo::default();
    if hashes.is_empty() {
        return Ok(out);
    }
    let cur = post(&format!("{MR}/version_files"), json!({ "hashes": hashes, "algorithm": "sha1" }))?;
    let ids: HashSet<String> = cur.as_object().map(|o| o.values().filter_map(|v| v["project_id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    if ids.is_empty() {
        return Ok(out);
    }
    let ids: Vec<String> = ids.into_iter().collect();
    if let Ok(projects) = get(&format!("{MR}/projects?ids={}", enc(&serde_json::to_string(&ids).unwrap_or_default()))) {
        let icon_of: HashMap<String, String> = projects
            .as_array()
            .map(|a| a.iter().filter_map(|p| Some((p["id"].as_str()?.to_string(), p["icon_url"].as_str()?.to_string()))).collect())
            .unwrap_or_default();
        for h in &hashes {
            if let Some(pid) = cur[h]["project_id"].as_str()
                && let Some(icon) = icon_of.get(pid)
            {
                out.icons.insert(h.clone(), icon.clone());
            }
        }
    }
    let shader_loader = if packs.shader_loader.as_deref() == Some("OptiFine") { "optifine" } else { "iris" };
    for (list, loader) in [(&shaders, shader_loader), (&rps, "minecraft")] {
        let mine: Vec<&String> = list.iter().filter(|h| cur.get(h.as_str()).is_some()).collect();
        if mine.is_empty() || mc.is_empty() {
            continue;
        }
        let Ok(newer) = post(&format!("{MR}/version_files/update"), json!({ "hashes": mine, "algorithm": "sha1", "loaders": [loader], "game_versions": [mc] })) else { continue };
        for (h, v) in newer.as_object().into_iter().flatten() {
            let Some(f) = primary_file(v) else { continue };
            let newer_date = v["date_published"].as_str().unwrap_or("");
            let cur_date = cur[h]["date_published"].as_str().unwrap_or("");
            if f["hashes"]["sha1"].as_str() != Some(h.as_str()) && newer_date > cur_date {
                out.updates.insert(
                    h.clone(),
                    Update { version: v["version_number"].as_str().unwrap_or("").into(), url: f["url"].as_str().unwrap_or("").into(), filename: f["filename"].as_str().unwrap_or("").into() },
                );
            }
        }
    }
    Ok(out)
}

fn latest_modrinth(pid: &str, kind: Kind, loader: &str, mc: &str, shader_loader: Option<&str>) -> Option<Value> {
    let loaders = match kind {
        Kind::Mods => mod_loaders(loader, mc),
        Kind::Shaders => shader_loaders(shader_loader),
        Kind::Packs => None,
    };
    let mut params = Vec::new();
    if let Some(l) = &loaders {
        params.push(format!("loaders={}", enc(&serde_json::to_string(l).unwrap_or_default())));
    }
    if !mc.is_empty() {
        params.push(format!("game_versions={}", enc(&format!("[\"{mc}\"]"))));
    }
    let mut list = get(&format!("{MR}/project/{pid}/version?{}", params.join("&"))).ok()?.as_array().cloned().unwrap_or_default();
    if list.is_empty() && kind != Kind::Mods && !mc.is_empty() {
        // some shaders and packs only tag their loader: the Minecraft version alone
        list = get(&format!("{MR}/project/{pid}/version?game_versions={}", enc(&format!("[\"{mc}\"]")))).ok()?.as_array().cloned().unwrap_or_default();
    }
    list.iter().find(|v| v["version_type"].as_str() == Some("release")).or(list.first()).cloned()
}

fn latest_cf_file(mod_id: u64, kind: Kind, loader: &str, mc: &str) -> Option<Value> {
    let mut params = vec![("pageSize", "30".to_string())];
    if !mc.is_empty() {
        params.push(("gameVersion", mc.to_string()));
    }
    let l = cf_loader(loader, kind);
    if l > 0 {
        params.push(("modLoaderType", l.to_string()));
    }
    let ext = if kind == Kind::Mods { ".jar" } else { ".zip" };
    let files: Vec<Value> = cf(&format!("/mods/{mod_id}/files"), &params)
        .ok()?["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f["fileName"].as_str().is_some_and(|n| n.to_lowercase().ends_with(ext)))
        .collect();
    files.iter().find(|f| f["releaseType"].as_u64() == Some(1)).or(files.first()).cloned()
}

pub fn norm_name(s: &str) -> String {
    s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect()
}

pub enum InstallError {
    Blocked(String),
    Failed(String),
}

pub struct Target<'a> {
    pub instance: &'a str,
    pub loader: &'a str,
    pub mc: &'a str,
    pub shader_loader: Option<&'a str>,
}

/// Installs a project; returns the names of the required dependencies it also installed and the
/// project ids now installed.
pub fn install(t: &Target, hit: &Hit, kind: Kind, installed: &HashSet<String>, names: &HashSet<String>) -> Result<(Vec<String>, Vec<String>), InstallError> {
    let none = || InstallError::Failed(format!("No hay versión para Minecraft {}", t.mc).trim().to_string());
    let put = |url: &str, filename: &str| data::install_instance_file(t.instance, kind.folder(), url, filename, None).map_err(InstallError::Failed);
    let mut deps = Vec::new();
    let mut ids = vec![hit.project_id.clone()];
    if let Some(cf_id) = hit.cf {
        let file = latest_cf_file(cf_id, kind, t.loader, t.mc).ok_or_else(none)?;
        let Some(url) = file["downloadUrl"].as_str() else {
            return Err(InstallError::Blocked("su autor solo permite descargarlo desde CurseForge".into()));
        };
        put(url, file["fileName"].as_str().unwrap_or(""))?;
        if kind != Kind::Mods {
            return Ok((deps, ids));
        }
        let mut names = names.clone();
        for d in file["dependencies"].as_array().into_iter().flatten() {
            if d["relationType"].as_u64() != Some(3) {
                continue;
            }
            let Some(mid) = d["modId"].as_u64() else { continue };
            let Ok(project) = cf(&format!("/mods/{mid}"), &[]) else { continue };
            let p = &project["data"];
            let slug = norm_name(p["slug"].as_str().unwrap_or(""));
            if names.contains(&slug) || names.contains(&norm_name(p["name"].as_str().unwrap_or(""))) {
                continue;
            }
            let Some(df) = latest_cf_file(mid, Kind::Mods, t.loader, t.mc) else { continue };
            let Some(url) = df["downloadUrl"].as_str() else { continue };
            if data::install_instance_file(t.instance, "mods", url, df["fileName"].as_str().unwrap_or(""), None).is_ok() {
                names.insert(slug);
                ids.push(format!("cf:{mid}"));
                deps.push(p["name"].as_str().unwrap_or("").to_string());
            }
        }
        return Ok((deps, ids));
    }
    let v = latest_modrinth(&hit.project_id, kind, t.loader, t.mc, t.shader_loader).ok_or_else(none)?;
    let f = primary_file(&v).ok_or_else(none)?;
    put(f["url"].as_str().unwrap_or(""), f["filename"].as_str().unwrap_or(""))?;
    if kind != Kind::Mods {
        return Ok((deps, ids));
    }
    let mut have = installed.clone();
    have.insert(hit.project_id.clone());
    for d in v["dependencies"].as_array().into_iter().flatten() {
        if d["dependency_type"].as_str() != Some("required") {
            continue;
        }
        let Some(pid) = d["project_id"].as_str() else { continue };
        if have.contains(pid) {
            continue;
        }
        let Some(dv) = latest_modrinth(pid, Kind::Mods, t.loader, t.mc, None) else { continue };
        let Some(df) = primary_file(&dv) else { continue };
        let filename = df["filename"].as_str().unwrap_or("");
        if data::install_instance_file(t.instance, "mods", df["url"].as_str().unwrap_or(""), filename, None).is_ok() {
            have.insert(pid.to_string());
            ids.push(pid.to_string());
            deps.push(filename.trim_end_matches(".jar").to_string());
        }
    }
    Ok((deps, ids))
}

pub fn fmt_num(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{} K", (n as f64 / 1e3).round())
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaders_match_webview2() {
        assert_eq!(mod_loaders("NeoForge", "1.20.1"), Some(vec!["neoforge", "forge"]));
        assert_eq!(mod_loaders("Quilt", "1.21"), Some(vec!["quilt", "fabric"]));
        assert_eq!(mod_loaders("Vanilla", "1.21"), None);
        assert_eq!(fmt_num(1_500_000), "1.5 M");
        assert_eq!(fmt_num(12_400), "12 K");
        assert_eq!(pretty_tag("game-mechanics"), "Mecánicas");
        assert_eq!(pretty_tag("kitchen-sink"), "Kitchen sink");
    }
}
