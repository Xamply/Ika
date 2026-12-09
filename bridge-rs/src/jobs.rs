//! Catalog jobs of `bridge/catalog.py`: online pages (Steam Workshop and
//! MotionBGs), poster thumbnails, H.264 catalog clips, downloads and imports.
//! They run on bridge threads instead of a `python catalog.py job` process.
use crate::{
    catalog::{self, clean, is_image, is_video, poster_key, unicode_title, Media, AGENT, CLIP_EXT, CLIP_FPS, CLIP_FRAMES, CLIP_SIZE, FAN_CACHE_LIMIT, FAN_PREVIEWS, FAN_SIZE, LOOPS, POSTERS, POSTER_SIZE},
    fsx::{self, atomic, entries, ext, key, TempDir},
    win, Cancel,
};
use image::{imageops::FilterType, DynamicImage, GenericImageView, Rgb, RgbImage, Rgba, RgbaImage};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Seek, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const MOTION: [&str; 10] = ["minecraft", "anime", "nature", "cyberpunk", "space", "pixel-art", "fantasy", "gaming", "relaxing", "sunset"];
const STEAM: [&str; 10] = ["", "minecraft", "Anime", "Landscape", "Pixel art", "Cyberpunk", "Relaxing", "Fantasy", "Sci-Fi", "Game"];
const SORTS: [&str; 4] = ["toprated", "trend", "totaluniquesubscribers", "mostrecent"];
const CLIP_X264: &str = "keyint=600:min-keyint=600:scenecut=0:ref=1:bframes=0";
const IDLE_PRIORITY_CLASS: u32 = 0x40;

pub type JobResult = Result<Value, String>;

// ───────────────────────────── network ─────────────────────────────

/// `catalog.remote`: HTTPS only, through curl.exe like the Python bridge.
pub fn remote(url: &str, target: &Path, seconds: u64, max_size: u64, cancel: Option<&Cancel>) -> bool {
    let mut command = win::hidden("curl.exe");
    command
        .args(["-fsSL", "--compressed", "--proto", "=https", "--proto-redir", "=https", "--max-time"])
        .arg(seconds.to_string())
        .arg("--max-filesize")
        .arg(max_size.to_string())
        .args(["-A", AGENT, "-o"])
        .arg(target)
        .args(["--", url])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else { return false };
    let limit = Instant::now() + Duration::from_secs(seconds + 2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && !cancel.is_some_and(Cancel::is_set),
            Ok(None) => {}
            Err(_) => return false,
        }
        let cancelled = match cancel {
            Some(c) => c.wait(Duration::from_millis(50)),
            None => {
                std::thread::sleep(Duration::from_millis(50));
                false
            }
        };
        if cancelled || Instant::now() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
    }
}

/// Lowercase host of an https URL without credentials.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    Some(authority.split(':').next()?.to_ascii_lowercase())
}

const STEAM_HOSTS: [&str; 3] = ["images.steamusercontent.com", "steamuserimages-a.akamaihd.net", "cdn.steamusercontent.com"];

pub fn online_preview(row: &Map<String, Value>, folder: &Path, cancel: &Cancel) -> Option<PathBuf> {
    static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-A-Za-z0-9_]+$").unwrap());
    if let Some(slug) = row.get("slug").and_then(Value::as_str) {
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default();
        if !SLUG.is_match(slug) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let url = format!("https://motionbgs.com/media/{id}/{slug}.960x540.mp4");
        let file = folder.join("preview.mp4");
        if remote(&url, &file, 8, 12_000_000, Some(cancel)) {
            let mut head = [0u8; 12];
            if fs::File::open(&file).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[4..8] == b"ftyp" {
                return Some(file);
            }
        }
        return None;
    }
    let url = row.get("image").and_then(Value::as_str).unwrap_or_default();
    let host = host_of(url)?;
    if !STEAM_HOSTS.contains(&host.as_str()) {
        return None;
    }
    let file = folder.join("preview.gif");
    if remote(url, &file, 5, 4_000_000, Some(cancel)) && animated_frames(&file).is_some_and(|n| n > 1) {
        return Some(file);
    }
    None
}

// ───────────────────────────── online pages ─────────────────────────────

type Page = (Vec<Value>, bool, String);

fn steam_page(body: &str) -> Result<Page, String> {
    static SSR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script[^>]+id="valve-ssr-data"[^>]*>(.*?)</script>"#).unwrap());
    if let Some(caps) = SSR.captures(body) {
        let outer: Value = serde_json::from_str(&caps[1]).map_err(|e| e.to_string())?;
        let query_data: Value =
            serde_json::from_str(outer["renderContext"]["queryData"].as_str().unwrap_or("{}")).map_err(|e| e.to_string())?;
        for query in query_data["queries"].as_array().into_iter().flatten() {
            let Some(mut data) = query["state"].get("data") else { continue };
            if !data.is_object() {
                continue;
            }
            data = data.get("data").unwrap_or(data);
            if data.get("current_page").is_none() || data.get("results").is_none() {
                continue;
            }
            let mut rows = Vec::new();
            for item in data["results"].as_array().into_iter().flatten().take(30) {
                let id = catalog::py_str(&item["publishedfileid"]);
                if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let tags: Vec<String> =
                    item["tags"].as_array().into_iter().flatten().map(|t| t.get("tag").map(catalog::py_str).unwrap_or_default()).collect();
                let size = item.get("file_size").map(catalog::py_str).unwrap_or_default();
                let size = if !size.is_empty() && size.bytes().all(|b| b.is_ascii_digit()) {
                    json!(size.parse::<u64>().unwrap_or(0))
                } else {
                    Value::Null
                };
                rows.push(json!({
                    "id": id, "name": clean(&catalog::py_str(&item["title"])),
                    "image": item.get("preview_url").cloned().unwrap_or(json!("")),
                    "tags": tags, "size_bytes": size,
                    "url": format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"),
                }));
            }
            let current = data["current_page"].as_i64().unwrap_or(0);
            let total = data.get("total_pages").and_then(Value::as_i64).unwrap_or(0);
            return Ok((rows, current < total, String::new()));
        }
    }
    static OLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<a\s+href="https://steamcommunity\.com/sharedfiles/filedetails/\?id=(\d+)"[^>]*>\s*<img\s+src="([^"]+)"\s+alt="([^"]+)""#).unwrap()
    });
    let rows: Vec<Value> = OLD
        .captures_iter(body)
        .take(30)
        .map(|c| {
            json!({
                "id": &c[1], "image": catalog::unescape(&c[2]), "name": clean(&c[3]), "tags": [],
                "url": format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", &c[1]),
            })
        })
        .collect();
    if !rows.is_empty() {
        return Ok((rows, body.contains("pagingNext"), String::new()));
    }
    Err("Steam no entregó resultados".into())
}

