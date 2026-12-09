//! `bridge/wallfx.py`: maps for the "contagio" wallpaper transition and the
//! ember color of each wallpaper. Same files as the Python version
//! (`%LOCALAPPDATA%\IkaNative\wallfx`), read by src/main.rs through `fx-N.json`.
//! Runs on one background-priority thread of the bridge.
use crate::{fsx, win};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

const GW: usize = 480;
const GH: usize = 270;
pub const POOL: usize = 12;
const THUMB: u32 = 256;
const DEFAULT_EMBER: [f64; 3] = [1.0, 0.62, 0.32];

fn root() -> PathBuf {
    fsx::local_app_data().join("IkaNative").join("wallfx")
}
fn pool_dir() -> PathBuf {
    root().join("spread-v1")
}
fn palette_dir() -> PathBuf {
    root().join("palette-v1")
}

pub fn pool_paths(k: usize) -> (PathBuf, PathBuf) {
    let dir = pool_dir();
    (dir.join(format!("spread-{k}.png")), dir.join(format!("spread-{k}-liso.png")))
}

// ───────────────────────────── images ─────────────────────────────

fn xpress(packed: &[u8], size: usize) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Storage::Compression::{CloseDecompressor, CreateDecompressor, Decompress, COMPRESS_ALGORITHM_XPRESS};
    let mut handle = std::ptr::null_mut();
    if unsafe { CreateDecompressor(COMPRESS_ALGORITHM_XPRESS, std::ptr::null(), &mut handle) } == 0 {
        return Err("CreateDecompressor".into());
    }
    let mut out = vec![0u8; size];
    let mut done = 0usize;
    let ok = unsafe { Decompress(handle, packed.as_ptr().cast(), packed.len(), out.as_mut_ptr().cast(), size, &mut done) };
    unsafe { CloseDecompressor(handle) };
    if ok == 0 {
        return Err("Decompress".into());
    }
    if done != size {
        return Err("fotograma incompleto".into());
    }
    Ok(out)
}

/// RGB thumbnail (at most 256 px) of an image or a `.ikf` first frame
/// (src/frame_cache.rs format: IKF1, width, height, DXGI format, payload).
pub fn load_rgb(path: &Path) -> Result<image::RgbImage, String> {
    if fsx::ext(path) != ".ikf" {
        let image = image::open(path).map_err(|e| e.to_string())?.to_rgb8();
        let (w, h) = image.dimensions();
        let scale = (THUMB as f64 / w as f64).min(THUMB as f64 / h as f64).min(1.0);
        let (tw, th) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
        return Ok(image::imageops::resize(&image, tw, th, image::imageops::FilterType::Triangle));
    }
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 20 {
        return Err("fotograma .ikf inválido".into());
    }
    let field = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
    let (width, height, fmt, payload) = (field(4), field(8), field(12), field(16));
    let size = width * height * 4;
    if &data[..4] != b"IKF1" || !(1..=8192).contains(&width) || !(1..=8192).contains(&height) || !(fmt == 28 || fmt == 87)
        || payload == 0 || payload > size || data.len() != 20 + payload
    {
        return Err("fotograma .ikf inválido".into());
    }
    if payload != size {
        let out = xpress(&data[20..], size)?;
        drop(data);
        return Ok(downsample_ikf(&out, width, height, fmt == 87));
    }
    Ok(downsample_ikf(&data[20..], width, height, fmt == 87))
}

