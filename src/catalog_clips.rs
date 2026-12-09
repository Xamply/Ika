//! Legacy Hap Q (`.ikc`) catalog clips, shown until replaced by `.h264`.
//! Decompresses one 12-frame window at a time into a single shared 2 MiB CPU
//! buffer and uploads it to a VRAM window cache so 60 FPS playback copies
//! frames GPU-to-GPU without holding megabytes of decoded frames per card in RAM.
use crate::wallpapers::{PosterKey, ROWS};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::Storage::Compression::{
    COMPRESS_ALGORITHM_XPRESS, CloseDecompressor, CreateDecompressor, DECOMPRESSOR_HANDLE,
    Decompress,
};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 352;
pub const FPS: u64 = 60;
pub const FRAMES: u64 = FPS * 10;
const BYTES: usize = (WIDTH * HEIGHT) as usize; // BC3: 16 bytes per 4×4 block.
const LEGACY_SLOTS: usize = 15;
const WINDOW: usize = 12;
const UPLOAD_CHUNK: usize = 4;
const WINDOW_BYTES: usize = BYTES * WINDOW;
const WINDOWS: usize = FRAMES as usize / WINDOW;
const MAGIC: &[u8; 4] = b"IKC1";
const INDEX: usize = 20 + 4 * WINDOWS;
/// Written by `bridge/catalog.py` (`pack_clip`).
pub const EXTENSION: &str = "ikc";
#[cfg(test)]
const OPENING_WINDOWS: u64 = 5;
#[cfg(test)]
const OPENING_LIMIT: usize = 512 << 10;
#[cfg(test)]
const LOOPS_LIMIT: usize = 512 << 10;

pub fn clock(epoch: Instant, now: Instant) -> u64 {
    (now.saturating_duration_since(epoch).as_nanos() * FPS as u128 / 1_000_000_000) as u64
}

pub fn deadline(epoch: Instant, tick: u64) -> Instant {
    epoch + Duration::from_nanos((tick * 1_000_000_000).div_ceil(FPS))
}

#[cfg(test)]
struct Clip {
    file: Option<(File, Box<[u64]>)>,
    decoded: Vec<u8>,
    window: Option<u64>,
}

#[cfg(test)]
impl Clip {
    fn new() -> Self {
        Self {
            file: None,
            decoded: Vec::new(),
            window: None,
        }
    }

    fn read(
        &mut self,
        tick: u64,
        key: PosterKey,
        path: &Path,
        cache: &mut Store,
        xpress: &Xpress,
        dst: &mut [u8],
    ) -> io::Result<()> {
        let frame = tick % FRAMES;
        let window = frame / WINDOW as u64;
        if self.window != Some(window) {
            self.window = None;
            let pool = if window < OPENING_WINDOWS {
                &mut cache.opening
            } else {
                &mut cache.loops
            };
            self.decoded.resize(WINDOW_BYTES, 0);
            let now = Instant::now();
            if let Some(packed) = pool.get((key, window), now) {
                decode_window(xpress, packed, &mut self.decoded)?;
                cache.ram_hits += 1;
            } else {
                if self.file.is_none() {
                    self.file = Some(open_clip(path)?);
                }
                let (file, offsets) = self.file.as_mut().expect("opened clip");
                let (start, end) = (offsets[window as usize], offsets[window as usize + 1]);
                let mut packed = vec![0; (end - start) as usize];
                file.seek(SeekFrom::Start(start))?;
                file.read_exact(&mut packed)?;
                cache.read_bytes += packed.len() as u64;
                decode_window(xpress, &packed, &mut self.decoded)?;
                pool.insert((key, window), packed.into_boxed_slice(), now);
            }
            self.window = Some(window);
        }
        let index = frame as usize % WINDOW * BYTES;
        dst.copy_from_slice(&self.decoded[index..index + BYTES]);
        Ok(())
    }
}