fn motion_page(body: &str) -> Result<Page, String> {
    static CARD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?si)<a\s+title="[^"]+"\s+href=["']?(/[-\w]+)["']?\s*>(.*?)</a>"#).unwrap());
    static PIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/i/c/364x205/media/(\d+)/([-\w]+)(?:\.(\d+x\d+))?\.jpg").unwrap());
    static TTL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<span class=["']?ttl["']?>(.*?)</span>"#).unwrap());
    static K4: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"class=frm>\s*4K\b").unwrap());
    static NEXT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<link href=["']?https://motionbgs\.com/tag:([-\w]+)/\d+/["']?\s+rel=["']?next"#).unwrap());
    let mut rows = Vec::new();
    for caps in CARD.captures_iter(body).take(120) {
        let (link, card) = (&caps[1], &caps[2]);
        let (Some(pic), Some(title)) = (PIC.captures(card), TTL.captures(card)) else { continue };
        let res = pic.get(3).map(|m| m.as_str());
        let hd = pic[0].replace("/364x205/", "/546x308/");
        let image = format!("https://motionbgs.com{}", if card.contains(&hd) { hd.as_str() } else { &pic[0] });
        rows.push(json!({
            "id": &pic[1], "name": clean(&title[1]), "image": image, "slug": &pic[2],
            "url": format!("https://motionbgs.com{link}"),
            "resolution": if res == Some("3840x2160") || K4.is_match(card) { "4K" } else { "1080p" },
        }));
    }
    let next = NEXT.captures(body).map(|c| c[1].to_string());
    if rows.is_empty() && !body.contains("No Results Found") && !body.contains("No wallpapers found") {
        return Err("MotionBGs no entregó resultados".into());
    }
    let more = !rows.is_empty() && next.is_some();
    Ok((rows, more, next.unwrap_or_default()))
}

fn urlencode(pairs: &[(&str, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v))).collect::<Vec<_>>().join("&")
}

/// `urllib.parse.quote_plus`.
pub fn quote_plus(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn online(req: &Value) -> JobResult {
    let q = req["q"].as_str().unwrap_or_default().trim().to_string();
    let page = req["page"].as_i64().unwrap_or(1).clamp(1, 1000);
    let tag = req["tag"].as_i64().unwrap_or(0).clamp(0, 9) as usize;
    let steam = req["source"] == "steam";
    let (url, ttl) = if steam {
        let sort = req["sort"].as_i64().unwrap_or(0).clamp(0, 3) as usize;
        let mut args = vec![
            ("appid", "431960".to_string()),
            ("section", "readytouseitems".to_string()),
            ("browsesort", SORTS[sort].to_string()),
            ("p", page.to_string()),
            ("numperpage", "30".to_string()),
            ("l", "english".to_string()),
        ];
        if !q.is_empty() {
            args.push(("searchtext", q.clone()));
        }
        if !STEAM[tag].is_empty() {
            args.push(("requiredtags[]", STEAM[tag].to_string()));
        }
        (format!("https://steamcommunity.com/workshop/browse/?{}", urlencode(&args)), 300)
    } else {
        static CAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-a-z0-9_]+$").unwrap());
        let mut cat = if page > 1 && !q.is_empty() { req["next_tag"].as_str().unwrap_or_default().to_string() } else { MOTION[tag].to_string() };
        if !CAT.is_match(&cat) {
            cat = MOTION[tag].to_string();
        }
        let url = if page == 1 && !q.is_empty() {
            format!("https://motionbgs.com/search?{}", urlencode(&[("q", q.clone())]))
        } else {
            format!("https://motionbgs.com/tag:{cat}/{}", if page > 1 { format!("{page}/") } else { String::new() })
        };
        (url, 43_200)
    };
    let parse = |body: &str| if steam { steam_page(body) } else { motion_page(body) };
    let done = |r: Page| json!({"rows": r.0, "more": r.1, "next_tag": r.2});
    let cache = fsx::cache().join("pages");
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let path = cache.join(format!("{}.html", key(&url)));
    if path.is_file() && fsx::age(&path).is_some_and(|age| age < Duration::from_secs(ttl)) {
        return parse(&fs::read_to_string(&path).unwrap_or_default()).map(done);
    }
    let temp = TempDir::in_temp("ika-page-").map_err(|e| e.to_string())?;
    let scratch = temp.path().join("page");
    if remote(&url, &scratch, 14, 4_000_000, None) {
        let body = String::from_utf8_lossy(&fs::read(&scratch).unwrap_or_default()).into_owned();
        match parse(&body) {
            Ok(result) => {
                let _ = atomic(&path, body.as_bytes());
                prune(&cache, 64);
                return Ok(done(result));
            }
            Err(error) if !path.is_file() => return Err(error),
            Err(_) => {}
        }
    }
    if path.is_file() {
        return parse(&fs::read_to_string(&path).unwrap_or_default()).map(done);
    }
    Err("No se pudo conectar con el catálogo".into())
}