/// RGB image of an image or `.ikf` first frame, scaled down to fit `limit`
/// without upscaling or cropping (matching PIL `thumbnail`).
pub fn load_rgb_limit(path: &Path, limit: (u32, u32)) -> Result<image::RgbImage, String> {
    let image = if fsx::ext(path) != ".ikf" {
        image::open(path).map_err(|e| e.to_string())?.to_rgb8()
    } else {
        let data = fs::read(path).map_err(|e| e.to_string())?;
        if data.len() < 20 {
            return Err("fotograma .ikf inválido".into());
        }
        let field = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let (width, height, fmt, payload) = (field(4), field(8), field(12), field(16));
        let size = width * height * 4;
        if &data[..4] != b"IKF1"
            || !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || !(fmt == 28 || fmt == 87)
            || payload == 0
            || payload > size
            || data.len() != 20 + payload
        {
            return Err("fotograma .ikf inválido".into());
        }
        let decompressed;
        let pixels = if payload != size {
            decompressed = xpress(&data[20..], size)?;
            &decompressed[..]
        } else {
            &data[20..]
        };
        let bgra = fmt == 87;
        let mut rgb = Vec::with_capacity(width * height * 3);
        for px in pixels.chunks_exact(4) {
            if bgra {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            } else {
                rgb.extend_from_slice(&[px[0], px[1], px[2]]);
            }
        }
        image::RgbImage::from_raw(width as u32, height as u32, rgb)
            .ok_or_else(|| "fotograma .ikf inválido".to_string())?
    };
    let (w, h) = image.dimensions();
    if w <= limit.0 && h <= limit.1 {
        return Ok(image);
    }
    let scale = (limit.0 as f64 / w as f64).min(limit.1 as f64 / h as f64);
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    Ok(image::imageops::resize(&image, tw, th, image::imageops::FilterType::Lanczos3))
}

fn downsample_ikf(pixels: &[u8], width: usize, height: usize, bgra: bool) -> image::RgbImage {
    let scale = (THUMB as f64 / width as f64).min(THUMB as f64 / height as f64).min(1.0);
    let tw = ((width as f64 * scale).round() as u32).max(1);
    let th = ((height as f64 * scale).round() as u32).max(1);
    image::RgbImage::from_fn(tw, th, |tx, ty| {
        let sx0 = ((tx as usize * width) / tw as usize).min(width - 1);
        let sy0 = ((ty as usize * height) / th as usize).min(height - 1);
        let sx1 = (((tx as usize * 2 + 1) * width) / (tw as usize * 2)).min(width - 1);
        let sy1 = (((ty as usize * 2 + 1) * height) / (th as usize * 2)).min(height - 1);
        let mut sum = [0u32; 3];
        for &(sx, sy) in &[(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)] {
            let i = (sy * width + sx) * 4;
            if bgra {
                sum[0] += pixels[i + 2] as u32;
                sum[1] += pixels[i + 1] as u32;
                sum[2] += pixels[i] as u32;
            } else {
                sum[0] += pixels[i] as u32;
                sum[1] += pixels[i + 1] as u32;
                sum[2] += pixels[i + 2] as u32;
            }
        }
        image::Rgb([(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8])
    })
}

/// Median-cut quantization to at most N colors (PIL `quantize(8, MEDIANCUT)`).
fn median_cut(pixels: &[[u8; 3]], n: usize) -> Vec<[f64; 3]> {
    let mut boxes: Vec<Vec<[u8; 3]>> = vec![pixels.to_vec()];
    while boxes.len() < n {
        let Some((index, channel)) = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .map(|(i, b)| {
                let range = |c: usize| b.iter().map(|p| p[c]).max().unwrap() - b.iter().map(|p| p[c]).min().unwrap();
                let (c, r) = (0..3).map(|c| (c, range(c))).max_by_key(|&(_, r)| r).unwrap();
                (i, c, r as usize * b.len())
            })
            .max_by_key(|&(_, _, score)| score)
            .map(|(i, c, _)| (i, c))
        else {
            break;
        };
        let mut b = boxes.swap_remove(index);
        b.sort_by_key(|p| p[channel]);
        let upper = b.split_off(b.len() / 2);
        boxes.push(b);
        boxes.push(upper);
    }
    boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let mut sum = [0f64; 3];
            for p in b {
                for c in 0..3 {
                    sum[c] += p[c] as f64;
                }
            }
            sum.map(|s| s / b.len() as f64 / 255.0)
        })
        .collect()
}