fn open_clip(path: &Path) -> io::Result<(File, Box<[u64]>)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut file = File::open(path)?;
    let mut index = [0u8; INDEX];
    file.read_exact(&mut index)?;
    let field = |at: usize| u32::from_le_bytes(index[at..at + 4].try_into().unwrap());
    if &index[..4] != MAGIC
        || [field(4), field(8), field(12), field(16)]
            != [WIDTH, HEIGHT, FRAMES as u32, WINDOW as u32]
    {
        return Err(invalid());
    }
    let mut offsets = Vec::with_capacity(WINDOWS + 1);
    let mut at = INDEX as u64;
    offsets.push(at);
    for window in 0..WINDOWS {
        let size = field(20 + 4 * window) as usize;
        if size == 0 || size > 2 * WINDOW_BYTES {
            return Err(invalid());
        }
        at += size as u64;
        offsets.push(at);
    }
    if file.metadata()?.len() != at {
        return Err(invalid());
    }
    Ok((file, offsets.into_boxed_slice()))
}

struct Xpress(DECOMPRESSOR_HANDLE);

impl Xpress {
    fn new() -> io::Result<Self> {
        let mut handle = DECOMPRESSOR_HANDLE::default();
        unsafe { CreateDecompressor(COMPRESS_ALGORITHM_XPRESS, None, &mut handle) }
            .map_err(io::Error::other)?;
        Ok(Self(handle))
    }

    fn decode(&self, packed: &[u8], output: &mut [u8]) -> io::Result<()> {
        let mut size = 0;
        unsafe {
            Decompress(
                self.0,
                Some(packed.as_ptr().cast()),
                packed.len(),
                Some(output.as_mut_ptr().cast()),
                output.len(),
                Some(&mut size),
            )
        }
        .map_err(io::Error::other)?;
        if size != output.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}

impl Drop for Xpress {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseDecompressor(self.0);
        }
    }
}

fn decode_window(xpress: &Xpress, packed: &[u8], frames: &mut [u8]) -> io::Result<()> {
    xpress.decode(packed, frames)?;
    for start in (BYTES..frames.len()).step_by(BYTES) {
        let (earlier, rest) = frames.split_at_mut(start);
        for (byte, prev) in rest[..BYTES].iter_mut().zip(&earlier[start - BYTES..]) {
            *byte ^= prev;
        }
    }
    Ok(())
}

#[cfg(test)]
type WindowKey = (PosterKey, u64);

#[cfg(test)]
const LOOP: Duration = Duration::from_secs(FRAMES / FPS);

#[cfg(test)]
struct WindowPool {
    entries: HashMap<WindowKey, (Box<[u8]>, Instant)>,
    bytes: usize,
    limit: usize,
}

#[cfg(test)]
impl WindowPool {
    fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            limit,
        }
    }

    fn get(&mut self, key: WindowKey, now: Instant) -> Option<&[u8]> {
        let (bytes, at) = self.entries.get_mut(&key)?;
        *at = now;
        Some(bytes)
    }

    /// Plain LRU never hits when the playing clips exceed the pool: each
    /// window is evicted just before its next turn. Keep windows of clips
    /// still in use and skip the new one instead.
    fn insert(&mut self, key: WindowKey, encoded: Box<[u8]>, now: Instant) {
        if encoded.len() > self.limit || self.entries.contains_key(&key) {
            return;
        }
        while self.bytes + encoded.len() > self.limit {
            let Some((&old, &(_, at))) = self.entries.iter().min_by_key(|(_, (_, at))| *at) else {
                break;
            };
            if now.saturating_duration_since(at) < LOOP {
                return;
            }
            self.bytes -= self.entries.remove(&old).expect("old clip window").0.len();
        }
        self.bytes += encoded.len();
        self.entries.insert(key, (encoded, now));
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.bytes = 0;
    }
}

#[cfg(test)]
struct Store {
    opening: WindowPool,
    loops: WindowPool,
    ram_hits: u64,
    read_bytes: u64,
}

#[cfg(test)]
#[derive(Clone)]
pub struct ClipCache(Arc<Mutex<Store>>);

#[cfg(test)]
impl ClipCache {
    pub fn clear(&self) {
        let mut store = self.0.lock().unwrap();
        store.opening.clear();
        store.loops.clear();
    }
}

#[cfg(test)]
impl Default for ClipCache {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Store {
            opening: WindowPool::new(OPENING_LIMIT),
            loops: WindowPool::new(LOOPS_LIMIT),
            ram_hits: 0,
            read_bytes: 0,
        })))
    }
}

