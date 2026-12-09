#![allow(dead_code, clippy::all)]
//! What was read from a file (a mod's metadata and hash, a pack's description...), remembered
//! while the file stays the same: same path, size and modification time. Kept in memory and
//! written to the launcher's data folder, so neither changing instance nor opening the launcher
//! again reads and hashes every .jar and .zip of an instance.

use serde::{
    de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, Visitor},
    Deserialize, Serialize,
};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Entry<T> {
    pub(crate) size: u64,
    pub(crate) modified: u64,
    pub(crate) value: T,
}

pub struct DiskCache<T> {
    name: &'static str,
    /// None until the file is read (the first time something is asked for)
    entries: Mutex<Option<HashMap<String, Entry<T>>>>,
    write_lock: Mutex<()>,
    save_pending: AtomicBool,
}

/// The launcher's data folder (the same one as the user's categories).
pub fn data_dir() -> PathBuf {
    let mut dir = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    dir.push("ModComparer");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Size and modification time (ms since the epoch) of a file; None if it cannot be read.
pub fn file_stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    Some((meta.len(), modified))
}

fn same_parent_dir(key: &str, target_norm: &str) -> bool {
    Path::new(key)
        .parent()
        .is_some_and(|p| crate::comparador::norm_path(&p.to_string_lossy()) == target_norm)
}