fn rgb_to_hls(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let l = (minc + maxc) / 2.0;
    if minc == maxc {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 { (maxc - minc) / (maxc + minc) } else { (maxc - minc) / (2.0 - maxc - minc) };
    let (rc, gc, bc) = ((maxc - r) / (maxc - minc), (maxc - g) / (maxc - minc), (maxc - b) / (maxc - minc));
    let h = if r == maxc { bc - gc } else if g == maxc { 2.0 + rc - bc } else { 4.0 + gc - rc };
    ((h / 6.0).rem_euclid(1.0), l, s)
}

fn hls_to_rgb(h: f64, l: f64, s: f64) -> [f64; 3] {
    if s == 0.0 {
        return [l, l, l];
    }
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let m1 = 2.0 * l - m2;
    let v = |hue: f64| {
        let hue = hue.rem_euclid(1.0);
        if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        }
    };
    [v(h + 1.0 / 3.0), v(h), v(h - 1.0 / 3.0)]
}

/// The most vivid color of IM, lightened so the front glows (`wallfx.palette`).
pub fn palette(image: &image::RgbImage) -> [f64; 3] {
    let small = image::imageops::resize(image, 96, 54, image::imageops::FilterType::Nearest);
    let pixels: Vec<[u8; 3]> = small.pixels().map(|p| p.0).collect();
    let mut colors = median_cut(&pixels, 8);
    if colors.is_empty() {
        colors.push(DEFAULT_EMBER);
    }
    let chroma = |c: &[f64; 3]| {
        let (_, l, s) = rgb_to_hls(c[0], c[1], c[2]);
        s * (1.0 - (2.0 * l - 1.0).abs())
    };
    let best = colors.iter().max_by(|a, b| chroma(a).partial_cmp(&chroma(b)).unwrap_or(Ordering::Equal)).unwrap();
    let (h, l, s) = rgb_to_hls(best[0], best[1], best[2]);
    hls_to_rgb(h, l.clamp(0.62, 0.82), s.max(0.55)).map(|v| (v * 10_000.0).round() / 10_000.0)
}

fn save_png(path: &Path, rgb: &[u8], w: usize, h: usize) -> Result<(), String> {
    let tmp = path.with_file_name(format!("{}.{}.tmp.png", path.file_name().unwrap().to_string_lossy(), std::process::id()));
    let mut encoded = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(&mut encoded, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Adaptive);
    image::ImageEncoder::write_image(encoder, rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
    fs::write(&tmp, encoded).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

// ───────────────────────────── contagion ─────────────────────────────

fn value_noise(rng: &mut StdRng, w: usize, h: usize, scale: f64) -> Vec<f64> {
    let (lw, lh) = ((w as f64 / scale) as usize + 3, (h as f64 / scale) as usize + 3);
    let lat: Vec<f64> = (0..lw * lh).map(|_| rng.r#gen::<f64>()).collect();
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        let ys = y as f64 / scale;
        let (iy, fy) = (ys as usize, smooth(ys - ys.floor()));
        for x in 0..w {
            let xs = x as f64 / scale;
            let (ix, fx) = (xs as usize, smooth(xs - xs.floor()));
            let at = |yy: usize, xx: usize| lat[yy * lw + xx];
            let top = at(iy, ix) * (1.0 - fx) + at(iy, ix + 1) * fx;
            let bot = at(iy + 1, ix) * (1.0 - fx) + at(iy + 1, ix + 1) * fx;
            out[y * w + x] = top * (1.0 - fy) + bot * fy;
        }
    }
    out
}

fn blur(a: &[f64], w: usize, h: usize, sigma: f64) -> Vec<f64> {
    let r = (3.0 * sigma) as isize + 1;
    let mut k: Vec<f64> = (-r..=r).map(|x| (-(x * x) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= total);
    let clamp = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
    let mut tmp = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            tmp[y * w + x] = (-r..=r).map(|d| k[(d + r) as usize] * a[y * w + clamp(x as isize + d, w)]).sum();
        }
    }
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            out[y * w + x] = (-r..=r).map(|d| k[(d + r) as usize] * tmp[clamp(y as isize + d, h) * w + x]).sum();
        }
    }
    out
}