pub fn prune(folder: &Path, limit: usize) {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries(folder)
        .into_iter()
        .filter(|p| p.is_file() && ext(p) != ".part")
        .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(limit) {
        let _ = fs::remove_file(path);
    }
}

// ───────────────────────────── images ─────────────────────────────

pub fn open_image(path: &Path, max_pixels: u64) -> Result<DynamicImage, String> {
    let reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if u64::from(w) * u64::from(h) > max_pixels {
        return Err("Poster too large".into());
    }
    let image = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    Ok(apply_exif(image, path))
}

/// `ImageOps.exif_transpose` for JPEG orientation tags.
fn apply_exif(image: DynamicImage, path: &Path) -> DynamicImage {
    let Ok(bytes) = fs::read(path) else { return image };
    match exif_orientation(&bytes).unwrap_or(1) {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate270().fliph(),
        8 => image.rotate270(),
        _ => image,
    }
}

fn exif_orientation(data: &[u8]) -> Option<u16> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if marker == 0xE1 && data.get(i + 4..i + 10)? == b"Exif\0\0" {
            let tiff = data.get(i + 10..(i + 2 + len).min(data.len()))?;
            let le = tiff.get(..2)? == b"II";
            let rd16 = |o: usize| tiff.get(o..o + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
            let rd32 = |o: usize| {
                tiff.get(o..o + 4).map(|b| if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
            };
            let ifd = rd32(4)? as usize;
            for n in 0..rd16(ifd)? as usize {
                let entry = ifd + 2 + n * 12;
                if rd16(entry)? == 0x0112 {
                    return rd16(entry + 8);
                }
            }
            return None;
        }
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// `ImageOps.fit(image, size, LANCZOS)`: center crop to the aspect, then resize.
pub fn fit(image: &DynamicImage, (w, h): (u32, u32)) -> RgbImage {
    let (iw, ih) = image.dimensions();
    let target = w as f64 / h as f64;
    let (cw, ch) = if iw as f64 / ih as f64 > target {
        (((ih as f64) * target).round().clamp(1.0, iw as f64) as u32, ih)
    } else {
        (iw, ((iw as f64) / target).round().clamp(1.0, ih as f64) as u32)
    };
    image.crop_imm((iw - cw) / 2, (ih - ch) / 2, cw, ch).resize_exact(w, h, FilterType::Lanczos3).to_rgb8()
}

/// Number of frames (capped at 2) of an animated GIF, WebP or APNG.
pub fn animated_frames(path: &Path) -> Option<usize> {
    use image::AnimationDecoder;
    let format = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.format()?;
    let reader = std::io::BufReader::new(fs::File::open(path).ok()?);
    Some(match format {
        image::ImageFormat::Gif => image::codecs::gif::GifDecoder::new(reader).ok()?.into_frames().take(2).count(),
        image::ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(reader).ok()?;
            if decoder.has_animation() { decoder.into_frames().take(2).count() } else { 1 }
        }
        image::ImageFormat::Png => {
            let decoder = image::codecs::png::PngDecoder::new(reader).ok()?;
            if decoder.is_apng().ok()? { decoder.apng().ok()?.into_frames().take(2).count() } else { 1 }
        }
        _ => 1,
    })
}

fn animation(path: &Path) -> Result<Option<Vec<image::Frame>>, String> {
    use image::AnimationDecoder;
    let s = |e: image::ImageError| e.to_string();
    let format = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?.format();
    let reader = std::io::BufReader::new(fs::File::open(path).map_err(|e| e.to_string())?);
    Ok(Some(match format {
        Some(image::ImageFormat::Gif) => image::codecs::gif::GifDecoder::new(reader).map_err(s)?.into_frames().collect_frames().map_err(s)?,
        Some(image::ImageFormat::WebP) => {
            let decoder = image::codecs::webp::WebPDecoder::new(reader).map_err(s)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            decoder.into_frames().collect_frames().map_err(s)?
        }
        Some(image::ImageFormat::Png) => {
            let decoder = image::codecs::png::PngDecoder::new(reader).map_err(s)?;
            if !decoder.is_apng().map_err(s)? {
                return Ok(None);
            }
            decoder.apng().map_err(s)?.into_frames().collect_frames().map_err(s)?
        }
        _ => return Ok(None),
    }))
}

static FRAME_LOCK: Mutex<()> = Mutex::new(());

fn video_frame(path: &Path, frame: &Path) -> Result<PathBuf, String> {
    let _guard = FRAME_LOCK.lock();
    let (w, h) = POSTER_SIZE;
    let ffmpeg = fsx::which("ffmpeg").ok_or("Frame unavailable")?;
    let mut child = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-protocol_whitelist", "file", "-threads", "1", "-ss", "0.3", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-filter_threads", "1", "-vf"])
        .arg(format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h},setsar=1"))
        .args(["-threads", "1"])
        .arg(frame)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(win::CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
        .spawn()
        .map_err(|e| e.to_string())?;
    if !win::wait_child(&mut child, Duration::from_secs(8)) {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Frame unavailable".into());
    }
    match child.wait() {
        Ok(status) if status.success() => Ok(frame.to_path_buf()),
        _ => Err("Frame unavailable".into()),
    }
}