impl<T: Serialize + DeserializeOwned + Clone + Send + 'static> DiskCache<T> {
    pub const fn new(name: &'static str) -> Self {
        DiskCache {
            name,
            entries: Mutex::new(None),
            write_lock: Mutex::new(()),
            save_pending: AtomicBool::new(false),
        }
    }

    fn file(&self) -> PathBuf {
        data_dir().join(format!("{}.json", self.name))
    }

    /// Reads the file now (it is otherwise read by the first lookup, which then waits for it).
    pub fn warm(&self) {
        self.with(|_| ());
    }

    /// Drops the in-memory map if no background save is pending.
    pub fn unload(&self) {
        if !self.save_pending.load(Ordering::Acquire) {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
    }

    /// Streams `self.file()` and returns ONLY entries whose parent matches `dir`, retaining nothing in `self`.
    pub fn load_dir(&self, dir: &Path) -> HashMap<String, Entry<T>> {
        Self::load_dir_from_file(&self.file(), dir)
    }

    fn load_dir_from_file(file: &Path, dir: &Path) -> HashMap<String, Entry<T>> {
        let Ok(f) = File::open(file) else {
            return HashMap::new();
        };
        let target_norm = crate::comparador::norm_path(&dir.to_string_lossy());
        struct DirFilterVisitor<'a, T> {
            target_norm: &'a str,
            _marker: PhantomData<T>,
        }
        impl<'de, 'a, T: DeserializeOwned> Visitor<'de> for DirFilterVisitor<'a, T> {
            type Value = HashMap<String, Entry<T>>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map of file path to cache entry")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut out = HashMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if same_parent_dir(&key, self.target_norm) {
                        let entry = map.next_value::<Entry<T>>()?;
                        out.insert(key, entry);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(out)
            }
        }
        let mut de = serde_json::Deserializer::from_reader(BufReader::new(f));
        de.deserialize_map(DirFilterVisitor::<T> { target_norm: &target_norm, _marker: PhantomData })
            .unwrap_or_default()
    }

    /// Merges `updates` and prunes missing files for `dir` on disk without retaining the full cache in RAM.
    pub fn apply_dir_updates(&self, dir: &Path, seen: &HashSet<String>, updates: Vec<(String, (u64, u64), T)>) {
        let _guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        Self::apply_dir_updates_to_file(&self.file(), dir, seen, updates);
    }

    fn apply_dir_updates_to_file(
        file: &Path,
        dir: &Path,
        seen: &HashSet<String>,
        updates: Vec<(String, (u64, u64), T)>,
    ) {
        let mut all: HashMap<String, Entry<T>> = File::open(file)
            .ok()
            .and_then(|f| serde_json::from_reader(BufReader::new(f)).ok())
            .unwrap_or_default();
        let target_norm = crate::comparador::norm_path(&dir.to_string_lossy());
        let seen_norm: HashSet<String> = seen.iter().map(|s| crate::comparador::norm_path(s)).collect();
        all.retain(|key, _| {
            seen_norm.contains(&crate::comparador::norm_path(key)) || !same_parent_dir(key, &target_norm)
        });
        for (key, stamp, value) in updates {
            all.insert(key, Entry { size: stamp.0, modified: stamp.1, value });
        }
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = file.with_extension("json.tmp");
        if let Ok(f) = File::create(&tmp) {
            let mut w = BufWriter::new(f);
            if serde_json::to_writer(&mut w, &all).is_ok() && w.flush().is_ok() {
                drop(w);
                let _ = std::fs::rename(&tmp, file);
            }
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut HashMap<String, Entry<T>>) -> R) -> R {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(|| {
            File::open(self.file())
                .ok()
                .and_then(|file| serde_json::from_reader::<_, HashMap<String, Entry<T>>>(BufReader::new(file)).ok())
                .unwrap_or_default()
        });
        f(map)
    }

    /// What is remembered of the file, if it is still the one it was read from.
    pub fn get(&self, path: &Path, stamp: (u64, u64)) -> Option<T> {
        let key = path.to_string_lossy();
        self.with(|map| map.get(key.as_ref()).filter(|e| (e.size, e.modified) == stamp).map(|e| e.value.clone()))
    }

    pub fn put(&'static self, path: &Path, stamp: (u64, u64), value: T) {
        let key = path.to_string_lossy().to_string();
        self.with(|map| {
            map.insert(key, Entry { size: stamp.0, modified: stamp.1, value });
        });
        self.save_later();
    }

    /// Forgets the files of a folder that are no longer in it (`seen`: the ones that are).
    pub fn forget_missing(&'static self, dir: &Path, seen: &HashSet<String>) {
        let removed = self.with(|map| {
            let before = map.len();
            map.retain(|key, _| seen.contains(key) || Path::new(key).parent() != Some(dir));
            before != map.len()
        });
        if removed {
            self.save_later();
        }
    }

    /// Written a moment later and once, however many files were added meanwhile (a scan adds
    /// hundreds in a row).
    fn save_later(&'static self) {
        if self.save_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            self.save_pending.store(false, Ordering::SeqCst);
            let _write_guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
            let file = self.file();
            let tmp = file.with_extension("json.tmp");
            let ok = self.with(|map| {
                File::create(&tmp).ok().is_some_and(|f| {
                    let mut w = BufWriter::new(f);
                    serde_json::to_writer(&mut w, map).is_ok() && w.flush().is_ok()
                })
            });
            if ok {
                let _ = std::fs::rename(&tmp, &file);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_dir_filters_only_target_directory_and_apply_preserves_others() {
        let tmp = std::env::temp_dir().join(format!("ika_disk_cache_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("cache.json");

        let dir_a = Path::new(r"C:\Instances\Alpha\mods");
        let dir_b = Path::new(r"C:\Instances\Beta\mods");
        let mut initial = HashMap::new();
        initial.insert(r"C:\Instances\Alpha\mods\a.jar".to_string(), Entry { size: 10, modified: 1, value: "mod-a".to_string() });
        initial.insert(r"C:\Instances\Alpha\mods\stale.jar".to_string(), Entry { size: 20, modified: 2, value: "stale".to_string() });
        initial.insert(r"C:\Instances\Beta\mods\b.jar".to_string(), Entry { size: 30, modified: 3, value: "mod-b".to_string() });
        std::fs::write(&file, serde_json::to_vec(&initial).unwrap()).unwrap();

        let loaded_a = DiskCache::<String>::load_dir_from_file(&file, Path::new(r"c:\instances\alpha\mods"));
        assert_eq!(loaded_a.len(), 2);
        assert_eq!(loaded_a.get(r"C:\Instances\Alpha\mods\a.jar").map(|e| e.value.as_str()), Some("mod-a"));
        assert!(!loaded_a.contains_key(r"C:\Instances\Beta\mods\b.jar"));

        let mut seen = HashSet::new();
        seen.insert(r"C:\Instances\Alpha\mods\a.jar".to_string());
        seen.insert(r"C:\Instances\Alpha\mods\c.jar".to_string());
        DiskCache::<String>::apply_dir_updates_to_file(
            &file,
            dir_a,
            &seen,
            vec![(r"C:\Instances\Alpha\mods\c.jar".to_string(), (40, 4), "mod-c".to_string())],
        );

        let after_a = DiskCache::<String>::load_dir_from_file(&file, dir_a);
        assert_eq!(after_a.len(), 2);
        assert!(!after_a.contains_key(r"C:\Instances\Alpha\mods\stale.jar"));
        assert_eq!(after_a.get(r"C:\Instances\Alpha\mods\c.jar").map(|e| e.value.as_str()), Some("mod-c"));

        let after_b = DiskCache::<String>::load_dir_from_file(&file, dir_b);
        assert_eq!(after_b.len(), 1);
        assert_eq!(after_b.get(r"C:\Instances\Beta\mods\b.jar").map(|e| e.value.as_str()), Some("mod-b"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
