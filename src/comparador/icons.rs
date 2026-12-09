//! Background mod/pack icon resolver for Comparador.
//! Order: memory cache -> disk cache -> explicit pack icon -> JAR embedded icon -> Modrinth batch SHA-1.

use super::scanner::ModInfo;
use image::{RgbaImage, imageops::FilterType};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use winit::event_loop::EventLoopProxy;

pub struct IconRequest {
    pub key: String,
    pub filepath: String,
    pub sha1: String,
    pub pack_icon: Option<String>,
}

pub enum IconUpdate {
    Loaded {
        epoch: u64,
        key: String,
        img: Option<RgbaImage>,
    },
}

fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("IkaNative").join("comparador-icons");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn key_hash(key: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn decode_icon(bytes: &[u8]) -> Option<RgbaImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let filter = if w <= 32 && h <= 32 {
        FilterType::Nearest
    } else {
        FilterType::Triangle
    };
    let sz = ATLAS_CELL as u32;
    Some(img.resize_to_fill(sz, sz, filter).to_rgba8())
}

fn extract_jar_icon(filepath: &str) -> Option<Vec<u8>> {
    let path = Path::new(filepath);
    if !path.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;

    let mut candidates: Vec<String> = Vec::new();

    // 1. fabric.mod.json
    if let Ok(mut entry) = zip.by_name("fabric.mod.json") {
        let mut s = String::new();
        if entry.read_to_string(&mut s).is_ok()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&s)
        {
            match v.get("icon") {
                Some(serde_json::Value::String(p)) => candidates.push(p.clone()),
                Some(serde_json::Value::Object(map)) => {
                    let mut sizes: Vec<(u32, String)> = map
                        .iter()
                        .filter_map(|(k, val)| Some((k.parse::<u32>().ok()?, val.as_str()?.to_string())))
                        .collect();
                    sizes.sort_by_key(|(sz, _)| *sz);
                    if let Some((_, p)) = sizes.last() {
                        candidates.push(p.clone());
                    }
                }
                _ => {}
            }
        }
    }

    // 2. quilt.mod.json
    if let Ok(mut entry) = zip.by_name("quilt.mod.json") {
        let mut s = String::new();
        if entry.read_to_string(&mut s).is_ok()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&s)
            && let Some(icon) = v.pointer("/quilt_loader/metadata/icon")
        {
            if let Some(p) = icon.as_str() {
                candidates.push(p.to_string());
            } else if let Some(map) = icon.as_object() {
                let mut sizes: Vec<(u32, String)> = map
                    .iter()
                    .filter_map(|(k, val)| Some((k.parse::<u32>().ok()?, val.as_str()?.to_string())))
                    .collect();
                sizes.sort_by_key(|(sz, _)| *sz);
                if let Some((_, p)) = sizes.last() {
                    candidates.push(p.clone());
                }
            }
        }
    }

    // 3. META-INF/neoforge.mods.toml or META-INF/mods.toml
    for toml_name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Ok(mut entry) = zip.by_name(toml_name) {
            let mut s = String::new();
            if entry.read_to_string(&mut s).is_ok() {
                for line in s.lines() {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("logoFile")
                        && let Some((_, rhs)) = rest.split_once('=')
                    {
                        let val = rhs.trim().trim_matches('"').trim_matches('\'');
                        if !val.is_empty() {
                            candidates.push(val.to_string());
                        }
                    }
                }
            }
        }
    }

    // 4. mcmod.info
    if let Ok(mut entry) = zip.by_name("mcmod.info") {
        let mut s = String::new();
        if entry.read_to_string(&mut s).is_ok()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&s)
        {
            let arr = v.as_array().or_else(|| v.get("modList").and_then(|m| m.as_array()));
            if let Some(first) = arr.and_then(|a| a.first())
                && let Some(p) = first.get("logoFile").and_then(|x| x.as_str())
                && !p.is_empty()
            {
                candidates.push(p.trim_start_matches('/').to_string());
            }
        }
    }

    // 5. Common root fallbacks
    for fallback in ["icon.png", "logo.png", "pack.png"] {
        candidates.push(fallback.to_string());
    }

    for raw in candidates {
        let name = raw.trim_start_matches("./").trim_start_matches('/');
        if name.is_empty() {
            continue;
        }
        if let Ok(mut entry) = zip.by_name(name)
            && entry.size() <= 1024 * 1024
        {
            let mut buf = Vec::new();
            if entry.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                return Some(buf);
            }
        }
    }
    None
}

