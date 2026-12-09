//! Window power on/off animations matching Comparer-RAM (`src/crt-fx.js` & `src/window-motion-recipes.js`).
use std::{
    sync::atomic::{AtomicU8, Ordering},
    time::Instant,
};

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Deserializer, Serialize};

use crate::titlebar::ease;

const OPEN: f32 = 0.760;
const CLOSE: f32 = 0.420;
const LINEAR: Curve = [0.0, 0.0, 1.0, 1.0];
const UNFOLD: Curve = [0.22, 1.0, 0.36, 1.0];
const SQUEEZE: Curve = [0.55, 0.0, 0.75, 0.2];
const IN: Curve = [0.42, 0.0, 1.0, 1.0];
const OUT: Curve = [0.0, 0.0, 0.58, 1.0];
const IN_OUT: Curve = [0.42, 0.0, 0.58, 1.0];
const ENTER: Curve = [0.16, 1.0, 0.3, 1.0];
const SMOOTH: Curve = [0.2, 0.8, 0.2, 1.0];
const SLAM: Curve = [0.6, 0.0, 0.9, 0.4];
const LAUNCH: Curve = [0.55, 0.0, 0.85, 0.3];
const GATE_SNAP: Curve = [0.5, 0.0, 0.15, 1.0];
const FLIP_OPEN: Curve = [0.2, 0.9, 0.3, 1.0];
const BACKDROP_CLOSE: Curve = [0.4, 0.0, 0.2, 1.0];
type Curve = [f32; 4];

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowAnim {
    #[default]
    Crt = 0,
    Flip = 1,
    Iris = 2,
    Hexaflux = 3,
    Gate = 4,
    Warp = 5,
}

impl<'de> Deserialize<'de> for WindowAnim {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Ok(Self::from_code(&code))
    }
}

impl WindowAnim {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Crt, "Tubo CRT"),
        (Self::Flip, "Despliegue 3D"),
        (Self::Iris, "Iris cinematográfico"),
        (Self::Hexaflux, "Colmena de neón"),
        (Self::Gate, "Compuerta blindada"),
        (Self::Warp, "Salto warp"),
    ];

    pub fn from_code(s: &str) -> Self {
        match s.trim() {
            "flip" => Self::Flip,
            "iris" => Self::Iris,
            "hexaflux" => Self::Hexaflux,
            "gate" => Self::Gate,
            "warp" => Self::Warp,
            _ => Self::Crt,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Flip,
            2 => Self::Iris,
            3 => Self::Hexaflux,
            4 => Self::Gate,
            5 => Self::Warp,
            _ => Self::Crt,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Crt => "Encendido de fósforo, barrido de luz y apagado de tubo clásico.",
            Self::Flip => "Despliegue en perspectiva con rebote suave sobre el borde superior.",
            Self::Iris => "La propia ventana se abre desde un punto mediante una apertura circular y se cierra como un diafragma.",
            Self::Hexaflux => "Una celda hexagonal de contenido gira, crece y despliega sus vértices hasta formar el panel.",
            Self::Gate => "Una rendija en punta se abre en el centro, los cierres se liberan con un golpe seco y las dos hojas se separan; al cerrar, se juntan de golpe.",
            Self::Warp => "La ventana llega desde el fondo estirada por la velocidad, se pasa un poco y frena en seco; al cerrar se encoge y sale disparada hacia el fondo.",
        }
    }

    pub fn open_duration(self) -> f32 {
        match self {
            Self::Crt => OPEN,
            Self::Flip => 0.560,
            Self::Iris => 0.880,
            Self::Hexaflux => 0.860,
            Self::Gate => 0.840,
            Self::Warp => 0.760,
        }
    }

    pub fn close_duration(self) -> f32 {
        match self {
            Self::Crt => CLOSE,
            Self::Flip => 0.320,
            Self::Iris => 0.460,
            Self::Hexaflux => 0.460,
            Self::Gate => 0.440,
            Self::Warp => 0.420,
        }
    }
}

static CURRENT_ANIM: AtomicU8 = AtomicU8::new(0);

pub fn current_anim() -> WindowAnim {
    WindowAnim::from_u8(CURRENT_ANIM.load(Ordering::Relaxed))
}

pub fn set_current_anim(anim: WindowAnim) {
    CURRENT_ANIM.store(anim as u8, Ordering::Relaxed);
}

enum Phase {
    Opening(Option<Instant>),
    Rest,
    Closing(Instant),
}

