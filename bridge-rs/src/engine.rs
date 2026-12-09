//! Wallpaper Engine staging and the producer processes (run.py `stage_engine`,
//! `stage_scene`, `scene_has_native_parallax`, `Worker`). host.exe starts the
//! official engine with producer.dll; ika_video.dll plays videos and images in-process.
use crate::{
    catalog::{Kind, Media},
    fsx::{self, atomic, key, link_or_copy, posix},
    video_inproc::{InProcParams, InProcessVideo},
    win::{self, Event, InheritableSelf, ProcessHandle},
    BridgeError, Cancel, Viewer,
};
use serde_json::{json, Map, Value};
use std::{
    fs,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::Duration,
};

pub const DEFAULT_SCENE_FPS: u32 = 60;
pub const HIGH_REFRESH_SCENE_FPS: u32 = 120;
pub const VIDEO_PART: &str = "ika_video.dll";
const ENGINE_USER_AUDIO_KEYS: [&str; 5] = ["audioinputdevice", "audioinputvolume", "audioinputthreshold", "reloadaudio", "mediaintegration"];

pub fn transfer_arch() -> String {
    std::env::var("IKA_TRANSFER_ARCH").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "direct_alias".into())
}

pub fn has_engine(path: &Path) -> bool {
    ["wallpaper64.exe", "version.json"].iter().all(|n| path.join(n).is_file())
        && ["bin", "assets", "locale"].iter().all(|n| path.join(n).is_dir())
}

pub fn can_play(item: &Media, engine_available: bool) -> bool {
    item.playable() && (!item.uses_engine() || engine_available)
}

pub fn default_scene_fps() -> u32 {
    // GDI reports whole Hz; a 119.88 Hz mode can appear as 119 Hz.
    if win::primary_display().2 >= 119 { HIGH_REFRESH_SCENE_FPS } else { DEFAULT_SCENE_FPS }
}