pub fn mod_icon_key(m: &ModInfo) -> String {
    if !m.sha1.is_empty() {
        m.sha1.clone()
    } else if !m.clean_slug.is_empty() {
        m.clean_slug.clone()
    } else if !m.mod_id.is_empty() {
        m.mod_id.clone()
    } else {
        m.display_name.clone()
    }
}

pub const ATLAS_SIZE: usize = 512;
pub const ATLAS_CELL: usize = 48;
pub const ATLAS_COLS: usize = ATLAS_SIZE / ATLAS_CELL;
pub const ATLAS_SLOTS: usize = ATLAS_COLS * ATLAS_COLS;

pub fn uv_rect_for_slot(slot: usize) -> egui::Rect {
    let col = (slot % ATLAS_COLS) as f32;
    let row = (slot / ATLAS_COLS) as f32;
    let cell = ATLAS_CELL as f32 / ATLAS_SIZE as f32;
    let inset = 0.5 / ATLAS_SIZE as f32;
    let u0 = col * cell + inset;
    let v0 = row * cell + inset;
    let u1 = (col + 1.0) * cell - inset;
    let v1 = (row + 1.0) * cell - inset;
    egui::Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u1, v1))
}

/// Fixed 512x512 RGBA8 true-LRU atlas (48x48 tiles, 100 slots = 1 MiB) shared by all visible mod rows.
pub struct ModIconAtlas {
    name: &'static str,
    tex: Option<egui::TextureHandle>,
    slots: HashMap<String, usize>,
    slot_keys: Vec<Option<String>>,
    slot_used: Vec<Cell<u64>>,
    missing: HashSet<String>,
    tick: Cell<u64>,
}