fn font_for(name: &str) -> Option<ab_glyph::FontVec> {
    let root = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("Fonts");
    let face = if name.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) {
        "YuGothB.ttc"
    } else if name.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c)) {
        "malgunbd.ttf"
    } else if name.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
        "msyhbd.ttc"
    } else {
        "seguisb.ttf"
    };
    ab_glyph::FontVec::try_from_vec_and_index(fs::read(root.join(face)).ok()?, 0).ok()
}

/// PIL `truetype(face, 26)` is 26 px per em; ab_glyph scales by ascent - descent.
fn scale_for(font: &ab_glyph::FontVec) -> ab_glyph::PxScale {
    use ab_glyph::Font;
    let em = font.units_per_em().unwrap_or(1000.0);
    let height = font.height_unscaled();
    ab_glyph::PxScale::from(26.0 * height / em)
}

fn text_width(font: &ab_glyph::FontVec, text: &str) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    let scaled = font.as_scaled(scale_for(font));
    let mut width = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, id);
        }
        width += scaled.h_advance(id);
        prev = Some(id);
    }
    width
}

/// Draws TEXT centered on (cx, cy) (PIL anchor "mm") into a coverage layer.
fn draw_text(buf: &mut image::GrayImage, font: &ab_glyph::FontVec, text: &str, cx: f32, cy: f32) {
    use ab_glyph::{point, Font, ScaleFont};
    let scale = scale_for(font);
    let scaled = font.as_scaled(scale);
    let mut x = cx - text_width(font, text) / 2.0;
    let baseline = cy + (scaled.ascent() + scaled.descent()) / 2.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(p) = prev {
            x += scaled.kern(p, id);
        }
        if let Some(outline) = font.outline_glyph(id.with_scale_and_position(scale, point(x, baseline))) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, cov| {
                let (px, py) = (bounds.min.x as i32 + gx as i32, bounds.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as u32) < buf.width() && (py as u32) < buf.height() {
                    let p = buf.get_pixel_mut(px as u32, py as u32);
                    p.0[0] = p.0[0].max((cov.clamp(0.0, 1.0) * 255.0) as u8);
                }
            });
        }
        x += scaled.h_advance(id);
        prev = Some(id);
    }
}

fn blit_white(canvas: &mut RgbImage, layer: &image::GrayImage, top: u32) {
    for (x, y, p) in layer.enumerate_pixels() {
        if top + y < canvas.height() && p.0[0] > 0 {
            let a = p.0[0] as u16;
            let dst = canvas.get_pixel_mut(x, top + y);
            for c in 0..3 {
                dst.0[c] = ((dst.0[c] as u16 * (255 - a) + 255 * a) / 255) as u8;
            }
        }
    }
}

/// The title strip under posters whose name is not Latin-1 (src/wallpapers.rs
/// shows it instead of drawing CJK text itself).
fn paint_title(canvas: &mut RgbImage, name: &str) {
    let (width, height) = POSTER_SIZE;
    let Some(font) = font_for(name) else { return };
    let limit = (width - 40) as f32;
    if text_width(&font, name) <= limit {
        let mut layer = image::GrayImage::new(width, 40);
        draw_text(&mut layer, &font, name, width as f32 / 2.0, 20.0);
        blit_white(canvas, &layer, height);
        return;
    }
    let chars: Vec<char> = name.chars().collect();
    let prefix = |n: usize| chars[..n].iter().collect::<String>();
    let mut cut = (1..=chars.len()).find(|&i| text_width(&font, &prefix(i)) > limit).unwrap_or(chars.len()) - 1;
    // rfind(' ', cut // 2, cut + 1)
    if let Some(space) = (cut / 2..=cut.min(chars.len() - 1)).rev().find(|&i| chars[i] == ' ')
        && space > 0
    {
        cut = space;
    }
    let first = prefix(cut).trim_end().to_string();
    let mut second: String = chars[cut..].iter().collect::<String>().trim_start().to_string();
    if text_width(&font, &second) > limit {
        while !second.is_empty() && text_width(&font, &format!("{}…", second.trim_end())) > limit {
            second.pop();
        }
        second = format!("{}…", second.trim_end());
    }
    for (i, label) in [first, second].iter().enumerate() {
        let mut line = image::GrayImage::new(width, 32);
        draw_text(&mut line, &font, label, width as f32 / 2.0, 16.0);
        let squashed = image::imageops::resize(&line, width, 20, FilterType::Lanczos3);
        blit_white(canvas, &squashed, height + 20 * i as u32);
    }
    for y in height..height + 8 {
        for x in 0..8 {
            canvas.put_pixel(x, y, Rgb([255, 255, 255]));
        }
    }
}

/// Replaces `imw`/`imh` query parameters with `imw=WIDTH`.
fn with_width(url: &str, width: u32) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut params: Vec<String> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .filter(|p| {
            let k = p.split('=').next().unwrap_or_default();
            k != "imw" && k != "imh"
        })
        .map(str::to_string)
        .collect();
    params.push(format!("imw={width}"));
    format!("{base}?{}", params.join("&"))
}

/// One thumbnail: (poster id, source path or URL, wallpaper name, video path).
pub type Thumb = (String, String, String, String);