fn junction(link: &Path, target: &Path) -> std::io::Result<()> {
    let status = win::hidden("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("mklink /J {}", link.display()))) }
}

/// Runs the signed, unmodified engine with disposable local settings: hard
/// links of its executables and junctions to its assets.
pub fn stage_engine(installation: &Path, stage_dir: &Path) -> std::io::Result<()> {
    for name in ["wallpaper64.exe", "version.json"] {
        link_or_copy(&installation.join(name), &stage_dir.join(name))?;
    }
    fs::create_dir(stage_dir.join("bin"))?;
    for file in fs::read_dir(installation.join("bin"))?.flatten().map(|e| e.path()) {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let ext = fsx::ext(&file);
        if file.is_file()
            && ([".dll", ".pak", ".dat", ".bin", ".json"].contains(&ext.as_str())
                || ["winrtutil64.exe", "webwallpaper64.exe", "edgewallpaper64.exe"].contains(&name.as_str()))
        {
            link_or_copy(&file, &stage_dir.join("bin").join(&name))?;
        }
    }
    for name in ["assets", "locale"] {
        junction(&stage_dir.join(name), &installation.join(name))?;
    }
    let locales = installation.join("bin").join("locales");
    if locales.exists() {
        junction(&stage_dir.join("bin").join("locales"), &locales)?;
    }
    Ok(())
}

fn login() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

fn engine_audio_prefs(stage_dir: &Path) -> Map<String, Value> {
    let Some(install) = fsx::resolve(&stage_dir.join("assets")).ok().and_then(|p| p.parent().map(Path::to_path_buf)) else {
        return Map::new();
    };
    let Some(Value::Object(data)) = fsx::read_json(&install.join("config.json")) else { return Map::new() };
    let general = |v: &Value| v.get("general").is_some_and(Value::is_object);
    let block = data.get(&login()).filter(|v| v.is_object() && general(v)).or_else(|| data.values().find(|v| v.is_object() && general(v)));
    let Some(user) = block.and_then(|b| b["general"].get("user")).and_then(Value::as_object) else { return Map::new() };
    ENGINE_USER_AUDIO_KEYS.iter().filter_map(|k| user.get(*k).map(|v| (k.to_string(), v.clone()))).collect()
}

/// Copies or links the scene into the stage and writes the engine config
/// (selected wallpaper on 16 monitors, properties, fps and playback rules).
pub fn stage_scene(item: &Media, stage_dir: &Path, index: i64, overrides: &Map<String, Value>, fps: u32) -> std::io::Result<()> {
    let scene = stage_dir.join(format!("scene-{index}"));
    if !scene.exists() {
        let source = &item.path;
        if let Some(package) = &item.package {
            fs::create_dir(&scene)?;
            fs::copy(source.join("project.json"), scene.join("project.json"))?;
            link_or_copy(package, &scene.join(package.file_name().unwrap()))?;
            let shaders = source.join("shaders").join("blobsSM40");
            if shaders.is_dir() {
                fsx::copy_tree(&shaders, &scene.join("shaders").join("blobsSM40"))?;
            }
        } else {
            junction(&scene, source)?;
        }
    }
    let project = posix(&scene.join("project.json"));
    let selected: Map<String, Value> = (0..16).map(|i| (format!("Monitor{i}"), json!({"file": project, "local": true}))).collect();
    let config = json!({"layout": 0, "profile": null, "selectedwallpapers": selected});
    let mut merged = item.preset.clone().unwrap_or_default();
    for (k, v) in overrides {
        merged.insert(k.clone(), v.clone());
    }
    let properties: Map<String, Value> = (0..16).map(|i| (format!("Monitor{i}"), Value::Object(merged.clone()))).collect();
    let mut user = Map::new();
    user.insert("reloadaudio".into(), json!(true));
    user.extend(engine_audio_prefs(stage_dir));
    for (k, v) in [
        ("hasshownwelcomedialog", json!(true)),
        ("hasshownhighprioritywarning", json!(true)),
        ("fps", json!(fps)),
        ("resolution", json!("full")),
        ("playbackmaximized", json!("run")),
        ("playbackfullscreen", json!("run")),
        ("playbackfocus", json!("run")),
        ("playbackaudio", json!("run")),
    ] {
        user.insert(k.into(), v);
    }
    let mut prop_names = vec!["project.json".to_string()];
    if let Some(package) = &item.package {
        prop_names.push(package.file_name().unwrap().to_string_lossy().into_owned());
    } else if item.uses_engine()
        && let Some(entry) = fsx::read_json(&item.path.join("project.json")).and_then(|p| p.get("file")?.as_str().map(String::from))
        && !entry.is_empty()
        && !prop_names.contains(&entry)
    {
        prop_names.push(entry);
    }
    let mut screensaver = config.clone();
    screensaver["sameaswallpaper"] = json!(true);
    let wproperties: Map<String, Value> = prop_names.iter().map(|n| (posix(&scene.join(n)), Value::Object(properties.clone()))).collect();
    let body = json!({ login(): {
        "general": {"wallpaperconfig": config, "user": user, "wallpaperconfigscreensaver": screensaver},
        "wproperties": wproperties,
    }});
    fs::write(stage_dir.join("config.json"), win::py_json(&body))
}

/// Whether the scene has the engine's own mouse parallax turned on. Reads the
/// scene entry inside `scene.pkg` (PKGV format) without unpacking it.
pub fn scene_has_native_parallax(item: &Media, overrides: Option<&Map<String, Value>>) -> bool {
    let (true, Some(package)) = (item.scene(), &item.package) else { return false };
    let project = fsx::read_json(&item.path.join("project.json")).unwrap_or(Value::Null);
    let entry_name = project.get("file").and_then(Value::as_str).unwrap_or("scene.json").to_string();
    let scene = (|| -> Option<Value> {
        let mut fp = std::io::BufReader::new(fs::File::open(package).ok()?);
        let mut u32_ = || -> Option<u32> {
            let mut b = [0u8; 4];
            fp.read_exact(&mut b).ok()?;
            Some(u32::from_le_bytes(b))
        };
        let magic_len = u32_()?;
        if magic_len > 32 {
            return None;
        }
        drop(u32_);
        let mut magic = vec![0u8; magic_len as usize];
        fp.read_exact(&mut magic).ok()?;
        if !magic.starts_with(b"PKGV") {
            return None;
        }
        let read_u32 = |fp: &mut std::io::BufReader<fs::File>| -> Option<u32> {
            let mut b = [0u8; 4];
            fp.read_exact(&mut b).ok()?;
            Some(u32::from_le_bytes(b))
        };
        let count = read_u32(&mut fp)?;
        if count > 4096 {
            return None;
        }
        let mut target = None;
        for _ in 0..count {
            let nlen = read_u32(&mut fp)?;
            if nlen > 1024 {
                return None;
            }
            let mut name = vec![0u8; nlen as usize];
            fp.read_exact(&mut name).ok()?;
            let (off, len) = (read_u32(&mut fp)?, read_u32(&mut fp)?);
            if String::from_utf8_lossy(&name) == entry_name {
                target = Some((off, len));
            }
        }
        let (off, len) = target?;
        if len > 16 * 1024 * 1024 {
            return None;
        }
        use std::io::{Seek, SeekFrom};
        fp.seek(SeekFrom::Current(off as i64)).ok()?;
        let mut data = vec![0u8; len as usize];
        fp.read_exact(&mut data).ok()?;
        serde_json::from_slice(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data)).ok()
    })();
    let Some(general) = scene.as_ref().and_then(|s| s.get("general")).filter(|g| g.is_object()) else { return false };
    let props = project.get("general").and_then(|g| g.get("properties")).cloned().unwrap_or(Value::Null);
    let resolve = |val: Option<&Value>, default: Value| -> Value {
        match val {
            Some(Value::Object(obj)) => {
                let user = obj.get("user");
                let name = match user {
                    Some(Value::Object(u)) => u.get("name").and_then(Value::as_str),
                    Some(Value::String(s)) => Some(s.as_str()),
                    _ => None,
                };
                if let Some(name) = name {
                    if let Some(v) = overrides.and_then(|o| o.get(name)) {
                        return v.clone();
                    }
                    if let Some(v) = item.preset.as_ref().and_then(|p| p.get(name)) {
                        return v.clone();
                    }
                    if let Some(v) = props.get(name).and_then(|p| p.get("value")) {
                        return v.clone();
                    }
                }
                obj.get("value").cloned().unwrap_or(default)
            }
            None | Some(Value::Null) => default,
            Some(other) => other.clone(),
        }
    };
    if !crate::catalog::truthy(&resolve(general.get("cameraparallax"), json!(false))) {
        return false;
    }
    let as_f = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    let influence = resolve(general.get("cameraparallaxmouseinfluence"), json!(1.0));
    let amount = resolve(general.get("cameraparallaxamount"), json!(0.5));
    match (as_f(&influence), as_f(&amount)) {
        (Some(i), Some(a)) => i != 0.0 && a != 0.0,
        _ => true,
    }
}