impl ModIconAtlas {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            tex: None,
            slots: HashMap::new(),
            slot_keys: vec![None; ATLAS_SLOTS],
            slot_used: (0..ATLAS_SLOTS).map(|_| Cell::new(0)).collect(),
            missing: HashSet::new(),
            tick: Cell::new(0),
        }
    }

    pub fn is_known(&self, key: &str) -> bool {
        self.slots.contains_key(key) || self.missing.contains(key)
    }

    fn touch_slot(&self, slot: usize) {
        let next = self.tick.get().wrapping_add(1);
        self.tick.set(next);
        self.slot_used[slot].set(next);
    }

    pub fn get_readonly(&self, key: &str) -> Option<(egui::TextureId, egui::Rect)> {
        let tex = self.tex.as_ref()?;
        let &slot = self.slots.get(key)?;
        self.touch_slot(slot);
        Some((tex.id(), uv_rect_for_slot(slot)))
    }

    pub fn texture_id(&self) -> Option<egui::TextureId> {
        self.tex.as_ref().map(egui::TextureHandle::id)
    }

    pub fn is_empty(&self) -> bool {
        self.tex.is_none() && self.slots.is_empty() && self.missing.is_empty()
    }

    pub fn clear(&mut self) {
        self.tex = None;
        self.slots.clear();
        for k in &mut self.slot_keys {
            *k = None;
        }
        for u in &self.slot_used {
            u.set(0);
        }
        self.missing.clear();
        self.tick.set(0);
    }

    fn alloc_slot(&mut self, key: &str) -> usize {
        if let Some(&slot) = self.slots.get(key) {
            self.touch_slot(slot);
            return slot;
        }
        if let Some(free) = self.slot_keys.iter().position(Option::is_none) {
            self.slot_keys[free] = Some(key.to_string());
            self.slots.insert(key.to_string(), free);
            self.touch_slot(free);
            return free;
        }
        let lru_slot = (0..ATLAS_SLOTS)
            .min_by_key(|&i| self.slot_used[i].get())
            .unwrap_or(0);
        if let Some(old_key) = self.slot_keys[lru_slot].take() {
            self.slots.remove(&old_key);
        }
        self.slot_keys[lru_slot] = Some(key.to_string());
        self.slots.insert(key.to_string(), lru_slot);
        self.touch_slot(lru_slot);
        lru_slot
    }

    pub fn insert(&mut self, ctx: &egui::Context, key: String, img: Option<RgbaImage>) {
        let Some(mut rgba) = img else {
            self.missing.insert(key);
            return;
        };
        let sz = ATLAS_CELL as u32;
        if rgba.width() != sz || rgba.height() != sz {
            rgba = image::imageops::resize(&rgba, sz, sz, FilterType::Triangle);
        }
        self.missing.remove(&key);
        let slot = self.alloc_slot(&key);
        let tex = self.tex.get_or_insert_with(|| {
            let blank = egui::ColorImage::filled([ATLAS_SIZE, ATLAS_SIZE], egui::Color32::TRANSPARENT);
            ctx.load_texture(self.name, blank, egui::TextureOptions::LINEAR)
        });
        let col = slot % ATLAS_COLS;
        let row = slot / ATLAS_COLS;
        let tile = egui::ColorImage::from_rgba_unmultiplied(
            [ATLAS_CELL, ATLAS_CELL],
            rgba.as_raw(),
        );
        tex.set_partial([col * ATLAS_CELL, row * ATLAS_CELL], tile, egui::TextureOptions::LINEAR);
    }
}

const MAX_QUEUE: usize = 32;

#[derive(Default)]
struct QueueState {
    queue: VecDeque<IconRequest>,
    queued: HashSet<String>,
    running: bool,
    epoch: u64,
}

impl QueueState {
    fn enqueue_lifo(&mut self, reqs: Vec<IconRequest>) -> bool {
        for req in reqs.into_iter().rev() {
            if self.queued.insert(req.key.clone()) {
                self.queue.push_front(req);
            }
        }
        while self.queue.len() > MAX_QUEUE {
            if let Some(dropped) = self.queue.pop_back() {
                self.queued.remove(&dropped.key);
            }
        }
        if !self.running && !self.queue.is_empty() {
            self.running = true;
            true
        } else {
            false
        }
    }

    fn clear(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.queue.clear();
        self.queued.clear();
        self.epoch
    }
}

#[derive(Clone, Default)]
pub struct IconLoader {
    state: Arc<Mutex<QueueState>>,
}

