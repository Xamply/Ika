#[global_allocator]
static ALLOC: alloc_stats::Counting = alloc_stats::Counting;

mod alloc_stats;
mod audio_bars;
mod bridge_signal;
mod comparador;
mod gestor;
mod search_icon;
mod servidores;
mod crt;
mod dock;
#[path = "dock/preview.rs"]
mod dock_preview;
mod frame_cache;
mod catalog_clips;
mod catalog_video;
mod gpu;
mod home;
mod home_widgets;
mod i18n;
mod minecraft;
mod theme;
mod profile;
mod resident_memory;
mod scene;
mod shared;
mod startup;
mod titlebar;
mod wallpaper_camera;
mod wallpapers;
mod window_cover;

use bytemuck::Zeroable;
use gpu::{Gpu, Params};
use scene::Scene;
use std::{
    error::Error,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
        },
        WindowsAndMessaging::GetCursorPos,
    },
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{CursorIcon, Fullscreen, Window, WindowId},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How often to check whether other windows hide the launcher.
const COVER_CHECK: Duration = Duration::from_millis(250);

/// Effective UI scale factor relative to the 1440p maximized reference
/// client area (2560×1392). Keeps identical proportions across 1080p, 1440p,
/// 4K, and 1366×768 regardless of OS DPI scaling.
pub(crate) fn ui_scale(window: &Window) -> f32 {
    let size = window.inner_size();
    ui_scale_for_size(size.width as f32, size.height as f32)
}

pub(crate) fn ui_scale_for_size(width: f32, height: f32) -> f32 {
    (width / 2560.0).min(height / 1392.0).max(0.25)
}

/// Fallback frame interval when the monitor's rate is unknown.
const COMPOSITOR_FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// Window title, also shown under Ika Launcher in Task Manager:
/// `Ika Wallpaper - <name>`, without the catalog's `Wallpaper Engine | ` / `MP4 | ` kind.
fn window_title(scene_title: &str) -> String {
    let name = scene_title.split_once(" | ").map_or(scene_title, |(_, name)| name).trim();
    format!("Ika Wallpaper - {name}")
}

/// Monitor refresh rate, re-read at most once a second. `current_monitor()`
/// enumerates display settings in the kernel and allocates; it was called
/// several times per frame.
pub(crate) fn refresh_rate_millihertz(window: &Window) -> Option<u32> {
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Instant, Option<u32>)>> = const { std::cell::Cell::new(None) };
    }
    let now = Instant::now();
    CACHE.with(|cache| match cache.get() {
        Some((at, rate)) if now.saturating_duration_since(at) < Duration::from_secs(1) => rate,
        _ => {
            let rate = window.current_monitor().and_then(|m| m.refresh_rate_millihertz());
            cache.set(Some((now, rate)));
            rate
        }
    })
}

/// Frame interval for UI animations: a whole number of monitor refreshes,
/// as close to 60 fps as possible (4 refreshes on a 240 Hz monitor, 1 on
/// 60 Hz, 2 on 120/144 Hz). A fixed 16.7 ms on a 239 Hz monitor alternated
/// 4 and 5 refreshes per frame, which reads as an uneven, stopping motion.
fn ui_frame_interval_for(window: &Window, target_ns: f64) -> Duration {
    let Some(mhz) = refresh_rate_millihertz(window)
        .filter(|&r| r >= 30_000)
    else {
        return COMPOSITOR_FRAME_INTERVAL;
    };
    let refresh = 1.0e12 / f64::from(mhz); // nanoseconds
    let refreshes = (target_ns / refresh).round().max(1.0);
    // Wake slightly early so the frame is ready for its vblank.
    Duration::from_nanos((refresh * refreshes - refresh * 0.25).max(1_000_000.0) as u64)
}

fn ui_frame_interval(window: &Window) -> Duration {
    ui_frame_interval_for(window, 16_666_667.0)
}

fn camera_frame_interval(window: &Window) -> Duration {
    ui_frame_interval_for(window, 8_333_333.0)
}

fn audio_frame_interval(window: &Window) -> Duration {
    audio_bars::frame_interval(refresh_rate_millihertz(window))
}

fn control_is_down(session: &Session) -> bool {
    session.ctrl
        || unsafe {
            GetKeyState(VK_CONTROL.0 as i32) < 0
                || GetKeyState(VK_LCONTROL.0 as i32) < 0
                || GetKeyState(VK_RCONTROL.0 as i32) < 0
                || GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
                || GetAsyncKeyState(VK_LCONTROL.0 as i32) < 0
                || GetAsyncKeyState(VK_RCONTROL.0 as i32) < 0
        }
}

/// Blocks global hook-based overlay injection (RivaTuner RTSSHooks64.dll, MSI Afterburner,
/// Fraps, Bandicam, AppInit_DLLs) before any window is created.
fn harden_against_overlays_early() {
    use windows::Win32::System::Threading::{
        ProcessExtensionPointDisablePolicy, SetProcessMitigationPolicy,
    };
    // PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY: u32 bitfield, bit 0 = DisableExtensionPoints.
    let flags: u32 = 1;
    unsafe {
        let _ = SetProcessMitigationPolicy(
            ProcessExtensionPointDisablePolicy,
            (&raw const flags).cast(),
            std::mem::size_of::<u32>(),
        );
    }
}

/// After D3D12/wgpu has loaded the GPU driver DLLs, block non-Microsoft signed DLLs from being
/// injected into this launcher process by third-party overlays (RTSS, Discord, Steam, Overwolf).
/// Does not affect child processes (Minecraft/Java, video-mpv).
fn harden_against_overlays_post_gpu() {
    use windows::Win32::System::Threading::{
        ProcessSignaturePolicy, SetProcessMitigationPolicy,
    };
    // PROCESS_MITIGATION_BINARY_SIGNATURE_POLICY: u32 bitfield, bit 0 = MicrosoftSignedOnly, bit 2 = MitigationOptIn.
    let flags: u32 = 0b101;
    unsafe {
        let _ = SetProcessMitigationPolicy(
            ProcessSignaturePolicy,
            (&raw const flags).cast(),
            std::mem::size_of::<u32>(),
        );
    }
}

