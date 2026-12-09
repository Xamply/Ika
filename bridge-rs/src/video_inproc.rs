use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, OnceLock,
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        LibraryLoader::{GetProcAddress, LoadLibraryW},
        Threading::{CreateEventW, SetEvent},
    },
};

#[repr(C)]
struct IkaVideoConfig {
    file_path: *const u16,
    stop_event: HANDLE,
    info_path: *const u16,
    log_path: *const u16,
    frame_event_name: *const u16,
    cache_frame_path: *const u16,
    audio_event_name: *const u16,
    audio_wake_name: *const u16,
    mpv_dll_dir: *const u16,
    backend_override: *const u16,
    max_width: u32,
    is_image: i32,
    warm: i32,
    has_cover: i32,
    cover_start: f64,
    cover_end: f64,
    loop_fade: i32,
    mpv_copy: i32,
    mpv_software: i32,
}

type IkaVideoRunFn = unsafe extern "system" fn(*const IkaVideoConfig) -> i32;
type IkaVideoTrimFn = unsafe extern "system" fn();

static VIDEO_FN: OnceLock<Result<usize, String>> = OnceLock::new();
static VIDEO_TRIM_FN: OnceLock<Option<usize>> = OnceLock::new();

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

fn wide_opt(s: Option<&OsStr>) -> Option<Vec<u16>> {
    s.filter(|v| !v.is_empty()).map(wide)
}

fn ptr_opt(v: &Option<Vec<u16>>) -> *const u16 {
    v.as_ref().map_or(std::ptr::null(), |b| b.as_ptr())
}

fn load_video_fn(dll_path: &Path) -> io::Result<IkaVideoRunFn> {
    let cached = VIDEO_FN.get_or_init(|| {
        let w = wide(dll_path.as_os_str());
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if module.is_null() {
            return Err(format!("No se pudo cargar {}: {}", dll_path.display(), io::Error::last_os_error()));
        }
        let proc = unsafe { GetProcAddress(module, c"ika_video_run".as_ptr().cast()) };
        let trim_proc = unsafe { GetProcAddress(module, c"ika_video_trim".as_ptr().cast()) };
        let _ = VIDEO_TRIM_FN.set(trim_proc.map(|f| f as usize));
        match proc {
            Some(f) => Ok(f as usize),
            None => Err(format!("Falta ika_video_run en {}", dll_path.display())),
        }
    });
    match cached {
        Ok(addr) => Ok(unsafe { std::mem::transmute::<usize, IkaVideoRunFn>(*addr) }),
        Err(msg) => Err(io::Error::new(io::ErrorKind::NotFound, msg.clone())),
    }
}

pub fn trim_video_engine() {
    if let Some(Some(addr)) = VIDEO_TRIM_FN.get() {
        let trim_fn: IkaVideoTrimFn = unsafe { std::mem::transmute::<usize, IkaVideoTrimFn>(*addr) };
        unsafe { trim_fn() };
    }
}

struct SendStop(HANDLE);
unsafe impl Send for SendStop {}

pub struct InProcParams {
    pub file_path: PathBuf,
    pub info_path: PathBuf,
    pub log_path: PathBuf,
    pub frame_event_name: String,
    pub cache_frame_path: Option<PathBuf>,
    pub audio_event_name: Option<String>,
    pub audio_wake_name: Option<String>,
    pub mpv_dll_dir: PathBuf,
    pub max_width: Option<u32>,
    pub is_image: bool,
    pub warm: bool,
    pub cover: Option<(f64, f64)>,
}

pub struct InProcessVideo {
    stop_event: HANDLE,
    done: Arc<AtomicBool>,
    exit_code: Arc<AtomicI32>,
    thread: Option<JoinHandle<()>>,
}

unsafe impl Send for InProcessVideo {}

impl InProcessVideo {
    pub fn spawn(dll_path: &Path, params: InProcParams) -> io::Result<Self> {
        let run_fn = load_video_fn(dll_path)?;
        let stop_event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if stop_event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let done = Arc::new(AtomicBool::new(false));
        let exit_code = Arc::new(AtomicI32::new(0));
        let done2 = done.clone();
        let code2 = exit_code.clone();
        let stop_copy = SendStop(stop_event);

        let backend_override = std::env::var_os("IKA_VIDEO_BACKEND");
        let loop_fade = i32::from(std::env::var_os("IKA_VIDEO_LOOP_FADE").is_some_and(|v| !v.is_empty()));
        let mpv_copy = i32::from(std::env::var_os("IKA_MPV_COPY").is_some_and(|v| !v.is_empty()));
        let mpv_software = i32::from(std::env::var_os("IKA_MPV_SOFTWARE").is_some_and(|v| !v.is_empty()));

        let thread = thread::Builder::new()
            .name("ika-video".into())
            .spawn(move || {
                let stop_ev = stop_copy;
                let file_w = wide(params.file_path.as_os_str());
                let info_w = wide(params.info_path.as_os_str());
                let log_w = wide(params.log_path.as_os_str());
                let frame_w = wide(OsStr::new(&params.frame_event_name));
                let cache_w = wide_opt(params.cache_frame_path.as_deref().map(Path::as_os_str));
                let audio_w = wide_opt(params.audio_event_name.as_deref().map(OsStr::new));
                let wake_w = wide_opt(params.audio_wake_name.as_deref().map(OsStr::new));
                let mpv_dir_w = wide(params.mpv_dll_dir.as_os_str());
                let backend_w = wide_opt(backend_override.as_deref());
                let (has_cover, cover_start, cover_end) = match params.cover {
                    Some((s, e)) => (1, s, e),
                    None => (0, 0.0, 0.0),
                };
                let cfg = IkaVideoConfig {
                    file_path: file_w.as_ptr(),
                    stop_event: stop_ev.0,
                    info_path: info_w.as_ptr(),
                    log_path: log_w.as_ptr(),
                    frame_event_name: frame_w.as_ptr(),
                    cache_frame_path: ptr_opt(&cache_w),
                    audio_event_name: ptr_opt(&audio_w),
                    audio_wake_name: ptr_opt(&wake_w),
                    mpv_dll_dir: mpv_dir_w.as_ptr(),
                    backend_override: ptr_opt(&backend_w),
                    max_width: params.max_width.unwrap_or(0),
                    is_image: i32::from(params.is_image),
                    warm: i32::from(params.warm),
                    has_cover,
                    cover_start,
                    cover_end,
                    loop_fade,
                    mpv_copy,
                    mpv_software,
                };
                let rc = unsafe { run_fn(&cfg) };
                code2.store(rc, Ordering::Release);
                done2.store(true, Ordering::Release);
            })?;

        Ok(Self {
            stop_event,
            done,
            exit_code,
            thread: Some(thread),
        })
    }

    pub fn alive(&self) -> bool {
        !self.done.load(Ordering::Acquire)
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.done.load(Ordering::Acquire).then(|| self.exit_code.load(Ordering::Acquire))
    }

    pub fn stop(&mut self) {
        if !self.stop_event.is_null() {
            unsafe { SetEvent(self.stop_event) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.stop_event.is_null() {
            unsafe { CloseHandle(self.stop_event) };
            self.stop_event = std::ptr::null_mut();
        }
    }
}

impl Drop for InProcessVideo {
    fn drop(&mut self) {
        self.stop();
    }
}