#[derive(PartialEq)]
struct Node(f64, usize);
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.partial_cmp(&self.0).unwrap_or(Ordering::Equal).then_with(|| other.1.cmp(&self.1))
    }
}

/// Dijkstra over the noise field: when the new wallpaper reaches each cell.
fn arrival(cost: &[f64], seeds: &[(usize, f64)], w: usize, h: usize) -> Vec<f64> {
    const STEPS: [(isize, isize, f64); 8] =
        [(-1, 0, 1.0), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0), (-1, -1, 1.4142), (1, -1, 1.4142), (-1, 1, 1.4142), (1, 1, 1.4142)];
    let mut arrival = vec![f64::INFINITY; w * h];
    let mut heap = BinaryHeap::new();
    for &(i, t0) in seeds {
        arrival[i] = t0;
        heap.push(Node(t0, i));
    }
    while let Some(Node(t, i)) = heap.pop() {
        if t != arrival[i] {
            continue;
        }
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        for (dx, dy, d) in STEPS {
            let (nx, ny) = (x + dx, y + dy);
            if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                let j = ny as usize * w + nx as usize;
                let cand = t + (cost[i] + cost[j]) * 0.5 * d;
                if cand < arrival[j] {
                    arrival[j] = cand;
                    heap.push(Node(cand, j));
                }
            }
        }
    }
    arrival
}

/// Rank 0..1: the covered AREA grows at a constant rate.
fn ranked(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].partial_cmp(&values[b]).unwrap_or(Ordering::Equal));
    let mut rank = vec![0.0; values.len()];
    let denom = (values.len() - 1).max(1) as f64;
    for (r, i) in order.into_iter().enumerate() {
        rank[i] = r as f64 / denom;
    }
    rank
}

pub fn contagion_map(seed: u64) -> Vec<f64> {
    let (w, h) = (GW, GH);
    let mut rng = StdRng::seed_from_u64(seed);
    let s1 = rng.gen_range(18.0..65.0);
    let n1 = value_noise(&mut rng, w, h, s1);
    let s2 = rng.gen_range(7.0..20.0);
    let n2 = value_noise(&mut rng, w, h, s2);
    let s3 = rng.gen_range(2.0..6.0);
    let n3 = value_noise(&mut rng, w, h, s3);
    let sharp = rng.gen_range(5.0..9.0);
    let grain = rng.gen_range(0.15..0.65);
    let cost: Vec<f64> = (0..w * h)
        .map(|i| {
            let n = 0.52 * n1[i] + 0.30 * n2[i] + 0.18 * n3[i];
            0.12 + (sharp * (n - 0.5)).exp() + grain * rng.r#gen::<f64>()
        })
        .collect();
    let count = rng.gen_range(6..13);
    let seeds: Vec<(usize, f64)> = (0..count)
        .map(|_| {
            let x = (rng.gen_range(0.06..0.94) * w as f64) as usize;
            let y = (rng.gen_range(0.08..0.92) * h as f64) as usize;
            (y * w + x, rng.gen_range(0.0..((w * h) as f64).sqrt() * 0.12))
        })
        .collect();
    ranked(&arrival(&cost, &seeds, w, h))
}

