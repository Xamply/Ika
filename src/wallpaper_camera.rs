//! Interactive zoom, framing pan and smooth camera parallax for shared
//! wallpapers (Wallpaper Engine `.pkg` scenes, `.mp4`/video and still backgrounds).

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use winit::{dpi::PhysicalPosition, window::Window};

const MIN_ZOOM: f32 = 1.0;
const MAX_ZOOM: f32 = 3.0;
const ZOOM_SNAP_ONE: f32 = 1.02;
const ZOOM_FACTOR_PER_NOTCH: f32 = 1.10;
/// Default zoom applied to wallpapers without native parallax so smooth camera
/// parallax has immediate UV margin out of the box (exact 1 wheel notch).
pub const PARALLAX_MIN_ZOOM: f32 = ZOOM_FACTOR_PER_NOTCH;
const PAN_STEP_TAP: f32 = 0.08;
const PAN_STEP_REPEAT: f32 = 0.05;
const ZOOM_TAU: f32 = 0.075;
const PARALLAX_TAU: f32 = 0.12;
const MAX_PARALLAX_UV: f32 = 0.045;
const PARALLAX_MARGIN_SHARE: f32 = 0.65;
const EPSILON: f32 = 0.0005;
const SAVE_DEBOUNCE: Duration = Duration::from_millis(450);