struct LegacyCard {
    path: PathBuf,
    opened: Option<(File, Box<[u64]>, u64)>,
    slot: u8,
    uploaded_window: Option<u64>,
    retry: Instant,
}

struct WindowUpload {
    slot: u8,
    key: PosterKey,
    window: u64,
    data: Vec<u8>,
}

struct Mailbox {
    stopped: bool,
    keys: [PosterKey; ROWS],
    tick: u64,
    defer_new: bool,
    /// Single pending window upload -> caps CPU RAM to one 2.06 MiB buffer total.
    pending_upload: Option<WindowUpload>,
    uploading: bool,
    recycled: Option<Vec<u8>>,
    /// Active `(key, start_tick)` per GPU slot.
    slots: [(PosterKey, u64); LEGACY_SLOTS],
}

type Mail = Arc<(Mutex<Mailbox>, Condvar)>;

fn stream(folder: PathBuf, mail: Mail) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    let Ok(xpress) = Xpress::new() else { return };
    let (lock, wake) = &*mail;
    let mut files = HashMap::<PosterKey, LegacyCard>::new();
    let mut packed_scratch = Vec::<u8>::new();
    let mut last_keys = [PosterKey::EMPTY; ROWS];
    let mut last_defer = false;
    loop {
        let (keys, tick, defer_new, mut decoded) = {
            let mut state = lock.lock().unwrap();
            loop {
                if state.stopped {
                    return;
                }
                let keys_changed = state.keys != last_keys;
                if keys_changed && state.keys.iter().all(|&key| key == PosterKey::EMPTY) {
                    files.clear();
                    files.shrink_to_fit();
                    packed_scratch = Vec::new();
                    state.recycled = None;
                    state.pending_upload = None;
                    state.slots = [(PosterKey::EMPTY, 0); LEGACY_SLOTS];
                    last_keys = state.keys;
                    last_defer = state.defer_new;
                }
                let has_keys = state.keys.iter().any(|&key| key != PosterKey::EMPTY);
                let settled = last_defer && !state.defer_new;
                let needs_work = has_keys
                    && state.pending_upload.is_none()
                    && !state.uploading
                    && (keys_changed
                        || settled
                        || (!state.defer_new
                            && state.keys.iter().any(|k| *k != PosterKey::EMPTY && !files.contains_key(k)))
                        || files.values().any(|card| {
                            if let Some((_, _, start_tick)) = &card.opened {
                                let window = (state.tick.saturating_sub(*start_tick) % FRAMES) / WINDOW as u64;
                                card.uploaded_window != Some(window)
                            } else {
                                !state.defer_new && Instant::now() >= card.retry
                            }
                        }));
                if needs_work {
                    let buf = state.recycled.take().unwrap_or_default();
                    break (state.keys, state.tick, state.defer_new, buf);
                }
                state = wake.wait(state).unwrap();
            }
        };
        if keys != last_keys {
            files.retain(|key, _| keys.contains(key));
        }
        last_keys = keys;
        last_defer = defer_new;
        let now = Instant::now();
        let mut used_slots = files.values().fold(0u32, |m, c| m | (1u32 << c.slot));
        let mut upload: Option<WindowUpload> = None;
        for key in keys {
            let Some(id) = key.as_str() else { continue };
            if !files.contains_key(&key) {
                if defer_new {
                    continue;
                }
                let Some(slot) = (0..LEGACY_SLOTS as u8).find(|&s| used_slots & (1u32 << s) == 0) else {
                    continue;
                };
                used_slots |= 1u32 << slot;
                files.insert(
                    key,
                    LegacyCard {
                        path: folder.join(format!("{id}.{EXTENSION}")),
                        opened: None,
                        slot,
                        uploaded_window: None,
                        retry: now,
                    },
                );
            }
            let Some(card) = files.get_mut(&key) else { continue };
            if card.opened.is_none() {
                if defer_new || now < card.retry {
                    continue;
                }
                match open_clip(&card.path) {
                    Ok((file, offsets)) => {
                        card.opened = Some((file, offsets, tick));
                        card.uploaded_window = None;
                    }
                    Err(_) => {
                        card.retry = now + Duration::from_millis(350);
                        continue;
                    }
                }
            }
            let Some((file, offsets, start_tick)) = card.opened.as_mut() else {
                continue;
            };
            let window = (tick.saturating_sub(*start_tick) % FRAMES) / WINDOW as u64;
            if card.uploaded_window == Some(window) {
                continue;
            }
            // Decode ONE missing window into our single shared 2.06 MiB buffer.
            let (start, end) = (offsets[window as usize], offsets[window as usize + 1]);
            packed_scratch.resize((end - start) as usize, 0);
            decoded.resize(WINDOW_BYTES, 0);
            let ok = file
                .seek(SeekFrom::Start(start))
                .and_then(|_| file.read_exact(&mut packed_scratch))
                .and_then(|_| decode_window(&xpress, &packed_scratch, &mut decoded))
                .is_ok();
            if ok {
                card.uploaded_window = Some(window);
                upload = Some(WindowUpload {
                    slot: card.slot,
                    key,
                    window,
                    data: std::mem::take(&mut decoded),
                });
                break;
            } else {
                card.opened = None;
                card.uploaded_window = None;
                card.retry = now + Duration::from_millis(350);
            }
        }
        let mut slot_table = [(PosterKey::EMPTY, 0u64); LEGACY_SLOTS];
        for (&key, card) in &files {
            if let Some((_, _, start_tick)) = &card.opened {
                slot_table[usize::from(card.slot)] = (key, *start_tick);
            }
        }
        let mut state = lock.lock().unwrap();
        state.slots = slot_table;
        if let Some(u) = upload {
            if state.keys.contains(&u.key) {
                state.pending_upload = Some(u);
            } else {
                state.recycled = Some(u.data);
            }
        } else if decoded.capacity() > 0 {
            state.recycled = Some(decoded);
        }
    }
}