/// Cell map (R high, G low) and its smooth twin (G high, B low).
pub fn write_contagion(k: usize) -> Result<(), String> {
    fs::create_dir_all(pool_dir()).map_err(|e| e.to_string())?;
    let (field, smooth) = pool_paths(k);
    let a = contagion_map(rand::thread_rng().gen_range(0..1u64 << 30));
    let mut rgb = vec![0u8; GW * GH * 3];
    for (i, v) in a.iter().enumerate() {
        let q = (v * 65535.0 + 0.5) as u32 as u16;
        rgb[i * 3] = (q >> 8) as u8;
        rgb[i * 3 + 1] = (q & 255) as u8;
    }
    let soft = blur(&a, GW, GH, 2.5);
    let mut rgb16 = vec![0u8; GW * GH * 3];
    for (i, v) in soft.iter().enumerate() {
        let q = (v * 65535.0 + 0.5).clamp(0.0, 65535.0) as u16;
        rgb16[i * 3 + 1] = (q >> 8) as u8;
        rgb16[i * 3 + 2] = (q & 255) as u8;
    }
    save_png(&smooth, &rgb16, GW, GH)?;
    save_png(&field, &rgb, GW, GH)
}

// ───────────────────────────── palette per wallpaper ─────────────────────────────

/// sha1(realpath|size|mtime_ns)[:20], the Python cache name.
pub fn source_key(src: &Path) -> Option<String> {
    let meta = fs::metadata(src).ok()?;
    let real = fsx::path_str(&fsx::resolve_lossy(src));
    let mtime = fsx::mtime_ns(src)?;
    let digest = Sha1::digest(format!("{real}|{}|{mtime}", meta.len()).as_bytes());
    Some(digest.iter().take(10).map(|b| format!("{b:02x}")).collect())
}

fn palette_path(key: &str) -> PathBuf {
    palette_dir().join(format!("{key}.json"))
}