fn main() -> Result<()> {
    alloc_stats::init();
    let _alloc_phase = alloc_stats::enter(1);
    resident_memory::init_allocator();
    if std::env::args_os().nth(1).is_some_and(|a| a == "--bridge") {
        ika_bridge::set_heap_trim_hook(resident_memory::collect_heap);
        ika_bridge::run_subcommand(std::env::args_os().skip(2).collect());
        return Ok(());
    }
    harden_against_overlays_early();
    let mut args = std::env::args_os().skip(1);
    let mut package = None;
    let mut proof = None;
    let mut home_proof = false;
    let mut source = None;
    let mut source_folder = None;
    let mut pending_source = None;
    let mut switch = None;
    let mut title = None;
    let mut trim = None;
    let mut fullscreen = false;
    while let Some(arg) = args.next() {
        if (arg == "--proof-dir" || arg == "--home-proof") && proof.is_none() {
            home_proof = arg == "--home-proof";
            proof = Some(PathBuf::from(
                args.next().ok_or("Falta la carpeta de verificación")?,
            ));
        } else if arg == "--shared-source" && source.is_none() && pending_source.is_none() {
            let path = PathBuf::from(args.next().ok_or("Faltan los metadatos de la fuente")?);
            source = Some(shared::Source::read(&path)?);
            source_folder = path.parent().map(PathBuf::from);
        } else if arg == "--await-source" && source.is_none() && pending_source.is_none() {
            pending_source = Some(PathBuf::from(
                args.next().ok_or("Faltan los metadatos de la fuente")?,
            ));
            source_folder = pending_source
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(PathBuf::from);
        } else if arg == "--switch-dir" && switch.is_none() {
            switch = Some(PathBuf::from(
                args.next().ok_or("Falta carpeta de control")?,
            ));
        } else if arg == "--title" && title.is_none() {
            title = Some(
                args.next()
                    .ok_or("Falta el nombre del fondo")?
                    .to_string_lossy()
                    .into_owned(),
            );
        } else if arg == "--trim-viewer-once" {
            trim = Some(resident_memory::WorkingSet::new());
        } else if arg == "--fullscreen" {
            fullscreen = true;
        } else if package.is_none() {
            package = Some(PathBuf::from(arg));
        } else {
            return Err("Uso: ika-launcher [archivo.pkg | --shared-source archivo | --await-source archivo] [--switch-dir carpeta] [--proof-dir carpeta] [--fullscreen]".into());
        }
    }
    let shared = source.is_some() || pending_source.is_some();
    if shared && package.is_some() {
        return Err("Elige una sola fuente de Wallpaper Engine".into());
    }
    if switch.is_some() && !shared {
        return Err("El selector requiere una textura compartida".into());
    }
    if pending_source.is_some() && proof.is_some() {
        return Err("--proof-dir requiere que la fuente ya esté lista".into());
    }
    let path = package.unwrap_or_else(|| {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest.join("media/3608457742/scene.pkg")
    });
    if let Some(dir) = &proof {
        std::fs::create_dir_all(dir)?;
    }
    let mut scene = if let Some(source) = source {
        Scene::shared(source.size)
    } else if pending_source.is_some() {
        let mut placeholder = Scene::shared([1, 1]);
        placeholder.texture = vec![0, 0, 0, 255];
        placeholder
    } else if home_proof {
        let mut placeholder = Scene::shared([1, 1]);
        placeholder.texture = vec![31, 23, 55, 255];
        placeholder
    } else {
        Scene::open(&path)?
    };
    if shared {
        if let Some(title) = title {
            scene.title = title;
        }
        if source.is_some() {
            println!("Fuente activa: {}", scene.title);
        }
    } else if scene.motion.is_some() {
        println!(
            "{}: textura y máscaras originales; efectos portados en WGSL",
            scene.title
        );
    } else {
        println!(
            "{}: {} cuadros del paquete, bucle de {:.2} s",
            scene.title,
            scene.frames.len(),
            scene.period
        );
    }
    let proof = proof.map(|dir| {
        if home_proof {
            (dir, Proof::Home(0))
        } else if switch.is_some() {
            (dir.join("0"), Proof::Warm(Instant::now()))
        } else {
            (dir, Proof::Before)
        }
    });
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let bridge_folder = switch.clone().or(source_folder);
    let wake = bridge_folder
        .as_deref()
        .and_then(|folder| bridge_signal::Wake::connect(folder, event_loop.create_proxy()));
    let mut app = App {
        epoch: Instant::now(),
        scene,
        source,
        pending_source,
        bridge_folder,
        wake,
        selector: switch.map(|folder| Selector {
            folder,
            generation: 0,
            state: Switch::Idle,
            active: 0,
            choice: None,
            queued: None,
            preview: None,
            preview_serial: 0,
            allow_cached_preview: false,
        }),
        session: None,
        frame_wake: bridge_signal::FrameWake::new(event_loop.create_proxy()).ok(),
        event_proxy: event_loop.create_proxy(),
        proof,
        trim,
        fullscreen,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

fn clipboard_text() -> Option<String> {
    use windows::Win32::{
        Foundation::HGLOBAL,
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
    };
    // CF_UNICODETEXT is a null-terminated UTF-16 string in a movable HGLOBAL.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(13).ok().and_then(|data| {
            let handle = HGLOBAL(data.0);
            let len = (GlobalSize(handle) / 2).min(2048);
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(ptr, len);
            let end = units.iter().position(|&unit| unit == 0).unwrap_or(len);
            let text = String::from_utf16_lossy(&units[..end]);
            let _ = GlobalUnlock(handle);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

enum Proof {
    Home(u8),
    HomeDone,
    Warm(Instant),
    Before,
    WaitingForClick,
    After,
    Moving(Instant),
    Done,
}

struct Selector {
    folder: PathBuf,
    generation: u32,
    state: Switch,
    active: usize,
    choice: Option<usize>,
    queued: Option<(Option<usize>, bool)>,
    preview: Option<i32>,
    preview_serial: u32,
    allow_cached_preview: bool,
}

impl Selector {
    fn prepare(&mut self, preview: Option<i32>, wake: &bridge_signal::Wake) {
        if self.preview == preview {
            return;
        }
        self.preview = preview;
        self.preview_serial += 1;
        let temp = self.folder.join("prepare.tmp");
        if std::fs::write(
            &temp,
            format!("{} {}", self.preview_serial, preview.unwrap_or(-2)),
        )
        .and_then(|()| std::fs::rename(temp, self.folder.join("prepare.txt")))
        .is_ok()
        {
            wake.request();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Switch {
    Idle,
    PinFrame,
    Waiting,
}

const WALLPAPER_FADE: Duration = Duration::from_millis(110);

struct WallpaperFade {
    aspect: f32,
    old_crop: [f32; 4],
    first_present: Option<Instant>,
    fx: Option<WallFx>,
}

const WALLPAPER_FX: Duration = Duration::from_millis(1800);

/// A contagion transition (bridge/wallfx.py maps).
struct WallFx {
    ember: [f32; 3],
    seed: f32,
}

/// Reads `fx-{id}.json` (written by the bridge, bridge-rs) and uploads its maps.
/// Without it, or if a map is unreadable, the switch keeps the plain fade.
fn load_wallpaper_fx(folder: &std::path::Path, id: u32, gpu: &mut Gpu) -> Option<WallFx> {
    let text = std::fs::read_to_string(folder.join(format!("fx-{id}.json"))).ok()?;
    let plan: serde_json::Value = serde_json::from_str(&text).ok()?;
    let read = |key: &str| {
        let path = plan[key].as_str()?;
        match image::open(path) {
            Ok(map) => Some(map.into_rgba8()),
            Err(error) => {
                eprintln!("No se pudo leer el mapa de transición {path}: {error}");
                None
            }
        }
    };
    let (field, line) = (read("field")?, read("line")?);
    let mut ember = [1.0, 0.62, 0.32];
    for (slot, value) in ember.iter_mut().zip(plan["ember"].as_array().into_iter().flatten()) {
        *slot = value.as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
    }
    gpu.set_wallpaper_fx([&field, &line]);
    Some(WallFx {
        ember,
        seed: rand::random::<f32>() * 100.0,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Blur,
    Next,
    Chrome(titlebar::Hit),
    Dock(usize),
    Home(home::Hit),
    Wallpapers(wallpapers::Hit),
}

struct App {
    scene: Scene,
    source: Option<shared::Source>,
    pending_source: Option<PathBuf>,
    bridge_folder: Option<PathBuf>,
    wake: Option<bridge_signal::Wake>,
    selector: Option<Selector>,
    epoch: Instant,
    session: Option<Session>,
    frame_wake: Option<bridge_signal::FrameWake>,
    event_proxy: winit::event_loop::EventLoopProxy<()>,
    proof: Option<(PathBuf, Proof)>,
    trim: Option<resident_memory::WorkingSet>,
    fullscreen: bool,
    error: Option<Box<dyn Error>>,
}

/// Runs an item of the instance menus (carousel right click, dock "⋮").
fn switch_to_home_on_play(titlebar: &mut titlebar::Titlebar, now: Instant) {
    if !titlebar.on_home() && !titlebar.on_console() {
        titlebar.select(0, now);
    }
}

/// What the Gestor de Instancia asks of the parts of the launcher it does not own.
fn gestor_action(session: &mut Session, action: gestor::Action, now: Instant) {
    use gestor::Action as G;
    match action {
        G::Create => session.profile.open_instance(profile::InstanceMode::Create, None),
        G::Edit(instance) => session.profile.open_instance(profile::InstanceMode::Edit, Some(instance)),
        G::Select(path) => {
            if let Some(home) = session.home.as_mut() {
                let index = home.collection().position(|i| i.path == path);
                if let Some(index) = index {
                    home.select_instance(index, now);
                }
            }
        }
        G::Refresh(path) => {
            if let Some(home) = session.home.as_mut() {
                match path {
                    Some(p) => home.select_after_refresh(std::path::Path::new(&p)),
                    None => home.refresh_catalog(),
                }
            }
        }
        G::ToggleFavorite(path) => {
            if let Some(widgets) = session.widgets.as_mut() {
                widgets.toggle_favorite(&path);
            }
        }
    }
}

fn menu_action(session: &mut Session, action: profile::MenuAction, path: &str, now: Instant) {
    use profile::MenuAction as A;
    match action {
        A::SwitchToGrid => {
            session.profile.set_instance_preset(true);
            session.window.request_redraw();
            return;
        }
        A::ToggleAutohide => {
            session.profile.toggle_carousel_autohide();
            session.window.request_redraw();
            return;
        }
        _ => {}
    }
    let Some(home) = &mut session.home else { return };
    let Some(instance) = home.collection().find(|i| i.path == path).cloned() else { return };
    let open = |folder: std::path::PathBuf, what: &str| {
        if let Err(error) = std::process::Command::new("explorer.exe").arg(&folder).spawn() {
            eprintln!("{what}: {error}");
        }
    };
    let game = minecraft::game_folder(&instance);
    let sub = |name: &str| {
        let dir = game.join(name);
        // Created on first play in WebView2 too; open the game folder meanwhile.
        if dir.is_dir() { dir } else { game.clone() }
    };
    match action {
        A::Play => {
            home.play_path(path, session.profile.account(), now);
            switch_to_home_on_play(&mut session.titlebar, now);
        }
        A::Stop => {
            if let Some(pid) = home.game_pid(path)
                && let Err(error) = minecraft::stop(pid)
            {
                eprintln!("Detener instancia: {error}");
            }
        }
        A::Edit => session.profile.open_instance(profile::InstanceMode::Edit, Some(instance)),
        A::Rename => session.profile.open_instance(profile::InstanceMode::Edit, Some(instance)),
        A::Duplicate => session.profile.open_instance(profile::InstanceMode::Copy, Some(instance)),
        A::Explorer => open(std::path::PathBuf::from(&instance.path), "Carpeta de instancia"),
        A::Mods => open(sub("mods"), "Carpeta de mods"),
        A::ResourcePacks => open(sub("resourcepacks"), "Carpeta de resource packs"),
        A::Shaders => open(sub("shaderpacks"), "Carpeta de shaders"),
        A::Screenshots => open(sub("screenshots"), "Carpeta de capturas"),
        A::Console => session.titlebar.select(1, now),
        // Their screens are still being ported; show where they will live.
        A::Manager => {
            session.profile.gestor.open_instance(path);
            session.titlebar.select(3, now);
        }
        A::Compare => session.titlebar.select(2, now),
        A::Delete => {
            if home.game_pid(path).is_some() {
                eprintln!("Cierra el juego antes de eliminar la instancia");
            } else {
                match minecraft::trash(&instance) {
                    Ok(_) => home.refresh_catalog(),
                    Err(error) => eprintln!("Eliminar instancia: {error}"),
                }
            }
        }
        A::WallpaperCopyName
        | A::WallpaperTogglePlaylist
        | A::WallpaperConfigure
        | A::WallpaperOpenSteam
        | A::WallpaperDelete
        | A::SwitchToGrid
        | A::ToggleAutohide => {}
    }
    session.window.request_redraw();
}

struct Session {
    window: Arc<Window>,
    gpu: Gpu,
    cursor: Option<PhysicalPosition<f64>>,
    down: Option<Button>,
    fullscreen: bool,
    titlebar: titlebar::Titlebar,
    dock: dock::Dock,
    dock_preview: dock_preview::Preview,
    home: Option<home::Home>,
    widgets: Option<home_widgets::Widgets>,
    audio_bars: Option<audio_bars::AudioBars>,
    profile: profile::Profile,
    wallpapers: wallpapers::Wallpapers,
    blur: bool,
    running_instance: Option<String>,
    game_minimized: bool,
    close_action: profile::CloseAction,
    autohide_last_active: Instant,
    autohide_opacity: f32,
    autohide_last_step: Instant,
    auto_theme_key: Option<String>,
    auto_theme_retry: Option<Instant>,
    refresh_instances: bool,
    occluded: bool,
    // Next z-order check for windows that hide the launcher (see window_cover).
    cover_check: Instant,
    shift: bool,
    ctrl: bool,
    last_frame: Option<usize>,
    // GPU diagnostics: successful presents and the subset with an audio update.
    present_stats: Option<(Instant, u32, u32)>,
    shown: bool,
    reduced_motion: bool,
    startup: Option<startup::Startup>,
    wallpaper_fade: Option<WallpaperFade>,
    wallpaper_camera: wallpaper_camera::WallpaperCamera,
    last_wallpaper_crop: [f32; 4],
    cached_aspect: Option<f32>,
    audio: Option<bridge_signal::Audio>,
    last_click: Option<(Instant, PhysicalPosition<f64>)>,
    /// When the last frame was presented. Pointer moves arrive at the mouse's
    /// rate (often 1000 Hz); drawing one frame per move made hovering the
    /// carousel present ~135 frames/s. Redraws closer than one frame are
    /// deferred to that frame instead.
    last_present: Option<Instant>,
    /// Tracks VideoOnly / DirectComposition camera-only presents so parallax
    /// ticks pace cleanly instead of busy-spinning when UI did not repaint.
    last_camera_present: Option<Instant>,
    /// When the last new shared video frame was drawn. While frames keep
    /// arriving the audio bars update on them instead of on their own timer.
    last_source_frame: Option<Instant>,
    redraw_pending: bool,
    /// UI frame interval aligned to the monitor's refresh (see ui_frame_interval).
    frame_interval: Duration,
    audio_frame_interval: Duration,
    high_res_timer: bool,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}

impl Drop for Session {
    fn drop(&mut self) {
        self.set_high_res_timer(false);
    }
}

impl Session {
    fn set_high_res_timer(&mut self, active: bool) {
        if self.high_res_timer != active {
            self.high_res_timer = active;
            unsafe {
                if active {
                    timeBeginPeriod(1);
                } else {
                    timeEndPeriod(1);
                }
            }
        }
    }

    fn wants_native_cadence(&self, cam_parallax: bool, now: Instant) -> bool {
        self.profile.model_animating()
            || self.profile.window_motion(now)
            || self.profile.console_minigame_running()
            || self.titlebar.section_motion(now).is_some()
            || self.widgets.as_ref().is_some_and(|w| w.dragging() || w.sliding(now))
            || self.wallpaper_camera.animating(cam_parallax)
            || self.wallpapers.dragging()
            || self.wallpapers.motion_animating(now)
    }

    fn active_frame_interval(&self, cam_parallax: bool, now: Instant) -> Duration {
        if self.widgets.as_ref().is_some_and(|w| w.clock_sliding(now)) {
            return ui_frame_interval_for(&self.window, 1.0e9 / 120.0);
        }
        if self.profile.model_animating()
            || self.profile.window_motion(now)
            || self.titlebar.section_motion(now).is_some()
            || self.widgets.as_ref().is_some_and(|w| w.dragging() || w.sliding(now))
            || self.wallpapers.dragging()
        {
            profile::Profile::model_frame_interval(&self.window)
        } else if self.wallpaper_camera.animating(cam_parallax)
            || self.profile.console_minigame_running()
            || self.wallpapers.motion_animating(now)
        {
            camera_frame_interval(&self.window)
        } else {
            self.frame_interval
        }
    }

    fn audio_deadline(&self, now: Instant) -> Option<Instant> {
        if !self.wallpapers.audio_bars() {
            return None;
        }
        self.audio_bars.as_ref()?.deadline(now)
    }

    /// When the audio bars need a redraw of their own. While the video
    /// delivers frames they ride those redraws; the timer only fires if the
    /// next video frame is half a bar interval late (paused, image, hidden).
    fn audio_wake(&self, now: Instant) -> Option<Instant> {
        let at = self.audio_deadline(now)?;
        Some(self.last_source_frame.map_or(at, |frame| at.max(frame + self.audio_frame_interval * 3 / 2)))
    }

    fn show(&mut self) -> Result<()> {
        if !self.shown {
            self.gpu.wait_for_draw()?;
            titlebar::reveal_startup(&self.window)?;
            self.shown = true;
            self.occluded = false;
        }
        Ok(())
    }

    fn tool_scale(&self) -> f32 {
        let size = self.window.inner_size();
        ui_scale(&self.window)
            .min(size.width as f32 / 620.0)
            .min(size.height as f32 / 560.0)
            .max(f32::EPSILON)
    }

    fn home_active(&self) -> bool {
        self.titlebar.on_home() && self.home.is_some()
    }

    fn console_view(&self) -> profile::ConsoleView {
        if self.wallpapers.in_skwd() {
            return profile::ConsoleView::Hidden;
        }
        resolve_console_view(
            self.home.is_some(),
            self.titlebar.picker.is_some(),
            self.titlebar.notification_open,
            self.startup.as_ref().is_some_and(startup::Startup::loading),
            self.wallpapers.visible(),
            self.titlebar.on_home(),
            self.titlebar.on_console(),
        )
    }

    fn home_pointer_clear(&self, cursor: PhysicalPosition<f64>, now: Instant) -> bool {
        self.home_active()
            && self.titlebar.picker.is_none()
            && !self.titlebar.notification_open
            && !self.wallpapers.visible()
            && self.profile.panel.is_none()
            && self.startup.as_ref().is_none_or(|s| !s.loading())
            && self
                .titlebar
                .hit(cursor, &self.window, !self.fullscreen, now)
                .is_none()
            && dock::hit(&self.window, cursor).is_none()
            && !self.profile.console_covers(&self.window, cursor)
            && !self.profile.oneko_covers(&self.window, cursor)
            && !self.widgets.as_ref().is_some_and(|w| {
                self.home
                    .as_ref()
                    .is_some_and(|h| w.blocks(&self.window, cursor, now, h))
            })
    }

    fn coverflow_visible(&self) -> bool {
        self.home_active()
            && self.profile.ui_settings.show_home_instances
            && self.profile.ui_settings.instance_preset == profile::InstancePreset::Coverflow
    }

    fn coverflow_animating(&self, now: Instant) -> bool {
        self.coverflow_visible()
            && self.autohide_opacity > 0.005
            && self.home.as_ref().is_some_and(|home| home.animated(now))
    }

    fn pointer_over_wallpaper(
        &self,
        cursor: PhysicalPosition<f64>,
        source: Option<shared::Source>,
    ) -> bool {
        let now = Instant::now();
        source.is_some()
            && !self.wallpapers.visible()
            && self.titlebar.picker.is_none()
            && !self.titlebar.notification_open
            && self.profile.panel.is_none()
            && self.startup.as_ref().is_none_or(|s| !s.loading())
            && self.hovered().is_none()
            && !self.profile.console_covers(&self.window, cursor)
            && !self.profile.comparador_covers(&self.window, cursor)
            && !self.profile.gestor_covers(&self.window, cursor)
            && !self.profile.servidores_covers(&self.window, cursor)
            && !self.profile.oneko_covers(&self.window, cursor)
            && !self.profile.grid_covers(&self.window, cursor)
            && !self.widgets.as_ref().is_some_and(|w| {
                self.home
                    .as_ref()
                    .is_some_and(|h| w.blocks(&self.window, cursor, now, h))
            })
            && !self.home.as_ref().is_some_and(|h| {
                self.coverflow_visible()
                    && self.autohide_opacity > 0.05
                    && h.is_over_toolbar(&self.window, cursor, now)
            })
    }

    fn widgets_interactive(&self) -> bool {
        self.home_active() && self.widgets.is_some() && self.profile.panel.is_none()
            && !self.wallpapers.visible() && self.titlebar.picker.is_none()
            && !self.titlebar.notification_open
    }

    fn cursor_position(&self) -> Option<PhysicalPosition<f64>> {
        self.cursor.or_else(|| {
            let mut point = POINT::default();
            unsafe {
                GetCursorPos(&mut point).ok()?;
                ScreenToClient(titlebar::window_handle(&self.window).ok()?, &mut point)
                    .as_bool()
                    .then(|| PhysicalPosition::new(point.x as f64, point.y as f64))
            }
        })
    }

    fn unobstructed_chrome(&self, p: PhysicalPosition<f64>) -> Option<Button> {
        if !self.profile.exposes_chrome_at(&self.window,p) {
            return None;
        }
        self.titlebar.hit(p,&self.window,!self.fullscreen,Instant::now()).map(Button::Chrome)
            .or_else(||self.home_active().then(||dock::hit(&self.window,p).map(Button::Dock)).flatten())
    }

    fn hovered(&self) -> Option<Button> {
        let p = self.cursor?;
        if self.profile.panel.is_some() {
            return self.unobstructed_chrome(p);
        }
        if self.wallpapers.visible() {
            if self.wallpapers.in_skwd() {
                return self.titlebar.hit(p, &self.window, !self.fullscreen, Instant::now())
                    .map(Button::Chrome)
                    .or_else(|| dock::hit(&self.window, p).map(Button::Dock))
                    .or_else(|| self.wallpapers.covers(&self.window, p).then(|| {
                        Button::Wallpapers(self.wallpapers.hit(&self.window, p, Instant::now(), self.audio.is_some()))
                    }));
            }
            if !self.wallpapers.dragging()
                && !matches!(self.down, Some(Button::Wallpapers(wallpapers::Hit::Dim)))
                && !self.wallpapers.covers(&self.window, p)
                && (self.profile.console_covers(&self.window, p) || self.profile.oneko_covers(&self.window, p))
            {
                return None;
            }
            return Some(Button::Wallpapers(self.wallpapers.hit(
                &self.window,
                p,
                Instant::now(),
                self.audio.is_some(),
            )));
        }
        if let Some(hit) = self
            .titlebar
            .hit(p, &self.window, !self.fullscreen, Instant::now())
        {
            return Some(Button::Chrome(hit));
        }
        if self.home_active() {
            if self.profile.console_covers(&self.window, p)
                || self.profile.grid_covers(&self.window, p)
            {
                return None;
            }
            if self.widgets_interactive()
                && let (Some(widgets), Some(home)) = (&self.widgets, &self.home)
                && widgets.blocks(&self.window, p, Instant::now(), home)
            {
                return None;
            }
            let home_hit = (self.coverflow_visible() && self.autohide_opacity > 0.05)
                .then(|| self.home.as_ref().and_then(|h| h.hit(&self.window, p, Instant::now()).map(Button::Home)))
                .flatten();
            // Do not cancel an instance card's hover effect when Oneko walks under the cursor;
            // clicks/drags on Oneko are already intercepted earlier by `oneko_event`.
            if !self.profile.oneko.is_moving() && self.profile.oneko_covers(&self.window, p)
                && !matches!(home_hit, Some(Button::Home(home::Hit::Card(_))))
            {
                return None;
            }
            return home_hit.or_else(|| dock::hit(&self.window, p).map(Button::Dock));
        }
        if self.titlebar.on_console() || self.titlebar.on_comparador() || self.titlebar.on_gestor() || self.titlebar.on_servidores() {
            if self.titlebar.on_servidores() && self.profile.servidores_covers(&self.window, p) {
                return None;
            }
            return dock::hit(&self.window, p).map(Button::Dock);
        }
        dock::hit(&self.window, p).map(Button::Dock)
    }
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            events.create_window(
                Window::default_attributes()
                    .with_title(window_title(&self.scene.title))
                    .with_decorations(false)
                    .with_inner_size(LogicalSize::new(1152, 648))
                    .with_min_inner_size(LogicalSize::new(
                        if self.selector.is_some() { 440 } else { 300 },
                        360,
                    ))
                    .with_transparent(true)
                    .with_visible(false),
            )?,
        );
        let hwnd = titlebar::window_handle(&window)?;
        // On Windows winit maximizes with ShowWindow(SW_MAXIMIZE), which
        // exposes even a window created with visible=false. Cloak it first.
        titlebar::stage_startup(&window)?;
        if let Some(folder) = &self.bridge_folder {
            let _ = std::fs::write(folder.join("viewer-hwnd.txt"), format!("{}", hwnd.0 as usize));
        }
        if self.fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(events.primary_monitor())));
        } else {
            titlebar::install(&window)?;
            window.set_maximized(true);
        }
        let gpu = pollster::block_on(Gpu::new(
            window.clone(),
            &self.scene,
            self.proof.is_some(),
            self.source,
        ))?;
        harden_against_overlays_post_gpu();
        window.set_visible(true);
        let now = Instant::now();
        let reduced_motion = titlebar::reduced_motion();
        let home = (self.proof.is_none() || matches!(self.proof, Some((_, Proof::Home(_)))))
            .then(|| home::Home::new(self.event_proxy.clone(), reduced_motion));
        let profile = profile::Profile::new(self.event_proxy.clone(), self.proof.is_none(), reduced_motion);
        self.session = Some(Session {
            window: window.clone(),
            gpu,
            cursor: None,
            down: None,
            fullscreen: self.fullscreen,
            titlebar: {
                let mut titlebar = titlebar::Titlebar::new(now);
                titlebar.frame = ui_frame_interval(&window);
                titlebar
            },
            dock: dock::Dock::new(now),
            dock_preview: dock_preview::Preview::default(),
            home,
            widgets: self.proof.is_none().then(|| home_widgets::Widgets::new(now, reduced_motion)),
            audio_bars: self.proof.is_none().then(|| audio_bars::AudioBars::new(self.event_proxy.clone())).flatten(),
            profile,
            wallpapers: wallpapers::Wallpapers::new(now),
            blur: false,
            running_instance: None,
            game_minimized: false,
            close_action: match profile::game_window_mode() {
                1 => profile::CloseAction::Hide,
                2 => profile::CloseAction::Close,
                _ => profile::CloseAction::Keep,
            },
            autohide_last_active: now,
            autohide_opacity: 1.0,
            autohide_last_step: now,
            auto_theme_key: None,
            auto_theme_retry: None,
            refresh_instances: false,
            occluded: false,
            cover_check: now,
            shift: false,
            ctrl: false,
            last_frame: None,
            present_stats: std::env::var_os("IKA_PRESENT_STATS").map(|_| (now, 0, 0)),
            shown: false,
            reduced_motion,
            startup: self
                .proof
                .is_none()
                .then(|| startup::Startup::new(now, reduced_motion)),
            wallpaper_fade: None,
            wallpaper_camera: wallpaper_camera::WallpaperCamera::new(reduced_motion),
            last_wallpaper_crop: [0.0; 4],
            cached_aspect: None,
            audio: self
                .bridge_folder
                .as_deref()
                .and_then(|dir| bridge_signal::Audio::open(dir, "0")),
            last_click: None,
            last_present: None,
            last_camera_present: None,
            last_source_frame: None,
            redraw_pending: false,
            frame_interval: ui_frame_interval(&window),
            audio_frame_interval: audio_frame_interval(&window),
            high_res_timer: false,
        });
        self.epoch = Instant::now();
        // The original atlas has been uploaded; the process does not stream new frames.
        self.scene.texture = Vec::new();
        if let Some(effects) = &mut self.scene.motion {
            effects.masks = Vec::new();
        }
        window.request_redraw();
        Ok(())
    }

    fn toggle(&mut self) {
        let session = self.session.as_mut().unwrap();
        session.blur = !session.blur;
        println!("Blur: {}", if session.blur { "ON" } else { "OFF" });
        if let Some((_, stage @ Proof::WaitingForClick)) = &mut self.proof {
            *stage = Proof::After;
        }
        session.window.request_redraw();
    }

    fn next(&mut self) {
        self.switch_to(None);
    }

    fn switch_to(&mut self, choice: Option<usize>) {
        self.switch_to_source(choice, false);
    }

    fn switch_to_source(&mut self, choice: Option<usize>, force: bool) {
        let Some(selector) = self.selector.as_mut() else {
            return;
        };
        if selector.state != Switch::Idle {
            selector.queued = Some((choice, force));
            return;
        }
        if !force && choice == Some(selector.active) {
            selector.queued = None;
            return;
        }
        let session = self.session.as_mut().unwrap();
        if session.wallpaper_fade.take().is_some() {
            session.gpu.finish_wallpaper_fade();
        }
        if let Some(audio) = &mut session.audio {
            audio.set(false);
        }
        selector.generation += 1;
        selector.state = Switch::PinFrame;
        selector.choice = choice;
        selector.allow_cached_preview = !force && self.proof.is_none();
        session.window.set_title("Ika Wallpaper - Cambiando fondo...");
        session.window.request_redraw();
    }

    fn open_wallpapers(&mut self) -> Result<()> {
        let session = self.session.as_mut().unwrap();
        if !session.fullscreen {
            titlebar::set_client_mode(&session.window, true)?;
        }
        session.titlebar.notification_open = false;
        let folder = self.selector.as_ref().map(|s| s.folder.as_path());
        session.wallpapers.open(folder, &self.scene.title, Instant::now())?;
        session.window.request_redraw();
        Ok(())
    }

    fn activate_wallpapers(&mut self, hit: wallpapers::Hit) {
        let active = self.selector.as_ref().map_or(0, |s| s.active);
        let session = self.session.as_mut().unwrap();
        let action = session.wallpapers.activate(hit, active, Instant::now());
        if hit == wallpapers::Hit::AudioBars
            && let Some(bars) = &mut session.audio_bars
        {
            bars.clear_displayed();
            if !session.wallpapers.audio_bars() {
                bars.set_visible(false);
            }
        }
        match action {
            wallpapers::Action::None => (),
            wallpapers::Action::Audio => {
                if let Some(audio) = session.audio.as_mut().filter(|_| {
                    self.selector
                        .as_ref()
                        .is_none_or(|s| s.state == Switch::Idle)
                }) {
                    audio.set(!audio.playing);
                }
                session.window.request_redraw();
            }
            wallpapers::Action::Apply(index) => self.switch_to(Some(index)),
            wallpapers::Action::Open(url) => open_steam_workshop(&url),
        }
    }

    fn prepare_selector(
        selector: &mut Option<Selector>,
        wake: &Option<bridge_signal::Wake>,
        preview: Option<i32>,
    ) {
        if let (Some(selector), Some(wake)) = (selector, wake) {
            selector.prepare(preview, wake);
        }
    }

    fn hover_preview(hovered: Option<Button>) -> Option<i32> {
        match hovered {
            Some(Button::Next) => Some(-1),
            _ => None,
        }
    }

    fn poll_switch(&mut self) -> Result<()> {
        let Some(selector) = self
            .selector
            .as_mut()
            .filter(|s| s.state == Switch::Waiting)
        else {
            return Ok(());
        };
        let id = selector.generation;
        let title = match std::fs::read_to_string(selector.folder.join(format!("ready-{id}.txt"))) {
            Ok(title) => title,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                if selector.allow_cached_preview
                    && let Ok(file) =
                        std::fs::read_to_string(selector.folder.join(format!("preview-{id}.txt")))
                {
                    selector.allow_cached_preview = false;
                    let path = std::path::Path::new(&file);
                    match frame_cache::CachedFrame::read(path) {
                        Ok(frame) => {
                            let session = self.session.as_mut().unwrap();
                            let mode = session.wallpapers.transition();
                            let fade = !session.reduced_motion && mode != wallpapers::TRANSITION_NONE;
                            session.gpu.show_cached_frame(&frame, fade);
                            session.cached_aspect =
                                Some(frame.size.width as f32 / frame.size.height as f32);
                            let fx = (fade && mode != wallpapers::TRANSITION_FADE)
                                .then(|| load_wallpaper_fx(&selector.folder, id, &mut session.gpu))
                                .flatten();
                            session.wallpaper_fade = fade.then_some(WallpaperFade {
                                aspect: self.scene.frame_aspect,
                                old_crop: session.last_wallpaper_crop,
                                first_present: None,
                                fx,
                            });
                            session.window.request_redraw();
                            println!("Fotograma en caché: {id}");
                        }
                        Err(error) => eprintln!("No se pudo leer el fotograma en caché: {error}"),
                    }
                }
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let source = shared::Source::read(&selector.folder.join(format!("surface-{id}.txt")))?;
        let session = self.session.as_mut().unwrap();
        let recovered = title.trim_end().ends_with("(no se pudo cambiar)");
        let cached = session.cached_aspect.take().is_some();
        let mode = session.wallpapers.transition();
        let fade = self.proof.is_none()
            && !session.reduced_motion
            && !recovered
            && mode != wallpapers::TRANSITION_NONE;
        if cached && !recovered {
            session.gpu.resume_live_frame(source)?;
        } else {
            session.gpu.attach_with_fade(source, fade)?;
            let fx = (fade && mode != wallpapers::TRANSITION_FADE)
                .then(|| load_wallpaper_fx(&selector.folder, id, &mut session.gpu))
                .flatten();
            session.wallpaper_fade = fade.then_some(WallpaperFade {
                aspect: self.scene.frame_aspect,
                old_crop: session.last_wallpaper_crop,
                first_present: None,
                fx,
            });
        }
        self.source = Some(source);
        self.scene = Scene::shared(source.size);
        self.scene.title = title.trim().to_owned();
        if !recovered && let Some(widgets) = &mut session.widgets {
            widgets.record(format!("Fondo aplicado: {}", self.scene.title));
        }
        selector.active =
            std::fs::read_to_string(selector.folder.join(format!("active-{id}.txt")))?
                .trim()
                .parse()?;
        let audio_id =
            match std::fs::read_to_string(selector.folder.join(format!("audio-{id}.txt"))) {
                Ok(audio_id) => audio_id,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => id.to_string(),
                Err(error) => return Err(error.into()),
            };
        session.audio = bridge_signal::Audio::open(&selector.folder, &audio_id);
        selector.state = Switch::Idle;
        session.wallpapers.applied(Instant::now());
        if title.ends_with("(no se pudo cambiar)") {
            session.wallpapers.playback_error();
        }
        session
            .window
            .set_title(&window_title(&self.scene.title));
        println!(
            "Fuente activa: {} | blur={}",
            self.scene.title, session.blur
        );
        if let Some((dir, stage)) = self.proof.as_mut() {
            *dir = dir.with_file_name(id.to_string());
            std::fs::create_dir_all(&dir)?;
            *stage = Proof::Warm(Instant::now());
        } else if session.hovered() == Some(Button::Next)
            && let Some(wake) = &self.wake
        {
            // Keeping the cursor on Next prepares another step in the cycle.
            selector.preview = None;
            selector.prepare(Some(-1), wake);
        }
        session.window.request_redraw();
        Ok(())
    }

    fn animation_elapsed(&self) -> Duration {
        if matches!(
            self.proof,
            Some((_, Proof::Before | Proof::WaitingForClick | Proof::After))
        ) {
            self.proof_frame_time()
        } else {
            self.epoch.elapsed()
        }
    }

    fn proof_frame_time(&self) -> Duration {
        Duration::from_secs_f64(if self.scene.motion.is_some() {
            1.65
        } else {
            self.scene.period / 3.0
        })
    }

    fn poll_initial_source(&mut self) -> Result<()> {
        let (Some(path), Some(session)) = (&self.pending_source, &mut self.session) else {
            return Ok(());
        };
        let source = match shared::Source::read(path) {
            Ok(source) => source,
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                    matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                    )
                }) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        session.gpu.attach(source)?;
        let mut scene = Scene::shared(source.size);
        std::mem::swap(&mut scene.title, &mut self.scene.title);
        self.scene = scene;
        self.source = Some(source);
        self.pending_source = None;
        session.audio = self
            .bridge_folder
            .as_deref()
            .and_then(|dir| bridge_signal::Audio::open(dir, "0"));
        println!("Fuente activa: {}", self.scene.title);
        session.window.request_redraw();
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        alloc_stats::frame();
        let _alloc_phase = alloc_stats::enter(2);
        let elapsed = self.animation_elapsed();
        let (i, _) = self.scene.frame_at(elapsed);
        let proof_time = self.proof_frame_time();
        let session = self.session.as_mut().unwrap();
        let size = session.window.inner_size();
        if (session.occluded && session.shown)
            || session.window.is_minimized() == Some(true)
            || size.width == 0
            || size.height == 0
        {
            session.titlebar.pause();
            return Ok(());
        }
        let now = Instant::now();
        let paint = session.startup.as_mut().and_then(|startup| {
            if let Some(source) = &self.pending_source {
                startup.update_progress(now, source);
            }
            startup.tick(now);
            startup.paint(
                now,
                [size.width, size.height],
                ui_scale(&session.window),
                self.pending_source.is_none(),
            )
        });
        if self.pending_source.is_some() {
            if let Some(paint) = &paint
                && session.gpu.draw_loading(&session.window, paint)?
            {
                session.show()?;
            }
            return Ok(());
        }
        if let Some((dir, stage @ Proof::Warm(_))) = &mut self.proof
            && matches!(stage, Proof::Warm(t) if t.elapsed() >= Duration::from_millis(1800))
        {
            std::fs::create_dir_all(dir)?;
            *stage = Proof::Before;
        }
        let candidate = match &self.proof {
            Some((dir, Proof::Home(stage)))
                if session
                    .home
                    .as_ref()
                    .is_some_and(|h| h.ready() && !h.animated(now)) =>
            {
                Some(dir.join(if *stage == 0 {
                    "home.png"
                } else {
                    "home-next.png"
                }))
            }
            Some((dir, Proof::Before)) => Some(dir.join("before.png")),
            Some((dir, Proof::After)) => Some(dir.join("after.png")),
            Some((dir, Proof::Moving(t))) if t.elapsed() >= Duration::from_millis(650) => {
                Some(dir.join("animated.png"))
            }
            _ => None,
        };
        session.titlebar.sync_picker(&session.window, now)?;
        if session.wallpapers.sync(now) {
            session.gpu.release_posters();
            if !session.fullscreen {
                titlebar::set_client_mode(&session.window, false)?;
            }
        }
        let hovered = session.hovered();
        let checking_blur = matches!(
            self.proof,
            Some((
                _,
                Proof::Warm(_) | Proof::Before | Proof::WaitingForClick | Proof::After
            ))
        );
        session.titlebar.set_hover(
            match (hovered, checking_blur) {
                (Some(Button::Chrome(hit)), false) => Some(hit),
                _ => None,
            },
            now,
        );
        let mut params = Params {
            screen: [
                size.width as f32,
                size.height as f32,
                session.cached_aspect.unwrap_or(self.scene.frame_aspect),
                ui_scale(&session.window),
            ],
            frame: self
                .scene
                .frames
                .get(i)
                .unwrap_or(&self.scene.frames[0])
                .rect,
            // Servidores starts empty: no demo panel or tool buttons.
            button: [0.0; 4],
            glass: [0.0; 4],
            state: [
                session.blur,
                hovered == Some(Button::Blur),
                session.down == Some(Button::Blur),
                self.scene.nearest,
            ]
            .map(|s| u8::from(s) as f32),
            glyphs: glyphs(if session.blur { "BLUR ON " } else { "BLUR OFF" }),
            motion: self.scene.motion.as_ref().map_or([[0.0; 4]; 8], |effects| {
                effects.parameters(elapsed.as_secs_f32())
            }),
            next_button: [0.0; 4],
            next_state: [
                u8::from(hovered == Some(Button::Next)) as f32,
                u8::from(session.down == Some(Button::Next)) as f32,
                session.tool_scale(),
                0.0,
            ],
            next_glyphs: glyphs("CAMBIAR FONDO"),
            ..Params::zeroed()
        };
        // Home <-> Console: Home stays drawn while it slides out (or in).
        params.theme = session.profile.ui_settings.active_theme().uniforms();
        {
            let dt_ah = now
                .saturating_duration_since(session.autohide_last_step)
                .as_secs_f32()
                .clamp(0.0, 0.1);
            session.autohide_last_step = now;
            let over_viewer = session.cursor.is_some_and(|c| {
                if session.profile.ui_settings.instance_preset == profile::InstancePreset::Grid {
                    session.profile.grid_covers(&session.window, c)
                } else {
                    session.home.as_ref().is_some_and(|h| h.is_over_viewer(&session.window, c, now))
                }
            });
            if !session.profile.autohide_active() || !session.home_active() || over_viewer {
                if over_viewer || !session.home_active() {
                    session.autohide_last_active = now;
                }
            }
            let target_ah = if !session.profile.autohide_active()
                || over_viewer
                || now.saturating_duration_since(session.autohide_last_active) < Duration::from_secs(2)
            {
                1.0
            } else {
                0.0
            };
            if session.reduced_motion {
                session.autohide_opacity = target_ah;
            } else {
                let step = (dt_ah / 0.24).min(1.0);
                session.autohide_opacity += (target_ah - session.autohide_opacity) * step;
                if (session.autohide_opacity - target_ah).abs() < 0.005 {
                    session.autohide_opacity = target_ah;
                }
            }
        }
        // the five sections slide into each other
        let ported = |i: usize| i <= 4;
        let selected_ported = true;
        let section = session.titlebar.section_motion(now).filter(|m| ported(m.from) && selected_ported);
        let home_active = session.home_active();
        let home_in_section = section.is_some_and(|m| m.from == 0 || session.titlebar.on_home());
        let skwd = session.wallpapers.in_skwd();
        if !skwd && session.home.is_some() && (home_active || home_in_section) {
            params.button = [0.0; 4];
            params.next_button = [0.0; 4];
            params.glass = [0.0; 4];
            let show_cf = session.profile.ui_settings.show_home_instances
                && session.profile.ui_settings.instance_preset == profile::InstancePreset::Coverflow
                && session.autohide_opacity > 0.005;
            if show_cf {
                let h_mut = session.home.as_mut().unwrap();
                h_mut.set_card_options(
                    session.profile.ui_settings.inst_badges,
                    session.profile.ui_settings.inst_tilt,
                );
                h_mut.uniforms(
                    &mut params,
                    &session.window,
                    now,
                    match hovered {
                        Some(Button::Home(hit)) if home_active => Some(hit),
                        _ => None,
                    },
                );
                params.home_view[3] *= session.autohide_opacity;
                if let Some(m) = section {
                    let out = if session.titlebar.on_home() { 1.0 - m.progress(now) } else { m.progress(now) };
                    params.home_controls[2] = [out, m.direction, m.linear(now), 1.0];
                }
            }
        }
        // The detailed Console follows the same curve, entering from the side
        // Home leaves towards. At rest it sits in place, fully opaque.
        let console_arrival = section
            .filter(|_| session.titlebar.on_console())
            .map_or((1.0, 1.0), |m| (m.progress(now), m.direction));
        session.profile.console_slide(&session.window, console_arrival.0, console_arrival.1);
        let cmp_visible_now = !skwd && session.home.is_some()
            && session.startup.as_ref().is_none_or(|st| !st.loading())
            && session.titlebar.on_comparador();
        session.profile.sync_comparador_active(cmp_visible_now, session.home.as_ref(), now);
        let cmp_arrival = section
            .filter(|_| session.titlebar.on_comparador())
            .map_or((1.0, 1.0), |m| (m.progress(now), m.direction));
        session.profile.comparador_slide(&session.window, cmp_arrival.0, cmp_arrival.1);
        let mgr_arrival = section
            .filter(|_| session.titlebar.on_gestor())
            .map_or((1.0, 1.0), |m| (m.progress(now), m.direction));
        session.profile.gestor_slide(&session.window, mgr_arrival.0, mgr_arrival.1);
        let srv_arrival = section
            .filter(|_| session.titlebar.on_servidores())
            .map_or((1.0, 1.0), |m| (m.progress(now), m.direction));
        session.profile.servidores_slide(&session.window, srv_arrival.0, srv_arrival.1);
        // The clock and the floating console travel with the carousel.
        let home_out = section.map_or(0.0, |m| {
            if session.titlebar.on_home() { 1.0 - m.progress(now) } else if m.from == 0 { m.progress(now) } else { 1.0 }
        });
        let home_direction = section.map_or(1.0, |m| m.direction);
        session.profile.home_slide(&session.window, home_out, home_direction);
        if session.titlebar.on_console() || session.titlebar.on_comparador() || session.titlebar.on_gestor() || session.titlebar.on_servidores() {
            params.button = [0.0; 4];
            params.next_button = [0.0; 4];
            params.glass = [0.0; 4];
            params.state[0] = 0.0;
        }
        let console_glass = session.profile.console_glass(&session.window, session.console_view());
        if let Some((r, radius)) = console_glass {
            let dpi = params.screen[3];
            params.glass = [r.left() * dpi, r.top() * dpi, r.width() * dpi, r.height() * dpi];
            params.state[0] = 1.;
            // > 0.5 marks the console glass; the value is its corner radius in points
            params.next_state[3] = radius;
        }
        let active_key = if let Some(sel) = &self.selector {
            if session.wallpapers.item_id(sel.active).is_none() {
                session.wallpapers.ensure_catalog(self.bridge_folder.as_deref());
            }
            session.wallpapers.item_id(sel.active).map(str::to_owned)
        } else {
            self.source.is_some().then(|| self.scene.title.clone())
        };
        let cam_parallax =
            self.proof.is_none() && self.source.is_some_and(|s| !s.native_parallax);
        if active_key.is_some() {
            session.wallpaper_camera.select(active_key.as_deref(), cam_parallax, now);
        }
        session.wallpaper_camera.step(now, cam_parallax);
        session.wallpaper_camera.maybe_flush(now);
        if self.source.is_some() {
            params.motion[7][3] = 1.0;
            let crop = session.wallpaper_camera.crop(
                [params.screen[0], params.screen[1]],
                params.screen[2],
                cam_parallax,
            );
            session.last_wallpaper_crop = crop;
            params.motion[6] = crop;
            params.motion[7][2] = if session.wallpaper_camera.is_transformed() {
                2.0
            } else {
                1.0
            };
        }
        if let Some(fade) = &session.wallpaper_fade {
            let duration = if fade.fx.is_some() { WALLPAPER_FX } else { WALLPAPER_FADE };
            let progress = fade.first_present.map_or(0.0, |start| {
                ((now - start).as_secs_f32() / duration.as_secs_f32()).min(1.0)
            });
            if let Some(fx) = fade.fx.as_ref().filter(|_| progress < 1.0) {
                // Any non-zero weight keeps the compositor path that samples
                // both wallpapers; the shader then follows the maps.
                params.motion[7][0] = 1.0;
                let [r, g, b] = fx.ember;
                params.wall_fx = [[progress, 1.0, 0.9, 0.0], [r, g, b, fx.seed], [0.0; 4], [0.0; 4]];
            } else if fade.fx.is_some() {
                params.motion[7][0] = 0.0;
            } else {
                // Show the new wallpaper on its first present, then let it settle quickly.
                let remaining = 1.0 - progress;
                params.motion[7][0] = 0.68 * remaining * remaining;
            }
            params.motion[7][1] = fade.aspect;
            params.motion[5] = fade.old_crop;
        }
        let hold_for_proof = matches!(
            self.proof,
            Some((_, Proof::Before | Proof::WaitingForClick))
        );
        let switching = self
            .selector
            .as_ref()
            .is_some_and(|s| s.state != Switch::Idle);
        let hold_titlebar = hold_for_proof || matches!(self.proof, Some((_, Proof::After)));
        session.titlebar.uniforms(
            &mut params,
            &session.window,
            now,
            hold_titlebar,
            !session.fullscreen,
        );
        let dock_hit = |button| match button {
            Some(Button::Dock(i)) if !hold_titlebar => Some(i),
            _ => None,
        };
        let play_state = session
            .home
            .as_ref()
            .map_or(dock::play::State::Idle, home::Home::play_state);
        session.dock.uniforms(
            &mut params,
            &session.window,
            now,
            session.titlebar.elapsed(),
            dock_hit(hovered),
            dock_hit(session.down),
            hold_titlebar,
            play_state,
        );
        let audio_frame = session.audio_bars.as_ref().filter(|_| session.wallpapers.audio_bars()).and_then(|bars| {
            let synced = session
                .last_source_frame
                .is_some_and(|at| now.saturating_duration_since(at) < session.audio_frame_interval * 2);
            let (view, bands, frame) = bars.snapshot(params.screen, now, session.audio_frame_interval, synced);
            params.audio_bar_view = view;
            params.audio_bands = bands;
            frame
        });
        // The last scale lane belongs to a tray button whose sprite has no
        // vertex scale. Use its sentinel to suppress the baked guest card.
        let profile_ready = session.profile.dock_ready();
        let show_profile = session.startup.is_none() || profile_ready;
        if show_profile && session.profile.has_account() {
            params.dock_scale[1][3] = 2.0;
        }
        let clip_tick = session.wallpapers.clip_tick(now);
        let scrolling = session.wallpapers.scrolling(now);
        let fast_scrolling = session.wallpapers.fast_scrolling();
        let fan = session.wallpapers.in_fan();
        if let Some((cache, posters, loops)) = session.wallpapers.posters(&session.window, now) {
            if fan {
                session.gpu.load_fan_previews(cache, posters, now);
            } else {
                session.gpu.load_catalog_art(cache, posters, loops, now, clip_tick, scrolling, fast_scrolling);
            }
        }
        let catalog_hover = match hovered {
            Some(Button::Wallpapers(hit)) if !switching && paint.is_none() => hit,
            _ => wallpapers::Hit::Inside,
        };
        let active = self.selector.as_ref().map_or(0, |s| s.active);
        session.wallpapers.uniforms(
            &mut params,
            &session.window,
            now,
            catalog_hover,
            active,
            switching,
            session.audio.as_ref().map(|audio| audio.playing),
            &session.gpu,
            &session.wallpaper_camera,
        );
        let shimmer = session
            .dock
            .shimmer_wake(session.titlebar.elapsed(), play_state, now)
            .is_some_and(|at| at <= now);
        let active_ui = session.titlebar.animated(now)
            || session.titlebar.decor_animated()
            || shimmer
            || session.profile.specs_animating(now)
            || session.profile.menu_animating(now)
            || session.profile.console_minigame_running()
            || session.dock.animated(now)
            || session.wallpapers.animating(now)
            || session.widgets.as_ref().is_some_and(|w| w.sliding(now))
            || session.coverflow_animating(now);
        let leaving_home = session.titlebar.section_motion(now).is_some_and(|m| m.from == 0);
        let show_clock = !skwd && (session.home_active() || leaving_home && session.home.is_some());
        let show_panels = session.widgets_interactive();
        if let Some(widgets) = &mut session.widgets {
            if let Some((style, clock_24h)) = session.profile.webview_clock() {
                widgets.apply_webview(style, clock_24h);
            }
            if let Some(favorites) = session.profile.webview_favorites() {
                widgets.import_favorites(favorites);
            }
            if let Some(recents) = session.profile.webview_recents() {
                gestor::import_recents(recents);
            }
            if let (Some(icons), Some(home)) = (session.profile.webview_instance_icons(), &mut session.home) {
                home.set_webview_icons(icons);
            }
            // the Favoritas tab of Inicio follows the stars of Mi Colección and the Gestor
            if let Some(home) = &mut session.home {
                home.set_favorites(widgets.favorites().cloned());
            }
            if widgets.sync_display(
                session.profile.ui_settings.show_clock,
                session.profile.ui_settings.clock_show_ampm,
                session.profile.ui_settings.clock_date_override,
                session.profile.ui_settings.language,
            ) {
                session.profile.invalidate();
            }
            if widgets.tick(show_clock, show_panels, now) {
                session.profile.invalidate();
            }
        }
        // the specs bar stays while the instances auto-hide
        let specs_inst = if session.profile.ui_settings.show_home_instances {
            session.home.as_ref().and_then(|home| home.active_instance())
        } else {
            None
        };
        session.profile.set_specs(specs_inst, now);
        session.profile.set_wallpaper_details(
            session
                .wallpapers
                .visible()
                .then(|| session.wallpapers.details_view(&session.window))
                .flatten(),
        );
        let frame_interval = session.active_frame_interval(cam_parallax, now);
        let source_ready = self.source.is_some()
            && session.gpu.shared_frame_ready().ok().flatten().unwrap_or(false);
        let coalesce_ui = source_ready
            && !session.wants_native_cadence(cam_parallax, now)
            && session
                .last_present
                .is_none_or(|at| now >= at + frame_interval.mul_f32(0.75));
        let ui_due = paint.is_some()
            || candidate.is_some()
            || coalesce_ui
            || session.last_present.is_none_or(|at| now >= at + frame_interval);
        if ui_due && session.profile.console_minigame_running() {
            session.profile.step_console_minigame(camera_frame_interval(&session.window), now);
        }
        let widgets = show_clock.then(|| session.widgets.as_ref().zip(session.home.as_ref())).flatten();
        session.profile.paint(
            &session.window, &mut session.gpu.profile, show_profile, session.wallpapers.dim,
            session.titlebar.elapsed(), widgets, show_panels,
            if widgets.is_some() { home_widgets::ClockOcclusion::from_scene(&params) } else { Default::default() },
            console_glass.is_some(),
            session.autohide_opacity,
        );
        if let Some(act) = session.profile.take_wallpaper_details_action() {
            match act {
                profile::WallpaperDetailsAction::Close => session.wallpapers.close_details(),
                profile::WallpaperDetailsAction::Reset => session.wallpapers.reset_details(),
                profile::WallpaperDetailsAction::Set(idx, val) => {
                    session.wallpapers.set_detail_value(idx, val);
                }
                profile::WallpaperDetailsAction::Preview(idx, val) => {
                    session.wallpapers.preview_detail_value(idx, val);
                }
            }
            session.window.request_redraw();
        }
        let grid_out = session.profile.take_grid_output();
        if let Some(idx) = grid_out.select_index
            && let Some(home) = &mut session.home
        {
            home.select_instance(idx, now);
        }
        if let Some((inst, logical_pos)) = grid_out.context_menu
            && let Some(home) = &session.home
        {
            let dpi = f64::from(ui_scale(&session.window));
            let phys = PhysicalPosition::new(logical_pos.x as f64 * dpi, logical_pos.y as f64 * dpi);
            let running = home.game_pid(&inst.path).is_some();
            session.profile.open_carousel_menu(&session.window, &inst, running, phys);
        }
        if grid_out.play_index.is_some()
            && !session.profile.loading()
            && let Some(home) = &mut session.home
        {
            home.play_as(session.profile.account());
        }
        if let Some(path) = &grid_out.unfavorite
            && let Some(widgets) = session.widgets.as_mut()
            && widgets.is_favorite(path)
        {
            widgets.toggle_favorite(path);
        }
        if grid_out.toggle_autohide {
            session.profile.toggle_grid_autohide();
        }
        if grid_out.switch_to_carousel {
            session.profile.set_instance_preset(false);
        }
        if grid_out.create_instance {
            session.profile.open_instance(profile::InstanceMode::Create, None);
        }
        if grid_out.refresh
            && let Some(home) = &mut session.home
        {
            home.refresh_catalog();
        }
        if grid_out.open_trash {
            let folder = minecraft::ika_root().join("papelera");
            let _ = std::fs::create_dir_all(&folder);
            if let Err(error) = std::process::Command::new("explorer.exe").arg(&folder).spawn() {
                eprintln!("Abrir la papelera: {error}");
            }
        }
        if let Some(path) = grid_out.trash_path
            && let Some(home) = &mut session.home
        {
            if home.game_pid(&path).is_some() {
                eprintln!("Cierra el juego antes de eliminar la instancia");
            } else if let Some(instance) = { let found = home.collection().find(|i| i.path == path).cloned(); found } {
                match minecraft::trash(&instance) {
                    Ok(_) => home.refresh_catalog(),
                    Err(error) => eprintln!("Eliminar instancia: {error}"),
                }
            }
        }
        if !session.wallpapers.visible() {
            session.profile.close_wallpaper_menu();
        }
        if let Some((action, info)) = session.profile.take_wallpaper_menu_action() {
            match action {
                profile::MenuAction::WallpaperCopyName => session.profile.copy_text(&info.name),
                profile::MenuAction::WallpaperTogglePlaylist => {
                    if let Some(local) = info.local_index {
                        session.wallpapers.toggle_playlist(local);
                    }
                }
                profile::MenuAction::WallpaperConfigure => {
                    if let Some(local) = info.local_index {
                        session.wallpapers.open_details(local);
                    }
                }
                profile::MenuAction::WallpaperOpenSteam => {
                    if let Some(url) = info.steam_url {
                        if info.local_index.is_none()
                            && let Some(id) = url
                                .strip_prefix("https://steamcommunity.com/sharedfiles/filedetails/?id=")
                                .and_then(|s| s.split('&').next())
                        {
                            session.wallpapers.watch_steam(id, Instant::now());
                        }
                        open_steam_workshop(&url);
                    }
                }
                profile::MenuAction::WallpaperDelete => {
                    if let Some(local) = info.local_index {
                        session.wallpapers.delete_from_disk(local);
                    }
                }
                _ => {}
            }
            session.window.request_redraw();
        }
        if let Some((action, path)) = session.profile.take_menu_action() {
            menu_action(session, action, &path, now);
        }
        if let Some(action) = session.profile.take_console_action() {
            match action {
                profile::ConsoleAction::Detail => {
                    if session.wallpapers.visible() {
                        session.wallpapers.close(now);
                    }
                    session.titlebar.select(1, now);
                }
                profile::ConsoleAction::Select(direction) => {
                    if let Some(home) = &mut session.home {
                        let count = home.collection().len() as i32;
                        if count > 0 {
                            let next = (home.selected() as i32 + direction).rem_euclid(count);
                            home.select_instance(next as usize, now);
                        }
                    }
                }
                profile::ConsoleAction::Launch => {
                    if let Some(home) = &mut session.home {
                        home.play_as(session.profile.account());
                    }
                }
            }
            session.window.request_redraw();
        }
        let outcome = {
            let _alloc_phase = alloc_stats::enter(3);
            session.gpu.draw(
            &session.window,
            &mut params,
            candidate.as_deref(),
            hold_for_proof || switching,
            paint.as_ref(),
            active_ui,
            ui_due,
            audio_frame.is_some(),
            session.wallpaper_camera.parallax_active(cam_parallax),
            session.dock_preview.playback(
                hovered == Some(Button::Dock(dock::WALLPAPERS)) && paint.is_none(),
            ),
        )?
        };
        if outcome != gpu::DrawOutcome::Skipped {
            if source_ready {
                session.last_source_frame = Some(now);
            }
            let audio_presented = if let Some((bars, frame)) = session.audio_bars.as_mut().zip(audio_frame) {
                bars.presented(frame);
                true
            } else {
                false
            };
            session.show()?;
            if paint.is_none() && session.startup.take().is_some() {
                session.gpu.finish_startup();
                println!("Pantalla de carga cerrada ({} ms)", self.epoch.elapsed().as_millis());
            }
            let presented = Instant::now();
            if outcome == gpu::DrawOutcome::Full {
                session.last_camera_present = Some(now);
                // Audio ticks have their own cadence and must not postpone a
                // pending UI repaint when the normal frame deadline isn't due.
                if ui_due || audio_frame.is_none() {
                    session.last_present = Some(now);
                    session.redraw_pending = false;
                }
                session.dock_preview.presented(presented, &session.gpu);
            } else if outcome == gpu::DrawOutcome::VideoOnly {
                session.last_camera_present = Some(now);
            }
            if let Some((start, frames, audio_frames)) = &mut session.present_stats {
                *frames += 1;
                *audio_frames += u32::from(audio_presented);
                let elapsed = presented - *start;
                if elapsed >= Duration::from_secs(1) {
                    println!(
                        "Viewer presents/s: {:.2}",
                        f64::from(*frames) / elapsed.as_secs_f64()
                    );
                    println!(
                        "Audio bar updates/s: {:.2}",
                        f64::from(*audio_frames) / elapsed.as_secs_f64()
                    );
                    *start = presented;
                    *frames = 0;
                    *audio_frames = 0;
                }
            }
            if let Some(picker) = &mut session.titlebar.picker {
                picker.presented(presented);
            }
            session.wallpapers.presented(presented);
            session.profile.presented(presented);
            if let Some(fade) = &mut session.wallpaper_fade {
                if params.motion[7][0] == 0.0 {
                    session.wallpaper_fade = None;
                    session.gpu.finish_wallpaper_fade();
                } else {
                    fade.first_present.get_or_insert(presented);
                }
            }
            if let Some(startup) = &mut session.startup {
                // The cover stays opaque until dock cards, wallpaper, and the
                // home instance carousel have all been submitted in the same frame.
                let home_ready = session.home.as_ref().is_none_or(home::Home::startup_ready);
                startup.presented(
                    presented,
                    profile_ready && home_ready && session.gpu.startup_dock_ready(),
                );
            }
            session.last_frame = Some(i);
            if let Some(selector) = self
                .selector
                .as_mut()
                .filter(|s| s.state == Switch::PinFrame)
            {
                // Keep the imported texture readable by withholding its used fence.
                // Its owner can exit; the viewer reuses that allocation until attach.
                let file = selector
                    .folder
                    .join(format!("request-{}", selector.generation));
                let temp = file.with_extension("tmp");
                std::fs::write(
                    &temp,
                    selector.choice.map_or_else(String::new, |i| i.to_string()),
                )?;
                std::fs::rename(temp, file)?;
                selector.state = Switch::Waiting;
                if let Some(wake) = &self.wake {
                    wake.request();
                }
            }
            if let (Some(file), Some((_, stage))) = (candidate, &mut self.proof) {
                println!("{} frame={} blur={}", file.display(), i, session.blur);
                *stage = match stage {
                    Proof::Home(0) => {
                        session
                            .home
                            .as_mut()
                            .unwrap()
                            .activate(home::Hit::Next, Instant::now());
                        Proof::Home(1)
                    }
                    Proof::Home(_) => Proof::HomeDone,
                    Proof::Before => Proof::WaitingForClick,
                    Proof::After => {
                        let now = Instant::now();
                        self.epoch = now - proof_time;
                        Proof::Moving(now)
                    }
                    _ => Proof::Done,
                };
            }
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drain submitted frames before releasing the surface and shared source.
        if let Some(mut session) = self.session.take() {
            session.wallpaper_camera.flush();
            if self.proof.is_none()
                && let Some(home) = &session.home
                && let Err(error) = home.save()
            {
                eprintln!("Perfil Minecraft: {error}");
            }
            if let Err(error) = session.gpu.finish() {
                self.error.get_or_insert(error);
            }
        }
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.session.is_none()
            && let Err(error) = self.open(events)
        {
            self.error = Some(error);
            events.exit();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(session) = self.session.as_mut().filter(|s| s.window.id() == id) else {
            return;
        };
        if let WindowEvent::CursorMoved { position, .. } = &event {
            let cam_parallax = self.proof.is_none()
                && self.source.is_some_and(|s| !s.native_parallax);
            let modal_open = session.wallpapers.visible()
                || session.profile.panel.is_some()
                || session.titlebar.picker.is_some()
                || session.titlebar.notification_open;
            if !modal_open
                && session.wallpaper_camera.set_cursor(&session.window, *position)
                && session.wallpaper_camera.parallax_active(cam_parallax)
            {
                session.window.request_redraw();
            }
        }
        if (self.pending_source.is_some()
            || session
                .startup
                .as_ref()
                .is_some_and(startup::Startup::loading))
            && matches!(
                &event,
                WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::KeyboardInput { .. }
            )
        {
            // Match the WebView: the cover blocks input until Home is ready,
            // then the leaves are decorative and do not intercept it.
            return;
        }
        // Menu input is modal over Home. The titlebar and dock retain their own hit targets.
        if session.profile.panel.is_some() {
            match &event {
                WindowEvent::MouseInput { state:ElementState::Pressed, button:MouseButton::Left,.. } => {
                    if let Some(hit)=session.cursor.and_then(|p|session.unobstructed_chrome(p)) {
                        let already_open=matches!((hit,session.profile.panel),
                            (Button::Dock(dock::PREFERENCES),Some(profile::Panel::Preferences))
                            | (Button::Dock(dock::FRIENDS),Some(profile::Panel::Friends))
                            | (Button::Dock(dock::GROUPS),Some(profile::Panel::Groups)));
                        if already_open {
                            session.profile.dismiss(Instant::now());
                            session.down=None;
                            session.window.request_redraw();
                            return;
                        }
                        session.profile.close();
                    }
                }
                _ => {}
            }
        }
        if session.profile.event(&session.window, &event)
            && !matches!(&event,WindowEvent::CursorMoved{..}|WindowEvent::CursorLeft{..}) {
            return;
        }
        let cursor = if let WindowEvent::CursorMoved { position, .. } = &event {
            Some(*position)
        } else {
            session.cursor_position()
        };
        if session.profile.menu_event(&session.window, cursor, &event) {
            if let WindowEvent::CursorMoved { position, .. } = event {
                session.cursor = Some(position);
            }
            session.down = None;
            session.window.request_redraw();
            return;
        }
        if session.wallpapers.visible()
            && session.profile.wallpaper_details_event(&session.window, cursor, &event)
        {
            if let WindowEvent::CursorMoved { position, .. } = event {
                session.cursor = Some(position);
            }
            session.down = None;
            session.window.request_redraw();
            return;
        }
        // Right click on a wallpaper card opens its context menu.
        if let WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } = &event
            && session.wallpapers.visible()
            && !session.wallpapers.dragging()
            && let Some(p) = cursor
            && let wallpapers::Hit::Apply(i) = session.wallpapers.hit(&session.window, p, Instant::now(), session.audio.is_some())
            && let Some(info) = session.wallpapers.context_info(i)
        {
            session.profile.open_wallpaper_menu(&session.window, info, p);
            session.window.request_redraw();
            return;
        }
        // Right click on the desktop grid's free background: its menu (Ver, Ordenar por, Nuevo...)
        if let WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } = &event
            && session.home_active()
            && !session.wallpapers.in_skwd()
            && let Some(p) = cursor
            && !session.profile.console_covers(&session.window, p)
            && session.profile.grid_background_menu(&session.window, p)
        {
            session.window.request_redraw();
            return;
        }
        // Right click on a carousel card opens its WebView2 menu.
        if let WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } = &event
            && session.home_active()
            && session.profile.panel.is_none()
            && let Some(p) = cursor
            && let Some(Button::Home(home::Hit::Card(offset))) = session.hovered()
            && let Some(home) = &session.home
            && let Some(instance) = home.card_at(offset).cloned()
        {
            let running = home.game_pid(&instance.path).is_some();
            session.profile.open_carousel_menu(&session.window, &instance, running, p);
            session.window.request_redraw();
            return;
        }
        // Ctrl + wheel over the specs strip or the console zooms its text.
        if let WindowEvent::MouseWheel { delta, .. } = &event
            && control_is_down(session)
            && session.profile.panel.is_none()
            && let Some(p) = cursor
        {
            let steps = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32,
            };
            if steps != 0.0 {
                let console_obscured = session.wallpapers.covers(&session.window, p)
                    || session.titlebar.picker.is_some()
                    || matches!(
                        session.titlebar.hit(p, &session.window, !session.fullscreen, Instant::now()),
                        Some(titlebar::Hit::NotificationPanel)
                    );
                if session.titlebar.on_gestor()
                    && !console_obscured
                    && session.profile.gestor_wheel(&session.window, p, steps)
                {
                    session.window.request_redraw();
                    return;
                }
                if session.console_view() != profile::ConsoleView::Hidden
                    && !console_obscured
                    && session.profile.console_wheel(&session.window, p, steps)
                {
                    session.window.request_redraw();
                    return;
                }
                if !session.wallpapers.visible()
                    && session.profile.specs_wheel(&session.window, p, steps)
                {
                    session.window.request_redraw();
                    return;
                }
            }
        }
        if session.profile.oneko_event(&session.window, cursor, &event) {
            if let WindowEvent::CursorMoved { position, .. } = event {
                session.cursor = Some(position);
            } else if matches!(event, WindowEvent::MouseInput { .. }) {
                session.down = None;
            }
            return;
        }
        let console_covers_cursor = session.console_view() != profile::ConsoleView::Hidden
            && cursor.is_some_and(|p| session.profile.console_covers(&session.window, p));
        let widgets_blocks = !session.profile.console_captured()
            && !console_covers_cursor
            && cursor.is_some_and(|p| {
                session.widgets_interactive()
                    && session.widgets.as_ref().zip(session.home.as_ref()).is_some_and(|(widgets, home)| {
                        widgets.blocks(&session.window, p, Instant::now(), home)
                    })
            });
        let pointer_for_console = !session.wallpapers.dragging() && session.down.is_none();
        if session.profile.invite_event(&session.window, cursor, &event) {
            if matches!(event, WindowEvent::MouseInput { .. }) {
                session.down = None;
            }
            return;
        }
        let widgets_editing = session.widgets.as_ref().is_some_and(|w| w.collection_editing());
        let allow_console_event = (!widgets_blocks
            || matches!(event, WindowEvent::KeyboardInput { .. }) && !widgets_editing)
            && session.profile.panel.is_none()
            && session.console_view() != profile::ConsoleView::Hidden
            && (pointer_for_console
                || !matches!(
                    event,
                    WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
                ));
        if allow_console_event {
            let over_notif = cursor.is_some_and(|p| {
                matches!(
                    session.titlebar.hit(p, &session.window, !session.fullscreen, Instant::now()),
                    Some(titlebar::Hit::NotificationPanel)
                )
            });
            let pointer_obscured = session.titlebar.picker.is_some()
                || over_notif
                || cursor.is_some_and(|p| session.wallpapers.covers(&session.window, p));
            let allow_dino_keys = (!session.wallpapers.visible() && session.titlebar.picker.is_none())
                || (!session.wallpapers.editing() && session.profile.console_minigame_running());
            let allow_egui_keys = !session.wallpapers.editing() && session.titlebar.picker.is_none();
            if session.profile.console_event(
                &session.window, cursor, &event, pointer_obscured, allow_dino_keys, allow_egui_keys,
            ) {
                if let WindowEvent::CursorMoved { position, .. } = event {
                    let was = session.hovered();
                    session.cursor = Some(position);
                    if was != session.hovered() {
                        session.window.request_redraw();
                    }
                } else if matches!(event, WindowEvent::MouseInput { .. }) {
                    session.down = None;
                    if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
                        session.wallpapers.blur_editing();
                    }
                }
                return;
            }
        }
        let allow_cmp_event = session.profile.panel.is_none()
            && !session.wallpapers.in_skwd()
            && session.profile.comparador_active()
            && (!session.wallpapers.dragging() && session.down.is_none()
                || !matches!(
                    event,
                    WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
                ));
        if allow_cmp_event {
            let over_titlebar = cursor.is_some_and(|p| {
                session.titlebar.hit(p, &session.window, !session.fullscreen, Instant::now()).is_some()
            });
            let over_dock = cursor.is_some_and(|p| dock::hit(&session.window, p).is_some());
            let pointer_obscured = session.titlebar.picker.is_some()
                || over_titlebar
                || over_dock
                || cursor.is_some_and(|p| session.wallpapers.covers(&session.window, p));
            let allow_egui_keys = !session.wallpapers.editing() && session.titlebar.picker.is_none();
            if session.profile.comparador_event(
                &session.window, cursor, &event, pointer_obscured, allow_egui_keys,
            ) {
                if let WindowEvent::CursorMoved { position, .. } = event {
                    let was = session.hovered();
                    session.cursor = Some(position);
                    if was != session.hovered() {
                        session.window.request_redraw();
                    }
                } else if matches!(event, WindowEvent::MouseInput { .. }) {
                    session.down = None;
                    if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
                        session.wallpapers.blur_editing();
                    }
                }
                return;
            }
        }
        let allow_srv_event = session.profile.panel.is_none()
            && !session.wallpapers.in_skwd()
            && session.profile.servidores_active()
            && (!session.wallpapers.dragging() && session.down.is_none()
                || !matches!(
                    event,
                    WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
                ));
        if allow_srv_event {
            let over_titlebar = cursor.is_some_and(|p| {
                session.titlebar.hit(p, &session.window, !session.fullscreen, Instant::now()).is_some()
            });
            let over_dock = cursor.is_some_and(|p| dock::hit(&session.window, p).is_some());
            let pointer_obscured = session.titlebar.picker.is_some()
                || over_titlebar
                || over_dock
                || cursor.is_some_and(|p| session.wallpapers.covers(&session.window, p));
            let allow_egui_keys = !session.wallpapers.editing() && session.titlebar.picker.is_none();
            if session.profile.servidores_event(
                &session.window, cursor, &event, pointer_obscured, allow_egui_keys,
            ) {
                if let WindowEvent::CursorMoved { position, .. } = event {
                    let was = session.hovered();
                    session.cursor = Some(position);
                    if was != session.hovered() {
                        session.window.request_redraw();
                    }
                } else if matches!(event, WindowEvent::MouseInput { .. }) {
                    session.down = None;
                    if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
                        session.wallpapers.blur_editing();
                    }
                }
                return;
            }
        }
        let allow_mgr_event = session.profile.panel.is_none()
            && !session.wallpapers.in_skwd()
            && session.profile.gestor_active()
            && (!session.wallpapers.dragging() && session.down.is_none()
                || !matches!(
                    event,
                    WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
                ));
        if allow_mgr_event {
            let over_titlebar = cursor.is_some_and(|p| {
                session.titlebar.hit(p, &session.window, !session.fullscreen, Instant::now()).is_some()
            });
            let over_dock = cursor.is_some_and(|p| dock::hit(&session.window, p).is_some());
            let pointer_obscured = session.titlebar.picker.is_some()
                || over_titlebar
                || over_dock
                || cursor.is_some_and(|p| session.wallpapers.covers(&session.window, p));
            let allow_egui_keys = !session.wallpapers.editing() && session.titlebar.picker.is_none();
            if session.profile.gestor_event(
                &session.window, cursor, &event, pointer_obscured, allow_egui_keys,
            ) {
                if let WindowEvent::CursorMoved { position, .. } = event {
                    let was = session.hovered();
                    session.cursor = Some(position);
                    if was != session.hovered() {
                        session.window.request_redraw();
                    }
                } else if matches!(event, WindowEvent::MouseInput { .. }) {
                    session.down = None;
                    if matches!(event, WindowEvent::MouseInput { state: ElementState::Pressed, .. }) {
                        session.wallpapers.blur_editing();
                    }
                }
                return;
            }
        }
        let now = Instant::now();
        if session.widgets_interactive() && self.pending_source.is_none()
            && session.startup.as_ref().is_none_or(|startup| !startup.loading())
        {
            let ctrl = matches!(event, WindowEvent::MouseWheel { .. }) && control_is_down(session);
            let pointer = matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. })
                .then(|| session.cursor_position()).flatten();
            let home = session.home.as_mut().unwrap();
            let widgets = session.widgets.as_mut().unwrap();
            match &event {
                WindowEvent::CursorMoved { position, .. } => {
                    let icon = widgets.moved(&session.window, *position, now, home);
                    // Edge entry may start a slide even before it covers the pointer.
                    session.window.request_redraw();
                    if let Some(icon) = icon {
                        session.cursor = Some(*position);
                        session.window.set_cursor(icon);
                        return;
                    }
                    if let Some(previous) = session.cursor
                        && widgets.blocks(&session.window, previous, now, home)
                    {
                        session.window.set_cursor(CursorIcon::Default);
                    }
                }
                WindowEvent::MouseInput { state, button: button @ (MouseButton::Left | MouseButton::Right), .. }
                    if let Some(p) = pointer =>
                {
                    let (handled, action) = widgets.button(
                        &session.window, p, now, state.is_pressed(), *button == MouseButton::Right, home,
                    );
                    if handled {
                        session.down = None;
                        session.cursor = Some(p);
                        session.window.request_redraw();
                        match action {
                            Some(home_widgets::Action::Instance(index)) => home.select_instance(index, now),
                            Some(home_widgets::Action::InstanceFolder(index)) => {
                                if let Some(instance) = home.collection().nth(index) {
                                    if let Err(error) = std::process::Command::new("explorer.exe").arg(&instance.path).spawn() {
                                        eprintln!("Carpeta de instancia: {error}");
                                    }
                                }
                            }
                            Some(home_widgets::Action::Folder) => {
                                if let Some(instance) = home.collection().nth(home.selected()) {
                                    match std::process::Command::new("explorer.exe").arg(minecraft::game_folder(instance)).spawn() {
                                        Ok(_) => widgets.record(format!("Carpeta abierta: {}", instance.name)),
                                        Err(error) => eprintln!("Carpeta de Minecraft: {error}"),
                                    }
                                }
                            }
                            Some(home_widgets::Action::Create) => session.profile.open_instance(profile::InstanceMode::Create, None),
                            Some(home_widgets::Action::Shortcut(1)) => {
                                if let Some(instance) = home.active_instance() {
                                    let game = minecraft::game_folder(instance);
                                    let mods = game.join("mods");
                                    let folder = if mods.is_dir() { mods } else { game };
                                    if let Err(error) = std::process::Command::new("explorer.exe").arg(folder).spawn() {
                                        eprintln!("Carpeta de mods: {error}");
                                    }
                                }
                            }
                            Some(home_widgets::Action::Shortcut(2 | 3)) => {
                                let mode = if matches!(action, Some(home_widgets::Action::Shortcut(2))) {
                                    profile::InstanceMode::Edit
                                } else { profile::InstanceMode::Copy };
                                session.profile.open_instance(mode, home.active_instance().cloned());
                            }
                            _ => {}
                        }
                        return;
                    }
                }
                WindowEvent::MouseWheel { delta, .. } if let Some(p) = pointer => {
                    let delta = match delta {
                        MouseScrollDelta::LineDelta(_, y) => *y,
                        MouseScrollDelta::PixelDelta(p) => (p.y / 120.) as f32,
                    };
                    if widgets.wheel(&session.window, p, now, ctrl, delta, home) {
                        session.window.request_redraw();
                        return;
                    }
                }
                WindowEvent::KeyboardInput { event, .. }
                    if widgets.collection_editing() && event.state.is_pressed()
                        && !matches!(event.physical_key, PhysicalKey::Code(KeyCode::ControlLeft | KeyCode::ControlRight)) =>
                {
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape | NamedKey::Enter) => widgets.dismiss_collection_input(&session.window, now),
                        Key::Named(NamedKey::Backspace) => widgets.collection_backspace(),
                        Key::Character(key) if session.ctrl && key.eq_ignore_ascii_case("v") => {
                            if let Some(text) = clipboard_text() {
                                widgets.collection_input(&text);
                            }
                        }
                        _ if !session.ctrl => {
                            if let Some(text) = &event.text {
                                widgets.collection_input(text);
                            }
                        }
                        _ => {}
                    }
                    session.window.request_redraw();
                    return;
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state.is_pressed() && event.logical_key == Key::Named(NamedKey::Escape)
                        && !home.editing() && widgets.close(now) =>
                {
                    session.window.request_redraw();
                    return;
                }
                _ => {}
            }
        }
        if let Some(widgets) = &mut session.widgets {
            match event {
                WindowEvent::CursorLeft { .. } => widgets.leave(now, false),
                WindowEvent::Focused(false) => widgets.leave(now, true),
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => session.profile.invalidate(),
                _ => {}
            }
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(size) => {
                if session.window.is_minimized() != Some(true) {
                    if !session.fullscreen && !session.window.is_maximized() {
                        session.window.set_maximized(true);
                    }
                    session.gpu.resize(size);
                }
                session.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => session.window.request_redraw(),
            WindowEvent::Moved(_) => {
                session.frame_interval = ui_frame_interval(&session.window);
                session.audio_frame_interval = audio_frame_interval(&session.window);
                session.titlebar.frame = session.frame_interval;
            }
            WindowEvent::Occluded(occluded) => {
                session.occluded = occluded;
                if occluded && session.shown {
                    session.titlebar.pause();
                } else {
                    session.window.request_redraw();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                session.shift = modifiers.state().shift_key();
                session.ctrl = modifiers.state().control_key();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let cursor = session.cursor.or_else(|| {
                    let mut point = POINT::default();
                    unsafe {
                        GetCursorPos(&mut point).ok()?;
                        ScreenToClient(titlebar::window_handle(&session.window).ok()?, &mut point)
                            .as_bool()
                            .then(|| PhysicalPosition::new(point.x as f64, point.y as f64))
                    }
                });
                if let Some(pos) = cursor {
                    session.cursor = Some(pos);
                }
                if control_is_down(session)
                    && session.titlebar.picker.is_none()
                    && !session.wallpapers.visible()
                    && session.profile.panel.is_none()
                    && let Some(cursor) = session.cursor
                {
                    let amount = match delta {
                        MouseScrollDelta::LineDelta(_, lines) => lines,
                        MouseScrollDelta::PixelDelta(position) => {
                            (position.y as f32 / 120.0).clamp(-4.0, 4.0)
                        }
                    };
                    let now = Instant::now();
                    let carousel_zoomed = session.home_pointer_clear(cursor, now)
                        && session
                            .home
                            .as_mut()
                            .is_some_and(|home| home.zoom(&session.window, cursor, amount, now));
                    if carousel_zoomed
                        || (session.pointer_over_wallpaper(cursor, self.source)
                            && session.wallpaper_camera.zoom(amount, now))
                    {
                        session.window.request_redraw();
                    }
                } else if session.wallpapers.visible() {
                    if session.wallpapers.in_skwd()
                        && !cursor.is_some_and(|p| session.wallpapers.covers(&session.window, p))
                    {
                        return;
                    }
                    let pixels = match delta {
                        MouseScrollDelta::LineDelta(cols, rows) => {
                            let rows = if session.wallpapers.in_skwd() && cols.abs() > rows.abs() { cols } else { rows };
                            rows * 80.0 * ui_scale(&session.window)
                        }
                        MouseScrollDelta::PixelDelta(position)
                            if session.wallpapers.in_skwd() && position.x.abs() > position.y.abs() => position.x as f32,
                        MouseScrollDelta::PixelDelta(position) => position.y as f32,
                    };
                    session.wallpapers.scroll(&session.window, -pixels, now);
                    session.window.request_redraw();
                } else if let Some(picker) = &mut session.titlebar.picker {
                    let delta = match delta {
                        MouseScrollDelta::LineDelta(_, lines) => lines * 36.0,
                        MouseScrollDelta::PixelDelta(p) => {
                            (p.y / f64::from(ui_scale(&session.window))) as f32
                        }
                    };
                    picker.scroll(&session.window, -delta);
                    session.window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let was = session.hovered();
                session.cursor = Some(position);
                if session.wallpapers.drag_skwd_bar(&session.window, position)
                    || session.wallpapers.drag_scroll(&session.window, position)
                    || session.wallpapers.drag_move(&session.window, position)
                {
                    session.window.request_redraw();
                    return;
                }
                if session.down == Some(Button::Wallpapers(wallpapers::Hit::Dim)) {
                    session.wallpapers.dim_at(&session.window, position.x);
                    session.window.request_redraw();
                }
                let hover = session.hovered();
                if hover != Some(Button::Dock(dock::WALLPAPERS)) {
                    session.dock_preview.leave(Instant::now(), &mut session.gpu);
                }
                if was != hover {
                    if self.proof.is_none() {
                        Self::prepare_selector(
                            &mut self.selector,
                            &self.wake,
                            Self::hover_preview(hover),
                        );
                    }
                    session.window.set_cursor(CursorIcon::Default);
                    session.window.request_redraw();
                }
            }
            WindowEvent::CursorLeft { .. } if session.wallpapers.dragging() => (),
            WindowEvent::CursorLeft { .. } => {
                session.dock_preview.leave(Instant::now(), &mut session.gpu);
                if let (Some(selector), Some(wake)) = (&mut self.selector, &self.wake) {
                    selector.prepare(None, wake);
                }
                session.wallpapers.end_scroll();
                session.wallpapers.end_move();
                session.cursor = None;
                session.down = None;
                session.window.set_cursor(CursorIcon::Default);
                session.window.request_redraw();
            }
            WindowEvent::Focused(true) => {
                session.wallpapers.on_focus(Instant::now());
            }
            WindowEvent::Focused(false) => {
                session.dock_preview.leave(Instant::now(), &mut session.gpu);
                if let (Some(selector), Some(wake)) = (&mut self.selector, &self.wake) {
                    selector.prepare(None, wake);
                }
                session.wallpapers.end_scroll();
                session.wallpapers.end_move();
                session.wallpapers.end_skwd_bar();
                session.cursor = None;
                session.down = None;
                session.ctrl = false;
                session.shift = false;
                session.last_click = None;
                session.window.set_cursor(CursorIcon::Default);
                session.window.request_redraw();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let hovered = session.hovered();
                if state == ElementState::Released && session.wallpapers.end_skwd_bar() {
                    session.down = None;
                    session.window.request_redraw();
                    return;
                }
                if state == ElementState::Released
                    && matches!(
                        session.down,
                        Some(Button::Wallpapers(wallpapers::Hit::Scrollbar(_) | wallpapers::Hit::Header))
                    )
                {
                    session.down = None;
                    session.wallpapers.end_scroll();
                    session.wallpapers.end_move();
                    session.window.set_cursor(CursorIcon::Default);
                    session.window.request_redraw();
                    return;
                }
                if state == ElementState::Pressed
                    && hovered != Some(Button::Home(home::Hit::Search))
                    && let Some(home) = &mut session.home
                {
                    home.search_blur();
                }
                match state {
                    ElementState::Pressed => {
                        let now = Instant::now();
                        let cursor_pos = session.cursor.or_else(|| {
                            let mut point = POINT::default();
                            unsafe {
                                GetCursorPos(&mut point).ok()?;
                                ScreenToClient(
                                    titlebar::window_handle(&session.window).ok()?,
                                    &mut point,
                                )
                                .as_bool()
                                .then(|| PhysicalPosition::new(point.x as f64, point.y as f64))
                            }
                        });
                        if let Some(pos) = cursor_pos {
                            session.cursor = Some(pos);
                        }
                        if control_is_down(session)
                            && let Some(pos) = session.cursor
                            && session.home_pointer_clear(pos, now)
                            && let Some(home) = &mut session.home
                            && !home.is_over_toolbar(&session.window, pos, now)
                            && home.is_over_carousel(&session.window, pos, now)
                        {
                            let is_double_click =
                                session.last_click.map_or(false, |(prev_time, prev_pos)| {
                                    now.saturating_duration_since(prev_time)
                                        <= Duration::from_millis(400)
                                        && (prev_pos.x - pos.x).hypot(prev_pos.y - pos.y) <= 10.0
                                });
                            if is_double_click {
                                session.last_click = None;
                                session.down = None;
                                if home.reset_zoom(now) {
                                    session.window.request_redraw();
                                }
                                return;
                            } else {
                                session.last_click = Some((now, pos));
                            }
                        } else if let Some(pos) = session.cursor {
                            session.last_click = Some((now, pos));
                        }
                        if self.proof.is_none() {
                            Self::prepare_selector(
                                &mut self.selector,
                                &self.wake,
                                Self::hover_preview(hovered),
                            );
                        }
                        session.down = hovered;
                        if let (Some(Button::Wallpapers(hit)), Some(pos)) = (hovered, session.cursor)
                            && session.wallpapers.start_skwd_bar(&session.window, pos, hit)
                        {
                            session.window.request_redraw();
                            return;
                        }
                        if hovered == Some(Button::Dock(dock::PLAY)) {
                            session.dock.play_pointer_down(now);
                        }
                        if matches!(
                            hovered,
                            Some(Button::Wallpapers(wallpapers::Hit::Scrollbar(_)))
                        ) && let Some(p) = session.cursor
                        {
                            session.wallpapers.start_scroll(&session.window, p, now);
                        }
                        if hovered == Some(Button::Wallpapers(wallpapers::Hit::Header))
                            && let Some(p) = session.cursor
                        {
                            session.wallpapers.start_move(&session.window, p);
                        }
                        if hovered == Some(Button::Wallpapers(wallpapers::Hit::Dim))
                            && let Some(p) = session.cursor
                        {
                            session.wallpapers.dim_at(&session.window, p.x);
                        }
                    }
                    ElementState::Released => {
                        let pressed = session.down.take();
                        if let Some(button) = pressed.filter(|_| pressed == hovered) {
                            if session.wallpapers.in_skwd() && matches!(button,
                                Button::Dock(_) | Button::Chrome(titlebar::Hit::Tab(_))
                                    | Button::Chrome(titlebar::Hit::Window(titlebar::Control::Notify | titlebar::Control::Monitor))
                            ) {
                                session.wallpapers.close(now);
                                if button == Button::Dock(dock::WALLPAPERS) {
                                    session.window.request_redraw();
                                    return;
                                }
                            }
                            match button {
                                Button::Blur => self.toggle(),
                                Button::Next => self.next(),
                                Button::Dock(dock::WALLPAPERS) => {
                                    if let Err(error) = self.open_wallpapers() {
                                        self.error = Some(error);
                                        events.exit();
                                    }
                                }
                                Button::Dock(dock::PLAY) => {
                                    if let Some(home) = &mut session.home && !session.profile.loading() {
                                        home.play_as(session.profile.account());
                                        switch_to_home_on_play(&mut session.titlebar, Instant::now());
                                    }
                                }
                                Button::Dock(dock::PROFILE) => {
                                    session.profile.open(profile::Panel::Profile);
                                }
                                Button::Dock(dock::PREFERENCES) => session.profile.open(profile::Panel::Preferences),
                                Button::Dock(dock::FRIENDS) => session.profile.open(profile::Panel::Friends),
                                Button::Dock(dock::GROUPS) => session.profile.open(profile::Panel::Groups),
                                Button::Dock(dock::EXPORT | dock::EDIT) => {
                                    let mode = if button == Button::Dock(dock::EXPORT) {
                                        profile::InstanceMode::Export
                                    } else { profile::InstanceMode::Edit };
                                    session.profile.open_instance(mode, session.home.as_ref().and_then(home::Home::active_instance).cloned());
                                }
                                Button::Dock(dock::FOLDER) => {
                                    if let Some(instance) = session.home.as_ref().and_then(home::Home::active_instance)
                                        && let Err(error) = std::process::Command::new("explorer.exe").arg(minecraft::game_folder(instance)).spawn()
                                    {
                                        eprintln!("Carpeta de Minecraft: {error}");
                                    }
                                }
                                Button::Dock(dock::MORE) => {
                                    if let Some(home) = &session.home
                                        && let Some(instance) = home.active_instance().cloned()
                                    {
                                        let running = home.game_pid(&instance.path).is_some();
                                        let (x, y) = dock::button_top(&session.window, dock::MORE);
                                        session.profile.toggle_dock_menu(&instance, running, egui::pos2(x, y));
                                    }
                                }
                                Button::Dock(i) => dock::open_link(i),
                                Button::Home(home::Hit::Create) => {
                                    session.profile.open_instance(profile::InstanceMode::Create, None);
                                }
                                Button::Home(hit) => {
                                    if let Some(home) = &mut session.home {
                                        home.activate(hit, Instant::now());
                                    }
                                }
                                Button::Wallpapers(hit) => self.activate_wallpapers(hit),
                                Button::Chrome(titlebar::Hit::Tab(index)) => {
                                    if index != 0
                                        && let Some(home) = &mut session.home
                                    {
                                        home.search_blur();
                                        if home.editing() {
                                            home.cancel();
                                        }
                                    }
                                    session.titlebar.select(index, Instant::now());
                                    session.window.request_redraw();
                                }
                                Button::Chrome(titlebar::Hit::Window(
                                    titlebar::Control::Notify,
                                )) => {
                                    session.titlebar.toggle_notification(Instant::now());
                                    if session.titlebar.notification_open {
                                        session.profile.check_incoming_invite();
                                    }
                                    session.window.request_redraw();
                                }
                                Button::Chrome(titlebar::Hit::NotificationPanel) => (),
                                Button::Chrome(titlebar::Hit::Window(
                                    titlebar::Control::Minimize,
                                )) => {
                                    session.window.set_minimized(true);
                                }
                                Button::Chrome(titlebar::Hit::Window(
                                    titlebar::Control::Monitor,
                                )) => {
                                    if let Err(error) =
                                        session.titlebar.open_picker(&session.window)
                                    {
                                        self.error = Some(error);
                                        events.exit();
                                    }
                                    session.window.request_redraw();
                                }
                                Button::Chrome(titlebar::Hit::Picker(hit)) => {
                                    if let Some(picker) = &mut session.titlebar.picker {
                                        picker.activate(&session.window, hit, Instant::now());
                                        session.window.request_redraw();
                                    }
                                }
                                Button::Chrome(titlebar::Hit::Window(titlebar::Control::Close)) => {
                                    events.exit()
                                }
                            }
                            if let Some(s) = &self.session {
                                s.window.request_redraw();
                            }
                            return;
                        }
                    }
                }
                if state == ElementState::Pressed
                    && !matches!(
                        hovered,
                        Some(Button::Chrome(
                            titlebar::Hit::Window(titlebar::Control::Notify)
                                | titlebar::Hit::NotificationPanel
                        ))
                    )
                {
                    session.titlebar.notification_open = false;
                }
                session.window.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. }
                if matches!(event.logical_key, Key::Named(NamedKey::Control)) =>
            {
                // Keep a local fallback for wheel events. Some Windows pointer
                // drivers deliver the wheel before the corresponding
                // ModifiersChanged notification.
                session.ctrl = event.state.is_pressed();
            }
            WindowEvent::KeyboardInput { event, .. }
                if matches!(
                    event.physical_key,
                    PhysicalKey::Code(KeyCode::ControlLeft | KeyCode::ControlRight)
                ) =>
            {
                session.ctrl = event.state.is_pressed();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if session.wallpapers.in_skwd() {
                    let editing = session.wallpapers.editing();
                    let mut apply = None;
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape) if editing => session.wallpapers.blur_editing(),
                        Key::Named(NamedKey::Escape) => session.wallpapers.skwd_back(),
                        Key::Named(NamedKey::Enter) if editing => session.wallpapers.blur_editing(),
                        Key::Named(NamedKey::Enter) if !event.repeat => apply = session.wallpapers.skwd_apply(),
                        Key::Named(NamedKey::Backspace) => session.wallpapers.backspace(),
                        Key::Named(NamedKey::ArrowRight) if !editing => session.wallpapers.skwd_step(1),
                        Key::Named(NamedKey::ArrowLeft) if !editing => session.wallpapers.skwd_step(-1),
                        Key::Named(NamedKey::ArrowDown) if !editing => session.wallpapers.skwd_step(3),
                        Key::Named(NamedKey::ArrowUp) if !editing => session.wallpapers.skwd_step(-3),
                        Key::Named(NamedKey::PageDown) if !editing => session.wallpapers.skwd_step(10),
                        Key::Named(NamedKey::PageUp) if !editing => session.wallpapers.skwd_step(-10),
                        Key::Character(key) if !editing && key.eq_ignore_ascii_case("m") => {
                            session.wallpapers.skwd_cycle_mode(if session.shift { -1 } else { 1 });
                        }
                        Key::Character(key) if !editing && key.eq_ignore_ascii_case("g") => session.wallpapers.skwd_cycle_shape(),
                        Key::Character(key) if !editing && key.eq_ignore_ascii_case("v") => session.wallpapers.skwd_cycle_variant(),
                        Key::Character(key) if editing && session.ctrl && key.eq_ignore_ascii_case("v") => {
                            if let Some(text) = clipboard_text() { session.wallpapers.key_text(text.trim()); }
                        }
                        _ => {
                            if let Some(text) = &event.text { session.wallpapers.key_text(text); }
                        }
                    }
                    session.window.request_redraw();
                    if let Some(index) = apply { self.switch_to(Some(index)); }
                    return;
                }
                if session.wallpapers.visible() {
                    match event.logical_key {
                        Key::Named(NamedKey::Escape) => session.wallpapers.close(Instant::now()),
                        Key::Named(NamedKey::Backspace) => session.wallpapers.backspace(),
                        Key::Named(NamedKey::Enter) if session.wallpapers.editing() => {
                            session.wallpapers.submit();
                        }
                        Key::Character(ref key)
                            if session.ctrl
                                && key.eq_ignore_ascii_case("v")
                                && session.wallpapers.editing() =>
                        {
                            if let Some(text) = clipboard_text() {
                                session.wallpapers.key_text(text.trim());
                            }
                        }
                        _ => {
                            if let Some(text) = &event.text {
                                session.wallpapers.key_text(text);
                            }
                        }
                    }
                    session.window.request_redraw();
                    return;
                }
                if session.home_active()
                    && session.titlebar.picker.is_none()
                    && let Some(home) = &mut session.home
                    && home.searching()
                {
                    match event.logical_key {
                        Key::Named(NamedKey::Escape) => home.search_escape(),
                        Key::Named(NamedKey::Backspace) => home.search_backspace(),
                        Key::Named(NamedKey::Enter) if !event.repeat => home.search_blur(),
                        Key::Named(NamedKey::ArrowLeft) => home.activate(home::Hit::Prev, Instant::now()),
                        Key::Named(NamedKey::ArrowRight) => home.activate(home::Hit::Next, Instant::now()),
                        Key::Character(ref key)
                            if session.ctrl && key.eq_ignore_ascii_case("v") =>
                        {
                            if let Some(text) = clipboard_text() {
                                home.search_input(text.trim());
                            }
                        }
                        _ if !session.ctrl => {
                            if let Some(text) = &event.text {
                                home.search_input(text);
                            }
                        }
                        _ => (),
                    }
                    session.window.request_redraw();
                    return;
                }
                if session.home_active()
                    && session.titlebar.picker.is_none()
                    && let Some(home) = &mut session.home
                    && home.editing()
                {
                    match event.logical_key {
                        Key::Named(NamedKey::Escape) => home.cancel(),
                        Key::Named(NamedKey::Backspace) => home.backspace(),
                        Key::Named(NamedKey::Enter) if !event.repeat => home.submit(),
                        Key::Character(ref key)
                            if session.ctrl && key.eq_ignore_ascii_case("v") =>
                        {
                            if let Some(text) = clipboard_text() {
                                home.input(text.trim());
                            }
                        }
                        _ if !session.ctrl => {
                            if let Some(text) = &event.text {
                                home.input(text);
                            }
                        }
                        _ => (),
                    }
                    session.window.request_redraw();
                    return;
                }
                if control_is_down(session)
                    && session.titlebar.picker.is_none()
                    && !session.wallpapers.visible()
                    && session.profile.panel.is_none()
                    && let Key::Named(
                        arrow @ (NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowRight),
                    ) = event.logical_key
                {
                    let cursor = session.cursor_position();
                    if let Some(cursor) = cursor {
                        let now = Instant::now();
                        if matches!(arrow, NamedKey::ArrowUp | NamedKey::ArrowDown)
                            && session.home_pointer_clear(cursor, now)
                            && let Some(home) = &mut session.home
                        {
                            let direction = if arrow == NamedKey::ArrowUp { -1 } else { 1 };
                            if home.nudge_layout(&session.window, cursor, direction, now, event.repeat) {
                                session.window.request_redraw();
                                return;
                            }
                        }
                        if session.pointer_over_wallpaper(cursor, self.source) {
                            let (dx, dy) = match arrow {
                                NamedKey::ArrowLeft => (-1.0, 0.0),
                                NamedKey::ArrowRight => (1.0, 0.0),
                                NamedKey::ArrowUp => (0.0, -1.0),
                                NamedKey::ArrowDown => (0.0, 1.0),
                                _ => (0.0, 0.0),
                            };
                            let size = session.window.inner_size();
                            let aspect = session.cached_aspect.unwrap_or(self.scene.frame_aspect);
                            if session.wallpaper_camera.pan(
                                dx,
                                dy,
                                [size.width as f32, size.height as f32],
                                aspect,
                                event.repeat,
                                now,
                            ) {
                                session.window.request_redraw();
                            }
                            return;
                        }
                    }
                }
                if !event.repeat
                    && control_is_down(session)
                    && session.shift
                    && matches!(&event.logical_key, Key::Character(key) if key.eq_ignore_ascii_case("t"))
                {
                    let next = theme::next_theme_id(&session.profile.ui_settings.theme, 1);
                    session.profile.ui_settings.theme = next.to_owned();
                    session.profile.ui_settings.theme_auto = false;
                    let _ = session.profile.ui_settings.save();
                    session.profile.invalidate();
                    session.window.request_redraw();
                    return;
                }
                if !event.repeat
                    && control_is_down(session)
                    && matches!(&event.logical_key, Key::Character(key) if key == "0")
                    && let Some(cursor) = session.cursor_position()
                    && session.pointer_over_wallpaper(cursor, self.source)
                {
                    if session.wallpaper_camera.reset(Instant::now()) {
                        session.window.request_redraw();
                    }
                    return;
                }
                if event.repeat {
                    return;
                }
                if let Some(picker) = &mut session.titlebar.picker {
                    match event.logical_key {
                        Key::Named(NamedKey::Escape) => picker.activate(
                            &session.window,
                            titlebar::monitor::Target::Close,
                            Instant::now(),
                        ),
                        Key::Named(NamedKey::Tab) => {
                            picker.focus_next(&session.window, session.shift)
                        }
                        Key::Named(NamedKey::Enter | NamedKey::Space) => {
                            picker.activate_focus(&session.window, Instant::now())
                        }
                        _ => (),
                    }
                    session.window.request_redraw();
                    return;
                }
                match event.logical_key {
                    Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Enter)
                        if session.home_active() =>
                    {
                        session.autohide_last_active = Instant::now();
                        if !session.coverflow_visible()
                            && matches!(event.logical_key, Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight))
                        {
                            return;
                        }
                        let home = session.home.as_mut().unwrap();
                        match event.logical_key {
                            Key::Named(NamedKey::ArrowLeft) => {
                                home.activate(home::Hit::Prev, Instant::now())
                            }
                            Key::Named(NamedKey::ArrowRight) => {
                                home.activate(home::Hit::Next, Instant::now())
                            }
                            _ if !session.profile.loading() => home.play_as(session.profile.account()),
                            _ => (),
                        }
                        session.window.request_redraw();
                    }
                    Key::Character(ref key) if key.eq_ignore_ascii_case("m") && !session.ctrl => {
                        self.activate_wallpapers(wallpapers::Hit::Audio);
                    }
                    Key::Named(NamedKey::Escape) => {
                        if session.titlebar.notification_open {
                            session.titlebar.notification_open = false;
                            session.window.request_redraw();
                        } else {
                            events.exit();
                        }
                    }
                    Key::Character(ref key) if key.eq_ignore_ascii_case("n") => self.next(),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let cam_parallax = self.proof.is_none()
                    && self.source.is_some_and(|src| !src.native_parallax);
                let source_has_frame = self.source.is_some()
                    && self.session.as_ref().is_some_and(|s| {
                        s.gpu.shared_frame_ready().ok().flatten().unwrap_or(false)
                    });
                if let Some(s) = self.session.as_mut() {
                    let frame_interval = s.active_frame_interval(cam_parallax, now);
                    let ui_due = s.last_present.is_none_or(|at| now >= at + frame_interval);
                    let audio_due = s.audio_wake(now).is_some_and(|at| at <= now);
                    let camera_due = s.wallpaper_camera.animating(cam_parallax)
                        && s.last_camera_present
                            .or(s.last_present)
                            .is_none_or(|at| now >= at + camera_frame_interval(&s.window));
                    if !ui_due && !audio_due && !camera_due && !source_has_frame {
                        // Too soon after the last frame: draw at the next frame.
                        s.redraw_pending = true;
                        return;
                    }
                    if ui_due || camera_due {
                        s.redraw_pending = false;
                    }
                }
                if let Err(error) = self.draw() {
                    self.error = Some(error);
                    events.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let cam_parallax = self.proof.is_none()
            && self.source.is_some_and(|src| !src.native_parallax);
        if let Some(s) = self.session.as_mut() {
            let now = Instant::now();
            if s.shown && now >= s.cover_check {
                s.cover_check = now + COVER_CHECK;
                let covered = s.window.is_minimized() != Some(true)
                    && titlebar::window_handle(&s.window).is_ok_and(window_cover::covered);
                if covered != s.occluded {
                    s.occluded = covered;
                    if covered {
                        s.titlebar.pause();
                    } else {
                        s.window.request_redraw();
                    }
                }
            }
            let high_res = !s.occluded
                && s.window.is_minimized() != Some(true)
                && (s.wants_native_cadence(cam_parallax, now) || s.audio_deadline(now).is_some());
            s.set_high_res_timer(high_res);
            let frame_interval = s.active_frame_interval(cam_parallax, now);
            let pending_ui_due = s.last_present.is_none_or(|at| now >= at + frame_interval);
            let pending_camera_due = s.wallpaper_camera.animating(cam_parallax)
                && s.last_camera_present
                    .or(s.last_present)
                    .is_none_or(|at| now >= at + camera_frame_interval(&s.window));
            if s.redraw_pending && (pending_ui_due || pending_camera_due) {
                s.redraw_pending = false;
                s.window.request_redraw();
            }
        }
        if let Err(error) = self.poll_initial_source().and_then(|()| self.poll_switch()) {
            self.error = Some(error);
            events.exit();
            return;
        }
        if let Some(action) = self.session.as_mut().and_then(|s|s.profile.take_app_action()) {
            match action {
                profile::AppAction::GameWindow(action) => self.session.as_mut().unwrap().close_action = action,
                profile::AppAction::InstanceFolderChanged => self.session.as_mut().unwrap().refresh_instances = true,
                profile::AppAction::ThemeChanged => {
                    let s = self.session.as_mut().unwrap();
                    s.auto_theme_key = None;
                    s.profile.invalidate();
                    s.window.request_redraw();
                }
                profile::AppAction::ClockStyle(style) => {
                    let s = self.session.as_mut().unwrap();
                    if let Some(w) = &mut s.widgets {
                        w.set_style(style);
                    }
                    s.profile.invalidate();
                    s.window.request_redraw();
                }
                profile::AppAction::ClockScale(scale) => {
                    let s = self.session.as_mut().unwrap();
                    if let Some(w) = &mut s.widgets {
                        w.set_preferred_scale(&s.window, scale);
                    }
                    s.profile.invalidate();
                    s.window.request_redraw();
                }
                profile::AppAction::Clock24h(clock_24h) => {
                    let s = self.session.as_mut().unwrap();
                    if let Some(w) = &mut s.widgets {
                        w.set_clock_24h(clock_24h);
                    }
                    s.profile.invalidate();
                    s.window.request_redraw();
                }
                profile::AppAction::HomeAutohideChanged => {
                    let s = self.session.as_mut().unwrap();
                    s.autohide_last_active = Instant::now();
                    s.autohide_opacity = 1.0;
                    s.window.request_redraw();
                }
                profile::AppAction::ResetDefaults => {
                    let s = self.session.as_mut().unwrap();
                    s.close_action = profile::CloseAction::Hide;
                    s.autohide_opacity = 1.0;
                    s.auto_theme_key = None;
                    s.wallpaper_camera.clear_all(Instant::now());
                    if let Some(w) = &mut s.widgets {
                        w.set_style(home_widgets::Style::Pixel);
                        w.set_preferred_scale(&s.window, 1.0);
                        w.set_clock_24h(false);
                    }
                    s.profile.invalidate();
                    s.window.request_redraw();
                }
            }
        }
        let now = Instant::now();
        if self.session.as_ref().is_some()
            && let Some((choice, force)) = self
                .selector
                .as_mut()
                .filter(|s| s.state == Switch::Idle)
                .and_then(|s| s.queued.take())
        {
            self.switch_to_source(choice, force);
        }
        let idle = self
            .selector
            .as_ref()
            .is_some_and(|s| s.state == Switch::Idle);
        if let Some(s) = self.session.as_mut()
            && let Some((index, force)) = s.wallpapers.poll(now, idle)
        {
            self.switch_to_source(Some(index), force);
        }
        if let Some(s) = self.session.as_mut()
            && s.wallpapers.take_dirty()
        {
            s.window.request_redraw();
        }
        if let Some(sel) = self.selector.as_ref().filter(|s| s.state == Switch::Idle)
            && let Some(s) = self.session.as_mut()
            && let Some(index) = s.wallpapers.rotate(sel.active, Instant::now())
        {
            self.switch_to(Some(index));
        }
        if let Some(s) = self.session.as_mut()
            && let Some(home) = &mut s.home
            && home.poll(&mut s.gpu)
        {
            s.profile.invalidate();
            s.window.request_redraw();
        }
        if let Some(s) = self.session.as_mut() && let Some(home) = &mut s.home {
            if s.refresh_instances && !home.busy() {
                s.refresh_instances = false;
                home.refresh_catalog();
            }
            let instance = home.running_instance();
            let running = instance.is_some();
            if let Some(instance) = instance
                && s.running_instance.as_deref() != Some(instance.path.as_str())
                && let Some(widgets) = &mut s.widgets
            {
                widgets.record(format!("Juego iniciado: {}", instance.name));
            }
            if s.running_instance.as_deref() != instance.map(|instance| instance.path.as_str()) {
                s.running_instance = instance.map(|instance| instance.path.clone());
            }
            if running && s.close_action == profile::CloseAction::Close {
                events.exit();
                return;
            }
            if running && !s.game_minimized && s.window.is_minimized() != Some(true)
                && s.close_action == profile::CloseAction::Hide
            {
                s.game_minimized = true;
                s.window.set_minimized(true);
            }
            if !running && std::mem::take(&mut s.game_minimized) {
                s.window.set_minimized(false);
            }
        }
        if matches!(self.proof, Some((_, Proof::HomeDone))) {
            events.exit();
            return;
        }
        let mut preview_hover = None;
        if let Some(s) = self.session.as_mut() {
            let visible = self.proof.is_none() && s.shown && !s.occluded
                && s.window.is_minimized() != Some(true)
                && s.window.inner_size().width > 0 && s.window.inner_size().height > 0;
            if s.profile.poll(now, visible, self.bridge_folder.as_deref(), self.wake.as_ref(), &mut s.gpu.profile) {
                s.window.request_redraw();
            }
            let console_view = if visible { s.console_view() } else { profile::ConsoleView::Hidden };
            if s.profile.poll_console(console_view, s.home.as_ref(), camera_frame_interval(&s.window), now) {
                s.window.request_redraw();
            }
            let cmp_visible = visible
                && !s.wallpapers.in_skwd()
                && s.home.is_some()
                && s.startup.as_ref().is_none_or(|st| !st.loading())
                && s.titlebar.on_comparador();
            if s.startup.is_none()
                && s.profile.poll_comparador(cmp_visible, s.home.as_ref(), now)
            {
                s.window.request_redraw();
            }
            if s.profile.take_comparador_reload() {
                if let Some(home) = s.home.as_mut() {
                    home.refresh_catalog();
                }
            }
            let mgr_visible = visible
                && !s.wallpapers.in_skwd()
                && s.home.is_some()
                && s.startup.as_ref().is_none_or(|st| !st.loading())
                && s.titlebar.on_gestor();
            if s.startup.is_none()
                && s.profile.poll_gestor(mgr_visible, s.home.as_ref(), s.widgets.as_ref(), now)
            {
                s.window.request_redraw();
            }
            if s.startup.is_none() {
                s.profile.sync_section_resources(
                    &mut s.gpu.profile,
                    s.titlebar.on_home(),
                    s.titlebar.on_comparador(),
                    s.titlebar.on_gestor(),
                    s.titlebar.on_servidores(),
                );
            }
            // the instance chosen in Inicio is the Gestor's too
            if s.titlebar.on_gestor()
                && let Some(path) = s.home.as_ref().and_then(|h| h.active_instance()).map(|i| i.path.clone())
            {
                s.profile.gestor.sync_from_home(&path);
            }
            let srv_visible = visible
                && !s.wallpapers.in_skwd()
                && s.startup.as_ref().is_none_or(|st| !st.loading())
                && s.titlebar.on_servidores();
            if s.startup.is_none() && s.profile.poll_servidores(srv_visible, now) {
                s.window.request_redraw();
            }
            for action in s.profile.take_gestor_actions() {
                gestor_action(s, action, now);
                s.window.request_redraw();
            }
            if visible && s.profile.poll_oneko(&s.window, now) {
                s.window.request_redraw();
            }
            if let Some((path, message)) = s.profile.take_instance_saved() {
                if let Some(home) = s.home.as_mut() {
                    home.select_after_refresh(&path);
                }
                if let Some(widgets) = s.widgets.as_mut() {
                    widgets.record(message);
                }
            }
            preview_hover = if visible && s.startup.is_none() {
                s.hovered()
            } else {
                None
            };
            let active = self.selector.as_ref().map_or(0, |sel| sel.active);
            let bridge = self.bridge_folder.as_deref().map(|folder| dock_preview::Bridge {
                folder,
                active,
                wake: self.wake.as_ref(),
                fade: !s.reduced_motion,
                prepare: visible && idle && !s.wallpapers.visible()
                    && s.startup.as_ref().is_none_or(|startup| !startup.loading()),
                retire_idle: s.wallpapers.visible(),
            });
            if s.dock_preview.poll(now, preview_hover == Some(Button::Dock(dock::WALLPAPERS)), bridge, &mut s.gpu) {
                s.window.request_redraw();
            }
            if s.wallpapers.sync_loop_requests(now, visible && s.startup.is_none(), idle)
                && let Some(wake) = self.wake.as_ref()
            {
                wake.request();
            }
        }
        if let Some(s) = self.session.as_mut() {
            let now_t = Instant::now();
            s.wallpaper_camera.maybe_flush(now_t);
            if s.profile.ui_settings.theme_auto
                && let Some(sel) = &self.selector
            {
                s.wallpapers.ensure_catalog(self.bridge_folder.as_deref());
                if let Some(id) = s.wallpapers.item_id(sel.active).map(str::to_owned) {
                    let need = s.auto_theme_key.as_deref() != Some(id.as_str())
                        || s.auto_theme_retry.is_some_and(|at| now_t >= at);
                    if need {
                        if let Some((px, bgra)) = s.wallpapers.sample_poster_pixels(sel.active) {
                            if let Some(def) = theme::theme_from_pixels(&px, bgra, 16)
                                && s.profile.ui_settings.theme_auto_def != Some(def)
                            {
                                s.profile.ui_settings.theme_auto_def = Some(def);
                                let _ = s.profile.ui_settings.save();
                                s.profile.invalidate();
                                s.window.request_redraw();
                            }
                            s.auto_theme_key = Some(id);
                            s.auto_theme_retry = None;
                        } else {
                            s.auto_theme_key = Some(id);
                            s.auto_theme_retry = Some(now_t + Duration::from_millis(1200));
                        }
                    }
                }
            }
        }
        let grid_trim_request = self
            .session
            .as_mut()
            .is_some_and(|s| s.profile.take_grid_trim_request());
        let hidden_now = self.session.as_ref().is_some_and(|s| {
            let size = s.window.inner_size();
            (s.occluded && s.shown)
                || s.window.is_minimized() == Some(true)
                || size.width == 0
                || size.height == 0
        });
        if hidden_now
            && let Some(s) = self.session.as_mut()
            && s.gpu.release_occluded_caches()
        {
            resident_memory::collect_heap();
        }
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let waiting = self
            .selector
            .as_ref()
            .is_some_and(|s| s.state == Switch::Waiting);
        let hidden = hidden_now;
        if let Some(bars) = &s.audio_bars {
            bars.set_visible(s.wallpapers.audio_bars() && !hidden && s.shown && s.startup.is_none());
        }
        let trim_at = self.trim.as_mut().and_then(|trim| {
            if grid_trim_request {
                trim.arm();
            }
            trim.on_catalog(
                now,
                s.wallpapers.visible(),
                s.gpu.catalog_video_warmed(),
                s.wallpapers.scrolling(now),
            );
            let section_id = if s.titlebar.on_comparador() {
                1
            } else if s.titlebar.on_gestor() {
                2
            } else if s.titlebar.on_console() {
                3
            } else if s.titlebar.on_servidores() {
                4
            } else {
                0
            };
            let (section_loading, section_active) = match section_id {
                1 => (s.profile.comparador_loading(), s.profile.comparador_active_input()),
                2 => (s.profile.gestor_loading(), s.profile.gestor_active_input()),
                3 => (false, s.profile.console_minigame_running() || s.titlebar.section_motion(now).is_some()),
                4 => (false, s.titlebar.section_motion(now).is_some()),
                _ => (false, false),
            };
            let sec_at = trim.on_section(now, section_id, section_loading, section_active);
            let loading_parts = [
                !s.shown,
                s.startup.is_some(),
                self.pending_source.is_some(),
                self.selector.as_ref().is_some_and(|sel| sel.state != Switch::Idle),
                s.profile.loading(),
                s.profile.grid_loading(),
                s.home.as_ref().is_some_and(home::Home::catalog_loading),
            ];
            let loading = loading_parts.iter().any(|p| *p);
            // Lab log (IKA_LAB_TRIMLOG=1): which loading condition holds the startup trim.
            {
                static LAB: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                thread_local! {
                    static LAST: std::cell::Cell<u8> = const { std::cell::Cell::new(0xff) };
                }
                if *LAB.get_or_init(|| std::env::var_os("IKA_LAB_TRIMLOG").is_some()) {
                    let bits = loading_parts.iter().enumerate().fold(0u8, |acc, (i, p)| acc | ((*p as u8) << i));
                    if LAST.with(|l| l.replace(bits)) != bits {
                        println!(
                            "Carga {:>6} ms: oculto={} arranque={} fuente={} selector={} perfil={} cuadricula={} catalogo={}",
                            self.epoch.elapsed().as_millis(),
                            loading_parts[0] as u8, loading_parts[1] as u8, loading_parts[2] as u8, loading_parts[3] as u8,
                            loading_parts[4] as u8, loading_parts[5] as u8, loading_parts[6] as u8,
                        );
                    }
                }
            }
            let cam_parallax = self.proof.is_none()
                && self.source.is_some_and(|src| !src.native_parallax);
            let autohide_animating = s.autohide_opacity > 0.005 && s.autohide_opacity < 0.995;
            let interactive = !hidden
                && (s.wallpaper_fade.is_some()
                    || s.wallpaper_camera.animating(cam_parallax)
                    || s.titlebar.section_motion(now).is_some()
                    || autohide_animating
                    || s.profile.oneko.is_moving()
                    || s.dock.animated(now)
                    || s.profile.specs_animating(now)
                    || s.profile.menu_animating(now)
                    || s.profile.console_minigame_running()
                    || s.wallpapers.visible()
                    || s.profile.panel.is_some()
                    || s.titlebar.picker.is_some()
                    || s.titlebar.notification_open
                    || s.widgets.as_ref().is_some_and(|widgets| widgets.transient_ui(now)));
            let idle_at = trim.update(
                now,
                loading || interactive,
                loading,
                s.window.has_focus(),
                s.occluded && s.shown,
                s.titlebar.on_home(),
            );
            [sec_at, idle_at].into_iter().flatten().min()
        });
        if hidden
            || (matches!(self.proof, Some((_, Proof::WaitingForClick))) && !s.wallpapers.visible())
        {
            let wake = if waiting {
                Some(now + Duration::from_millis(32))
            } else if let Some(at) = s.wallpapers.deadline() {
                Some(at)
            } else if s.dock_preview.needs_poll() {
                Some(now + Duration::from_millis(16))
            } else {
                None
            };
            events.set_control_flow(
                // While covered, keep checking so the launcher resumes when uncovered.
                wake.into_iter().chain(trim_at).chain(s.occluded.then_some(s.cover_check)).min()
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
            return;
        }
        if let Some(startup) = &s.startup
            && !waiting
        {
            s.window.request_redraw();
            let interval = if !s.shown || startup.animating() {
                COMPOSITOR_FRAME_INTERVAL
            } else if self.pending_source.is_some() {
                Duration::from_millis(125)
            } else {
                // Reduced motion still needs draws to seed the video thumbnail.
                Duration::from_millis(32)
            };
            events.set_control_flow(ControlFlow::WaitUntil(now + interval));
            return;
        }
        let (index, delay) = self.scene.frame_at(self.animation_elapsed());
        let now = Instant::now();
        let mut next_title = s.titlebar.next_tick(now);
        let cam_parallax = self.proof.is_none()
            && self.source.is_some_and(|src| !src.native_parallax);
        if s.titlebar.section_motion(now).is_some()
            || s.profile.window_motion(now)
            || s.profile.console_minigame_running()
            || s.widgets.as_ref().is_some_and(|w| w.dragging() || w.sliding(now))
            || s.wallpapers.dragging()
            || s.wallpapers.motion_animating(now)
        {
            let native = s.active_frame_interval(cam_parallax, now);
            let tick = s.last_present.unwrap_or_else(|| s.titlebar.last_draw()) + native;
            next_title = Some(next_title.map_or(tick, |t| t.min(tick)));
        }
        if s.wallpaper_camera.animating(cam_parallax) {
            let cam_interval = camera_frame_interval(&s.window);
            let tick = s
                .last_camera_present
                .or(s.last_present)
                .unwrap_or_else(|| s.titlebar.last_draw())
                + cam_interval;
            next_title = Some(next_title.map_or(tick, |t| t.min(tick)));
        }
        // When a 60 FPS animated wallpaper is active and no high-cadence
        // interaction is running, give the wallpaper fence a small 3 ms lead
        // over the 60 Hz UI fallback timer so wallpaper + ambient UI coalesce
        // into one clean 60 FPS present instead of beating at ~95-115 presents/s.
        let ui_tick = if self.source.is_some_and(|src| src.animated)
            && !s.wants_native_cadence(cam_parallax, now)
        {
            s.last_present.unwrap_or_else(|| s.titlebar.last_draw())
                + s.frame_interval
                + Duration::from_millis(3)
        } else {
            s.titlebar.interaction_tick()
        };
        let shimmer_at = s.home.as_ref().and_then(|home| {
            s.dock.shimmer_wake(s.titlebar.elapsed(), home.play_state(), now)
        });
        if shimmer_at.is_some_and(|at| at <= now) {
            next_title = Some(next_title.map_or(ui_tick, |t| t.min(ui_tick)));
        } else if let Some(at) = shimmer_at {
            next_title = Some(next_title.map_or(at, |t| t.min(at)));
        }
        if s.profile.autohide_active()
            && s.home_active()
            && s.autohide_opacity > 0.995
        {
            let due = s.autohide_last_active + Duration::from_secs(2);
            if due > now {
                next_title = Some(next_title.map_or(due, |t| t.min(due)));
            }
        }
        if let Some(retry) = s.auto_theme_retry {
            next_title = Some(next_title.map_or(retry, |t| t.min(retry)));
        }
        if let Some(at) = s.audio_wake(now) {
            next_title = Some(next_title.map_or(at, |t| t.min(at)));
        }
        if s.titlebar.decor_animated()
            || s.dock.animated(now)
            || s.profile.specs_animating(now)
            || s.profile.menu_animating(now)
            || s.dock_preview.animating(&s.gpu)
            || s.wallpapers.animating(now)
            || s.wallpaper_fade.is_some()
            || (s.profile.autohide_active()
                && s.home_active()
                && s.autohide_opacity > 0.005
                && (s.autohide_opacity < 0.995
                    || now.saturating_duration_since(s.autohide_last_active) >= Duration::from_secs(2)))
            || s.coverflow_animating(now)
        {
            next_title = Some(next_title.map_or(ui_tick, |t| t.min(ui_tick)));
        }
        if waiting {
            if next_title.is_some_and(|t| now >= t) {
                s.window.request_redraw();
            }
            events.set_control_flow(if let Some(t) = next_title {
                ControlFlow::WaitUntil(
                    t.max(now)
                        .min(now + Duration::from_millis(if self.wake.is_some() { 32 } else { 16 })),
                )
            } else {
                ControlFlow::WaitUntil(
                    now + Duration::from_millis(if self.wake.is_some() { 32 } else { 16 }),
                )
            });
            return;
        }

        let has_source = self.source.is_some();
        let source_has_frame = has_source && s.gpu.shared_frame_ready().ok().flatten().unwrap_or(false);
        let frame_wake = self.frame_wake.as_ref().is_some_and(|wake| {
            s.gpu.profile.wake_for_cover(wake);
            if s.dock_preview.playback(preview_hover == Some(Button::Dock(dock::WALLPAPERS)))
                == gpu::dock_preview::Playback::Remote
            {
                s.gpu.dock_preview.wake_for_frame(wake);
            }
            has_source && s.gpu.wake_for_shared_frame(wake)
        });
        let anim_ready = next_title.is_some_and(|t| now >= t);
        let scene_frame_changed = s.last_frame != Some(index);
        let widget_tick = s.widgets.as_ref().and_then(|widgets| widgets.deadline(now));

        let poster_wake = s.wallpapers.catalog_deadline(&s.gpu);
        if source_has_frame || anim_ready || scene_frame_changed || s.gpu.dock_preview.seed_due(now)
            || widget_tick.is_some_and(|t| t <= now)
            || poster_wake.is_some_and(|t| t <= now)
        {
            s.window.request_redraw();
        }

        let next_wake = match (has_source, next_title) {
            (_, Some(t)) => t.max(now).min(now + Duration::from_millis(16)),
            (true, None) => now + Duration::from_millis(if frame_wake { 50 } else { 16 }),
            (false, None) => now + delay,
        };
        let next_wake = s.dock_preview.deadline(now).map_or(next_wake, |at| next_wake.min(at));
        let next_wake = s.gpu.dock_preview.seed_deadline()
            .filter(|&at| at > now).map_or(next_wake, |at| next_wake.min(at));
        let next_wake = if s.dock_preview.needs_poll() {
            next_wake.min(now + Duration::from_millis(16))
        } else { next_wake };
        let next_wake = poster_wake.map_or(next_wake, |at| next_wake.min(at));
        let next_wake = s.profile.deadline().map_or(next_wake, |at| next_wake.min(at.max(now)));
        let next_wake = widget_tick.map_or(next_wake, |at| next_wake.min(at));
        let next_wake = trim_at.map_or(next_wake, |at| next_wake.min(at));
        // A deferred redraw runs at the next frame.
        // (handled at the top of about_to_wait once it is due).
        let next_wake = match (s.redraw_pending, s.last_present) {
            (true, Some(at)) => {
                let frame_interval = s.active_frame_interval(cam_parallax, now);
                next_wake.min((at + frame_interval).max(now))
            }
            _ => next_wake,
        };
        events.set_control_flow(ControlFlow::WaitUntil(next_wake));
    }
}

const fn resolve_console_view(
    has_home: bool,
    _picker_open: bool,
    _notification_open: bool,
    startup_loading: bool,
    _wallpapers_visible: bool,
    on_home: bool,
    on_console: bool,
) -> profile::ConsoleView {
    if !has_home || startup_loading {
        return profile::ConsoleView::Hidden;
    }
    if on_home {
        profile::ConsoleView::Home
    } else if on_console {
        profile::ConsoleView::Detail
    } else {
        profile::ConsoleView::Hidden
    }
}

const fn glyphs(text: &str) -> [[u32; 4]; 8] {
    let mut rows = [[0; 4]; 8];
    let chars = text.as_bytes();
    let mut i = 0;
    while i < chars.len() {
        let glyph = font8x8::legacy::BASIC_LEGACY[chars[i] as usize];
        let mut y = 0;
        while y < 8 {
            rows[y][i / 4] |= (glyph[y] as u32) << ((i % 4) * 8);
            y += 1;
        }
        i += 1;
    }
    rows
}

fn open_steam_workshop(url: &str) {
    if let Some(desktop) = wallpapers::steam_desktop_url(url) {
        if dock::open_target(&desktop).is_err() {
            let _ = dock::open_target(url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_title_names_ika_wallpaper_and_the_wallpaper() {
        assert_eq!(window_title("Wallpaper Engine | Miku | Dreams"), "Ika Wallpaper - Miku | Dreams");
        assert_eq!(window_title("MP4 | Chainsaw Man"), "Ika Wallpaper - Chainsaw Man");
        assert_eq!(window_title("Fondo de Ika"), "Ika Wallpaper - Fondo de Ika");
    }

    #[test]
    fn floating_console_stays_visible_when_wallpapers_open() {
        assert_eq!(
            resolve_console_view(true, false, false, false, true, true, false),
            profile::ConsoleView::Home
        );
        assert_eq!(
            resolve_console_view(true, false, false, false, false, true, false),
            profile::ConsoleView::Home
        );
    }

    #[test]
    fn detail_console_stays_visible_when_wallpapers_open_and_overlays_hide_all() {
        assert_eq!(
            resolve_console_view(true, false, false, false, true, false, true),
            profile::ConsoleView::Detail
        );
        assert_eq!(
            resolve_console_view(true, false, false, false, false, false, true),
            profile::ConsoleView::Detail
        );
        assert_eq!(
            resolve_console_view(true, true, false, false, true, true, false),
            profile::ConsoleView::Home
        );
        assert_eq!(
            resolve_console_view(true, false, true, false, true, true, false),
            profile::ConsoleView::Home
        );
        assert_eq!(
            resolve_console_view(true, false, false, true, true, true, false),
            profile::ConsoleView::Hidden
        );
    }

    #[test]
    fn launching_instance_from_console_keeps_console_tab_active() {
        let now = Instant::now();
        let mut bar = titlebar::Titlebar::new(now);
        bar.select(1, now);
        assert!(bar.on_console());
        switch_to_home_on_play(&mut bar, now);
        assert!(bar.on_console());

        bar.select(2, now);
        switch_to_home_on_play(&mut bar, now);
        assert!(bar.on_home());
    }
}
