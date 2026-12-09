//! Picker layouts inspired by the seven views in Skwd Wall.
//! These transforms are shared by pointer hit testing and the wgpu card pass.

use std::time::Instant;

#[path = "skwd_spring.rs"]
mod spring;
use spring::Spring;
#[path = "skwd_radial.rs"]
pub(super) mod radial;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Slices,
    Depth,
    Wall,
    Geometric,
    Sandy,
    Hand,
    Collection,
    Radial,
}

impl Mode {
    pub const ALL: [Self; 8] = [
        Self::Slices,
        Self::Depth,
        Self::Wall,
        Self::Geometric,
        Self::Sandy,
        Self::Hand,
        Self::Collection,
        Self::Radial,
    ];
    pub const LABELS: [&'static str; 8] = [
        "Slices",
        "Depth",
        "Wall",
        "Geometric",
        "Sandy",
        "Card hand",
        "Collection",
        "Abanico",
    ];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&m| m == self).unwrap()
    }

    pub fn range(self, style: Style, selected: usize, total: usize) -> (usize, usize) {
        if self == Self::Slices {
            // A finite strip: retain a buffer on either side while the camera catches up.
            let first = selected.saturating_sub(10).min(total);
            let end = selected.saturating_add(11).min(total);
            return (first, end - first);
        }
        let (prefix, limit) = match self {
            Self::Geometric => (selected / 2 * 2, 18),
            Self::Wall => {
                let stride = style.wheel_stride(self) as usize;
                let visible = if style.wall == 4 { 18 } else { 3 * stride };
                (selected / stride * stride, visible)
            }
            Self::Collection | Self::Depth => (selected, 9),
            Self::Hand => (selected, 7),
            Self::Sandy => (selected, 10),
            Self::Slices | Self::Radial => unreachable!(),
        };
        let center = match self {
            Self::Geometric => 8,
            Self::Wall | Self::Collection => 0,
            _ => limit / 2,
        };
        let last = total.saturating_sub(limit);
        let last = if self == Self::Wall {
            last.div_ceil(style.wheel_stride(self) as usize) * style.wheel_stride(self) as usize
        } else {
            last
        };
        let first = prefix.saturating_sub(center).min(last);
        (first, (total - first).min(limit))
    }

    pub fn focus_slot(self, style: Style, selected: usize, total: usize) -> usize {
        if total == 0 {
            0
        } else {
            selected - self.range(style, selected, total).0
        }
    }

    pub fn variants(self) -> &'static [&'static str] {
        match self {
            Self::Slices => &["Clásico", "Elástico"],
            Self::Geometric => &["Plano", "Arco", "Cinta", "Curva en S", "Cilindro"],
            Self::Wall => &[
                "Uniforme",
                "Ladrillo",
                "Mosaico",
                "Justificado",
                "Editorial",
                "Cilindro",
            ],
            _ => &[],
        }
    }
}

pub(super) const SHAPES: [&str; 4] = ["Hexágonos", "Triángulos", "Diamantes", "Rombos"];
pub(super) const FILTERS: [&str; 4] = ["TODO", "IMG", "VID", "WE"];
pub(super) const SOURCES: [&str; 4] = [
    "Todas las fuentes",
    "Steam Workshop",
    "MotionBGs",
    "Importados",
];
pub(super) const SOURCE_KEYS: [&str; 4] = ["", "steam", "motion", "imported"];
pub const BAR_CELLS: usize = 27;
pub const CARDS: usize = 42; // Up to 21 outgoing and 21 incoming Wall cards.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Type(usize),
    Forms,
    Sources,
    Source(usize),
    Sort,
    Random,
    List,
    Color(usize),
    Search,
    Clear,
    Motion,
    Edit,
    Exit,
}

#[derive(Clone, Copy)]
pub(super) struct ToolCell {
    pub tool: Tool,
    pub x: f32,
    pub width: f32,
}

pub(super) const TOOL_TOP: f32 = 27.0;
pub(super) const TOOL_H: f32 = 33.0;
pub(super) const TOOL_LEAN: f32 = 0.48;

fn toolbar(width: f32) -> [ToolCell; BAR_CELLS] {
    use Tool::*;
    // One continuous strip, with the same cell geometry for rendering and clicks.
    let entries = [
        (Type(0), 57.0),
        (Type(1), 48.0),
        (Type(2), 48.0),
        (Type(3), 48.0),
        (Forms, 74.0),
        (Sources, 192.0),
        (Sort, 82.0),
        (Random, 75.0),
        (List, 66.0),
        (Color(0), 25.0),
        (Color(1), 25.0),
        (Color(2), 25.0),
        (Color(3), 25.0),
        (Color(4), 25.0),
        (Color(5), 25.0),
        (Color(6), 25.0),
        (Color(7), 25.0),
        (Color(8), 25.0),
        (Color(9), 25.0),
        (Color(10), 25.0),
        (Color(11), 25.0),
        (Color(12), 25.0),
        (Search, 52.0),
        (Clear, 76.0),
        (Motion, 64.0),
        (Edit, 72.0),
        (Exit, 77.0),
    ];
    let mut x = (width - entries.iter().map(|e| e.1).sum::<f32>()) * 0.5;
    entries.map(|(tool, width)| {
        let cell = ToolCell { tool, x, width };
        x += width;
        cell
    })
}