pub fn process(src: &Path) -> Result<(), String> {
    let path = palette_path(&source_key(src).ok_or("sin archivo")?);
    if path.is_file() {
        return Ok(());
    }
    fs::create_dir_all(palette_dir()).map_err(|e| e.to_string())?;
    let ember = palette(&load_rgb(src)?);
    let tmp = path.with_file_name(format!("{}.{}.tmp", path.file_name().unwrap().to_string_lossy(), std::process::id()));
    fs::write(&tmp, json!({"src": fsx::path_str(src), "ember": ember}).to_string()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// (plan, k): the plan the viewer reads and the pool map it uses, or (None, None).
pub fn choose(src: Option<&Path>) -> (Option<Value>, Option<usize>) {
    let mut ember = json!(DEFAULT_EMBER);
    if let Some(src) = src
        && let Some(key) = source_key(src)
        && let Some(data) = fsx::read_json(&palette_path(&key))
        && let Some(found) = data.get("ember")
    {
        ember = found.clone();
    }
    let ready: Vec<usize> = (0..POOL).filter(|&k| {
        let (a, b) = pool_paths(k);
        a.is_file() && b.is_file()
    }).collect();
    let Some(&k) = ready.choose(&mut rand::thread_rng()) else { return (None, None) };
    let (field, smooth) = pool_paths(k);
    (Some(json!({"kind": "contagio", "field": fsx::path_str(&field), "line": fsx::path_str(&smooth), "ember": ember})), Some(k))
}

pub fn run_task(task: &str) -> Result<(), String> {
    if task == "pool" {
        for k in 0..POOL {
            let (a, b) = pool_paths(k);
            if !(a.is_file() && b.is_file()) {
                write_contagion(k)?;
            }
        }
        Ok(())
    } else if let Some(k) = task.strip_prefix("renew ") {
        write_contagion(k.trim().parse::<usize>().map_err(|e| e.to_string())? % POOL)
    } else if !task.is_empty() {
        process(Path::new(task))
    } else {
        Ok(())
    }
}

// ───────────────────────────── service ─────────────────────────────

#[derive(Default)]
struct Queue {
    tasks: VecDeque<String>,
    later: Vec<(Instant, String)>,
    running: bool,
    busy: bool,
    finished: bool,
    closed: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The `wallfx.Service` queue: urgent work (the wallpaper under the cursor)
/// first and delayed renewals, spawning lazily and exiting after 3 s idle.
pub struct Service {
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

impl Service {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self {
            queue: Arc::new((Mutex::new(Queue::default()), Condvar::new())),
        })
    }

    pub fn is_busy(&self) -> bool {
        let q = self.queue.0.lock().unwrap();
        q.busy || !q.tasks.is_empty()
    }

    pub fn take_finished(&self) -> bool {
        let mut q = self.queue.0.lock().unwrap();
        std::mem::take(&mut q.finished)
    }

    pub fn put(&self, task: impl Into<String>, urgent: bool, delay: f64) {
        let task = task.into();
        let (lock, cond) = &*self.queue;
        let mut q = lock.lock().unwrap();
        if q.closed {
            return;
        }
        if delay > 0.0 {
            q.later.push((Instant::now() + Duration::from_secs_f64(delay), task));
        } else {
            q.tasks.retain(|t| *t != task);
            if urgent { q.tasks.push_front(task) } else { q.tasks.push_back(task) }
        }
        if !q.running {
            let prev = q.thread.take();
            q.running = true;
            let shared = self.queue.clone();
            drop(q);
            if let Some(h) = prev {
                let _ = h.join();
            }
            let handle = std::thread::Builder::new()
                .name("wallfx".into())
                .spawn(move || {
                    win::background_thread();
                    while let Some(task) = next(&shared) {
                        if let Err(error) = run_task(&task) {
                            eprintln!("wallfx: {task}: {error}");
                        }
                    }
                })
                .ok();
            let mut g = lock.lock().unwrap();
            if g.running {
                g.thread = handle;
            }
        } else {
            cond.notify_one();
        }
    }
}

fn next(queue: &(Mutex<Queue>, Condvar)) -> Option<String> {
    let (lock, cond) = queue;
    let mut q = lock.lock().unwrap();
    if q.busy {
        q.busy = false;
        q.finished = true;
    }
    loop {
        if q.closed {
            q.running = false;
            return None;
        }
        let now = Instant::now();
        let (due, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut q.later).into_iter().partition(|(at, _)| *at <= now);
        q.later = wait;
        for (_, task) in due {
            q.tasks.push_back(task);
        }
        if let Some(task) = q.tasks.pop_front() {
            q.busy = true;
            return Some(task);
        }
        let timeout = q.later.iter().map(|(at, _)| at.saturating_duration_since(now)).min();
        match timeout {
            Some(t) => q = cond.wait_timeout(q, t).unwrap().0,
            None => {
                let (g, res) = cond.wait_timeout(q, Duration::from_secs(3)).unwrap();
                q = g;
                if res.timed_out() && q.tasks.is_empty() && q.later.is_empty() {
                    q.running = false;
                    return None;
                }
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let (lock, cond) = &*self.queue;
        let mut q = lock.lock().unwrap();
        q.closed = true;
        cond.notify_all();
        // A map being computed finishes on its own; do not block the exit on it.
        drop(q.thread.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hls_round_trip_matches_colorsys() {
        // colorsys.rgb_to_hls(0.2, 0.4, 0.8) == (0.6111..., 0.5, 0.6)
        let (h, l, s) = rgb_to_hls(0.2, 0.4, 0.8);
        assert!((h - 0.611111).abs() < 1e-5 && (l - 0.5).abs() < 1e-9 && (s - 0.6).abs() < 1e-9);
        let back = hls_to_rgb(h, l, s);
        assert!((back[0] - 0.2).abs() < 1e-9 && (back[2] - 0.8).abs() < 1e-9);
    }

    #[test]
    fn contagion_is_a_rank() {
        let a = contagion_map(7);
        assert_eq!(a.len(), GW * GH);
        let max = a.iter().cloned().fold(0.0, f64::max);
        assert!((max - 1.0).abs() < 1e-9);
    }
}