fn make_thumb(target: &Path, (id, source, name, video): &Thumb) {
    let dst = target.join(format!("{id}.png"));
    if dst.is_file() {
        return;
    }
    let (width, height) = POSTER_SIZE;
    let mut canvas = RgbImage::from_pixel(width, height + 40, Rgb([0, 0, 0]));
    for y in 0..height {
        for x in 0..width {
            canvas.put_pixel(x, y, Rgb([18, 14, 37]));
        }
    }
    let painted = (|| -> Result<(), String> {
        if source.is_empty() {
            return Ok(());
        }
        let tmp = TempDir::in_temp("ika-thumb-").map_err(|e| e.to_string())?;
        let mut path = PathBuf::from(source);
        if source.starts_with("https://") {
            let host = host_of(source).ok_or("Unknown poster host")?;
            if host != "motionbgs.com" && !STEAM_HOSTS.contains(&host.as_str()) {
                return Err("Unknown poster host".into());
            }
            path = tmp.path().join("thumb");
            let url = if host != "motionbgs.com" { with_width(source, 640) } else { source.clone() };
            if !(remote(&url, &path, 6, 6_000_000, None) || (url != *source && remote(source, &path, 4, 6_000_000, None))) {
                return Err("Poster unavailable".into());
            }
        } else if is_video(&path) {
            path = video_frame(&path, &tmp.path().join("frame.png"))?;
        }
        let mut image = open_image(&path, 32_000_000)?;
        if !video.is_empty()
            && (image.width() < width || image.height() < height)
            && let Ok(frame) = video_frame(Path::new(video), &tmp.path().join("frame.png"))
            && let Ok(better) = open_image(&frame, 32_000_000)
        {
            image = better;
        }
        image::imageops::replace(&mut canvas, &fit(&image, POSTER_SIZE), 0, 0);
        Ok(())
    })();
    if painted.is_err() && !source.is_empty() && !unicode_title(name) {
        return;
    }
    if unicode_title(name) {
        paint_title(&mut canvas, name);
    }
    let rgba = RgbaImage::from_fn(canvas.width(), canvas.height(), |x, y| {
        let p = canvas.get_pixel(x, y).0;
        Rgba([p[0], p[1], p[2], 255])
    });
    let mut encoded = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut encoded,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    if image::ImageEncoder::write_image(encoder, rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8).is_ok() {
        let _ = atomic(&dst, &encoded);
    }
}

/// `catalog.thumbs`: 464x320 poster plus a 40 px title strip, four at a time.
pub fn thumbs(paths: &[Thumb]) {
    let target = fsx::cache().join(POSTERS);
    let _ = fs::create_dir_all(&target);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = paths.get(i) else { break };
                make_thumb(&target, item);
            });
        }
    });
    prune(&target, 256);
}

/// One fan preview entry: (fan_preview key, candidate source paths).
pub type FanMedia = (String, Vec<String>);

/// Encodes a fast `.ikfn` fan preview: 12-byte header (`IKFN`, LE width/height, camera) + quality-92 JPEG.
pub fn write_fan_preview(dst: &Path, image: &RgbImage, scene_camera: u8) -> Result<(), String> {
    let (width, height) = FAN_SIZE;
    let (iw, ih) = image.dimensions();
    let scaled;
    let fitted = if iw <= width && ih <= height {
        image
    } else {
        let scale = (width as f64 / iw as f64).min(height as f64 / ih as f64);
        let nw = ((iw as f64 * scale).round() as u32).max(1);
        let nh = ((ih as f64 * scale).round() as u32).max(1);
        scaled = image::imageops::resize(image, nw, nh, FilterType::Lanczos3);
        &scaled
    };
    let (nw, nh) = fitted.dimensions();
    let mut encoded = Vec::with_capacity(256 * 1024);
    encoded.extend_from_slice(&[
        b'I',
        b'K',
        b'F',
        b'N',
        (nw & 0xff) as u8,
        (nw >> 8) as u8,
        (nh & 0xff) as u8,
        (nh >> 8) as u8,
        scene_camera,
        0,
        0,
        0,
    ]);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 92);
    encoder
        .encode(fitted.as_raw(), nw, nh, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    atomic(dst, &encoded).map_err(|e| e.to_string())
}

fn fan_video_frame(path: &Path, frame: &Path) -> Result<PathBuf, String> {
    let (width, height) = FAN_SIZE;
    let ffmpeg = fsx::which("ffmpeg").ok_or("ffmpeg unavailable")?;
    let vf = format!("scale='min(iw,{width})':'min(ih,{height})':force_original_aspect_ratio=decrease:flags=lanczos");
    for seek in [&["-ss", "4"][..], &["-ss", "0.3"][..], &[][..]] {
        let _ = fs::remove_file(frame);
        let mut command = std::process::Command::new(&ffmpeg);
        command
            .args(["-nostdin", "-loglevel", "error", "-y", "-protocol_whitelist", "file", "-threads", "1"])
            .args(seek)
            .arg("-i")
            .arg(path)
            .args(["-frames:v", "1", "-filter_threads", "1", "-vf", &vf, "-an", "-threads", "1"])
            .arg(frame)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(win::CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS);
        let Ok(mut child) = command.spawn() else {
            continue;
        };
        if !win::wait_child(&mut child, Duration::from_secs(8)) {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        }
        let _ = child.wait();
        if fs::metadata(frame).is_ok_and(|m| m.len() > 0) {
            return Ok(frame.to_path_buf());
        }
    }
    Err("Frame unavailable".into())
}

fn make_fan_preview(target: &Path, (key, sources): &FanMedia) {
    let dst = target.join(format!("{key}.ikfn"));
    if dst.is_file() || target.join(format!("{key}.png")).is_file() {
        return;
    }
    let Ok(tmp) = TempDir::in_temp("ika-fan-") else {
        return;
    };
    let frame = tmp.path().join("frame.png");
    let mut image = None;
    for source in sources {
        let path = PathBuf::from(source);
        let read_path = if is_video(&path) {
            match fan_video_frame(&path, &frame) {
                Ok(p) => p,
                Err(_) => continue,
            }
        } else {
            path
        };
        if let Ok(decoded) = open_image(&read_path, 32_000_000) {
            image = Some(decoded.to_rgb8());
            break;
        }
    }
    if let Some(image) = image {
        let _ = write_fan_preview(&dst, &image, 0);
    }
}