/// Ika adapter for Skwd Wall's bar/reorder.rs: slot hysteresis, a finger-held
/// control and springs for the neighbours and the drop.
pub(super) struct Bar {
    order: [usize; BAR_CELLS],
    offsets: [Spring; BAR_CELLS],
    drag: Option<(usize, f32, f32)>, // cell ID, grab offset within cell, pointer X
    last: Option<Instant>,
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            order: std::array::from_fn(|i| i),
            offsets: [Spring::for_duration_ms(0.0, 250.0); BAR_CELLS],
            drag: None,
            last: None,
        }
    }
}

impl Bar {
    fn targets(&self) -> [ToolCell; BAR_CELLS] {
        let base = toolbar(0.0);
        let mut cells = base;
        let mut x = base[0].x;
        for id in self.order {
            cells[id].x = x;
            x += cells[id].width;
        }
        cells
    }

    pub fn cells(&self, width: f32) -> [ToolCell; BAR_CELLS] {
        let mut cells = self.targets();
        for (i, cell) in cells.iter_mut().enumerate() {
            cell.x += width * 0.5 + self.offsets[i].value();
        }
        if let Some((id, grab, pointer)) = self.drag {
            cells[id].x = width * 0.5 + pointer - grab;
        }
        cells
    }

    pub fn lifted(&self) -> Option<usize> {
        self.drag.map(|d| d.0)
    }

    pub fn begin(&mut self, tool: Tool, width: f32, x: f32, y: f32) -> bool {
        // Keep the palette together and the edit/exit commands at the end.
        if matches!(
            tool,
            Tool::Color(_) | Tool::Edit | Tool::Exit | Tool::Source(_)
        ) || !(TOOL_TOP..TOOL_TOP + TOOL_H).contains(&y)
        {
            return false;
        }
        let cells = self.cells(0.0);
        let Some(id) = cells.iter().position(|cell| cell.tool == tool) else {
            return false;
        };
        let point = slanted_x(x, y) - width * 0.5;
        self.drag = Some((id, point - cells[id].x, point));
        true
    }

    pub fn drag_to(&mut self, width: f32, x: f32, y: f32, animate: bool) -> bool {
        let Some((id, grab, _)) = self.drag else {
            return false;
        };
        let point = slanted_x(x, y.clamp(TOOL_TOP, TOOL_TOP + TOOL_H)) - width * 0.5;
        self.drag = Some((id, grab, point));
        let before = self.targets();
        let center = point - grab + before[id].width * 0.5;
        let center_of = |i: usize| before[i].x + before[i].width * 0.5;
        let current = self.order.iter().position(|&i| i == id).unwrap();
        let next = self
            .order
            .iter()
            .enumerate()
            .filter(|&(_, i)| !matches!(before[*i].tool, Tool::Edit | Tool::Exit | Tool::Color(_)))
            .filter(|&(slot, i)| {
                let anchor = center_of(*i);
                (slot > current && center > anchor + 8.0)
                    || (slot < current && center < anchor - 8.0)
            })
            .min_by(|&(_, a), &(_, b)| {
                (center - center_of(*a))
                    .abs()
                    .total_cmp(&(center - center_of(*b)).abs())
            })
            .map(|(slot, _)| slot);
        if let Some(next) = next {
            if next > current {
                self.order[current..=next].rotate_left(1);
            } else {
                self.order[next..=current].rotate_right(1);
            }
            for (i, (old, new)) in before.iter().zip(self.targets()).enumerate() {
                if i != id {
                    // Keep position and velocity when the target moves again.
                    self.offsets[i].x += old.x - new.x;
                }
            }
            if !animate {
                self.snap();
            }
        }
        true
    }

    pub fn finish(&mut self, animate: bool) -> bool {
        let Some((id, grab, point)) = self.drag.take() else {
            return false;
        };
        self.offsets[id].snap(point - grab - self.targets()[id].x);
        self.offsets[id].retarget(0.0);
        if !animate {
            self.snap();
        }
        true
    }

    pub fn snap(&mut self) {
        for offset in &mut self.offsets {
            offset.snap(0.0);
        }
        self.last = None;
    }

    pub fn tick(&mut self, now: Instant) {
        if self.animating() {
            let dt = self.last.replace(now).map_or(1.0 / 120.0, |last| {
                now.saturating_duration_since(last).as_secs_f32()
            });
            for offset in &mut self.offsets {
                offset.tick(dt);
            }
        } else {
            self.last = None;
        }
    }

    pub fn animating(&self) -> bool {
        self.offsets.iter().any(|spring| !spring.settled())
    }
}

fn slanted_x(x: f32, y: f32) -> f32 {
    x + (y - TOOL_TOP - TOOL_H * 0.5) * TOOL_LEAN
}

pub(super) fn tool_at(
    bar: &Bar,
    width: f32,
    x: f32,
    y: f32,
    sources_open: bool,
    search: bool,
) -> Option<Tool> {
    if (TOOL_TOP..TOOL_TOP + TOOL_H).contains(&y) {
        let local_x = slanted_x(x, y);
        let cells = bar.cells(width);
        if let Some(cell) = bar.lifted().map(|id| cells[id])
            && (cell.x..cell.x + cell.width).contains(&local_x)
        {
            return Some(cell.tool);
        }
        return cells
            .iter()
            .rev()
            .find(|c| (c.x..c.x + c.width).contains(&local_x))
            .map(|c| c.tool);
    }
    if sources_open
        && (width * 0.5 - 384.0..width * 0.5 + 384.0).contains(&x)
        && (69.0..101.0).contains(&y)
    {
        return Some(Tool::Source(((x - (width * 0.5 - 384.0)) / 192.0) as usize));
    }
    if search
        && (width * 0.5 - 212.0..width * 0.5 + 212.0).contains(&x)
        && (69.0..103.0).contains(&y)
    {
        return Some(Tool::Search);
    }
    None
}