pub struct Tube {
    phase: Phase,
    reduced: bool,
    style: WindowAnim,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Layers {
    pub panel: [f32; 4],     // scale X/Y, element opacity, offset Y (logical px)
    pub flash: [f32; 4],     // scale X/Y, flash opacity, scanline opacity
    pub beam: [f32; 4],      // scale X, vertical separation / height, opacity, power off
    pub dot: [f32; 4],       // scale X/Y, opacity, monitor content fade
    pub motion: [f32; 4],    // [tilt_rad, rotate_rad, clip_kind (0=none,1=circle,2=poly6), circle_radius_frac]
    pub poly: [[f32; 4]; 3], // 6 polygon vertices in [0..1] box coords: (x0,y0,x1,y1), (x2,y2,x3,y3), (x4,y4,x5,y5)
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub layers: Layers,
    pub backdrop: f32,
    pub content: [f32; 3],
    pub rest: bool,
}

impl Tube {
    pub fn new(reduced: bool) -> Self {
        Self::with_style(reduced, current_anim())
    }

    pub fn with_style(reduced: bool, style: WindowAnim) -> Self {
        Self {
            phase: if reduced {
                Phase::Rest
            } else {
                Phase::Opening(None)
            },
            reduced,
            style,
        }
    }

    pub fn presented(&mut self, at: Instant) {
        if let Phase::Opening(first) = &mut self.phase {
            let started = *first.get_or_insert(at);
            let limit = if self.style == WindowAnim::Crt {
                OPEN + 0.14
            } else {
                self.style.open_duration()
            };
            if (at - started).as_secs_f32() >= limit {
                self.phase = Phase::Rest;
            }
        }
    }

    pub fn close(&mut self, at: Instant) {
        self.style = current_anim();
        if !self.closing() {
            self.phase = Phase::Closing(at);
        }
    }

    pub fn awaiting_present(&self) -> bool {
        matches!(self.phase, Phase::Opening(None))
    }

    pub fn closing(&self) -> bool {
        matches!(self.phase, Phase::Closing(_))
    }

    pub fn finished(&self, now: Instant) -> bool {
        let dur = self.style.close_duration();
        matches!(self.phase, Phase::Closing(start) if self.reduced || dur <= 0.0 || (now - start).as_secs_f32() >= dur)
    }

    pub fn opening_before(&self, now: Instant, seconds: f32) -> bool {
        if self.reduced {
            return false;
        }
        let cap = seconds.min(self.style.open_duration() * 0.55);
        match self.phase {
            Phase::Opening(Some(start)) => (now - start).as_secs_f32() < cap,
            Phase::Opening(None) => true,
            _ => false,
        }
    }

    pub fn animating(&self, now: Instant, settle: f32) -> bool {
        let open_end = if self.style == WindowAnim::Crt {
            settle
        } else {
            self.style.open_duration()
        };
        !self.reduced
            && (match self.phase {
                Phase::Opening(Some(start)) => (now - start).as_secs_f32() < open_end,
                Phase::Opening(None) => true,
                _ => false,
            } || (self.closing() && !self.finished(now)))
    }