/// `catalog.fan_previews`: static `.ikfn` fan previews for MP4s and images, four at a time.
pub fn fan_previews(paths: &[FanMedia]) {
    let target = fsx::cache().join(FAN_PREVIEWS);
    let _ = fs::create_dir_all(&target);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = paths.get(i) else { break };
                make_fan_preview(&target, item);
            });
        }
    });
    prune(&target, FAN_CACHE_LIMIT);
}

/// Migrates existing `fan-previews-v3/*.png` captures to `.ikfn` so they aren't re-rendered.
pub fn migrate_fan_pngs() {
    let target = fsx::cache().join(FAN_PREVIEWS);
    let pngs: Vec<PathBuf> = entries(&target).into_iter().filter(|p| ext(p) == ".png").collect();
    if pngs.is_empty() {
        return;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(src) = pngs.get(i) else { break };
                let dst = src.with_extension("ikfn");
                if dst.is_file() {
                    let _ = fs::remove_file(src);
                    continue;
                }
                let Ok(img) = image::open(src).map(|im| im.to_rgba8()) else { continue };
                let (iw, ih) = img.dimensions();
                if iw != FAN_SIZE.0 || ih != FAN_SIZE.1 + 1 {
                    continue;
                }
                let meta = img.get_pixel(0, FAN_SIZE.1).0;
                let w = u16::from_le_bytes([meta[0], meta[1]]) as u32;
                let h = u16::from_le_bytes([meta[2], meta[3]]) as u32;
                let cam = img.get_pixel(1, FAN_SIZE.1).0[0];
                if w == 0 || w > FAN_SIZE.0 || h == 0 || h > FAN_SIZE.1 {
                    continue;
                }
                let rgb = RgbImage::from_fn(w, h, |x, y| {
                    let p = img.get_pixel(x, y).0;
                    Rgb([p[0], p[1], p[2]])
                });
                if write_fan_preview(&dst, &rgb, cam).is_ok() {
                    let _ = fs::remove_file(src);
                }
            });
        }
    });
}

// ───────────────────────────── clips ─────────────────────────────

/// An H.264 clip written by `encode_clip` (renamed into place only when whole).
pub fn clip_ready(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else { return false };
    let mut head = [0u8; 5];
    if file.read_exact(&mut head).is_err() {
        return false;
    }
    head[..4] == [0, 0, 0, 1] && matches!(head[4] & 31, 7 | 9) && file.metadata().is_ok_and(|m| m.len() > 1024)
}

pub fn legacy_clip(target: &Path, key: &str) -> bool {
    catalog::LEGACY_EXTS.iter().any(|e| target.join(format!("{key}{e}")).is_file())
}

pub fn drop_legacy(target: &Path, key: &str) {
    for e in catalog::LEGACY_EXTS {
        let _ = fs::remove_file(target.join(format!("{key}{e}")));
    }
}

/// `catalog.prune_clips`: library clips stay; others share a 6 GiB budget.
pub fn prune_clips(target: &Path, local: &HashSet<String>, preferred: &[String], free_bytes: Option<u64>) -> HashSet<String> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{24}\.(?:h264|ikc|hapq|still)$").unwrap());
    let mut files = Vec::new();
    for path in entries(target) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if !NAME.is_match(name) {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        if catalog::LEGACY_EXTS.contains(&ext(&path).as_str()) && target.join(format!("{stem}{CLIP_EXT}")).is_file() {
            let _ = fs::remove_file(&path);
            continue;
        }
        if local.contains(&stem) {
            continue;
        }
        if let Ok(meta) = fs::metadata(&path) {
            files.push((meta.modified().ok(), meta.len(), path, stem));
        }
    }
    let mut budget = catalog::CLIP_EXTRA_CACHE_BYTES;
    if let Some(free) = free_bytes {
        let total: u64 = files.iter().map(|f| f.1).sum();
        budget = budget.min((total + free).saturating_sub(catalog::CLIP_FREE_BYTES));
    }
    files.sort_by(|a, b| (preferred.contains(&b.3), b.0).cmp(&(preferred.contains(&a.3), a.0)));
    let mut total = 0;
    let mut removed = HashSet::new();
    for (i, (_, size, path, stem)) in files.into_iter().enumerate() {
        if total + size > budget || i >= 256 {
            if fs::remove_file(&path).is_ok() {
                removed.insert(stem);
            }
        } else {
            total += size;
        }
    }
    removed
}

/// `catalog.image_clip`: an animated image as 10 s of raw RGB at 60 fps.
fn image_clip(input: &Path, raw: &Path, cancel: &Cancel) -> Result<bool, String> {
    let Some(frames) = animation(input)? else { return Ok(false) };
    if frames.len() < 2 {
        return Ok(false);
    }
    let (w, h) = frames[0].buffer().dimensions();
    if u64::from(w) * u64::from(h) > 16_000_000 {
        return Ok(false);
    }
    let mut file = std::io::BufWriter::new(fs::File::create(raw).map_err(|e| e.to_string())?);
    let (mut elapsed, mut tick) = (0.0f64, 0u32);
    loop {
        for frame in &frames {
            if cancel.is_set() {
                return Ok(false);
            }
            let (num, den) = frame.delay().numer_denom_ms();
            let ms = if num == 0 { 1000.0 / CLIP_FPS as f64 } else { num as f64 / den as f64 };
            elapsed += ms.max(10.0);
            let end = CLIP_FRAMES.min((elapsed * CLIP_FPS as f64 / 1000.0).round() as u32);
            if end > tick {
                let pixels = fit(&DynamicImage::ImageRgba8(frame.buffer().clone()), CLIP_SIZE);
                for _ in tick..end {
                    file.write_all(pixels.as_raw()).map_err(|e| e.to_string())?;
                }
                tick = end;
            }
            if tick == CLIP_FRAMES {
                file.flush().map_err(|e| e.to_string())?;
                return Ok(true);
            }
        }
    }
}