#[derive(Clone, Copy)]
pub(super) enum Movement {
    Travel(f32),
    Reveal,
    Filter,
    Layout,
}

#[derive(Clone, Copy)]
pub(super) struct Motion {
    started: Instant,
    last: Instant,
    spring: Spring,
    pub movement: Movement,
}

impl Motion {
    pub fn new(now: Instant, mode: Mode, movement: Movement) -> Self {
        let mut spring = Spring::for_duration_ms(
            0.0,
            match mode {
                Mode::Slices | Mode::Geometric => 250.0,
                Mode::Hand | Mode::Collection => 450.0,
                _ => 320.0,
            },
        );
        if mode == Mode::Slices {
            spring.set_zeta(0.78);
        }
        spring.retarget(1.0);
        Self {
            started: now,
            last: now,
            spring,
            movement,
        }
    }

    pub fn tick(&mut self, now: Instant) {
        self.spring.tick_with_precision(
            now.saturating_duration_since(self.last).as_secs_f32(),
            0.002,
        );
        self.last = now;
    }

    pub fn finished(self, now: Instant) -> bool {
        match self.movement {
            Movement::Travel(_) | Movement::Layout => self.spring.settled_with_precision(0.002),
            _ => self.progress(now) >= 1.0,
        }
    }

    pub fn progress(self, now: Instant) -> f32 {
        let seconds = match self.movement {
            Movement::Travel(_) | Movement::Layout => return self.spring.x,
            Movement::Reveal => 0.52,
            Movement::Filter => 0.48,
        };
        (now.saturating_duration_since(self.started).as_secs_f32() / seconds).clamp(0.0, 1.0)
    }
}

// Port of Skwd Wall's layout_helpers::slice_scroll_steps.
pub(super) fn wheel_steps(accumulator: &mut f32, amount: f32) -> i32 {
    if amount.abs() >= 1.0 {
        *accumulator = 0.0;
        amount.round() as i32
    } else {
        *accumulator += amount;
        let steps = accumulator.trunc() as i32;
        *accumulator -= steps as f32;
        steps
    }
}

// Skwd Wall's reel_state::flip_phase and the 0.6 wave sweep, normalized to
// the duration of one outgoing + incoming roll. Negative = outgoing.
pub(super) fn reel(
    mode: Mode,
    card: Card,
    [width, height]: [f32; 2],
    t: f32,
    leaving: bool,
) -> f32 {
    let [x, y, ..] = card.rect;
    let phase = match mode {
        Mode::Wall => (x / width + y / height) * 0.5,
        Mode::Geometric => ((x / width - 0.5).hypot(y / height - 0.5)) * 1.4,
        _ => x / width,
    }
    .clamp(0.0, 1.0);
    let local = ((t * 1.6 - phase * 0.6) * 2.0 - if leaving { 0.0 } else { 1.0 }).clamp(0.0, 1.0);
    let roll = local * local * (3.0 - 2.0 * local);
    if leaving { -roll } else { 1.0 - roll }
}

pub(super) fn move_card(
    mut target: Card,
    from: Option<Card>,
    mode: Mode,
    movement: Movement,
    t: f32,
    ordinal: usize,
) -> Card {
    let intensity = match movement {
        Movement::Travel(_) | Movement::Layout => {
            let f = t;
            if let Some(from) = from {
                for (at, before) in target.rect.iter_mut().zip(from.rect) {
                    *at = before + (*at - before) * f;
                }
                for i in 0..2 {
                    target.pose[i] = from.pose[i] + (target.pose[i] - from.pose[i]) * f;
                }
                1.0
            } else {
                if let Movement::Travel(direction) = movement {
                    let axis = usize::from(mode == Mode::Wall);
                    target.rect[axis] +=
                        direction * (1.0 - f) * (target.rect[2 + axis] * 2.0 + 12.0);
                }
                f.clamp(0.0, 1.0)
            }
        }
        Movement::Reveal => {
            let offset = (ordinal % 12) as f32 * 0.026;
            let local = ((t - offset) / (1.0 - offset)).clamp(0.0, 1.0);
            let rest = (1.0 - local).powi(3);
            target.rect[1] += 52.0 * rest;
            target.rect[2] *= 1.0 - 0.24 * rest;
            target.rect[3] *= 1.0 - 0.12 * rest;
            target.pose[0] -= if mode == Mode::Hand {
                0.35 * rest
            } else {
                0.08 * rest
            };
            (local * 3.0).min(1.0)
        }
        Movement::Filter => 1.0,
    };
    target.pose[3] = target.slot() as f32 + target.pose[3].fract() * intensity;
    target
}
pub(super) const MODE_W: f32 = 112.0;
pub(super) const MODE_GAP: f32 = 6.0;
pub(super) const BAR_Y: f32 = 92.0;
pub(super) const VARIANT_W: f32 = 114.0;
pub(super) const VARIANT_STEP: f32 = 120.0;

pub(super) struct Canvas {
    pub rect: [f32; 4],
    pub size: [f32; 2],
}

impl Canvas {
    pub fn new([width, height]: [f32; 2], title: f32, dock: f32) -> Self {
        let top = title.ceil().min(height);
        let bottom = (height - dock).floor().max(top);
        let content = bottom - top;
        let scale = (width / 1600.0).min(content / 900.0).max(f32::EPSILON);
        Self {
            rect: [0.0, top, scale, content / scale],
            size: [width / scale, content / scale],
        }
    }