pub fn scene_settings(path: &Path) -> Map<String, Value> {
    fsx::read_json(path).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// Options of a producer launch (the keyword arguments of run.py `Worker`).
#[derive(Default)]
pub struct WorkerOptions<'a> {
    pub warm: bool,
    pub cache_frame: Option<PathBuf>,
    pub cancel: Option<&'a Cancel>,
    pub cover: Option<(f64, f64)>,
    pub max_width: Option<u32>,
    pub catalog_capture: Option<(PathBuf, PathBuf)>,
    pub scene_overrides: Option<&'a Map<String, Value>>,
    pub still_delay_ms: Option<u32>,
}

/// One producer: an isolated Wallpaper Engine (host.exe) or a video player.
/// It publishes `surface-<generation>.txt`, which the viewer attaches to.
pub struct Worker {
    pub process: Option<Child>,
    in_process: Option<InProcessVideo>,
    handle: Option<ProcessHandle>,
    pub audio: Option<Event>,
    audio_wake: Option<Event>,
    pub pid: u32,
    pub runtime: PathBuf,
    pub audio_id: String,
    pub settings: Option<Map<String, Value>>,
    pub info: PathBuf,
    pub engine: bool,
}

impl Worker {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        item: &Media,
        index: i64,
        generation: &str,
        runtime: &Path,
        folder: &Path,
        binaries: &Path,
        viewer: Option<&Viewer>,
        scene_720p: bool,
        settings_dir: &Path,
        scene_fps: u32,
        options: WorkerOptions,
    ) -> Result<Self, BridgeError> {
        let mut worker = Self {
            process: None,
            in_process: None,
            handle: None,
            audio: None,
            audio_wake: None,
            pid: 0,
            runtime: runtime.to_path_buf(),
            audio_id: generation.strip_suffix("-recovered").unwrap_or(generation).to_string(),
            settings: None,
            info: folder.join(format!("surface-{generation}.txt")),
            engine: item.uses_engine(),
        };
        match worker.launch(item, index, generation, folder, binaries, viewer, scene_720p, settings_dir, scene_fps, options) {
            Ok(()) => Ok(worker),
            Err(error) => {
                worker.close();
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &mut self,
        item: &Media,
        index: i64,
        generation: &str,
        folder: &Path,
        binaries: &Path,
        viewer: Option<&Viewer>,
        scene_720p: bool,
        settings_dir: &Path,
        scene_fps: u32,
        options: WorkerOptions,
    ) -> Result<(), BridgeError> {
        let runtime = self.runtime.clone();
        let mut env: Vec<(String, String)> = vec![
            ("IKA_TRANSFER_ARCH".into(), transfer_arch()),
            ("IKA_WE_BRIDGE_INFO".into(), fsx::path_str(&self.info)),
            ("IKA_WE_BRIDGE_LOG".into(), fsx::path_str(&folder.join(format!("dxgi-{generation}.log")))),
        ];
        let mut remove: Vec<&str> = Vec::new();
        if let Some(viewer) = viewer {
            env.push(("IKA_WE_BRIDGE_VIEWER_PID".into(), viewer.pid.to_string()));
        }
        if let Some((start, end)) = options.cover {
            env.push(("IKA_PROFILE_VIDEO_START".into(), format!("{start:.6}")));
            env.push(("IKA_PROFILE_VIDEO_END".into(), format!("{end:.6}")));
        }
        if options.warm {
            env.push(("IKA_WE_BRIDGE_PREPARE".into(), "1".into()));
        }
        if let Some(frame) = &options.cache_frame {
            env.push(("IKA_WE_BRIDGE_CACHE_FRAME".into(), fsx::path_str(frame)));
        }
        if let Some(delay_ms) = options.still_delay_ms {
            env.push(("IKA_WE_BRIDGE_STILL_DELAY_MS".into(), delay_ms.to_string()));
        }
        if let Some(cancel) = options.cancel {
            remove.extend(["IKA_WE_BRIDGE_AUDIO", "IKA_WE_BRIDGE_AUDIO_WAKE"]);
            if cancel.is_set() {
                return Err(BridgeError::Cancelled);
            }
        }
        if item.kind != Kind::Image && (options.cancel.is_none() || item.uses_engine()) {
            // SceneAudio needs a permanently disabled event to mute an isolated scene.
            let audio = Event::new(folder, &format!("audio-{}", self.audio_id), true)?;
            let wake = Event::new(folder, &format!("audio-wake-{}", self.audio_id), false)?;
            env.push(("IKA_WE_BRIDGE_AUDIO".into(), audio.name.clone()));
            env.push(("IKA_WE_BRIDGE_AUDIO_WAKE".into(), wake.name.clone()));
            self.audio = Some(audio);
            self.audio_wake = Some(wake);
        }
        let dll_path = binaries.join("ika_video.dll");
        if !item.uses_engine() && dll_path.is_file() {
            let first_frame = Event::new(folder, &format!("frame-{generation}"), false)?;
            let inproc = InProcessVideo::spawn(&dll_path, InProcParams {
                file_path: item.path.clone(),
                info_path: self.info.clone(),
                log_path: folder.join(format!("dxgi-{generation}.log")),
                frame_event_name: first_frame.name.clone(),
                cache_frame_path: options.cache_frame.clone(),
                audio_event_name: self.audio.as_ref().map(|a| a.name.clone()),
                audio_wake_name: self.audio_wake.as_ref().map(|w| w.name.clone()),
                mpv_dll_dir: binaries.to_path_buf(),
                max_width: options.max_width,
                is_image: item.kind == Kind::Image,
                warm: options.warm,
                cover: options.cover,
            })?;
            self.in_process = Some(inproc);
            let info = self.info.clone();
            let mut waited = 0u64;
            let deadline = std::time::Instant::now() + Duration::from_secs(12);
            let metadata = loop {
                if let Some(s) = fs::read_to_string(&info).ok().filter(|s| !s.is_empty()) {
                    break s;
                }
                if let Some(code) = self.in_process.as_ref().and_then(InProcessVideo::exit_code) {
                    return Err(BridgeError::msg(format!("Worker exited with code {code}")));
                }
                if let Some(v) = viewer
                    && !v.alive()
                {
                    return Err(BridgeError::msg("El visor se cerró durante la preparación"));
                }
                if options.cancel.is_some_and(Cancel::is_set) {
                    return Err(BridgeError::Cancelled);
                }
                if std::time::Instant::now() >= deadline {
                    return Err(BridgeError::msg("Tiempo de espera agotado para el trabajador"));
                }
                waited += 1;
                let slice = if waited < 10 { 0.01 } else { 0.05 };
                first_frame.wait(slice);
            };
            drop(first_frame);
            self.pid = std::process::id();
            self.handle = None;
            let tag = match item.kind {
                Kind::Video => Some("video"),
                Kind::Image => Some("image"),
                _ => None,
            };
            if let Some(tag) = tag {
                atomic(&self.info, format!("{} {tag}\n", metadata.trim_end()).as_bytes())?;
            }
            return Ok(());
        }
        let mut command: Vec<std::ffi::OsString>;
        if item.uses_engine() {
            let settings = options
                .scene_overrides
                .cloned()
                .unwrap_or_else(|| scene_settings(&settings_dir.join(format!("{}.json", key(&item.id)))));
            stage_scene(item, &runtime, index, &settings, scene_fps)?;
            self.settings = Some(settings);
            let cef = runtime.join(format!("cef-{generation}"));
            let _ = fs::create_dir(&cef);
            env.push(("IKA_WEB_CEF_DIR".into(), fsx::path_str(&cef)));
            command = vec![
                binaries.join("host.exe").into(),
                runtime.join("wallpaper64.exe").into(),
                binaries.join("producer.dll").into(),
                runtime.clone().into(),
            ];
            if let Some((pipe, ready)) = &options.catalog_capture {
                env.push(("IKA_WE_BRIDGE_CATALOG_PIPE".into(), fsx::path_str(pipe)));
                env.push(("IKA_WE_BRIDGE_CATALOG_CAPTURE".into(), fsx::path_str(ready)));
                command.push("--catalog-loop".into());
            } else if scene_720p {
                command.push("--scene-720p".into());
            }
        } else {
            let video = binaries.join(if binaries.join(VIDEO_PART).is_file() { VIDEO_PART } else { "video.exe" });
            command = vec![video.into(), item.path.clone().into(), std::process::id().to_string().into()];
            if item.kind == Kind::Image {
                command.push("--image".into());
            } else if let Some(width) = options.max_width {
                command.push("--max-width".into());
                command.push(width.to_string().into());
            }
        }
        let first_frame = Event::new(folder, &format!("frame-{generation}"), false)?;
        env.push(("IKA_WE_BRIDGE_FRAME_EVENT".into(), first_frame.name.clone()));
        let log = fs::File::create(folder.join(format!("worker-{generation}.log")))?;
        let mut cmd = std::process::Command::new(&command[0]);
        cmd.args(&command[1..])
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .creation_flags(win::CREATE_NO_WINDOW);
        for name in remove {
            cmd.env_remove(name);
        }
        for (k, v) in &env {
            cmd.env(k, v);
        }
        // host.exe exits with the bridge: pass a real, inheritable handle to
        // this process. Rust's Command inherits every inheritable handle.
        let parent = if item.uses_engine() { Some(InheritableSelf::new()?) } else { None };
        if let Some(parent) = &parent {
            cmd.env("IKA_WE_BRIDGE_PARENT", (parent.0 as usize).to_string());
        }
        let child = cmd.spawn();
        drop(parent);
        self.process = Some(child?);
        let process = self.process.as_mut().unwrap();
        if let Some((_, ready)) = &options.catalog_capture {
            let ready = ready.clone();
            win::wait_for(|| ready.is_file().then_some(()), process, viewer, Duration::from_secs(35), None, options.cancel)?;
            return Ok(());
        }
        if options.still_delay_ms.is_some()
            && let Some(still) = &options.cache_frame
        {
            let still = still.clone();
            win::wait_for(|| still.is_file().then_some(()), process, viewer, Duration::from_secs(20), Some(&first_frame), options.cancel)?;
            return Ok(());
        }
        let info = self.info.clone();
        let metadata = win::wait_for(
            || fs::read_to_string(&info).ok().filter(|s| !s.is_empty()),
            process,
            viewer,
            Duration::from_secs(12),
            Some(&first_frame),
            options.cancel,
        )?;
        drop(first_frame);
        self.pid = metadata.split_whitespace().next().and_then(|p| p.parse().ok()).ok_or_else(|| BridgeError::msg("surface sin pid"))?;
        self.handle = Some(ProcessHandle::open(self.pid)?);
        let tag = match item.kind {
            Kind::Video => Some("video"),
            Kind::Image => Some("image"),
            _ if item.uses_engine() => Some(if scene_has_native_parallax(item, self.settings.as_ref()) { "scene_parallax" } else { "scene" }),
            _ => None,
        };
        if let Some(tag) = tag {
            // Tag the manifest here so older producer binaries work too.
            atomic(&self.info, format!("{} {tag}\n", metadata.trim_end()).as_bytes())?;
        }
        Ok(())
    }

    pub fn alive(&mut self) -> bool {
        if let Some(inproc) = &self.in_process {
            return inproc.alive();
        }
        self.process.as_mut().is_some_and(win::alive)
    }

    pub fn exit_code(&mut self) -> Option<i32> {
        if let Some(inproc) = &self.in_process {
            return inproc.exit_code();
        }
        match self.process.as_mut()?.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            _ => None,
        }
    }

    pub fn close(&mut self) {
        if let Some(mut inproc) = self.in_process.take() {
            inproc.stop();
        }
        if let Some(process) = self.process.as_mut() {
            win::stop(process, false);
        }
        if let Some(handle) = self.handle.take() {
            // Stopping the scene host also closes its kill-on-close job.
            if !handle.wait(Duration::from_secs(3)) {
                eprintln!("Worker {} did not stop", self.pid);
            }
        }
        self.audio = None;
        self.audio_wake = None;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.close();
    }
}