pub struct CatalogClips {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    windows: wgpu::Texture,
    mail: Mail,
    in_flight: Option<(WindowUpload, usize)>,
    loaded_window: [Option<(PosterKey, u64)>; LEGACY_SLOTS],
    keys: [PosterKey; LEGACY_SLOTS],
    tick: Option<u64>,
}

impl CatalogClips {
    pub fn open(device: &wgpu::Device, folder: PathBuf) -> Option<Self> {
        let mail = Arc::new((
            Mutex::new(Mailbox {
                stopped: false,
                keys: [PosterKey::EMPTY; ROWS],
                tick: 0,
                defer_new: false,
                pending_upload: None,
                uploading: false,
                recycled: None,
                slots: [(PosterKey::EMPTY, 0); LEGACY_SLOTS],
            }),
            Condvar::new(),
        ));
        let worker = mail.clone();
        std::thread::Builder::new()
            .name("ika-catalog-stream".into())
            .spawn(move || stream(folder, worker))
            .ok()?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Catalog 60 FPS compressed frames"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: LEGACY_SLOTS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bc3RgbaUnorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let windows = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Catalog legacy .ikc GPU window cache"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: (LEGACY_SLOTS * WINDOW) as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bc3RgbaUnorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Some(Self {
            texture,
            view,
            windows,
            mail,
            in_flight: None,
            loaded_window: [None; LEGACY_SLOTS],
            keys: [PosterKey::EMPTY; LEGACY_SLOTS],
            tick: None,
        })
    }

    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        keys: &[PosterKey; ROWS],
        tick: u64,
        defer_new: bool,
    ) -> bool {
        let (lock, wake) = &*self.mail;
        let (pending, slots) = {
            let Ok(mut state) = lock.try_lock() else {
                return false;
            };
            let settled = state.defer_new && !defer_new;
            let keys_changed = state.keys != *keys;
            state.defer_new = defer_new;
            if keys_changed {
                state.keys = *keys;
            }
            let tick_changed = state.tick != tick;
            state.tick = tick;
            let pending = if self.in_flight.is_none() {
                state.pending_upload.take()
            } else {
                None
            };
            if pending.is_some() {
                state.uploading = true;
            }
            let slots = state.slots;
            if keys_changed || settled || (tick_changed && state.keys != [PosterKey::EMPTY; ROWS]) {
                wake.notify_one();
            }
            (pending, slots)
        };
        if let Some(u) = pending {
            self.in_flight = Some((u, 0));
        }
        let mut uploaded_new = false;
        if let Some((u, next_layer)) = self.in_flight.take() {
            let slot = usize::from(u.slot);
            if keys.contains(&u.key) && slot < LEGACY_SLOTS {
                let count = UPLOAD_CHUNK.min(WINDOW - next_layer);
                let start = next_layer * BYTES;
                let end = (next_layer + count) * BYTES;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.windows,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: (slot * WINDOW + next_layer) as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &u.data[start..end],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(WIDTH * 4),
                        rows_per_image: Some(HEIGHT / 4),
                    },
                    wgpu::Extent3d {
                        width: WIDTH,
                        height: HEIGHT,
                        depth_or_array_layers: count as u32,
                    },
                );
                uploaded_new = true;
                let done = next_layer + count;
                if done < WINDOW {
                    self.in_flight = Some((u, done));
                } else {
                    self.loaded_window[slot] = Some((u.key, u.window));
                    let mut state = lock.lock().unwrap();
                    state.uploading = false;
                    if keys.iter().any(|&k| k != PosterKey::EMPTY) {
                        state.recycled = Some(u.data);
                    }
                    wake.notify_one();
                }
            } else {
                let mut state = lock.lock().unwrap();
                state.uploading = false;
                if keys.iter().any(|&k| k != PosterKey::EMPTY) {
                    state.recycled = Some(u.data);
                }
                wake.notify_one();
            }
        }
        if !uploaded_new && self.tick == Some(tick) {
            return false;
        }
        let mut encoder: Option<wgpu::CommandEncoder> = None;
        let mut next_keys = [PosterKey::EMPTY; LEGACY_SLOTS];
        for (slot, &(key, start_tick)) in slots.iter().enumerate() {
            if key == PosterKey::EMPTY || !keys.contains(&key) {
                continue;
            }
            let Some((loaded_key, loaded_win)) = self.loaded_window[slot] else {
                continue;
            };
            if loaded_key != key {
                continue;
            }
            next_keys[slot] = key;
            let frame = tick.saturating_sub(start_tick) % FRAMES;
            let window = frame / WINDOW as u64;
            if window != loaded_win {
                // Keep showing the last frame of the loaded window until the next window arrives.
                continue;
            }
            let in_window = (frame % WINDOW as u64) as u32;
            let enc = encoder.get_or_insert_with(|| {
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Catalog legacy .ikc GPU frame copy"),
                })
            });
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.windows,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: (slot * WINDOW) as u32 + in_window,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: slot as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: WIDTH,
                    height: HEIGHT,
                    depth_or_array_layers: 1,
                },
            );
        }
        if let Some(enc) = encoder {
            queue.submit([enc.finish()]);
            self.tick = Some(tick);
        }
        self.keys = next_keys;
        uploaded_new
    }

    pub fn layer(&self, key: PosterKey) -> Option<u32> {
        if key == PosterKey::EMPTY {
            return None;
        }
        self.keys
            .iter()
            .position(|&candidate| candidate == key)
            .map(|i| i as u32)
    }

    pub fn frame(&self) -> Option<u64> {
        self.tick
    }
}

