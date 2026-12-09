use std::time::{Duration, Instant};
use windows::Win32::System::{
    Memory::{GetProcessHeap, HEAP_FLAGS, HeapCompact},
    ProcessStatus::{EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
    Threading::GetCurrentProcess,
};

/// After the loading screen closes. Startup animations (dock, widgets, fades)
/// do not delay it: they used to hold ~100 MB of freed startup pages for ~15 s.
const STARTUP_SETTLE: Duration = Duration::from_millis(300);
const STARTUP_FOLLOWUP_SETTLE: Duration = Duration::from_secs(3);
const IDLE_SETTLE: Duration = Duration::from_secs(2);
const OCCLUDED_SETTLE: Duration = Duration::from_millis(400);
const HOME_IDLE_SETTLE: Duration = Duration::from_secs(5);
const HOME_IDLE_COOLDOWN: Duration = Duration::from_secs(12);
const CATALOG_SETTLE: Duration = Duration::from_millis(600);
const CATALOG_SCROLL_SETTLE: Duration = Duration::from_millis(1200);
const CATALOG_TRIM_COOLDOWN: Duration = Duration::from_secs(5);
const SECTION_SETTLE: Duration = Duration::from_millis(600);
const SECTION_ACTIVITY_SETTLE: Duration = Duration::from_millis(1000);
const SECTION_TRIM_COOLDOWN: Duration = Duration::from_secs(4);
const SECTION_IDLE_COOLDOWN: Duration = Duration::from_secs(10);
const ACTIVE_TRIM_COOLDOWN: Duration = Duration::from_secs(6);
const LOW_RESIDENT_BYTES: usize = 3 * 1024 * 1024;
const HOME_RESIDENT_LIMIT: usize = 3 * 1024 * 1024;
const SECTION_RESIDENT_LIMIT: usize = 4 * 1024 * 1024;
const CATALOG_RESIDENT_LIMIT: usize = 6 * 1024 * 1024;
const ACTIVE_RESIDENT_LIMIT: usize = 5 * 1024 * 1024;

// Verified against libmimalloc-sys 0.1.49 (mimalloc v2 include/mimalloc.h `enum mi_option_e`).
const MI_OPTION_EAGER_COMMIT: std::ffi::c_int = 3;
const MI_OPTION_ARENA_EAGER_COMMIT: std::ffi::c_int = 4;
const MI_OPTION_PURGE_DECOMMITS: std::ffi::c_int = 5;
const MI_OPTION_ABANDONED_PAGE_PURGE: std::ffi::c_int = 12;
const MI_OPTION_PURGE_DELAY: std::ffi::c_int = 15;
const MI_OPTION_ARENA_PURGE_MULT: std::ffi::c_int = 24;

/// Configure mimalloc at startup so it commits pages lazily instead of
/// eagerly committing 4 MiB segments, and decommits freed/abandoned pages
/// promptly back to Windows.
static PROCESS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub fn init_allocator() {
    let _ = PROCESS_START.get_or_init(Instant::now);
    unsafe {
        mi_option_set(MI_OPTION_EAGER_COMMIT, 0);
        mi_option_set(MI_OPTION_ARENA_EAGER_COMMIT, 0);
        mi_option_set(MI_OPTION_PURGE_DECOMMITS, 1);
        mi_option_set(MI_OPTION_ABANDONED_PAGE_PURGE, 1);
        mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        mi_option_set(MI_OPTION_ARENA_PURGE_MULT, 1);
    }
}

/// One trim after startup or after a return to idle, plus a rate-limited guard
/// during continuous animations so one-time cold setup pages do not stay pinned
/// in the private working set without repeatedly evicting hot playback pages.
pub struct WorkingSet {
    startup: bool,
    startup_since: Option<Instant>,
    startup_followup: bool,
    startup_followup_since: Option<Instant>,
    pending: bool,
    quiet_since: Option<Instant>,
    focused: bool,
    occluded: bool,
    occluded_pending: bool,
    occluded_since: Option<Instant>,
    home_quiet_since: Option<Instant>,
    home_last_trim: Option<Instant>,
    active_last_trim: Option<Instant>,
    catalog_warm_at: Option<Instant>,
    catalog_trimmed: bool,
    catalog_scroll_dirty: bool,
    catalog_scroll_quiet: Option<Instant>,
    catalog_last_trim: Option<Instant>,
    section_id: u8,
    section_ready_at: Option<Instant>,
    section_trimmed: bool,
    section_dirty: bool,
    section_quiet_since: Option<Instant>,
    section_last_trim: Option<Instant>,
}

impl WorkingSet {
    pub fn new() -> Self {
        Self {
            startup: true,
            startup_since: None,
            startup_followup: false,
            startup_followup_since: None,
            pending: true,
            quiet_since: None,
            focused: false,
            occluded: false,
            occluded_pending: false,
            occluded_since: None,
            home_quiet_since: None,
            home_last_trim: None,
            active_last_trim: None,
            catalog_warm_at: None,
            catalog_trimmed: false,
            catalog_scroll_dirty: false,
            catalog_scroll_quiet: None,
            catalog_last_trim: None,
            section_id: 0,
            section_ready_at: None,
            section_trimmed: false,
            section_dirty: false,
            section_quiet_since: None,
            section_last_trim: None,
        }
    }

    pub fn arm(&mut self) {
        self.pending = true;
        self.quiet_since = None;
    }

    /// One-shot trim shortly after Wallpapers' D3D12 video decoder and initial
    /// posters warm up, plus a rate-limited trim after scrolling settles
    /// so dead PNG/D3D12 init pages are evicted without touching active playback.
    pub fn on_catalog(&mut self, now: Instant, open: bool, warmed: bool, scrolling: bool) {
        if !open {
            self.catalog_warm_at = None;
            self.catalog_trimmed = false;
            self.catalog_scroll_dirty = false;
            self.catalog_scroll_quiet = None;
            self.catalog_last_trim = None;
            return;
        }
        if warmed && !self.catalog_trimmed {
            let since = *self.catalog_warm_at.get_or_insert(now);
            if now.saturating_duration_since(since) >= CATALOG_SETTLE {
                self.catalog_trimmed = true;
                self.catalog_last_trim = Some(now);
                self.catalog_scroll_dirty = false;
                self.catalog_scroll_quiet = None;
                trim("Catalog", false, LOW_RESIDENT_BYTES);
            }
        }
        if scrolling {
            self.catalog_scroll_dirty = true;
            self.catalog_scroll_quiet = None;
        } else if self.catalog_trimmed && self.catalog_scroll_dirty {
            let quiet = *self.catalog_scroll_quiet.get_or_insert(now);
            let cooled = self
                .catalog_last_trim
                .is_none_or(|t| now.saturating_duration_since(t) >= CATALOG_TRIM_COOLDOWN);
            if now.saturating_duration_since(quiet) >= CATALOG_SCROLL_SETTLE && cooled {
                self.catalog_scroll_dirty = false;
                self.catalog_scroll_quiet = None;
                self.catalog_last_trim = Some(now);
                trim("Catalog scroll", false, CATALOG_RESIDENT_LIMIT);
            }
        }
    }

    /// One-shot trim after entering a non-Home section once initial loading finishes,
    /// plus a rate-limited trim after in-section scrolling/browsing/modals settle.
    /// `section_id`: 1 = Comparador, 2 = Gestor, 3 = Consola, 4 = Servidores.
    pub fn on_section(
        &mut self,
        now: Instant,
        section_id: u8,
        loading: bool,
        active_input: bool,
    ) -> Option<Instant> {
        match self.decide_section_trim(now, section_id, loading, active_input) {
            TrimDecision::None => None,
            TrimDecision::WaitUntil(at) => Some(at),
            TrimDecision::Trim { phase, force, limit } => {
                trim(phase, force, limit);
                None
            }
        }
    }

    fn section_phase(section_id: u8, idle: bool) -> &'static str {
        match (section_id, idle) {
            (1, false) => "Comparador",
            (1, true) => "Comparador idle",
            (2, false) => "Gestor",
            (2, true) => "Gestor idle",
            (3, false) => "Consola",
            (3, true) => "Consola idle",
            (4, false) => "Servidores",
            _ => "Servidores idle",
        }
    }

    fn decide_section_trim(
        &mut self,
        now: Instant,
        section_id: u8,
        loading: bool,
        active_input: bool,
    ) -> TrimDecision {
        if section_id != self.section_id {
            self.section_id = section_id;
            self.section_ready_at = None;
            self.section_trimmed = false;
            self.section_dirty = false;
            self.section_quiet_since = None;
            self.section_last_trim = None;
        }
        if section_id == 0 {
            return TrimDecision::None;
        }
        if !self.section_trimmed {
            if loading || active_input {
                self.section_ready_at = None;
                return TrimDecision::None;
            }
            let deadline = *self.section_ready_at.get_or_insert(now) + SECTION_SETTLE;
            if now < deadline {
                return TrimDecision::WaitUntil(deadline);
            }
            self.section_trimmed = true;
            self.section_dirty = false;
            self.section_quiet_since = None;
            self.section_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: Self::section_phase(section_id, false),
                force: true,
                limit: 0,
            };
        }
        if loading || active_input {
            self.section_dirty = true;
            self.section_quiet_since = None;
            return TrimDecision::None;
        }
        if !self.section_dirty {
            let idle_deadline = self
                .section_last_trim
                .map_or(now, |t| t + SECTION_IDLE_COOLDOWN);
            if now < idle_deadline {
                return TrimDecision::WaitUntil(idle_deadline);
            }
            self.section_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: Self::section_phase(section_id, true),
                force: false,
                limit: SECTION_RESIDENT_LIMIT,
            };
        }
        let quiet_deadline = *self.section_quiet_since.get_or_insert(now) + SECTION_ACTIVITY_SETTLE;
        let cooldown_deadline = self
            .section_last_trim
            .map_or(now, |t| t + SECTION_TRIM_COOLDOWN);
        let deadline = quiet_deadline.max(cooldown_deadline);
        if now < deadline {
            return TrimDecision::WaitUntil(deadline);
        }
        self.section_dirty = false;
        self.section_quiet_since = None;
        self.section_last_trim = Some(now);
        TrimDecision::Trim {
            phase: Self::section_phase(section_id, true),
            force: false,
            limit: SECTION_RESIDENT_LIMIT,
        }
    }

    pub fn update(
        &mut self,
        now: Instant,
        busy: bool,
        loading: bool,
        focused: bool,
        occluded: bool,
        on_home: bool,
    ) -> Option<Instant> {
        match self.decide_trim(now, busy, loading, focused, occluded, on_home) {
            TrimDecision::None => None,
            TrimDecision::WaitUntil(at) => Some(at),
            TrimDecision::Trim { phase, force, limit } => {
                trim(phase, force, limit);
                None
            }
        }
    }

    fn decide_trim(
        &mut self,
        now: Instant,
        busy: bool,
        loading: bool,
        focused: bool,
        occluded: bool,
        on_home: bool,
    ) -> TrimDecision {
        if !self.occluded && occluded {
            self.occluded_pending = true;
            self.occluded_since = None;
        } else if !occluded {
            self.occluded_pending = false;
            self.occluded_since = None;
        }
        self.occluded = occluded;

        let lost_focus = self.focused && !focused;
        self.focused = focused;
        if busy || lost_focus {
            self.pending = true;
            self.quiet_since = None;
        }
        if busy || occluded || !on_home {
            self.home_quiet_since = None;
        }
        if loading || occluded {
            self.startup_followup_since = None;
        }
        if self.startup {
            // Only loading holds the first trim; `busy` animations reset
            // quiet_since every frame and must not.
            if loading {
                self.startup_since = None;
                return TrimDecision::None;
            }
            let deadline = *self.startup_since.get_or_insert(now) + STARTUP_SETTLE;
            if now < deadline {
                return TrimDecision::WaitUntil(deadline);
            }
            self.startup = false;
            self.pending = false;
            self.quiet_since = None;
            self.startup_followup = true;
            self.startup_followup_since = None;
            self.home_quiet_since = None;
            self.home_last_trim = Some(now);
            self.active_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: "Startup",
                force: true,
                limit: LOW_RESIDENT_BYTES,
            };
        }
        if self.startup_followup && !loading && !occluded {
            let deadline = *self.startup_followup_since.get_or_insert(now) + STARTUP_FOLLOWUP_SETTLE;
            if now >= deadline {
                self.startup_followup = false;
                self.startup_followup_since = None;
                self.home_quiet_since = None;
                self.home_last_trim = Some(now);
                self.active_last_trim = Some(now);
                return TrimDecision::Trim {
                    phase: "Startup settle",
                    force: true,
                    limit: 0,
                };
            }
            if busy {
                return TrimDecision::WaitUntil(deadline);
            }
        }
        if busy {
            // While sustained animations run (Dino, Oneko, audio bars, parallax,
            // sliding panels), rate-limit a soft cap check so one-time cold pages
            // are evicted without touching hot playback pages every frame.
            if loading || occluded {
                return TrimDecision::None;
            }
            let deadline = self
                .active_last_trim
                .map_or(now + ACTIVE_TRIM_COOLDOWN, |t| t + ACTIVE_TRIM_COOLDOWN);
            if now < deadline {
                if self.active_last_trim.is_none() {
                    self.active_last_trim = Some(now);
                }
                return TrimDecision::WaitUntil(deadline);
            }
            self.active_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: "Active guard",
                force: false,
                limit: ACTIVE_RESIDENT_LIMIT,
            };
        }
        if occluded && self.occluded_pending {
            let deadline = *self.occluded_since.get_or_insert(now) + OCCLUDED_SETTLE;
            if now < deadline {
                return TrimDecision::WaitUntil(deadline);
            }
            self.occluded_pending = false;
            self.occluded_since = None;
            self.startup_followup = false;
            self.startup_followup_since = None;
            self.pending = false;
            self.quiet_since = None;
            self.home_quiet_since = None;
            self.home_last_trim = Some(now);
            self.active_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: "Occluded",
                force: true,
                limit: 0,
            };
        }
        if self.pending {
            let settle = if self.startup {
                STARTUP_SETTLE
            } else {
                IDLE_SETTLE
            };
            let deadline = *self.quiet_since.get_or_insert(now) + settle;
            if now < deadline {
                return TrimDecision::WaitUntil(deadline);
            }
            self.pending = false;
            self.quiet_since = None;
            self.home_quiet_since = None;
            self.home_last_trim = Some(now);
            self.active_last_trim = Some(now);
            let startup = std::mem::take(&mut self.startup);
            if startup {
                self.startup_followup = true;
                self.startup_followup_since = None;
            }
            return TrimDecision::Trim {
                phase: if startup { "Startup" } else { "Idle" },
                force: startup,
                limit: LOW_RESIDENT_BYTES,
            };
        }
        if self.startup_followup {
            let deadline = *self.startup_followup_since.get_or_insert(now) + STARTUP_FOLLOWUP_SETTLE;
            if now < deadline {
                return TrimDecision::WaitUntil(deadline);
            }
            self.startup_followup = false;
            self.startup_followup_since = None;
            self.home_quiet_since = None;
            self.home_last_trim = Some(now);
            self.active_last_trim = Some(now);
            return TrimDecision::Trim {
                phase: "Startup settle",
                force: true,
                limit: 0,
            };
        }
        if !on_home || occluded {
            return TrimDecision::None;
        }
        let quiet_deadline = *self.home_quiet_since.get_or_insert(now) + HOME_IDLE_SETTLE;
        let cool_deadline = self.home_last_trim.map_or(now, |t| t + HOME_IDLE_COOLDOWN);
        let deadline = quiet_deadline.max(cool_deadline);
        if now < deadline {
            return TrimDecision::WaitUntil(deadline);
        }
        self.home_quiet_since = None;
        self.home_last_trim = Some(now);
        self.active_last_trim = Some(now);
        TrimDecision::Trim {
            phase: "Home idle",
            force: false,
            limit: HOME_RESIDENT_LIMIT,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TrimDecision {
    None,
    WaitUntil(Instant),
    Trim {
        phase: &'static str,
        force: bool,
        limit: usize,
    },
}

unsafe extern "C" {
    fn mi_collect(force: bool);
    fn mi_option_set(option: std::ffi::c_int, value: std::ffi::c_long);
}

pub fn collect_heap() {
    unsafe {
        mi_collect(true);
    }
}

pub fn private_working_set_bytes() -> Option<usize> {
    let process = unsafe { GetCurrentProcess() };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    counters.cb = std::mem::size_of_val(&counters) as u32;
    let measured = unsafe {
        K32GetProcessMemoryInfo(
            process,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
            counters.cb,
        )
    }
    .as_bool();
    measured.then_some(counters.PrivateWorkingSetSize)
}

fn trim(phase: &str, force: bool, limit: usize) {
    unsafe {
        mi_collect(true);
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    };
    if !force && private_working_set_bytes().is_some_and(|bytes| bytes <= limit) {
        return;
    }
    let process = unsafe { GetCurrentProcess() };
    let status = unsafe { EmptyWorkingSet(process) };
    println!(
        "{phase} working set trim: {} ({} ms)",
        if status.is_ok() { "done" } else { "failed" },
        PROCESS_START.get().map_or(0, |t| t.elapsed().as_millis()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occluded_triggers_forced_trim_once_and_rearms_only_after_uncover() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        ws.startup = false;
        ws.pending = false;

        // Visible and focused: nothing pending.
        assert_eq!(ws.decide_trim(t0, false, false, true, false, false), TrimDecision::None);

        // Alt+Tab fully covers the launcher: schedules occluded trim after OCCLUDED_SETTLE.
        let t1 = t0 + Duration::from_millis(10);
        assert_eq!(
            ws.decide_trim(t1, false, false, false, true, false),
            TrimDecision::WaitUntil(t1 + OCCLUDED_SETTLE)
        );

        // Once settled, fires forced trim (limit = 0) and does not re-arm while staying occluded.
        let t2 = t1 + OCCLUDED_SETTLE;
        assert_eq!(
            ws.decide_trim(t2, false, false, false, true, false),
            TrimDecision::Trim {
                phase: "Occluded",
                force: true,
                limit: 0,
            }
        );
        assert_eq!(
            ws.decide_trim(t2 + Duration::from_secs(5), false, false, false, true, false),
            TrimDecision::None
        );

        // Uncovering and re-covering arms one more occluded trim.
        let t3 = t2 + Duration::from_secs(6);
        assert_eq!(ws.decide_trim(t3, false, false, true, false, false), TrimDecision::None);
        assert_eq!(
            ws.decide_trim(t3 + Duration::from_millis(10), false, false, false, true, false),
            TrimDecision::WaitUntil(t3 + Duration::from_millis(10) + OCCLUDED_SETTLE)
        );
    }

    #[test]
    fn home_idle_trim_checks_with_cooldown_and_resets_when_busy() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        ws.startup = false;
        ws.pending = false;

        assert_eq!(
            ws.decide_trim(t0, false, false, true, false, true),
            TrimDecision::WaitUntil(t0 + HOME_IDLE_SETTLE)
        );

        // Busy resets home quiet timer and schedules rate-limited active guard.
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(
            ws.decide_trim(t1, true, false, true, false, true),
            TrimDecision::WaitUntil(t1 + ACTIVE_TRIM_COOLDOWN)
        );

        // Next idle arms standard Idle trim first after IDLE_SETTLE.
        let t2 = t1 + Duration::from_millis(100);
        assert_eq!(
            ws.decide_trim(t2, false, false, true, false, true),
            TrimDecision::WaitUntil(t2 + IDLE_SETTLE)
        );
        let t3 = t2 + IDLE_SETTLE;
        assert_eq!(
            ws.decide_trim(t3, false, false, true, false, true),
            TrimDecision::Trim {
                phase: "Idle",
                force: false,
                limit: LOW_RESIDENT_BYTES,
            }
        );

        // Subsequent steady-state Home idle trim waits for HOME_IDLE_COOLDOWN.
        let t4 = t3 + Duration::from_secs(1);
        assert_eq!(
            ws.decide_trim(t4, false, false, true, false, true),
            TrimDecision::WaitUntil(t3 + HOME_IDLE_COOLDOWN)
        );
        assert_eq!(
            ws.decide_trim(t3 + HOME_IDLE_COOLDOWN, false, false, true, false, true),
            TrimDecision::Trim {
                phase: "Home idle",
                force: false,
                limit: HOME_RESIDENT_LIMIT,
            }
        );
    }

    #[test]
    fn active_guard_trims_after_cooldown_during_continuous_animation() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        ws.startup = false;
        ws.pending = false;

        assert_eq!(
            ws.decide_trim(t0, true, false, true, false, true),
            TrimDecision::WaitUntil(t0 + ACTIVE_TRIM_COOLDOWN)
        );
        assert_eq!(
            ws.decide_trim(t0 + ACTIVE_TRIM_COOLDOWN, true, false, true, false, true),
            TrimDecision::Trim {
                phase: "Active guard",
                force: false,
                limit: ACTIVE_RESIDENT_LIMIT,
            }
        );
    }

    #[test]
    fn section_trim_waits_for_load_and_fires_once_per_entry() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        assert_eq!(ws.decide_section_trim(t0, 0, false, false), TrimDecision::None);

        // Entering Gestor while still loading does not start settle timer.
        assert_eq!(ws.decide_section_trim(t0 + Duration::from_millis(50), 2, true, false), TrimDecision::None);

        // Load completes: schedules trim after SECTION_SETTLE.
        let t1 = t0 + Duration::from_millis(200);
        assert_eq!(
            ws.decide_section_trim(t1, 2, false, false),
            TrimDecision::WaitUntil(t1 + SECTION_SETTLE)
        );

        // Once settled, fires forced trim once and schedules periodic idle trim.
        let t2 = t1 + SECTION_SETTLE;
        assert_eq!(
            ws.decide_section_trim(t2, 2, false, false),
            TrimDecision::Trim {
                phase: "Gestor",
                force: true,
                limit: 0,
            }
        );
        assert_eq!(
            ws.decide_section_trim(t2 + Duration::from_secs(5), 2, false, false),
            TrimDecision::WaitUntil(t2 + SECTION_IDLE_COOLDOWN)
        );
        assert_eq!(
            ws.decide_section_trim(t2 + SECTION_IDLE_COOLDOWN, 2, false, false),
            TrimDecision::Trim {
                phase: "Gestor idle",
                force: false,
                limit: SECTION_RESIDENT_LIMIT,
            }
        );

        // Returning to Inicio and entering Consola (3) and Servidores (4) also trims cleanly.
        assert_eq!(ws.decide_section_trim(t2 + Duration::from_secs(6), 0, false, false), TrimDecision::None);
        let t3 = t2 + Duration::from_secs(7);
        assert_eq!(
            ws.decide_section_trim(t3, 3, false, false),
            TrimDecision::WaitUntil(t3 + SECTION_SETTLE)
        );
        assert_eq!(
            ws.decide_section_trim(t3 + SECTION_SETTLE, 3, false, false),
            TrimDecision::Trim {
                phase: "Consola",
                force: true,
                limit: 0,
            }
        );
        let t4 = t3 + Duration::from_secs(2);
        assert_eq!(
            ws.decide_section_trim(t4, 4, false, false),
            TrimDecision::WaitUntil(t4 + SECTION_SETTLE)
        );
        assert_eq!(
            ws.decide_section_trim(t4 + SECTION_SETTLE, 4, false, false),
            TrimDecision::Trim {
                phase: "Servidores",
                force: true,
                limit: 0,
            }
        );
    }

    #[test]
    fn section_post_activity_trim_fires_after_quiet_with_cooldown() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        assert_eq!(
            ws.decide_section_trim(t0, 1, false, false),
            TrimDecision::WaitUntil(t0 + SECTION_SETTLE)
        );
        let t1 = t0 + SECTION_SETTLE;
        assert_eq!(
            ws.decide_section_trim(t1, 1, false, false),
            TrimDecision::Trim {
                phase: "Comparador",
                force: true,
                limit: 0,
            }
        );

        // Scrolling marks section dirty and waits for both activity settle and cooldown.
        let t2 = t1 + Duration::from_millis(500);
        assert_eq!(ws.decide_section_trim(t2, 1, false, true), TrimDecision::None);

        let t3 = t2 + Duration::from_millis(200);
        let expected_deadline = (t3 + SECTION_ACTIVITY_SETTLE).max(t1 + SECTION_TRIM_COOLDOWN);
        assert_eq!(
            ws.decide_section_trim(t3, 1, false, false),
            TrimDecision::WaitUntil(expected_deadline)
        );

        assert_eq!(
            ws.decide_section_trim(expected_deadline, 1, false, false),
            TrimDecision::Trim {
                phase: "Comparador idle",
                force: false,
                limit: SECTION_RESIDENT_LIMIT,
            }
        );
        assert_eq!(
            ws.decide_section_trim(expected_deadline + Duration::from_secs(5), 1, false, false),
            TrimDecision::WaitUntil(expected_deadline + SECTION_IDLE_COOLDOWN)
        );
    }

    #[test]
    fn startup_trim_does_not_wait_for_animations() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();
        // Still loading: nothing.
        assert_eq!(ws.decide_trim(t0, true, true, true, false, true), TrimDecision::None);
        // Loading done while startup animations keep the launcher busy.
        let t1 = t0 + Duration::from_millis(600);
        assert_eq!(
            ws.decide_trim(t1, true, false, true, false, true),
            TrimDecision::WaitUntil(t1 + STARTUP_SETTLE)
        );
        assert_eq!(
            ws.decide_trim(t1 + Duration::from_millis(100), true, false, true, false, true),
            TrimDecision::WaitUntil(t1 + STARTUP_SETTLE)
        );
        assert_eq!(
            ws.decide_trim(t1 + STARTUP_SETTLE, true, false, true, false, true),
            TrimDecision::Trim {
                phase: "Startup",
                force: true,
                limit: LOW_RESIDENT_BYTES,
            }
        );
    }

    #[test]
    fn startup_triggers_one_shot_followup_settle_trim() {
        let t0 = Instant::now();
        let mut ws = WorkingSet::new();

        // 1) Initial startup trim fires after STARTUP_SETTLE.
        assert_eq!(
            ws.decide_trim(t0, false, false, true, false, true),
            TrimDecision::WaitUntil(t0 + STARTUP_SETTLE)
        );
        let t1 = t0 + STARTUP_SETTLE;
        assert_eq!(
            ws.decide_trim(t1, false, false, true, false, true),
            TrimDecision::Trim {
                phase: "Startup",
                force: true,
                limit: LOW_RESIDENT_BYTES,
            }
        );

        // 2) Follow-up Startup settle trim fires once after STARTUP_FOLLOWUP_SETTLE.
        assert_eq!(
            ws.decide_trim(t1 + Duration::from_millis(100), false, false, true, false, true),
            TrimDecision::WaitUntil(t1 + Duration::from_millis(100) + STARTUP_FOLLOWUP_SETTLE)
        );
        let t2 = t1 + Duration::from_millis(100) + STARTUP_FOLLOWUP_SETTLE;
        assert_eq!(
            ws.decide_trim(t2, false, false, true, false, true),
            TrimDecision::Trim {
                phase: "Startup settle",
                force: true,
                limit: 0,
            }
        );

        // 3) Does not re-fire Startup settle and respects HOME_IDLE_COOLDOWN before Home idle.
        let t3 = t2 + Duration::from_secs(2);
        assert_eq!(
            ws.decide_trim(t3, false, false, true, false, true),
            TrimDecision::WaitUntil(t2 + HOME_IDLE_COOLDOWN)
        );
        assert_eq!(
            ws.decide_trim(t2 + HOME_IDLE_COOLDOWN, false, false, true, false, true),
            TrimDecision::Trim {
                phase: "Home idle",
                force: false,
                limit: HOME_RESIDENT_LIMIT,
            }
        );
    }
}