    pub fn point(&self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let [left, top, scale, _] = self.rect;
        let p = [(x - left) / scale, (y - top) / scale];
        ((0.0..self.size[0]).contains(&p[0]) && (0.0..self.size[1]).contains(&p[1])).then_some(p)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Style {
    pub shape: usize,
    pub geometric: usize,
    pub wall: usize,
    pub slice_wobble: bool,
    pub size_step: [i8; Mode::ALL.len()],
}

impl Style {
    pub fn wheel_stride(self, mode: Mode) -> i32 {
        match mode {
            Mode::Wall if matches!(self.wall, 1 | 2) => 6,
            Mode::Wall if self.wall == 4 => 9,
            Mode::Wall => 7,
            Mode::Geometric => 2,
            _ => 1,
        }
    }

    pub fn variant(self, mode: Mode) -> usize {
        match mode {
            Mode::Slices => usize::from(self.slice_wobble),
            Mode::Geometric => self.geometric,
            Mode::Wall => self.wall,
            _ => 0,
        }
    }

    pub fn resize(self, mode: Mode, card: &mut Card) {
        let scale = 1.0 + 0.06 * f32::from(self.size_step[mode.index()]);
        card.rect[2] *= scale;
        card.rect[3] *= scale;
    }
}

pub(super) fn mode_left(width: f32) -> f32 {
    (width - (MODE_W + MODE_GAP) * Mode::ALL.len() as f32 + MODE_GAP) * 0.5
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Card {
    // Center, half extents. Pose is rotation (radians), normalized shear, shape, catalog slot.
    pub rect: [f32; 4],
    pub pose: [f32; 4],
    pub selection: f32,
    pub bend: f32,
}

impl Card {
    fn new(slot: usize, x: f32, y: f32, hw: f32, hh: f32) -> Self {
        Self {
            rect: [x, y, hw, hh],
            pose: [0.0, 0.0, 0.0, slot as f32 + 0.5],
            selection: 0.0,
            bend: 0.0,
        }
    }

    pub fn slot(self) -> usize {
        self.pose[3] as usize
    }

    #[cfg(test)]
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.contains_cut(x, y, 0.0)
    }

    pub fn contains_cut(self, x: f32, y: f32, cut: f32) -> bool {
        if cut >= 1.0 || self.rect[2] <= 0.0 || self.rect[3] <= 0.0 {
            return false;
        }
        let [cx, cy, hw, hh] = self.rect;
        let [angle, shear, shape, _] = self.pose;
        let (s, c) = angle.sin_cos();
        let (dx, dy) = (x - cx, y - cy);
        let mut y = (-s * dx + c * dy) / hh;
        let mut x = (c * dx + s * dy) / hw;
        if self.bend != 0.0 {
            x -= self.bend * 0.5 * y.clamp(-1.35, 1.35).powi(2);
            y *= 1.0 + self.bend.abs() * 0.12 * (1.0 - x.abs().min(1.0));
        }
        x -= shear * y;
        if x < -1.0 + 2.0 * cut {
            return false;
        }
        let a = x.abs();
        let b = y.abs();
        match shape as u32 {
            1 => b <= 1.0 && a + 0.5 * b <= 1.0,
            2 => y <= 1.0 && 2.0 * a - y <= 1.0,
            3 => y >= -1.0 && 2.0 * a + y <= 1.0,
            4 => a + b <= 1.0,
            _ => a <= 1.0 && b <= 1.0,
        }
    }
}

/// Slices uses independent width/selection springs and a travelling camera
/// as in Skwd Wall's selection.rs and view_slices.rs. Camera units are
/// compact slice strides, so the integrator is independent of window size.
pub(super) struct Slices {
    camera: Spring,
    widths: Vec<(usize, Spring, Spring)>,
    selected: usize,
    last: Instant,
}

impl Slices {
    pub fn new(now: Instant) -> Self {
        Self {
            camera: Spring::for_duration_ms(0.0, 250.0),
            widths: Vec::new(),
            selected: 0,
            last: now,
        }
    }

    pub fn reset(&mut self, selected: usize, now: Instant) {
        self.selected = selected;
        self.camera.snap(selected as f32);
        self.widths.clear();
        self.last = now;
    }

    pub fn select(&mut self, next: usize, wobble: bool, now: Instant) {
        if self.selected == next {
            return;
        }
        if !self.animating() {
            self.last = now;
        }
        for (index, start, target) in [(self.selected, 1.0, 0.0), (next, 0.0, 1.0)] {
            let i = self
                .widths
                .iter()
                .position(|(id, ..)| *id == index)
                .unwrap_or_else(|| {
                    self.widths.push((
                        index,
                        Spring::for_duration_ms(start, 250.0),
                        Spring::for_duration_ms(start, 250.0),
                    ));
                    self.widths.len() - 1
                });
            let (_, width, selection) = &mut self.widths[i];
            width.set_zeta(if wobble { 0.5 } else { 1.0 });
            width.retarget(target);
            selection.retarget(target);
        }
        self.camera.set_zeta(if wobble { 0.45 } else { 1.0 });
        let target = next as f32;
        let gap = target - self.camera.x;
        // Skwd Wall's nav::land: skip the off-screen part of a long jump.
        if gap.abs() > 5.0 {
            self.camera.snap(target - 5.0_f32.copysign(gap));
        }
        self.camera.retarget(target);
        self.selected = next;
    }

    pub fn animating(&self) -> bool {
        !self.widths.is_empty() || !self.camera.settled_with_precision(0.002)
    }

    pub fn tick(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        self.camera.tick_with_precision(dt, 0.002);
        self.widths.retain_mut(|(_, width, selection)| {
            width.tick_with_precision(dt, 0.002);
            selection.tick_with_precision(dt, 0.002);
            !width.settled_with_precision(0.002) || !selection.settled_with_precision(0.002)
        });
    }

    fn fractions(&self, idx: usize) -> (f32, f32) {
        self.widths.iter().find(|(id, ..)| *id == idx).map_or_else(
            || {
                let selected = f32::from(idx == self.selected);
                (selected, selected)
            },
            |(_, width, selection)| (width.x, selection.x.clamp(0.0, 1.0)),
        )
    }

    pub fn layout(
        &self,
        style: Style,
        [w, h]: [f32; 2],
        total: usize,
        selected: usize,
    ) -> Vec<Card> {
        let (first, count) = Mode::Slices.range(style, selected, total);
        if count == 0 {
            return Vec::new();
        }
        let expanded = (w * 0.47).min(h * 0.96);
        let narrow = (expanded * (135.0 / 924.0)).min(w * 0.0485);
        let gap = 2.0;
        let stride = narrow + gap;
        let extra = expanded - narrow;
        let hh = (expanded * 0.5 * (520.0 / 924.0)).min(h * 0.35);
        let skew = h * 0.021;
        let half_view = ((expanded + 10.0 * stride) * 0.5).min(w * 0.5);
        let full_zone = 0.6_f32.min((expanded * 0.5 + 2.0 * stride) / half_view);
        let camera = self.camera.x * stride + expanded * 0.5;
        let bend = if style.slice_wobble {
            (self.camera.v * stride / (expanded * 2.2)).clamp(-1.35, 1.35)
        } else {
            0.0
        };
        // Sum the widths of every earlier slice, including those clipped off screen.
        let prefix = self
            .widths
            .iter()
            .filter(|(idx, ..)| *idx < first)
            .map(|(_, width, _)| width.x)
            .sum::<f32>()
            + f32::from(
                self.selected < first && !self.widths.iter().any(|(idx, ..)| *idx == self.selected),
            );
        let mut x = first as f32 * stride + prefix * extra - camera + w * 0.5;
        let mut cards = Vec::with_capacity(count);
        for slot in 0..count {
            let (width, selection) = self.fractions(first + slot);
            let width = (narrow + extra * width).max(narrow * 0.60);
            let cx = x + width * 0.5;
            x += width + gap;
            let distance = (cx - w * 0.5).abs() / half_view;
            let opacity = (1.0 - (distance - full_zone).max(0.0) / (1.2 - full_zone)).max(0.0);
            if opacity <= 0.01 {
                continue;
            }
            let mut card = Card::new(slot, cx, h * 0.46, width * 0.5, hh);
            card.pose[1] = -skew / card.rect[2];
            card.pose[3] = slot as f32 + 0.5 * opacity;
            card.selection = selection;
            card.bend = bend;
            cards.push(card);
        }
        cards.sort_by_key(|card| std::cmp::Reverse((first + card.slot()).abs_diff(selected)));
        cards
    }
}

pub(super) fn layout(
    mode: Mode,
    style: Style,
    [w, h]: [f32; 2],
    total: usize,
    selected: usize,
    aspects: &[f32],
) -> Vec<Card> {
    if mode == Mode::Slices {
        let now = Instant::now();
        let mut slices = Slices::new(now);
        slices.reset(selected, now);
        return slices.layout(style, [w, h], total, selected);
    }
    let (_, count) = mode.range(style, selected, total);
    if count == 0 {
        return Vec::new();
    }
    if mode == Mode::Wall {
        return wall(style.wall, [w, h], count, aspects);
    }
    let focus = mode.focus_slot(style, selected, total);
    let (cx, cy) = (w * 0.5, h * 0.46);
    let mut cards = Vec::with_capacity(count + 1);
    for i in 0..count {
        let d = i as f32 - focus as f32;
        let a = d.abs();
        let card = match mode {
            Mode::Slices | Mode::Radial => unreachable!(),
            Mode::Depth => {
                let hw = (w * 0.089).min(150.0);
                let depth = 1.0 / (1.0 + a * 0.16);
                Card::new(
                    i,
                    cx + d.signum() * hw * (1.10 * a + (a / 2.0).min(1.0)),
                    cy + 17.0 * a.min(3.0),
                    hw * depth,
                    h * 0.315 * depth,
                )
            }
            Mode::Wall => unreachable!(),
            Mode::Geometric => {
                let shape = style.shape;
                let col = i / 2;
                let row = i % 2;
                let r = (h * 0.16).min(w * 0.067);
                let sy = r * 0.866;
                let columns = count.div_ceil(2);
                let distance = col as f32 - (columns - 1) as f32 * 0.5;
                let (step, pitch, hw, hh, stagger) = match shape {
                    1 => (r * 1.16, sy * 1.50, r * 0.88, sy * 0.94, sy * 0.72),
                    2 => (r * 1.08, sy * 2.94, r * 1.01, sy * 1.45, sy * 1.47),
                    3 => (r * 1.54, sy * 1.72, r * 1.48, sy * 0.82, sy * 0.86),
                    _ => (r * 1.53, sy * 2.02, r * 0.98, sy * 0.98, sy),
                };
                let t = distance / 4.0;
                let bend = r * match style.geometric {
                    1 => -t * t * 0.95,
                    2 => (t * std::f32::consts::PI).sin() * 0.84,
                    3 => t.powi(3) * 1.02,
                    _ => 0.0,
                };
                let stagger = if columns == 1 {
                    0.0
                } else if col % 2 == 1 {
                    stagger * 0.5
                } else {
                    -stagger * 0.5
                };
                let y =
                    cy + (row as f32 - if count == 1 { 0.0 } else { 0.5 }) * pitch + stagger + bend;
                let mut c = if style.geometric == 4 {
                    let (offset, scale, foreshorten) = cylinder(distance * step, step * 4.3);
                    Card::new(
                        i,
                        cx + offset,
                        cy + (y - cy) * scale,
                        hw * scale * foreshorten,
                        hh * scale,
                    )
                } else {
                    Card::new(i, cx + distance * step, y, hw, hh)
                };
                c.pose[2] = match shape {
                    1 => 2.0 + ((col + row) % 2) as f32,
                    2 | 3 => 4.0,
                    _ => 1.0,
                };
                c
            }
            Mode::Sandy => {
                let hw = w * 0.033;
                Card::new(i, cx + d * hw * 2.28, h * 0.755, hw, h * 0.092)
            }
            Mode::Hand => {
                let hw = (w * 0.099).min(158.0);
                let mut c = Card::new(
                    i,
                    cx + d * hw * 0.86,
                    cy + a.powf(1.45) * h * 0.016,
                    hw * (1.0 - a * 0.052),
                    h * 0.26 * (1.0 - a * 0.071),
                );
                c.pose[0] = d * 0.144;
                c
            }
            Mode::Collection => {
                let depth = if d < 0.0 { a + count as f32 } else { a };
                let hw = (w * 0.265).min(388.0);
                let shrink = (1.0 - depth * 0.029).max(0.62);
                let mut c = Card::new(
                    i,
                    cx + depth * 3.0,
                    h * 0.61 - depth * h * 0.036,
                    hw * shrink,
                    h * 0.149 * shrink,
                );
                c.pose[1] = -0.075;
                c
            }
        };
        cards.push(card);
    }
    if matches!(
        mode,
        Mode::Slices | Mode::Depth | Mode::Hand | Mode::Collection
    ) {
        let order = |card: &Card| {
            if mode == Mode::Collection && card.slot() < focus {
                card.slot().abs_diff(focus) + count
            } else {
                card.slot().abs_diff(focus)
            }
        };
        cards.sort_by_key(|card| std::cmp::Reverse(order(card)));
    }
    if mode == Mode::Sandy {
        let hw = (w * 0.28).min(h * 0.36);
        cards.push(Card::new(focus, cx, h * 0.391, hw, hw * 0.55));
    }
    cards
}

fn cylinder(offset: f32, half_span: f32) -> (f32, f32, f32) {
    let angle = offset / half_span * 1.06;
    let edge = angle.cos();
    let scale = 0.67 + edge * 0.33;
    (angle.sin() * half_span * scale, scale, edge.max(0.42))
}

fn wall(variant: usize, [w, h]: [f32; 2], count: usize, aspects: &[f32]) -> Vec<Card> {
    let cx = w * 0.5;
    let cy = h * 0.45;
    let span = (w * 0.87).min(h * 1.85);
    let cols = match variant {
        1 | 2 => 6,
        _ => 7,
    };
    let gap = 7.0;
    let cell_w = (span - gap * (cols - 1) as f32) / cols as f32;
    let row_h = h * 0.139;
    let aspect = |i: usize| {
        aspects
            .get(i)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map_or(16.0 / 9.0, |v| v.clamp(0.45, 2.5))
    };
    let mut cards = Vec::with_capacity(count);
    let mut place = |i, x: f32, y: f32, width, height| {
        cards.push(Card::new(
            i,
            x + width * 0.5,
            y + height * 0.5,
            width * 0.5,
            height * 0.5,
        ));
    };
    match variant {
        2 => {
            // Masonry fills whichever column ends earliest, preserving the media ratio when known.
            let mut bottoms = [0.0_f32; 6];
            for i in 0..count {
                let col = (0..cols)
                    .min_by(|&a, &b| bottoms[a].total_cmp(&bottoms[b]))
                    .unwrap();
                let height = (cell_w / aspect(i)).clamp(row_h * 0.54, row_h * 1.72);
                place(i, col as f32 * (cell_w + gap), bottoms[col], cell_w, height);
                bottoms[col] += height + gap;
            }
        }
        3 => {
            // Gallery Wall: rows of up to seven, fit by the sum of their media ratios.
            let mut y = 0.0;
            for start in (0..count).step_by(cols) {
                let end = (start + cols).min(count);
                let ratios = (start..end).map(aspect).sum::<f32>();
                let gaps = gap * (end - start - 1) as f32;
                let height = ((span - gaps) / ratios).min(row_h * 1.22);
                let mut x = (span - height * ratios - gaps) * 0.5;
                for i in start..end {
                    let width = aspect(i) * height;
                    place(i, x, y, width, height);
                    x += width + gap;
                }
                y += height + gap;
            }
        }
        4 => {
            let block_height = row_h * 2.0 + gap;
            let hero_width = span * 0.47;
            let small_width = (span - hero_width - gap * 4.0) / 4.0;
            for i in 0..count {
                let (block, slot) = (i / 9, i % 9);
                let y = block as f32 * (block_height + gap);
                let right = block % 2 == 1;
                if slot == 0 {
                    place(
                        i,
                        if right { span - hero_width } else { 0.0 },
                        y,
                        hero_width,
                        block_height,
                    );
                } else {
                    let n = slot - 1;
                    let x0 = if right { 0.0 } else { hero_width + gap };
                    place(
                        i,
                        x0 + (n % 4) as f32 * (small_width + gap),
                        y + (n / 4) as f32 * (row_h + gap),
                        small_width,
                        row_h,
                    );
                }
            }
        }
        _ => {
            for i in 0..count {
                let (row, col) = (i / cols, i % cols);
                let stagger = if variant == 1 {
                    if row % 2 == 0 { -0.23 } else { 0.23 }
                } else {
                    0.0
                };
                let x = (col as f32 + stagger) * (cell_w + gap);
                place(i, x, row as f32 * (row_h + gap), cell_w, row_h);
            }
        }
    }
    let content_h = cards
        .iter()
        .map(|c| c.rect[1] + c.rect[3])
        .fold(1.0, f32::max);
    let scale = (h * 0.49 / content_h).min(1.0);
    for c in &mut cards {
        let [x, y, hw, hh] = c.rect;
        let x = x - span * 0.5;
        let y = (y - content_h * 0.5) * scale;
        c.rect = if variant == 5 {
            let (offset, depth, foreshorten) = cylinder(x, span * 0.5);
            [
                cx + offset,
                cy + y * depth,
                hw * depth * foreshorten,
                hh * scale * depth,
            ]
        } else {
            [cx + x, cy + y, hw, hh * scale]
        };
    }
    cards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slanted_cell_uses_the_same_target_at_the_top_and_bottom() {
        let bar = Bar::default();
        for width in [1600.0, 2320.0] {
            for cell in toolbar(width) {
                for dy in [1.0, TOOL_H - 1.0] {
                    let x = cell.x + 2.0 - (dy - TOOL_H / 2.0) * TOOL_LEAN;
                    assert_eq!(
                        tool_at(&bar, width, x, TOOL_TOP + dy, false, false),
                        Some(cell.tool)
                    );
                }
            }
            assert_eq!(
                tool_at(&bar, width, width * 0.5 + 200.0, 80.0, true, false),
                Some(Tool::Source(3))
            );
            assert_eq!(
                tool_at(&bar, width, width * 0.5, 80.0, false, true),
                Some(Tool::Search)
            );
        }
    }

    #[test]
    fn reorder_holds_the_grab_moves_neighbors_and_hits_the_new_slot_after_drop() {
        let mut bar = Bar::default();
        let w = 1600.0;
        let y = TOOL_TOP + TOOL_H / 2.0;
        let center = |c: ToolCell| c.x + c.width / 2.0;
        let before = bar.cells(w);
        assert!(bar.begin(Tool::Type(0), w, center(before[0]), y));
        let pointer = center(before[1]) + 14.0;
        bar.drag_to(w, pointer, y, true);
        assert_eq!(bar.cells(w)[1].x, before[1].x);
        assert_eq!(
            tool_at(&bar, w, pointer, y, false, false),
            Some(Tool::Type(0))
        );
        assert!(bar.finish(true));
        assert!(bar.animating());
        let now = Instant::now();
        for i in 0..60 {
            bar.tick(now + std::time::Duration::from_millis(i * 16));
        }
        let after = bar.cells(w);
        assert!(!bar.animating());
        assert_eq!(after[1].x, before[0].x);
        assert_eq!(after[0].x, before[0].x + before[1].width);
        assert_eq!(
            tool_at(&bar, w, center(after[0]), y, false, false),
            Some(Tool::Type(0))
        );
    }

    #[test]
    fn filter_reel_reveals_clicks_only_on_the_incoming_visible_edge() {
        let size = [1600.0, 900.0];
        let card = Card::new(0, 800.0, 450.0, 200.0, 100.0);
        let cut = |t| reel(Mode::Slices, card, size, t, false);
        assert!(!card.contains_cut(950.0, 450.0, cut(0.0)));
        assert!(card.contains_cut(960.0, 450.0, cut(0.66)));
        assert!(!card.contains_cut(640.0, 450.0, cut(0.66)));
        assert!(card.contains_cut(640.0, 450.0, cut(1.0)));
        assert_eq!(reel(Mode::Slices, card, size, 1.0, true), -1.0);
    }

    #[test]
    fn wheel_accumulates_trackpad_deltas_but_each_notch_advances_once() {
        let mut remainder = 0.0;
        for _ in 0..3 {
            assert_eq!(wheel_steps(&mut remainder, 0.25), 0);
        }
        assert_eq!(wheel_steps(&mut remainder, 0.25), 1);
        for _ in 0..8 {
            assert_eq!(wheel_steps(&mut remainder, -1.0), -1);
        }
        assert_eq!(remainder, 0.0);
    }

    #[test]
    fn travel_interpolates_geometry_without_changing_the_new_catalog_slot() {
        let from = Card::new(4, 920.0, 360.0, 25.0, 130.0);
        let target = Card::new(3, 800.0, 360.0, 330.0, 130.0);
        let at_start = move_card(
            target,
            Some(from),
            Mode::Slices,
            Movement::Travel(1.0),
            0.0,
            0,
        );
        assert_eq!(at_start.rect, from.rect);
        assert_eq!(at_start.slot(), 3);
        let at_end = move_card(
            target,
            Some(from),
            Mode::Slices,
            Movement::Travel(1.0),
            1.0,
            0,
        );
        assert_eq!(at_end.rect, target.rect);
        let early = move_card(target, None, Mode::Hand, Movement::Reveal, 0.1, 8);
        assert_eq!(early.pose[3].fract(), 0.0);
    }

    #[test]
    fn canvas_reserves_the_launcher_bars_without_shifting_pointer_hits() {
        for (size, top, dock) in [
            ([2560.0, 1392.0], 116.0, 190.0),
            ([1280.0, 720.0], 58.0, 95.0),
            ([440.0, 360.0], 29.0, 39.0),
        ] {
            let canvas = Canvas::new(size, top, dock);
            let mid = size[0] * 0.5;
            let [_, origin, scale, height] = canvas.rect;
            assert!(canvas.point([mid, origin - 1.0]).is_none());
            assert!(canvas.point([mid, size[1] - dock + 1.0]).is_none());
            let arrow_y = origin + height * 0.45 * scale;
            let point = canvas.point([41.0 * scale, arrow_y]).unwrap();
            assert!((point[0] - 41.0).abs() < 0.01);
            assert!((point[1] - height * 0.45).abs() < 0.01);
        }
    }

    #[test]
    fn all_views_keep_the_focused_item_in_the_painted_catalog_window() {
        for mode in Mode::ALL {
            if mode == Mode::Radial {
                continue;
            } // Uses angular sectors, not the card pass.
            for total in [1, 7, 31, 130] {
                for selected in [0, total / 2, total - 1] {
                    let (first, count) = mode.range(Style::default(), selected, total);
                    let cards = layout(
                        mode,
                        Style::default(),
                        [1600.0, 900.0],
                        total,
                        selected,
                        &[],
                    );
                    assert!(cards.iter().all(|c| c.slot() < count));
                    assert!(cards.iter().any(|c| (c.slot() + first) % total == selected));
                }
            }
        }
    }

    #[test]
    fn transparent_polygon_corners_are_not_clickable() {
        for shape in 0..SHAPES.len() {
            let card = layout(
                Mode::Geometric,
                Style {
                    shape,
                    ..Style::default()
                },
                [1600.0, 900.0],
                1,
                0,
                &[],
            )[0];
            let [x, y, hw, hh] = card.rect;
            assert!(card.contains(x, y));
            assert!(!card.contains(x + hw * 0.95, y - hh * 0.95));
        }
    }

    #[test]
    fn slices_start_without_predecessors_and_stop_without_wrapping() {
        let style = Style::default();
        for (selected, sides) in [(0, [false, true]), (21, [true, true]), (59, [true, false])] {
            let cards = layout(Mode::Slices, style, [1600.0, 900.0], 60, selected, &[]);
            let hero = cards.last().unwrap();
            let first = Mode::Slices.range(style, selected, 60).0;
            assert_eq!(first + hero.slot(), selected);
            assert!((hero.rect[0] - 800.0).abs() < 0.01);
            assert_eq!(
                [
                    cards.iter().any(|c| c.slot() < hero.slot()),
                    cards.iter().any(|c| c.slot() > hero.slot())
                ],
                sides
            );
        }
    }

    #[test]
    fn slices_transfer_width_and_highlight_as_the_strip_moves() {
        use std::time::Duration;
        let t = Instant::now();
        let mut strip = Slices::new(t);
        let style = Style {
            slice_wobble: true,
            ..Style::default()
        };
        let size = [1600.0, 900.0];
        let card = |strip: &Slices, i| {
            strip
                .layout(style, size, 60, strip.selected)
                .into_iter()
                .find(|c| c.slot() == i)
                .unwrap()
        };
        let initial = card(&strip, 0);
        let next = card(&strip, 1);
        strip.select(1, true, t);
        assert_eq!(card(&strip, 0).rect, initial.rect);
        assert_eq!(card(&strip, 1).rect, next.rect);
        strip.tick(t + Duration::from_millis(32));
        assert!(card(&strip, 0).rect[2] < initial.rect[2]);
        assert!(card(&strip, 1).rect[2] > next.rect[2]);
        assert!(card(&strip, 1).selection > 0.0 && card(&strip, 1).bend > 0.0);
        let midway = card(&strip, 1).rect;
        strip.select(0, true, t + Duration::from_millis(32));
        assert_eq!(card(&strip, 1).rect, midway);
        for frame in 3..=80 {
            strip.tick(t + Duration::from_millis(frame * 16));
        }
        assert!(!strip.animating());
        assert_eq!(card(&strip, 0).rect, initial.rect);
    }

    #[test]
    fn wall_uses_aspect_ratios_and_geometric_changes_the_field_independently_of_shape() {
        let size = [1600.0, 900.0];
        let ratios = [0.56, 1.78, 2.40];
        let masonry = layout(
            Mode::Wall,
            Style {
                wall: 2,
                ..Style::default()
            },
            size,
            3,
            0,
            &ratios,
        );
        assert!(masonry[0].rect[3] > masonry[2].rect[3]);
        let gallery = layout(
            Mode::Wall,
            Style {
                wall: 3,
                ..Style::default()
            },
            size,
            3,
            0,
            &ratios,
        );
        assert_eq!(gallery[0].rect[3], gallery[2].rect[3]);
        assert!(gallery[0].rect[2] < gallery[2].rect[2]);

        let fields: Vec<_> = (0..Mode::Geometric.variants().len())
            .map(|geometric| {
                layout(
                    Mode::Geometric,
                    Style {
                        shape: 2,
                        geometric,
                        wall: 0,
                        ..Style::default()
                    },
                    size,
                    18,
                    0,
                    &[],
                )
            })
            .collect();
        for (i, field) in fields.iter().enumerate() {
            assert!(
                field
                    .iter()
                    .all(|c| c.pose[2] == 4.0 && c.contains(c.rect[0], c.rect[1]))
            );
            assert!(
                fields[..i]
                    .iter()
                    .all(|other| field.iter().zip(other).any(|(a, b)| a.rect != b.rect))
            );
        }
    }
}
