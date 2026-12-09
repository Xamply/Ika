//! Allocation counter for memory measurements (`IKA_ALLOC_STATS=1`).
//! Wraps mimalloc; when off it costs one relaxed atomic load per call.
//! Every 5 s it writes to viewer.log, per draw and per phase of the main
//! thread, how many allocations happened and how many bytes they asked for,
//! plus the live heap and the private working set.
use std::{
    alloc::{GlobalAlloc, Layout},
    cell::Cell,
    sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed},
    time::Instant,
};

pub struct Counting;

const PHASES: usize = 4;
const NAMES: [&str; PHASES] = ["otros hilos", "principal fuera de draw", "draw: estado e interfaz", "draw: gpu.draw"];
static ENABLED: AtomicBool = AtomicBool::new(false);
static COUNT: [AtomicU64; PHASES] = [const { AtomicU64::new(0) }; PHASES];
static BYTES: [AtomicU64; PHASES] = [const { AtomicU64::new(0) }; PHASES];
static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static PHASE: Cell<u8> = const { Cell::new(0) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn record(size: usize) {
    let phase = PHASE.try_with(Cell::get).unwrap_or(0) as usize;
    COUNT[phase].fetch_add(1, Relaxed);
    BYTES[phase].fetch_add(size as u64, Relaxed);
    let live = LIVE.fetch_add(size as isize, Relaxed) + size as isize;
    PEAK.fetch_max(live, Relaxed);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { mimalloc::MiMalloc.alloc(layout) };
        if !ptr.is_null() && ENABLED.load(Relaxed) {
            record(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) };
        if !ptr.is_null() && ENABLED.load(Relaxed) {
            record(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) };
        if ENABLED.load(Relaxed) {
            LIVE.fetch_sub(layout.size() as isize, Relaxed);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { mimalloc::MiMalloc.realloc(ptr, layout, new_size) };
        if !out.is_null() && ENABLED.load(Relaxed) {
            record(new_size);
            LIVE.fetch_sub(layout.size() as isize, Relaxed);
        }
        out
    }
}

/// Turns the counter on when `IKA_ALLOC_STATS=1`. Call first in `main`.
pub fn init() {
    if std::env::var("IKA_ALLOC_STATS").as_deref() == Ok("1") {
        ENABLED.store(true, Relaxed);
    }
}

/// Marks what the current thread is doing; the previous phase comes back on drop.
pub struct PhaseGuard(u8);

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        let _ = PHASE.try_with(|p| p.set(self.0));
    }
}

pub fn enter(phase: u8) -> PhaseGuard {
    PhaseGuard(PHASE.try_with(|p| p.replace(phase)).unwrap_or(0))
}

/// Called once per `draw`; writes the report every 5 s.
pub fn frame() {
    if !ENABLED.load(Relaxed) {
        return;
    }
    let frames = FRAMES.fetch_add(1, Relaxed) + 1;
    let now = Instant::now();
    let last = LAST.with(|l| match l.get() {
        Some(at) => at,
        None => {
            l.set(Some(now));
            now
        }
    });
    if now.duration_since(last).as_secs_f32() < 5.0 {
        return;
    }
    LAST.with(|l| l.set(Some(now)));
    FRAMES.store(0, Relaxed);
    let per = |v: u64| v as f64 / frames as f64;
    let live = LIVE.load(Relaxed);
    let mut line = format!(
        "Asignaciones: {frames} draws/5 s | heap vivo {:.2} MB (pico {:.2}) | privado {:.2} MB",
        live as f64 / 1048576.0,
        PEAK.swap(live, Relaxed) as f64 / 1048576.0,
        crate::resident_memory::private_working_set_bytes().unwrap_or(0) as f64 / 1048576.0,
    );
    for (i, name) in NAMES.iter().enumerate() {
        let count = COUNT[i].swap(0, Relaxed);
        let bytes = BYTES[i].swap(0, Relaxed);
        line.push_str(&format!(" | {name}: {:.1} asig/draw, {:.1} KB/draw", per(count), per(bytes) / 1024.0));
    }
    println!("{line}");
}