    pub fn frame(&self, now: Instant) -> Frame {
        if self.reduced {
            return Frame::rest();
        }
        match self.phase {
            Phase::Opening(start) => {
                Frame::opening_styled(self.style, start.map_or(0.0, |s| (now - s).as_secs_f32()))
            }
            Phase::Rest => Frame::rest(),
            Phase::Closing(start) => Frame::closing_styled(self.style, (now - start).as_secs_f32()),
        }
    }
}

/// A blast door's opening from `window-motion-recipes.js`: two leaves parted by
/// `w`% from the centre, their edges pointed by `k`%. Returned as 12 floats
/// representing 6 `(x, y)` vertices in normalized `[0..1]` box coordinates.
const fn gate_poly(w_pct: f32, k_pct: f32) -> [f32; 12] {
    let w = w_pct * 0.01;
    let k = k_pct * 0.01;
    [
        0.5 - w, 0.0,
        0.5 + w, 0.0,
        0.5 + w + k, 0.5,
        0.5 + w, 1.0,
        0.5 - w, 1.0,
        0.5 - w - k, 0.5,
    ]
}

const fn pack_poly(v: [f32; 12]) -> [[f32; 4]; 3] {
    [
        [v[0], v[1], v[2], v[3]],
        [v[4], v[5], v[6], v[7]],
        [v[8], v[9], v[10], v[11]],
    ]
}

const HEX_OPEN_0: [f32; 12] = [0.50, 0.48, 0.52, 0.49, 0.52, 0.51, 0.50, 0.52, 0.48, 0.51, 0.48, 0.49];
const HEX_OPEN_1: [f32; 12] = [0.50, 0.10, 0.85, 0.30, 0.85, 0.70, 0.50, 0.90, 0.15, 0.70, 0.15, 0.30];
const HEX_FULL:   [f32; 12] = [0.00, 0.00, 1.00, 0.00, 1.00, 0.50, 1.00, 1.00, 0.00, 1.00, 0.00, 0.50];
const HEX_CLOSE_1:[f32; 12] = [0.50, 0.12, 0.83, 0.31, 0.83, 0.69, 0.50, 0.88, 0.17, 0.69, 0.17, 0.31];
const HEX_CLOSE_2:[f32; 12] = [0.50, 0.49, 0.51, 0.50, 0.51, 0.51, 0.50, 0.52, 0.49, 0.51, 0.49, 0.50];

const GATE_SHUT: [f32; 12] = gate_poly(0.0, 0.0);
const GATE_SLIT_1: [f32; 12] = gate_poly(0.4, 1.2);
const GATE_SLIT_2: [f32; 12] = gate_poly(0.8, 2.5);
const GATE_WIDE: [f32; 12] = gate_poly(55.0, 9.0);
const GATE_OPEN: [f32; 12] = gate_poly(62.0, 10.0);
const GATE_CLOSE_1: [f32; 12] = gate_poly(3.0, 3.0);
const GATE_CLOSE_2: [f32; 12] = gate_poly(0.6, 1.5);

fn backdrop_closing(seconds: f32, duration: f32) -> f32 {
    let t = (seconds / duration).clamp(0.0, 1.0);
    if t <= 0.55 {
        1.0
    } else {
        1.0 - curve((t - 0.55) / 0.45, BACKDROP_CLOSE)
    }
}

impl Frame {
    pub fn is_rest(&self) -> bool {
        self.rest
    }

    fn rest() -> Self {
        Self {
            layers: Layers {
                panel: [1.0, 1.0, 1.0, 0.0],
                ..Layers::zeroed()
            },
            backdrop: 1.0,
            content: [1.0; 3],
            rest: true,
        }
    }