impl IconLoader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_queued(&self, key: &str) -> bool {
        self.state.lock().ok().is_some_and(|s| s.queued.contains(key))
    }

    pub fn is_busy(&self) -> bool {
        self.state
            .lock()
            .ok()
            .is_some_and(|s| s.running || !s.queue.is_empty())
    }

    pub fn clear(&self) -> u64 {
        self.state.lock().map_or(0, |mut s| s.clear())
    }

    pub fn enqueue(
        &self,
        reqs: Vec<IconRequest>,
        tx: mpsc::Sender<IconUpdate>,
        wake: EventLoopProxy<()>,
    ) {
        if reqs.is_empty() {
            return;
        }
        let should_spawn = {
            let Ok(mut s) = self.state.lock() else { return };
            s.enqueue_lifo(reqs)
        };
        if !should_spawn {
            return;
        }
        let state = self.state.clone();
        std::thread::spawn(move || {
            super::stage_gpu::lower_thread_priority();
            let dir = cache_dir();
            let mut need_remote: Vec<(u64, String, String)> = Vec::new();
            loop {
                let next = {
                    let Ok(mut s) = state.lock() else { return };
                    if let Some(req) = s.queue.pop_front() {
                        s.queued.remove(&req.key);
                        Some((s.epoch, req))
                    } else if need_remote.is_empty() {
                        s.running = false;
                        drop(s);
                        crate::resident_memory::collect_heap();
                        return;
                    } else {
                        None
                    }
                };
                if let Some((epoch, req)) = next {
                    let cache_path = dir.join(format!("{}.png", key_hash(&req.key)));
                    if let Ok(bytes) = std::fs::read(&cache_path)
                        && let Some(img) = decode_icon(&bytes)
                    {
                        let _ = tx.send(IconUpdate::Loaded { epoch, key: req.key, img: Some(img) });
                        let _ = wake.send_event(());
                        continue;
                    }
                    if let Some(pack_icon) = &req.pack_icon
                        && let Ok(bytes) = std::fs::read(pack_icon)
                        && let Some(img) = decode_icon(&bytes)
                    {
                        let _ = tx.send(IconUpdate::Loaded { epoch, key: req.key, img: Some(img) });
                        let _ = wake.send_event(());
                        continue;
                    }
                    if let Some(bytes) = extract_jar_icon(&req.filepath)
                        && let Some(img) = decode_icon(&bytes)
                    {
                        let _ = img.save(&cache_path);
                        let _ = tx.send(IconUpdate::Loaded { epoch, key: req.key, img: Some(img) });
                        let _ = wake.send_event(());
                        continue;
                    }
                    if req.sha1.len() == 40 {
                        need_remote.push((epoch, req.key, req.sha1));
                        if need_remote.len() < 32 {
                            continue;
                        }
                    } else {
                        let _ = tx.send(IconUpdate::Loaded { epoch, key: req.key, img: None });
                        continue;
                    }
                }
                let batch = std::mem::take(&mut need_remote);
                let cur_epoch = state.lock().map_or(0, |s| s.epoch);
                let active: Vec<(u64, String, String)> =
                    batch.into_iter().filter(|(ep, _, _)| *ep == cur_epoch).collect();
                if !active.is_empty() {
                    resolve_remote_chunk(&dir, &active, &tx, &wake);
                }
            }
        });
    }
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(12))
            .user_agent("IkaLauncher/1.6")
            .build()
    })
}

