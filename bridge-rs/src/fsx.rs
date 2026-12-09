//! Disk helpers shared by every module: atomic writes, JSON publication and
//! the cache keys of `bridge/catalog.py` (same format, so caches are reused).
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// `catalog.key`: first 24 hex digits of the SHA-256 of the text.
pub fn key(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Writes `path` through a `.part` file and renames it into place. Windows
/// can deny the rename while a reader holds the target for a moment.
pub fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let tmp = path.with_file_name(name);
    fs::write(&tmp, data)?;
    let mut attempt = 0;
    loop {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < 5 && matches!(error.raw_os_error(), Some(5 | 32)) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(5 * attempt));
            }
            Err(error) => return Err(error),
        }
    }
}

/// `catalog.publish`: JSON with non-ASCII characters kept as they are.
pub fn publish(path: &Path, data: &Value) -> io::Result<()> {
    atomic(path, serde_json::to_string(data).unwrap_or_default().as_bytes())
}

pub fn read_json(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(text).ok()
}

/// Sorted directory listing; an unreadable folder is empty.
pub fn entries(path: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = fs::read_dir(path)
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    list.sort();
    list
}

pub fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default()
}

pub fn mtime_ns(path: &Path) -> Option<u128> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_nanos())
}

pub fn age(path: &Path) -> Option<Duration> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

/// `Path.resolve()`: absolute, symlinks and junctions followed, without the
/// `\\?\` prefix that `fs::canonicalize` adds.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path).map(|p| strip_verbatim(&p))
}

pub fn resolve_lossy(path: &Path) -> PathBuf {
    resolve(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// `catalog.child`: a file inside FOLDER named by REL, or None.
pub fn child(folder: &Path, rel: Option<&str>) -> Option<PathBuf> {
    let rel = rel.filter(|r| !r.is_empty())?;
    let path = resolve(&folder.join(rel)).ok()?;
    let root = resolve(folder).ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// Python's `str(path)` for keys: Windows separators, no verbatim prefix.
pub fn path_str(path: &Path) -> String {
    strip_verbatim(path).to_string_lossy().replace('/', "\\")
}

/// `Path.as_posix()`.
pub fn posix(path: &Path) -> String {
    path_str(path).replace('\\', "/")
}

/// Python `repr()` of a str. Non-printable characters (approximating
/// `str.isprintable`) are escaped the way CPython does.
pub fn py_repr_str(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if !printable(c) => {
                let n = c as u32;
                if n < 0x100 {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n < 0x10000 {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn printable(c: char) -> bool {
    let n = c as u32;
    if c == ' ' {
        return true;
    }
    !(n < 0x20
        || (0x7f..=0xa0).contains(&n)
        || n == 0xad
        || (0x600..=0x605).contains(&n)
        || n == 0x61c
        || n == 0x6dd
        || n == 0x70f
        || n == 0x1680
        || n == 0x180e
        || (0x2000..=0x200f).contains(&n)
        || (0x2028..=0x202f).contains(&n)
        || (0x205f..=0x2064).contains(&n)
        || (0x2066..=0x206f).contains(&n)
        || n == 0x3000
        || (0xd800..=0xf8ff).contains(&n)
        || n == 0xfeff
        || (0xfff9..=0xfffb).contains(&n)
        || n == 0xe0001
        || (0xe0020..=0xe007f).contains(&n)
        || n >= 0xf0000)
}

/// One element of a Python tuple whose `str()` feeds `catalog.key`.
pub enum Py<'a> {
    S(&'a str),
    I(i128),
    P(&'a Path),
}

/// `str(tuple)` with Python's repr rules (`WindowsPath('C:/x')` for paths).
pub fn py_tuple(items: &[Py]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|item| match item {
            Py::S(s) => py_repr_str(s),
            Py::I(n) => n.to_string(),
            Py::P(p) => format!("WindowsPath({})", py_repr_str(&posix(p))),
        })
        .collect();
    if parts.len() == 1 { format!("({},)", parts[0]) } else { format!("({})", parts.join(", ")) }
}
pub fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

pub fn user_profile() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// `%LOCALAPPDATA%\IkaNative\wallpapers`.
pub fn cache() -> PathBuf {
    local_app_data().join("IkaNative").join("wallpapers")
}

pub fn downloads() -> PathBuf {
    user_profile().join("Downloads").join("ModComparer_Wallpapers")
}

/// A unique folder under PARENT, like `tempfile.mkdtemp(prefix=...)`.
pub fn mkdtemp(prefix: &str, parent: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    Ok(tempfile::Builder::new().prefix(prefix).tempdir_in(parent)?.keep())
}

/// Hard link or copy (`link_or_copy` in run.py).
pub fn link_or_copy(source: &Path, destination: &Path) -> io::Result<()> {
    if fs::hard_link(source, destination).is_err() {
        fs::copy(source, destination)?;
    }
    Ok(())
}

pub fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Removes a folder tree, leaving junctions' targets alone (rmtree semantics
/// on Windows: a junction is removed as a link, not followed).
pub fn remove_tree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if is_link(&meta) {
        let _ = fs::remove_dir(path).or_else(|_| fs::remove_file(path));
        return;
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            remove_tree(&entry.path());
        }
        let _ = fs::remove_dir(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

fn is_link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// A disposable folder removed on drop (`TemporaryDirectory`).
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str, parent: &Path) -> io::Result<Self> {
        mkdtemp(prefix, parent).map(Self)
    }
    pub fn in_temp(prefix: &str) -> io::Result<Self> {
        Self::new(prefix, &std::env::temp_dir())
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_tree(&self.0);
    }
}

/// Free bytes on the volume that holds PATH.
pub fn free_bytes(path: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(free) }
}

pub fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
        .split(';')
        .map(str::to_ascii_lowercase)
        .collect();
    for dir in std::env::split_paths(&path) {
        let direct = dir.join(program);
        if direct.extension().is_some() && direct.is_file() {
            return Some(direct);
        }
        for e in &exts {
            let candidate = dir.join(format!("{program}{e}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_matches_python() {
        // python: hashlib.sha256('we:123'.encode()).hexdigest()[:24]
        assert_eq!(key("we:123"), "5de9757008b65ae8396cc6bd");
    }

    #[test]
    fn tuple_matches_python() {
        // str((WindowsPath(r"C:\a b\x.png"), 12, "Ñame", "title-mask-v2"))
        let p = std::path::PathBuf::from(r"C:\a b\x.png");
        assert_eq!(py_tuple(&[Py::P(&p), Py::I(12), Py::S("Ñame"), Py::S("title-mask-v2")]), "(WindowsPath('C:/a b/x.png'), 12, 'Ñame', 'title-mask-v2')");
        assert_eq!(py_tuple(&[Py::S("a")]), "('a',)");
        assert_eq!(py_repr_str("a\u{200d}b"), "'a\\u200db'");
    }

    #[test]
    fn repr_matches_python() {
        assert_eq!(py_repr_str("abc"), "'abc'");
        assert_eq!(py_repr_str("it's"), "\"it's\"");
        assert_eq!(py_repr_str("a\\b"), "'a\\\\b'");
    }
}