    fn opening_styled(style: WindowAnim, seconds: f32) -> Self {
        match style {
            WindowAnim::Crt => Self::opening_crt(seconds),
            WindowAnim::Flip => {
                let dur = style.open_duration();
                if seconds >= dur {
                    return Self::rest();
                }
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let e = curve(t, FLIP_OPEN);
                let [deg, sc, dy, op] = track(
                    e,
                    &[
                        (0.0, [-22.0, 0.94, -18.0, 0.0], LINEAR),
                        (0.7, [4.0, 1.005, 0.0, 1.0], LINEAR),
                        (1.0, [0.0, 1.0, 0.0, 1.0], LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), dy];
                f.layers.motion = [deg.to_radians(), 0.0, 0.0, 0.0];
                f.backdrop = curve(seconds / 0.35, ENTER);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Iris => {
                let dur = style.open_duration();
                if seconds >= dur {
                    return Self::rest();
                }
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [sc, op, radius] = track(
                    t,
                    &[
                        (0.00, [0.86, 0.0, 0.00], SMOOTH),
                        (0.18, [0.90, 1.0, 0.08], SMOOTH),
                        (0.64, [1.012, 1.0, 0.75], SMOOTH),
                        (0.84, [0.998, 1.0, 0.75], SMOOTH),
                        (1.00, [1.000, 1.0, 0.75], LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, 0.0, 1.0, radius.max(0.0)];
                f.backdrop = curve(seconds / 0.38, ENTER);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Hexaflux => {
                let dur = style.open_duration();
                if seconds >= dur {
                    return Self::rest();
                }
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [rot_deg, sc, op] = track(
                    t,
                    &[
                        (0.00, [-30.0, 0.80, 0.0], SMOOTH),
                        (0.25, [-12.0, 0.92, 1.0], SMOOTH),
                        (0.65, [1.0, 1.00, 1.0], SMOOTH),
                        (1.00, [0.0, 1.00, 1.0], LINEAR),
                    ],
                );
                let poly = track(
                    t,
                    &[
                        (0.00, HEX_OPEN_0, SMOOTH),
                        (0.25, HEX_OPEN_1, SMOOTH),
                        (0.65, HEX_FULL, SMOOTH),
                        (1.00, HEX_FULL, LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, rot_deg.to_radians(), 2.0, 0.0];
                f.layers.poly = pack_poly(poly);
                f.backdrop = curve(seconds / 0.38, ENTER);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Gate => {
                let dur = style.open_duration();
                if seconds >= dur {
                    return Self::rest();
                }
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [sc, op] = track(
                    t,
                    &[
                        (0.00, [0.970, 0.0], SMOOTH),
                        (0.12, [0.970, 1.0], SMOOTH),
                        (0.30, [0.975, 1.0], SMOOTH),
                        (0.35, [0.986, 1.0], GATE_SNAP),
                        (0.64, [1.010, 1.0], SMOOTH),
                        (0.82, [0.998, 1.0], SMOOTH),
                        (1.00, [1.000, 1.0], LINEAR),
                    ],
                );
                let poly = track(
                    t,
                    &[
                        (0.00, GATE_SHUT, SMOOTH),
                        (0.12, GATE_SLIT_1, SMOOTH),
                        (0.30, GATE_SLIT_2, SMOOTH),
                        (0.35, GATE_SLIT_2, GATE_SNAP),
                        (0.64, GATE_WIDE, SMOOTH),
                        (0.82, GATE_OPEN, SMOOTH),
                        (1.00, GATE_OPEN, LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, 0.0, 2.0, 0.0];
                f.layers.poly = pack_poly(poly);
                f.backdrop = curve(seconds / 0.38, ENTER);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Warp => {
                let dur = style.open_duration();
                if seconds >= dur {
                    return Self::rest();
                }
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [tz, sx, sy, op] = track(
                    t,
                    &[
                        (0.00, [-1600.0, 2.20, 0.35, 0.0], SMOOTH),
                        (0.30, [-420.0, 1.45, 0.72, 1.0], SMOOTH),
                        (0.56, [60.0, 0.97, 1.03, 1.0], SMOOTH),
                        (0.78, [-12.0, 1.00, 1.00, 1.0], SMOOTH),
                        (1.00, [0.0, 1.00, 1.00, 1.0], LINEAR),
                    ],
                );
                let p = 1200.0 / (1200.0 - tz).max(100.0);
                f.layers.panel = [sx * p, sy * p, op.clamp(0.0, 1.0), 0.0];
                f.backdrop = curve(seconds / 0.35, ENTER);
                f.content = [1.0; 3];
                f
            }
        }
    }

    fn closing_styled(style: WindowAnim, seconds: f32) -> Self {
        match style {
            WindowAnim::Crt => Self::closing_crt(seconds),
            WindowAnim::Flip => {
                let dur = style.close_duration();
                let mut f = Self::rest();
                f.rest = false;
                let k = curve((seconds / dur).clamp(0.0, 1.0), IN);
                let deg = 16.0 * k;
                let sc = 1.0 - 0.05 * k;
                f.layers.panel = [sc, sc, (1.0 - k).clamp(0.0, 1.0), 0.0];
                f.layers.motion = [deg.to_radians(), 0.0, 0.0, 0.0];
                f.backdrop = backdrop_closing(seconds, dur);
                f.content = [1.0 - curve(seconds / 0.14, IN); 3];
                f
            }
            WindowAnim::Iris => {
                let dur = style.close_duration();
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [sc, op, radius] = track(
                    t,
                    &[
                        (0.00, [1.00, 1.0, 0.75], SMOOTH),
                        (0.30, [0.99, 1.0, 0.42], SMOOTH),
                        (0.78, [0.94, 1.0, 0.04], SMOOTH),
                        (1.00, [0.92, 0.0, 0.00], LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, 0.0, 1.0, radius.max(0.0)];
                f.backdrop = backdrop_closing(seconds, dur);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Hexaflux => {
                let dur = style.close_duration();
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [rot_deg, sc, op] = track(
                    t,
                    &[
                        (0.00, [0.0, 1.00, 1.0], SMOOTH),
                        (0.45, [12.0, 0.92, 1.0], SMOOTH),
                        (1.00, [60.0, 0.65, 0.0], LINEAR),
                    ],
                );
                let poly = track(
                    t,
                    &[
                        (0.00, HEX_FULL, SMOOTH),
                        (0.45, HEX_CLOSE_1, SMOOTH),
                        (1.00, HEX_CLOSE_2, LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, rot_deg.to_radians(), 2.0, 0.0];
                f.layers.poly = pack_poly(poly);
                f.backdrop = backdrop_closing(seconds, dur);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Gate => {
                let dur = style.close_duration();
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [sc, op] = track(
                    t,
                    &[
                        (0.00, [1.000, 1.0], SLAM),
                        (0.48, [0.985, 1.0], SMOOTH),
                        (0.60, [0.980, 1.0], SMOOTH),
                        (1.00, [0.970, 0.0], LINEAR),
                    ],
                );
                let poly = track(
                    t,
                    &[
                        (0.00, GATE_OPEN, SLAM),
                        (0.48, GATE_CLOSE_1, SMOOTH),
                        (0.60, GATE_CLOSE_2, SMOOTH),
                        (1.00, GATE_SHUT, LINEAR),
                    ],
                );
                f.layers.panel = [sc, sc, op.clamp(0.0, 1.0), 0.0];
                f.layers.motion = [0.0, 0.0, 2.0, 0.0];
                f.layers.poly = pack_poly(poly);
                f.backdrop = backdrop_closing(seconds, dur);
                f.content = [1.0; 3];
                f
            }
            WindowAnim::Warp => {
                let dur = style.close_duration();
                let mut f = Self::rest();
                f.rest = false;
                let t = (seconds / dur).clamp(0.0, 1.0);
                let [tz, sx, sy, op] = track(
                    t,
                    &[
                        (0.00, [0.0, 1.00, 1.00, 1.00], SMOOTH),
                        (0.26, [36.0, 0.96, 1.04, 1.00], LAUNCH),
                        (0.80, [-1100.0, 1.90, 0.45, 0.85], SMOOTH),
                        (1.00, [-2000.0, 2.40, 0.30, 0.00], LINEAR),
                    ],
                );
                let p = 1200.0 / (1200.0 - tz).max(100.0);
                f.layers.panel = [sx * p, sy * p, op.clamp(0.0, 1.0), 0.0];
                f.backdrop = backdrop_closing(seconds, dur);
                f.content = [1.0; 3];
                f
            }
        }
    }

    fn opening_crt(seconds: f32) -> Self {
        let mut frame = Self::rest();
        frame.content = [
            curve((seconds - 0.30) / 0.42, ENTER),
            curve((seconds - 0.36) / 0.42, ENTER),
            curve((seconds - 0.40) / 0.50, ENTER),
        ];
        frame.backdrop = curve(seconds / 0.45, ENTER);
        if seconds >= OPEN {
            return frame;
        }
        frame.rest = false;
        let t = seconds / OPEN;
        let [x, y, panel] = track(
            t,
            &[
                (0.00, [0.004, 0.003, 0.0], LINEAR),
                (0.16, [0.004, 0.003, 0.0], LINEAR),
                (0.17, [0.010, 0.003, 1.0], UNFOLD),
                (0.42, [1.000, 0.003, 1.0], UNFOLD),
                (0.74, [1.000, 1.035, 1.0], IN_OUT),
                (0.86, [1.000, 0.988, 1.0], IN_OUT),
                (1.00, [1.000, 1.000, 1.0], LINEAR),
            ],
        );
        let [flash] = track(
            t,
            &[
                (0.00, [0.00], LINEAR),
                (0.16, [0.00], LINEAR),
                (0.17, [1.00], LINEAR),
                (0.46, [1.00], LINEAR),
                (0.74, [0.40], LINEAR),
                (0.90, [0.06], LINEAR),
                (1.00, [0.00], LINEAR),
            ],
        );
        let [scan] = track(
            t,
            &[
                (0.00, [0.0], LINEAR),
                (0.70, [0.0], LINEAR),
                (0.78, [0.8], LINEAR),
                (0.90, [0.4], LINEAR),
                (1.00, [0.0], LINEAR),
            ],
        );
        let [slide, beam] = track(
            t,
            &[
                (0.00, [0.000, 0.0], LINEAR),
                (0.16, [0.000, 0.0], LINEAR),
                (0.17, [0.000, 1.0], LINEAR),
                (0.42, [0.000, 1.0], OUT),
                (0.60, [0.275, 0.0], LINEAR),
            ],
        );
        let [dx, dy, dot] = track(
            t,
            &[
                (0.00, [0.1, 0.1, 0.0], LINEAR),
                (0.08, [1.4, 1.4, 1.0], UNFOLD),
                (0.17, [1.0, 1.0, 1.0], LINEAR),
                (0.30, [2.2, 0.6, 0.6], LINEAR),
                (0.42, [4.0, 0.3, 0.0], LINEAR),
            ],
        );
        frame.layers = Layers {
            panel: [x, y, panel, 0.0],
            flash: [x, y, flash, scan],
            beam: [x, slide, beam, 0.0],
            dot: [dx, dy, dot, 0.0],
            motion: [0.0; 4],
            poly: [[0.0; 4]; 3],
        };
        frame
    }

    fn closing_crt(seconds: f32) -> Self {
        let t = (seconds / CLOSE).min(1.0);
        let [x, y, panel] = track(
            t,
            &[
                (0.00, [1.000, 1.000, 1.0], SQUEEZE),
                (0.42, [1.010, 0.003, 1.0], SQUEEZE),
                (0.72, [0.004, 0.003, 1.0], LINEAR),
                (0.73, [0.004, 0.003, 0.0], LINEAR),
            ],
        );
        let [fx, fy, flash] = track(
            t,
            &[
                (0.00, [1.000, 1.000, 0.00], SQUEEZE),
                (0.30, [1.000, 0.300, 0.75], SQUEEZE),
                (0.42, [1.010, 0.003, 1.00], SQUEEZE),
                (0.72, [0.004, 0.003, 1.00], LINEAR),
                (0.73, [0.004, 0.003, 0.00], LINEAR),
            ],
        );
        let [width, beam] = track(
            t,
            &[
                (0.00, [1.000, 0.0], LINEAR),
                (0.38, [1.000, 0.0], LINEAR),
                (0.42, [1.000, 1.0], SQUEEZE),
                (0.72, [0.004, 1.0], LINEAR),
                (0.73, [0.004, 0.0], LINEAR),
            ],
        );
        let [scale, dot] = track(
            t,
            &[
                (0.00, [1.00, 0.0], LINEAR),
                (0.66, [1.00, 0.0], LINEAR),
                (0.74, [1.50, 1.0], LINEAR),
                (0.86, [0.80, 0.9], LINEAR),
                (1.00, [0.05, 0.0], LINEAR),
            ],
        );
        let backdrop = backdrop_closing(seconds, 0.40);
        Self {
            layers: Layers {
                panel: [x, y, panel, 0.0],
                flash: [fx, fy, flash, 0.0],
                beam: [width.min(x), 0.0, beam, 1.0],
                dot: [scale, scale, dot, 0.0],
                motion: [0.0; 4],
                poly: [[0.0; 4]; 3],
            },
            backdrop,
            content: [1.0 - curve(seconds / 0.14, IN); 3],
            rest: false,
        }
    }
}

fn curve(x: f32, easing: Curve) -> f32 {
    if x <= 0.0 || x >= 1.0 || easing == LINEAR {
        x.clamp(0.0, 1.0)
    } else {
        ease(x, easing)
    }
}

fn track<const N: usize>(t: f32, stops: &[(f32, [f32; N], Curve)]) -> [f32; N] {
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let (t0, a, easing) = pair[0];
        let (t1, b, _) = pair[1];
        if t <= t1 {
            let k = curve((t - t0) / (t1 - t0), easing);
            return std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
        }
    }
    stops.last().unwrap().1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_window_anims_deserialize_and_settle_cleanly() {
        for &(anim, _) in &WindowAnim::ALL {
            let json = serde_json::to_string(&anim).unwrap();
            let parsed: WindowAnim = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, anim);

            let f0 = Frame::opening_styled(anim, 0.0);
            assert!(!f0.is_rest());
            assert_eq!(f0.layers.panel[2], 0.0);

            let f_mid = Frame::opening_styled(anim, anim.open_duration() * 0.5);
            assert!(!f_mid.is_rest());
            assert!(f_mid.layers.panel[2] > 0.5);

            let f_end = Frame::opening_styled(anim, anim.open_duration() + 0.01);
            assert!(f_end.is_rest());
            assert_eq!(f_end.layers.panel, [1.0, 1.0, 1.0, 0.0]);
            assert_eq!(f_end.layers.motion, [0.0; 4]);

            let c_end = Frame::closing_styled(anim, anim.close_duration());
            assert_eq!(c_end.layers.panel[2], 0.0);
        }
        // Legacy animation codes from earlier 1.6 builds must fall back cleanly to Crt.
        for legacy in ["\"soft\"", "\"slide\"", "\"holo\"", "\"portal\"", "\"none\""] {
            let parsed: WindowAnim = serde_json::from_str(legacy).unwrap();
            assert_eq!(parsed, WindowAnim::Crt);
        }
    }
}