/// `catalog.encode_clip`: H.264 Annex B the GPU decodes in src/catalog_video.rs.
pub fn encode_clip(id: &str, source: &Path, folder: &Path, cancel: &Cancel, raw: bool) -> Result<bool, String> {
    if cancel.is_set() {
        return Ok(false);
    }
    let ffmpeg = fsx::which("ffmpeg").ok_or("FFmpeg no está disponible")?;
    let (width, height) = CLIP_SIZE;
    let mut raw = raw;
    let mut source = source.to_path_buf();
    let threads = if !raw && is_video(&source) { "2" } else { "1" };
    let mut args: Vec<String> = ["-nostdin", "-loglevel", "error", "-y", "-protocol_whitelist", "file,pipe", "-threads", threads].map(String::from).to_vec();
    if !raw && !is_video(&source) {
        let path = folder.join("image.rgb");
        if !image_clip(&source, &path, cancel)? {
            return Ok(false);
        }
        source = path;
        raw = true;
    }
    if raw {
        args.extend(["-f", "rawvideo", "-pixel_format", "rgb24", "-video_size"].map(String::from));
        args.push(format!("{width}x{height}"));
        args.push("-framerate".into());
        args.push(CLIP_FPS.to_string());
    } else {
        args.extend(["-stream_loop", "-1"].map(String::from));
    }
    args.push("-i".into());
    args.push(fsx::path_str(&source));
    args.extend(["-map", "0:v:0", "-an", "-sn", "-dn", "-filter_threads", "1", "-vf"].map(String::from));
    let color = "out_color_matrix=bt709:out_range=tv";
    args.push(if raw {
        format!("scale={color}")
    } else {
        format!("fps={CLIP_FPS}:start_time=0,scale={width}:{height}:force_original_aspect_ratio=increase:flags=lanczos:{color},crop={width}:{height},setsar=1")
    });
    let target = fsx::cache().join(LOOPS);
    fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let tmp = tempfile::Builder::new()
        .prefix(&format!("{id}-"))
        .suffix(".part")
        .tempfile_in(&target)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    args.extend(
        [
            "-frames:v", &CLIP_FRAMES.to_string(), "-pix_fmt", "yuv420p", "-threads", "2", "-c:v", "libx264", "-preset", "medium",
            "-crf", "26", "-x264-params", CLIP_X264, "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            "-color_range", "tv", "-f", "h264",
        ]
        .map(String::from),
    );
    args.push(fsx::path_str(&tmp));
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = std::process::Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors.try_clone().map_err(|e| e.to_string())?)
        .creation_flags(win::CREATE_NO_WINDOW | win::BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()
        .map_err(|e| e.to_string())?;
    let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let until = Instant::now() + Duration::from_secs(if raw { 45 } else { 90 });
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            if cancel.is_set() {
                return Ok(false);
            }
            if !status.success() {
                let _ = errors.seek(std::io::SeekFrom::Start(0));
                let mut buf = vec![0u8; 500];
                let n = errors.read(&mut buf).unwrap_or(0);
                let detail = String::from_utf8_lossy(&buf[..n]).trim().replace('\n', " ");
                return Err(format!("FFmpeg ({}): {}", status.code().unwrap_or(-1), if detail.is_empty() { name } else { detail }));
            }
            break;
        }
        if cancel.wait(Duration::from_millis(80)) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("FFmpeg tardó demasiado: {name}"));
        }
    }
    if !clip_ready(&tmp) {
        return Err(format!("Clip incompleto para {name}"));
    }
    tmp.persist(target.join(format!("{id}{CLIP_EXT}"))).map_err(|e| e.error.to_string())?;
    Ok(true)
}

// ───────────────────────────── import / download ─────────────────────────────