impl Drop for CatalogClips {
    fn drop(&mut self) {
        let (lock, wake) = &*self.mail;
        lock.lock().unwrap().stopped = true;
        wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use windows::Win32::Storage::Compression::{CloseCompressor, Compress, CreateCompressor};

    /// Same layout as `pack_clip` in `bridge/catalog.py`. Frame N is filled with N.
    fn write_clip(file: &mut impl Write) -> io::Result<Vec<usize>> {
        let mut handle = Default::default();
        unsafe { CreateCompressor(COMPRESS_ALGORITHM_XPRESS, None, &mut handle) }
            .map_err(io::Error::other)?;
        let (mut sizes, mut body) = (Vec::new(), Vec::new());
        for window in 0..WINDOWS {
            let mut raw = vec![0u8; WINDOW_BYTES];
            for i in 0..WINDOW {
                let value = (window * WINDOW + i) as u8;
                let previous = if i == 0 { 0 } else { value.wrapping_sub(1) };
                raw[i * BYTES..(i + 1) * BYTES].fill(value ^ previous);
            }
            let mut packed = vec![0u8; WINDOW_BYTES + 4096];
            let mut size = 0;
            unsafe {
                Compress(
                    handle,
                    Some(raw.as_ptr().cast()),
                    raw.len(),
                    Some(packed.as_mut_ptr().cast()),
                    packed.len(),
                    &mut size,
                )
            }
            .map_err(io::Error::other)?;
            sizes.push(size);
            body.extend_from_slice(&packed[..size]);
        }
        unsafe {
            let _ = CloseCompressor(handle);
        }
        file.write_all(MAGIC)?;
        for field in [WIDTH, HEIGHT, FRAMES as u32, WINDOW as u32] {
            file.write_all(&field.to_le_bytes())?;
        }
        for &size in &sizes {
            file.write_all(&(size as u32).to_le_bytes())?;
        }
        file.write_all(&body)?;
        Ok(sizes)
    }

    #[test]
    fn reopened_clip_reuses_exact_frames_without_reading_the_file() -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let sizes = write_clip(&mut file)?;
        file.flush()?;
        let holder = ClipCache::default();
        let mut cache = holder.0.lock().unwrap();
        let xpress = Xpress::new()?;
        let mut frame = vec![0; BYTES];
        let key = PosterKey::EMPTY;
        Clip::new().read(1, key, file.path(), &mut cache, &xpress, &mut frame)?;
        assert!(frame.iter().all(|&byte| byte == 1));
        assert_eq!(cache.read_bytes, sizes[0] as u64);
        Clip::new().read(130, key, file.path(), &mut cache, &xpress, &mut frame)?;
        assert!(frame.iter().all(|&byte| byte == 130));
        assert_eq!(cache.read_bytes, (sizes[0] + sizes[10]) as u64);
        let path = file.path().to_path_buf();
        file.close()?;
        Clip::new().read(10, key, &path, &mut cache, &xpress, &mut frame)?;
        assert!(frame.iter().all(|&byte| byte == 10));
        assert_eq!(cache.read_bytes, (sizes[0] + sizes[10]) as u64);
        assert_eq!(cache.ram_hits, 1);
        Ok(())
    }