fn resolve_remote_chunk(
    dir: &Path,
    chunk: &[(u64, String, String)],
    tx: &mpsc::Sender<IconUpdate>,
    wake: &EventLoopProxy<()>,
) {
    let agent = http_agent();
    let hashes: Vec<&str> = chunk.iter().map(|(_, _, s)| s.as_str()).collect();
    let body = serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1"
    });
    let mut sha_to_project: HashMap<String, String> = HashMap::new();
    if let Ok(payload) = serde_json::to_string(&body)
        && let Ok(resp) = agent
            .post("https://api.modrinth.com/v2/version_files")
            .set("Content-Type", "application/json")
            .send_string(&payload)
        && let Ok(val) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader())
        && let Some(obj) = val.as_object()
    {
        for (sha, entry) in obj {
            if let Some(pid) = entry.get("project_id").and_then(|v| v.as_str()) {
                sha_to_project.insert(sha.to_lowercase(), pid.to_string());
            }
        }
    }

    if sha_to_project.is_empty() {
        for (epoch, key, _) in chunk {
            let _ = tx.send(IconUpdate::Loaded { epoch: *epoch, key: key.clone(), img: None });
        }
        return;
    }

    let pids: Vec<String> = sha_to_project
        .values()
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut pid_to_url: HashMap<String, String> = HashMap::new();
    if let Ok(ids_json) = serde_json::to_string(&pids)
        && let Ok(resp) = agent
            .get("https://api.modrinth.com/v2/projects")
            .query("ids", &ids_json)
            .call()
        && let Ok(val) = serde_json::from_reader::<_, serde_json::Value>(resp.into_reader())
        && let Some(arr) = val.as_array()
    {
        for proj in arr {
            if let (Some(id), Some(url)) = (
                proj.get("id").and_then(|v| v.as_str()),
                proj.get("icon_url").and_then(|v| v.as_str()),
            ) && !url.is_empty()
            {
                pid_to_url.insert(id.to_string(), url.to_string());
            }
        }
    }

    for (epoch, key, sha) in chunk {
        let url = sha_to_project
            .get(&sha.to_lowercase())
            .and_then(|pid| pid_to_url.get(pid));
        let mut loaded = None;
        if let Some(url) = url
            && let Ok(resp) = agent.get(url).call()
        {
            let mut bytes = Vec::new();
            if resp.into_reader().take(2 * 1024 * 1024).read_to_end(&mut bytes).is_ok()
                && let Some(img) = decode_icon(&bytes)
            {
                let cache_path = dir.join(format!("{}.png", key_hash(key)));
                let _ = img.save(&cache_path);
                loaded = Some(img);
            }
        }
        let _ = tx.send(IconUpdate::Loaded { epoch: *epoch, key: key.clone(), img: loaded });
        let _ = wake.send_event(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_rect_stays_strictly_inside_tile_bounds() {
        let cell = ATLAS_CELL as f32 / ATLAS_SIZE as f32;
        for slot in [0, 9, 10, 99] {
            let col = (slot % ATLAS_COLS) as f32;
            let row = (slot / ATLAS_COLS) as f32;
            let r = uv_rect_for_slot(slot);
            assert!(r.min.x > col * cell && r.max.x < (col + 1.0) * cell);
            assert!(r.min.y > row * cell && r.max.y < (row + 1.0) * cell);
        }
    }

    #[test]
    fn atlas_lru_touch_prevents_evicting_visible_icon() {
        let mut atlas = ModIconAtlas::new("test-atlas");
        for i in 0..ATLAS_SLOTS {
            let slot = atlas.alloc_slot(&format!("k{i}"));
            assert_eq!(slot, i);
        }
        // Simulate rendering k0 (touch_slot via get_readonly), so k1 becomes the LRU entry.
        atlas.touch_slot(0);
        let evicted_slot = atlas.alloc_slot("k_new");
        assert_eq!(evicted_slot, 1);
        assert!(!atlas.is_known("k1"));
        assert!(atlas.is_known("k0"));
        assert!(atlas.is_known("k_new"));
    }

    #[test]
    fn icon_loader_caps_queue_lifo_and_clear_bumps_epoch() {
        let mut qs = QueueState::default();
        let reqs: Vec<IconRequest> = (0..50)
            .map(|i| IconRequest {
                key: format!("mod-{i}"),
                filepath: String::new(),
                sha1: String::new(),
                pack_icon: None,
            })
            .collect();
        assert!(qs.enqueue_lifo(reqs));
        assert_eq!(qs.queue.len(), MAX_QUEUE);
        // Single batch preserves top-to-bottom order and caps tail at MAX_QUEUE.
        assert_eq!(qs.queue.front().unwrap().key, "mod-0");
        assert_eq!(qs.queue.back().unwrap().key, "mod-31");
        assert!(!qs.queued.contains("mod-49"));

        // Newer batch jumps to the front (LIFO) and evicts old items from the back.
        let newer: Vec<IconRequest> = (50..60)
            .map(|i| IconRequest {
                key: format!("mod-{i}"),
                filepath: String::new(),
                sha1: String::new(),
                pack_icon: None,
            })
            .collect();
        assert!(!qs.enqueue_lifo(newer));
        assert_eq!(qs.queue.len(), MAX_QUEUE);
        assert_eq!(qs.queue.front().unwrap().key, "mod-50");
        assert_eq!(qs.queue.back().unwrap().key, "mod-21");
        assert!(!qs.queued.contains("mod-31"));
        assert!(qs.queued.contains("mod-50"));

        let e1 = qs.clear();
        assert_eq!(e1, 1);
        assert!(qs.queue.is_empty());
        assert!(qs.queued.is_empty());
    }
}