/// `catalog.import_file`: the Windows file picker in a PowerShell helper.
pub fn import_file() -> JobResult {
    let script = "Add-Type -AssemblyName System.Windows.Forms; \
        $d=New-Object System.Windows.Forms.OpenFileDialog; \
        $d.Title=\"Agregar fondo\"; $d.Filter=\"Fondos|*.mp4;*.webm;*.m4v;*.mov;*.wmv;*.mkv;*.avi;*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp;*.avif;*.tif;*.tiff\"; \
        if ($d.ShowDialog() -eq \"OK\") { [Console]::OutputEncoding=[Text.Encoding]::UTF8; [Console]::Write($d.FileName) }";
    let output = win::hidden("powershell.exe").args(["-NoProfile", "-STA", "-Command", script]).output().map_err(|e| e.to_string())?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() {
        return Ok(json!({"path": null}));
    }
    let item = Media::from_path(Path::new(&path), "imported")?;
    let folder = fsx::downloads().join("imported");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut dst = folder.join(item.path.file_name().unwrap_or_default());
    if fsx::resolve_lossy(&dst) != item.path {
        let stem = item.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let suffix = item.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mut n = 1;
        loop {
            match fs::OpenOptions::new().write(true).create_new(true).open(&dst) {
                Ok(mut out) => {
                    if let Err(error) = fs::File::open(&item.path).and_then(|mut src| std::io::copy(&mut src, &mut out)) {
                        drop(out);
                        let _ = fs::remove_file(&dst);
                        return Err(error.to_string());
                    }
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && n < 10000 => {
                    dst = folder.join(format!("{stem} ({n}){suffix}"));
                    n += 1;
                }
                Err(_) => return Err("No se pudo elegir un nombre libre".into()),
            }
        }
    }
    Ok(json!({"path": fsx::path_str(&dst)}))
}

fn mp4_head(path: &Path) -> bool {
    let mut head = [0u8; 12];
    fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[4..8] == b"ftyp"
}

/// `catalog.download`: a MotionBGs video at the best size it has.
pub fn download(row: &Map<String, Value>) -> JobResult {
    static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-a-zA-Z0-9_]+$").unwrap());
    let slug = row.get("slug").and_then(Value::as_str).unwrap_or_default();
    let id = row.get("id").and_then(Value::as_str).unwrap_or_default();
    if !SLUG.is_match(slug) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Fondo inválido".into());
    }
    let downloads = fsx::downloads();
    fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
    let mut sizes = vec![("3840x2160", "4k"), ("2560x1440", "1440p"), ("1920x1080", "1080p")];
    if row.get("resolution").and_then(Value::as_str) != Some("4K") {
        sizes.remove(0);
    }
    for (res, label) in sizes {
        let dst = downloads.join(format!("{slug}_{label}.mp4"));
        if dst.is_file() {
            return Ok(json!({"path": fsx::path_str(&dst)}));
        }
        let tmp = TempDir::new("ika-download-", &downloads).map_err(|e| e.to_string())?;
        let part = tmp.path().join("wallpaper.mp4");
        let url = format!("https://motionbgs.com/media/{id}/{slug}.{res}.mp4");
        if remote(&url, &part, 90, 1_500_000_000, None) {
            if !mp4_head(&part) {
                continue;
            }
            if !dst.exists() {
                let _ = fs::rename(&part, &dst);
            }
            let preview = downloads.join(format!("{slug}.jpg"));
            if !preview.is_file() {
                let poster = tmp.path().join("poster.jpg");
                if let Some(image) = row.get("image").and_then(Value::as_str)
                    && remote(image, &poster, 5, 4_000_000, None)
                {
                    let _ = fs::rename(&poster, &preview);
                }
            }
            return Ok(json!({"path": fsx::path_str(&dst)}));
        }
    }
    Err("No se pudo descargar el video".into())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len() + 0
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `catalog.import_url`: a direct HTTPS link to a video or image.
pub fn import_url(url: &str) -> JobResult {
    let bad = || "Usa un enlace HTTPS directo a un video o imagen".to_string();
    let host = host_of(url).ok_or_else(bad)?;
    if host.is_empty() {
        return Err(bad());
    }
    let after = &url["https://".len()..];
    let path_part = after.find('/').map_or("", |i| &after[i..]);
    let path_part = path_part.split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(path_part);
    let file = PathBuf::from(decoded.rsplit('/').next().unwrap_or_default());
    if !(is_image(&file) || is_video(&file)) {
        return Err(bad());
    }
    static UNSAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w.-]+").unwrap());
    let stem_raw = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let stem: String = UNSAFE.replace_all(&stem_raw, "-").trim_matches(|c| c == '.' || c == '-').chars().take(80).collect();
    let stem = if stem.is_empty() { "Fondo".to_string() } else { stem };
    let suffix = ext(&file);
    let folder = fsx::downloads().join("imported");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let dst = folder.join(format!("{stem}-{}{suffix}", &key(url)[..8]));
    if dst.is_file() {
        return Ok(json!({"path": fsx::path_str(&dst)}));
    }
    let tmp = TempDir::new("ika-download-", &folder).map_err(|e| e.to_string())?;
    let part = tmp.path().join(dst.file_name().unwrap());
    if !remote(url, &part, 90, 1_500_000_000, None) || fs::metadata(&part).map_or(true, |m| m.len() == 0) {
        return Err("No se pudo descargar el archivo".into());
    }
    if !dst.exists() {
        let _ = fs::rename(&part, &dst);
    }
    Ok(json!({"path": fsx::path_str(&dst)}))
}

/// Poster key of an online row (`CatalogJobs.finish`).
pub fn online_poster(row: &Map<String, Value>) -> String {
    let name = row.get("name").and_then(Value::as_str).unwrap_or_default();
    let image = row.get("image").and_then(Value::as_str).unwrap_or_default();
    if !image.is_empty() || unicode_title(name) { poster_key(name, &[fsx::Py::S(image)]) } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_plus_matches_python() {
        assert_eq!(quote_plus("a b&c/ñ"), "a+b%26c%2F%C3%B1");
        assert_eq!(urlencode(&[("requiredtags[]", "Pixel art".into())]), "requiredtags%5B%5D=Pixel+art");
    }

    #[test]
    fn imw_rewrite() {
        assert_eq!(with_width("https://x/y?imw=5&a=1", 640), "https://x/y?a=1&imw=640");
    }

    #[test]
    fn fan_preview_metadata_row() {
        let dir = TempDir::in_temp("ika-fan-test-").unwrap();
        let dst = dir.path().join("preview.ikfn");
        let src = RgbImage::from_pixel(800, 600, Rgb([10, 20, 30]));
        write_fan_preview(&dst, &src, 2).unwrap();
        let bytes = fs::read(&dst).unwrap();
        assert_eq!(&bytes[..4], b"IKFN");
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 800);
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 600);
        assert_eq!(bytes[8], 2);
        let img = image::load_from_memory_with_format(&bytes[12..], image::ImageFormat::Jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (800, 600));
    }
}