    #[test]
    fn truncated_clip_is_rejected() -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        write_clip(&mut file)?;
        file.flush()?;
        let len = file.as_file().metadata()?.len();
        file.as_file().set_len(len - 1)?;
        assert!(open_clip(file.path()).is_err());
        Ok(())
    }

    #[test]
    fn full_pool_keeps_windows_that_are_still_looping() {
        let key = |i| (PosterKey::EMPTY, i);
        let start = Instant::now();
        let mut pool = WindowPool::new(2);
        pool.insert(key(0), Box::new([0]), start);
        pool.insert(key(1), Box::new([1]), start);
        pool.insert(key(2), Box::new([2]), start + Duration::from_secs(1));
        assert!(pool.get(key(0), start).is_some());
        assert!(pool.get(key(2), start).is_none());
        let later = start + LOOP + Duration::from_secs(1);
        pool.insert(key(2), Box::new([2]), later);
        assert!(pool.get(key(2), later).is_some());
        assert_eq!(pool.bytes, 2);
    }

    #[test]
    fn cache_clear_releases_all_retained_windows() {
        let cache = ClipCache::default();
        let now = Instant::now();
        {
            let mut store = cache.0.lock().unwrap();
            store.opening.insert((PosterKey::EMPTY, 0), vec![1u8; 64].into_boxed_slice(), now);
            store.loops.insert((PosterKey::EMPTY, 10), vec![2u8; 64].into_boxed_slice(), now);
            assert_eq!(store.opening.bytes + store.loops.bytes, 128);
        }
        cache.clear();
        let store = cache.0.lock().unwrap();
        assert_eq!(store.opening.bytes, 0);
        assert_eq!(store.loops.bytes, 0);
        assert!(store.opening.entries.is_empty());
        assert!(store.loops.entries.is_empty());
    }
}