#[inline]
fn default_zoom_for(parallax_enabled: bool) -> f32 {
    if parallax_enabled {
        PARALLAX_MIN_ZOOM
    } else {
        MIN_ZOOM
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Framing {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Default for Framing {
    fn default() -> Self {
        Self {
            zoom: PARALLAX_MIN_ZOOM,
            pan: [0.0, 0.0],
        }
    }
}

impl Framing {
    fn default_for(parallax_enabled: bool) -> Self {
        Self {
            zoom: default_zoom_for(parallax_enabled),
            pan: [0.0, 0.0],
        }
    }

    fn sanitized(self) -> Self {
        let zoom = if self.zoom.is_finite() {
            self.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            PARALLAX_MIN_ZOOM
        };
        let pan = self.pan.map(|v| {
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });
        Self { zoom, pan }
    }

    fn matches_default(self, parallax_enabled: bool) -> bool {
        (self.zoom - default_zoom_for(parallax_enabled)).abs() <= EPSILON
            && self.pan[0].abs() <= EPSILON
            && self.pan[1].abs() <= EPSILON
    }
}

pub struct WallpaperCamera {
    path: Option<PathBuf>,
    saved: BTreeMap<String, Framing>,
    active_key: Option<String>,
    active_parallax_default: bool,
    target_zoom: f32,
    current_zoom: f32,
    target_pan: [f32; 2],
    current_pan: [f32; 2],
    target_mouse: [f32; 2],
    smooth_mouse: [f32; 2],
    last_step: Option<Instant>,
    dirty_since: Option<Instant>,
    reduced_motion: bool,
}

impl WallpaperCamera {
    pub fn new(reduced_motion: bool) -> Self {
        let path = Self::storage_path();
        let saved = path.as_deref().map(Self::load).unwrap_or_default();
        let initial_zoom = if reduced_motion {
            MIN_ZOOM
        } else {
            PARALLAX_MIN_ZOOM
        };
        Self {
            path,
            saved,
            active_key: None,
            active_parallax_default: !reduced_motion,
            target_zoom: initial_zoom,
            current_zoom: initial_zoom,
            target_pan: [0.0, 0.0],
            current_pan: [0.0, 0.0],
            target_mouse: [0.0, 0.0],
            smooth_mouse: [0.0, 0.0],
            last_step: None,
            dirty_since: None,
            reduced_motion,
        }
    }

    fn storage_path() -> Option<PathBuf> {
        if let Some(prefs) = std::env::var_os("IKA_WALLPAPER_PREFS") {
            let prefs = PathBuf::from(prefs);
            return Some(prefs.with_file_name("framing.json"));
        }
        std::env::var_os("IKA_WALLPAPER_CACHE")
            .map(|dir| PathBuf::from(dir).join("framing.json"))
    }

    fn load(path: &Path) -> BTreeMap<String, Framing> {
        let Ok(raw) = fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        let Ok(map) = serde_json::from_str::<BTreeMap<String, Framing>>(&raw) else {
            return BTreeMap::new();
        };
        map.into_iter().map(|(k, v)| (k, v.sanitized())).collect()
    }

    fn save_to(path: &Path, saved: &BTreeMap<String, Framing>) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_string_pretty(saved) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(path);
            let _ = fs::rename(&tmp, path);
        }
    }

    pub fn flush(&mut self) {
        if self.dirty_since.take().is_some()
            && let Some(path) = &self.path
        {
            Self::save_to(path, &self.saved);
        }
    }

    pub fn maybe_flush(&mut self, now: Instant) {
        if self
            .dirty_since
            .is_some_and(|at| now.saturating_duration_since(at) >= SAVE_DEBOUNCE)
        {
            self.flush();
        }
    }

    pub fn select(&mut self, key: Option<&str>, parallax_enabled: bool, now: Instant) {
        let want_parallax = parallax_enabled && !self.reduced_motion;
        let next = key.map(str::to_owned);
        if self.active_key == next && self.active_parallax_default == want_parallax {
            return;
        }
        let had_key = self.active_key.is_some();
        let key_changed = self.active_key != next;
        if key_changed {
            self.flush();
        }
        self.active_key = next;
        self.active_parallax_default = want_parallax;
        let framing = self
            .active_key
            .as_deref()
            .and_then(|k| self.saved.get(k))
            .copied()
            .unwrap_or_else(|| Framing::default_for(want_parallax));
        self.target_zoom = framing.zoom;
        self.current_zoom = framing.zoom;
        self.target_pan = framing.pan;
        self.current_pan = framing.pan;
        if had_key && key_changed {
            self.smooth_mouse = [0.0, 0.0];
        }
        self.last_step = Some(now);
    }

    /// A still preview uses the saved placement without the transient pointer offset.
    pub fn saved_framing(&self, key: &str) -> Option<Framing> {
        self.saved.get(key).copied()
    }

    pub fn clear_all(&mut self, now: Instant) {
        self.saved.clear();
        let framing = Framing::default_for(self.active_parallax_default);
        self.target_zoom = framing.zoom;
        self.current_zoom = framing.zoom;
        self.target_pan = framing.pan;
        self.current_pan = framing.pan;
        self.dirty_since = Some(now);
        self.flush();
    }

    fn record_current(&mut self, now: Instant) {
        let Some(key) = self.active_key.clone() else {
            return;
        };
        let framing = Framing {
            zoom: self.target_zoom,
            pan: self.target_pan,
        }
        .sanitized();
        if framing.matches_default(self.active_parallax_default) {
            self.saved.remove(&key);
        } else {
            self.saved.insert(key, framing);
        }
        self.dirty_since = Some(now);
    }

    pub fn zoom(&mut self, delta: f32, now: Instant) -> bool {
        if !delta.is_finite() || delta.abs() <= f32::EPSILON {
            return false;
        }
        let mut next =
            (self.target_zoom * ZOOM_FACTOR_PER_NOTCH.powf(delta)).clamp(MIN_ZOOM, MAX_ZOOM);
        if delta < 0.0 && next < ZOOM_SNAP_ONE {
            next = MIN_ZOOM;
        }
        if (next - self.target_zoom).abs() <= EPSILON * 0.5 {
            return false;
        }
        self.target_zoom = next;
        if (next - MIN_ZOOM).abs() <= EPSILON {
            self.target_pan = [0.0, 0.0];
        }
        if self.reduced_motion {
            self.current_zoom = self.target_zoom;
            self.current_pan = self.target_pan;
        }
        self.last_step.get_or_insert(now);
        self.record_current(now);
        true
    }

    /// Moves the wallpaper visually in `(dx, dy)` screen directions (`+1` = right/down).
    pub fn pan(
        &mut self,
        dx: f32,
        dy: f32,
        screen: [f32; 2],
        source_aspect: f32,
        repeat: bool,
        now: Instant,
    ) -> bool {
        let max_off = Self::max_offset(screen, source_aspect, self.target_zoom);
        let step = if repeat { PAN_STEP_REPEAT } else { PAN_STEP_TAP };
        let mut changed = false;
        if dx != 0.0 && max_off[0] > EPSILON {
            let next = (self.target_pan[0] - dx * step).clamp(-1.0, 1.0);
            if (next - self.target_pan[0]).abs() > EPSILON * 0.25 {
                self.target_pan[0] = next;
                changed = true;
            }
        }
        if dy != 0.0 && max_off[1] > EPSILON {
            let next = (self.target_pan[1] - dy * step).clamp(-1.0, 1.0);
            if (next - self.target_pan[1]).abs() > EPSILON * 0.25 {
                self.target_pan[1] = next;
                changed = true;
            }
        }
        if !changed {
            return false;
        }
        if self.reduced_motion {
            self.current_pan = self.target_pan;
        }
        self.last_step.get_or_insert(now);
        self.record_current(now);
        true
    }

    pub fn reset(&mut self, now: Instant) -> bool {
        let def_zoom = default_zoom_for(self.active_parallax_default);
        if (self.target_zoom - def_zoom).abs() <= EPSILON
            && self.target_pan[0].abs() <= EPSILON
            && self.target_pan[1].abs() <= EPSILON
        {
            return false;
        }
        self.target_zoom = def_zoom;
        self.target_pan = [0.0, 0.0];
        if self.reduced_motion {
            self.current_zoom = def_zoom;
            self.current_pan = [0.0, 0.0];
            self.smooth_mouse = [0.0, 0.0];
        }
        self.last_step.get_or_insert(now);
        self.record_current(now);
        true
    }

    pub fn set_cursor(&mut self, window: &Window, pos: PhysicalPosition<f64>) -> bool {
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return false;
        }
        let nx = ((pos.x as f32 / size.width as f32) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let ny = ((pos.y as f32 / size.height as f32) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let changed = (nx - self.target_mouse[0]).abs() > EPSILON
            || (ny - self.target_mouse[1]).abs() > EPSILON;
        self.target_mouse = [nx, ny];
        changed
    }

    pub fn step(&mut self, now: Instant, parallax_enabled: bool) {
        let dt = self.last_step.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32().clamp(0.0, 0.033)
        });
        self.last_step = Some(now);
        if self.reduced_motion {
            self.current_zoom = self.target_zoom;
            self.current_pan = self.target_pan;
            self.smooth_mouse = [0.0, 0.0];
            return;
        }
        let a_zoom = if dt > 0.0 {
            1.0 - (-dt / ZOOM_TAU).exp()
        } else {
            0.0
        };
        Self::approach(&mut self.current_zoom, self.target_zoom, a_zoom);
        Self::approach(&mut self.current_pan[0], self.target_pan[0], a_zoom);
        Self::approach(&mut self.current_pan[1], self.target_pan[1], a_zoom);

        let mouse_goal = if parallax_enabled && self.current_zoom > MIN_ZOOM + EPSILON {
            self.target_mouse
        } else {
            [0.0, 0.0]
        };
        let a_mouse = if dt > 0.0 {
            1.0 - (-dt / PARALLAX_TAU).exp()
        } else {
            0.0
        };
        Self::approach(&mut self.smooth_mouse[0], mouse_goal[0], a_mouse);
        Self::approach(&mut self.smooth_mouse[1], mouse_goal[1], a_mouse);
    }

    fn approach(value: &mut f32, target: f32, alpha: f32) {
        let diff = target - *value;
        if diff.abs() <= EPSILON {
            *value = target;
        } else if alpha > 0.0 {
            *value += diff * alpha;
            if (target - *value).abs() <= EPSILON {
                *value = target;
            }
        }
    }

    pub fn animating(&self, parallax_enabled: bool) -> bool {
        if self.reduced_motion {
            return false;
        }
        let mouse_goal = if parallax_enabled && self.current_zoom > MIN_ZOOM + EPSILON {
            self.target_mouse
        } else {
            [0.0, 0.0]
        };
        (self.current_zoom - self.target_zoom).abs() > EPSILON
            || (self.current_pan[0] - self.target_pan[0]).abs() > EPSILON
            || (self.current_pan[1] - self.target_pan[1]).abs() > EPSILON
            || (self.smooth_mouse[0] - mouse_goal[0]).abs() > EPSILON
            || (self.smooth_mouse[1] - mouse_goal[1]).abs() > EPSILON
    }

    pub fn parallax_active(&self, parallax_enabled: bool) -> bool {
        !self.reduced_motion && parallax_enabled && self.current_zoom > MIN_ZOOM + EPSILON
    }

    pub fn is_transformed(&self) -> bool {
        self.current_zoom > MIN_ZOOM + EPSILON
            || self.current_pan[0].abs() > EPSILON
            || self.current_pan[1].abs() > EPSILON
            || self.smooth_mouse[0].abs() > EPSILON
            || self.smooth_mouse[1].abs() > EPSILON
    }

    fn base_cover(screen: [f32; 2], source_aspect: f32) -> [f32; 2] {
        let view_aspect = (screen[0] / screen[1].max(1.0)).max(0.001);
        let aspect = source_aspect.max(0.001);
        let ratio = view_aspect / aspect;
        [ratio.min(1.0), ratio.recip().min(1.0)]
    }

    fn max_offset(screen: [f32; 2], source_aspect: f32, zoom: f32) -> [f32; 2] {
        let base = Self::base_cover(screen, source_aspect);
        let z = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        [(1.0 - base[0] / z) * 0.5, (1.0 - base[1] / z) * 0.5]
    }

    /// Returns `[sx, sy, ox, oy]` such that `uv = pixel_xy * [sx, sy] + [ox, oy]`.
    pub fn crop(&self, screen: [f32; 2], source_aspect: f32, parallax_enabled: bool) -> [f32; 4] {
        let base = Self::base_cover(screen, source_aspect);
        let z = self.current_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let vis = [base[0] / z, base[1] / z];
        let max_off = [(1.0 - vis[0]) * 0.5, (1.0 - vis[1]) * 0.5];

        let parallax = if parallax_enabled && !self.reduced_motion && z > MIN_ZOOM + EPSILON {
            let zoom_margin = (1.0 - 1.0 / z) * 0.5;
            let strength = (zoom_margin * PARALLAX_MARGIN_SHARE).min(MAX_PARALLAX_UV);
            [
                self.smooth_mouse[0] * strength.min(max_off[0]),
                self.smooth_mouse[1] * strength.min(max_off[1]),
            ]
        } else {
            [0.0, 0.0]
        };

        let off_x = (self.current_pan[0] * max_off[0] + parallax[0]).clamp(-max_off[0], max_off[0]);
        let off_y = (self.current_pan[1] * max_off[1] + parallax[1]).clamp(-max_off[1], max_off[1]);
        let ox = 0.5 + off_x - vis[0] * 0.5;
        let oy = 0.5 + off_y - vis[1] * 0.5;
        [
            vis[0] / screen[0].max(1.0),
            vis[1] / screen[1].max(1.0),
            ox,
            oy,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_camera(parallax_default: bool) -> WallpaperCamera {
        let z = default_zoom_for(parallax_default);
        WallpaperCamera {
            path: None,
            saved: BTreeMap::new(),
            active_key: Some("we:test".into()),
            active_parallax_default: parallax_default,
            target_zoom: z,
            current_zoom: z,
            target_pan: [0.0, 0.0],
            current_pan: [0.0, 0.0],
            target_mouse: [0.0, 0.0],
            smooth_mouse: [0.0, 0.0],
            last_step: None,
            dirty_since: None,
            reduced_motion: false,
        }
    }

    #[test]
    fn default_zoom_activates_camera_parallax_by_default() {
        let mut cam = WallpaperCamera::new(false);
        let t0 = Instant::now();
        cam.select(Some("mp4:clip"), true, t0);
        assert!((cam.current_zoom - PARALLAX_MIN_ZOOM).abs() < 1e-6);
        assert!(cam.parallax_active(true));

        cam.target_mouse = [1.0, -1.0];
        let mut t = t0;
        for _ in 0..30 {
            t += Duration::from_millis(25);
            cam.step(t, true);
        }
        let moved = cam.crop([1920.0, 1080.0], 16.0 / 9.0, true);
        let centered = cam.crop([1920.0, 1080.0], 16.0 / 9.0, false);
        assert!((moved[2] - centered[2]).abs() > 0.01);
        assert!((moved[3] - centered[3]).abs() > 0.01);
    }

    #[test]
    fn native_parallax_wallpaper_stays_at_one_by_default() {
        let mut cam = WallpaperCamera::new(false);
        let t0 = Instant::now();
        cam.select(Some("we:native"), false, t0);
        assert!((cam.current_zoom - MIN_ZOOM).abs() < 1e-6);
        let crop = cam.crop([2560.0, 1440.0], 16.0 / 9.0, false);
        assert!((crop[0] - 1.0 / 2560.0).abs() < 1e-6);
        assert!((crop[1] - 1.0 / 1440.0).abs() < 1e-6);
        assert!(crop[2].abs() < 1e-6 && crop[3].abs() < 1e-6);
    }

    #[test]
    fn zoom_clamps_and_snaps_back_to_one_and_reset_restores_default() {
        let mut cam = test_camera(true);
        let t0 = Instant::now();
        for _ in 0..40 {
            cam.zoom(1.0, t0);
        }
        assert!((cam.target_zoom - MAX_ZOOM).abs() < 1e-5);
        for _ in 0..40 {
            cam.zoom(-1.0, t0);
        }
        assert_eq!(cam.target_zoom, MIN_ZOOM);
        assert_eq!(cam.target_pan, [0.0, 0.0]);
        assert!(cam.reset(t0));
        assert!((cam.target_zoom - PARALLAX_MIN_ZOOM).abs() < 1e-6);
    }

    #[test]
    fn pan_and_parallax_stay_inside_texture_bounds() {
        let mut cam = test_camera(true);
        let t0 = Instant::now();
        cam.zoom(4.0, t0);
        for _ in 0..30 {
            cam.pan(1.0, 1.0, [1920.0, 1080.0], 16.0 / 9.0, false, t0);
        }
        cam.target_mouse = [1.0, 1.0];
        let mut t = t0;
        for _ in 0..40 {
            t += Duration::from_millis(25);
            cam.step(t, true);
        }
        let [sx, sy, ox, oy] = cam.crop([1920.0, 1080.0], 16.0 / 9.0, true);
        assert!(ox >= -1e-6 && ox + sx * 1920.0 <= 1.0 + 1e-6);
        assert!(oy >= -1e-6 && oy + sy * 1080.0 <= 1.0 + 1e-6);
    }

    #[test]
    fn framing_persists_per_wallpaper() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("ika-framing-{}-{nanos}.json", std::process::id()));
        let t0 = Instant::now();
        {
            let mut cam = test_camera(true);
            cam.path = Some(path.clone());
            cam.select(Some("we:123"), true, t0);
            cam.zoom(3.0, t0);
            cam.pan(1.0, -1.0, [1920.0, 1080.0], 16.0 / 9.0, false, t0);
            cam.flush();
        }
        let loaded = WallpaperCamera::load(&path);
        let _ = fs::remove_file(&path);
        let f = loaded.get("we:123").expect("saved framing");
        assert!(f.zoom > 1.2);
        assert!(f.pan[0] < 0.0 && f.pan[1] > 0.0);
    }
}
