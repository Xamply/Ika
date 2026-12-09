//! `bridge/startup_cache.py`: lossless first frames kept across sessions in
//! `%LOCALAPPDATA%\IkaNative\wallpapers\frames-v1`. The key is the SHA-256 of a
//! `json.dumps(..., sort_keys=True)`, rebuilt byte for byte so the frames the
//! Python bridge saved stay valid.
use crate::{
    catalog::Media,
    engine::VIDEO_PART,
    fsx::{self, key},
    win,
};
use serde_json::{json, Map, Value};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 3 * 1024 * 1024 * 1024;

/// `stamp(path)`: [str(path), mtime_ns, size] or [str(path), None, None].
fn stamp(path: &Path) -> Value {
    match stat_size(path) {
        Some(size) => json!([fsx::path_str(path), fsx::mtime_ns(path).map_or(Value::Null, |n| json!(n as u64)), size]),
        None => json!([fsx::path_str(path), null, null]),
    }
}

/// `os.stat(path).st_size`: for a folder, NTFS reports its index size
/// (std's `metadata().len()` gives 0 there).
fn stat_size(path: &Path) -> Option<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS};
    let file = fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    Some((u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow))
}

pub struct FrameCache {
    pub root: PathBuf,
    scene: Value,
    media: Value,
}

impl FrameCache {
    pub fn new(root: PathBuf, engine: &Path, binaries: &Path, scene_720p: bool, fps: u32) -> std::io::Result<Self> {
        fs::create_dir_all(&root)?;
        let (w, h, _) = win::primary_display();
        let scene = json!([1, stamp(&engine.join("wallpaper64.exe")), stamp(&engine.join("version.json")), stamp(&binaries.join("producer.dll")), [w, h], scene_720p, fps]);
        let video = binaries.join(if binaries.join(VIDEO_PART).is_file() { VIDEO_PART } else { "video.exe" });
        let media = json!([1, stamp(&video), stamp(&binaries.join("libmpv-2.dll"))]);
        Ok(Self { root, scene, media })
    }

    pub fn path(&self, item: &Media, settings: Option<&Map<String, Value>>) -> PathBuf {
        let data = if item.scene() {
            let shaders = item.path.join("shaders").join("blobsSM40");
            let mut assets = vec![
                item.package.as_deref().map_or(json!([ "None", null, null ]), stamp),
                stamp(&item.path.join("project.json")),
                stamp(&shaders),
            ];
            if let Some(preset) = &item.preset {
                for value in preset.values() {
                    if let Some(s) = value.as_str()
                        && Path::new(s).is_absolute()
                    {
                        assets.push(stamp(Path::new(s)));
                    }
                }
            }
            json!([self.scene, assets, item.preset.clone().map_or(Value::Null, Value::Object), settings.cloned().map_or(Value::Null, Value::Object)])
        } else {
            json!([self.media, stamp(&item.path)])
        };
        let text = sorted_dumps(&json!([item.id, item.kind.as_str(), data]));
        if std::env::var("IKA_DEBUG_FRAME_KEY").is_ok_and(|v| v == item.id) {
            eprintln!("{text}");
        }
        self.root.join(format!("{}.ikf", key(&text)))
    }

    /// A complete `.ikf` (IKF1 header, BGRA/RGBA, whole payload), returning its dimensions.
    pub fn size(path: Option<&Path>) -> Option<(i32, i32)> {
        let path = path?;
        let mut file = fs::File::open(path).ok()?;
        let mut head = [0u8; 20];
        if file.read_exact(&mut head).is_err() {
            return None;
        }
        let field = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as u64;
        let (width, height, fmt, payload) = (field(4), field(8), field(12), field(16));
        (&head[..4] == b"IKF1"
            && (1..=8192).contains(&width)
            && (1..=8192).contains(&height)
            && (fmt == 28 || fmt == 87)
            && payload > 0
            && payload <= width * height * 4
            && file.metadata().is_ok_and(|m| m.len() == 20 + payload))
            .then_some((width as i32, height as i32))
    }

    /// A complete `.ikf` (IKF1 header, BGRA/RGBA, whole payload).
    pub fn ready(path: Option<&Path>) -> bool {
        Self::size(path).is_some()
    }

    #[allow(dead_code)]
    pub fn trim(&self, keep: &[PathBuf]) {
        let mut files: Vec<(PathBuf, fs::Metadata)> = fsx::entries(&self.root)
            .into_iter()
            .filter(|p| fsx::ext(p) == ".ikf")
            .filter_map(|p| fs::metadata(&p).ok().map(|m| (p, m)))
            .collect();
        let mut size: u64 = files.iter().map(|(_, m)| m.len()).sum();
        files.sort_by_key(|(p, m)| (keep.contains(p), m.modified().ok()));
        for (path, meta) in files {
            if size <= LIMIT {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                size -= meta.len();
            }
        }
    }
}

/// `json.dumps(value, sort_keys=True)` with Python's separators and escapes.
pub fn sorted_dumps(value: &Value) -> String {
    fn sort(value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                Value::Object(keys.into_iter().map(|k| (k.clone(), sort(&map[k]))).collect())
            }
            Value::Array(list) => Value::Array(list.iter().map(sort).collect()),
            other => other.clone(),
        }
    }
    win::py_json(&sort(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dumps_matches_python() {
        // json.dumps(['we:1', 'scene', [[1, ['C:\\a', 5, 6]], None, {'b': 1, 'a': 2.5}]], sort_keys=True)
        let v = json!(["we:1", "scene", [[1, ["C:\\a", 5, 6]], null, {"b": 1, "a": 2.5}]]);
        assert_eq!(sorted_dumps(&v), r#"["we:1", "scene", [[1, ["C:\\a", 5, 6]], null, {"a": 2.5, "b": 1}]]"#);
    }
}
