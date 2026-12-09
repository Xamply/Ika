//! Exact 1:1 Rust/egui port of the legacy `:v` arcade minigame (`src/games/v.js` & `v-model.js`).

#[path = "v_audio.rs"]
mod v_audio;

use egui::{
    Align2, Color32 as C, FontFamily, FontId, Painter, Pos2, Rect, Response, Shape, Stroke,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use std::collections::VecDeque;

const SPRITE_BYTES: &[u8] = include_bytes!("v-sprites.png");
const WALLS_BYTES: &[u8] = include_bytes!("v-walls.png");
const MAP: &str = include_str!("maze.txt");

const W: usize = 28;
const H: usize = 31;
const TUNNEL_ROW: usize = 14;
const SPAWN: (usize, usize) = (13, 23);
const GHOST_HOME: (usize, usize) = (13, 14);
const DIRS: [(isize, isize); 4] = [(1, 0), (0, -1), (-1, 0), (0, 1)]; // 0:R, 1:U, 2:L, 3:D

const BOARD_W: f32 = (W * 10) as f32; // 280
const BOARD_H: f32 = (H * 10) as f32; // 310
const HUD_H: f32 = 18.0;
const FRAME_H: f32 = BOARD_H + HUD_H + 2.0; // 330

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VStatus {
    Ready,
    Starting,
    Running,
    Over,
    Won,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VButton {
    Right,
    Up,
    Left,
    Down,
    Start,
    Pause,
}

#[derive(Clone, Copy)]
struct Actor {
    x: usize,
    y: usize,
    prev_x: usize,
    prev_y: usize,
    dir: usize,
    recovering: u16,
}

impl Actor {
    fn new(x: usize, y: usize, dir: usize) -> Self {
        Self { x, y, prev_x: x, prev_y: y, dir, recovering: 0 }
    }
}

pub struct VGame {
    tiles: [u8; W * H],
    gates: Vec<(usize, usize)>,
    dots: [bool; W * H],
    power: [bool; W * H],
    dots_left: usize,
    player: Actor,
    ghosts: [Actor; 4],
    pub desired: usize,
    level: u32,
    score: u32,
    lives: u8,
    frightened: u16,
    ticks: u32,
    status: VStatus,
    paused: bool,
    elapsed: f32,
    intro_remaining: f32,
    munch_toggle: bool,
    sprites_tex: Option<TextureHandle>,
    walls_tex: Option<TextureHandle>,
    walls_size: [f32; 2],
}

impl VGame {
    pub fn new() -> Self {
        Self::new_level(1, 0, 3)
    }

    fn new_level(level: u32, score: u32, lives: u8) -> Self {
        let mut tiles = [b'_'; W * H];
        let mut gates = Vec::new();
        let mut dots = [false; W * H];
        let mut power = [false; W * H];
        let mut dots_left = 0;

        for (y, row) in MAP.lines().take(H).enumerate() {
            for (x, tile) in row.bytes().take(W).enumerate() {
                let i = y * W + x;
                tiles[i] = tile;
                if tile == b'-' {
                    gates.push((x, y));
                }
                if tile == b'.' || tile == b'o' {
                    dots[i] = true;
                    dots_left += 1;
                }
                if tile == b'o' {
                    power[i] = true;
                }
            }
        }
        let mut g = Self {
            tiles,
            gates,
            dots,
            power,
            dots_left,
            player: Actor::new(SPAWN.0, SPAWN.1, 2),
            ghosts: [
                Actor::new(GHOST_HOME.0, 11, 0),
                Actor::new(GHOST_HOME.0, GHOST_HOME.1, 0),
                Actor::new(11, GHOST_HOME.1, 0),
                Actor::new(16, GHOST_HOME.1, 0),
            ],
            desired: 2,
            level,
            score,
            lives,
            frightened: 0,
            ticks: 0,
            status: VStatus::Ready,
            paused: false,
            elapsed: 0.0,
            intro_remaining: 0.0,
            munch_toggle: false,
            sprites_tex: None,
            walls_tex: None,
            walls_size: [669.0, 755.0],
        };
        g.reset_actors();
        g
    }

    fn reset_level_keeping_textures(&mut self, level: u32, score: u32, lives: u8) {
        let sprites_tex = self.sprites_tex.take();
        let walls_tex = self.walls_tex.take();
        let walls_size = self.walls_size;
        *self = Self::new_level(level, score, lives);
        self.sprites_tex = sprites_tex;
        self.walls_tex = walls_tex;
        self.walls_size = walls_size;
    }

    fn reset_actors(&mut self) {
        self.player = Actor::new(SPAWN.0, SPAWN.1, 2);
        let (x, y) = GHOST_HOME;
        self.ghosts = [
            Actor::new(x, 11, 0),
            Actor::new(x, y, 0),
            Actor::new(11, y, 0),
            Actor::new(16, y, 0),
        ];
        self.frightened = 0;
    }

    pub fn running(&self) -> bool {
        matches!(self.status, VStatus::Running | VStatus::Starting) && !self.paused
    }

    pub fn paused(&self) -> bool {
        self.paused && matches!(self.status, VStatus::Running | VStatus::Starting)
    }

    pub fn pause(&mut self) {
        if matches!(self.status, VStatus::Running | VStatus::Starting) {
            self.paused = true;
            v_audio::sync_loops(false, false, false, 0);
        }
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn input(&mut self, button: VButton, volume: u8) -> bool {
        let dir = match button {
            VButton::Right => 0,
            VButton::Up => 1,
            VButton::Left => 2,
            VButton::Down => 3,
            VButton::Start => {
                if self.paused {
                    self.resume();
                    return true;
                }
                if !matches!(self.status, VStatus::Running | VStatus::Starting) {
                    self.begin(volume);
                    return true;
                }
                return false;
            }
            VButton::Pause => {
                if matches!(self.status, VStatus::Running | VStatus::Starting) {
                    self.paused = !self.paused;
                    if self.paused {
                        v_audio::sync_loops(false, false, false, 0);
                    }
                    return true;
                }
                return false;
            }
        };
        if self.paused {
            self.resume();
        } else if !matches!(self.status, VStatus::Running | VStatus::Starting) {
            self.begin(volume);
        }
        self.desired = dir;
        if self.status == VStatus::Running && !self.paused {
            let interval = self.interval_sec();
            if dir == (self.player.dir + 2) % 4
                && (self.player.prev_x != self.player.x || self.player.prev_y != self.player.y)
            {
                // Reverse mid-tile immediately while keeping visual sub-tile position continuous.
                let fraction = (self.elapsed / interval).clamp(0.0, 1.0);
                std::mem::swap(&mut self.player.prev_x, &mut self.player.x);
                std::mem::swap(&mut self.player.prev_y, &mut self.player.y);
                self.player.dir = dir;
                self.elapsed = interval * (1.0 - fraction);
            } else if self.player.prev_x == self.player.x
                && self.player.prev_y == self.player.y
                && dir != self.player.dir
                && self.destination(self.player.x, self.player.y, dir, false).is_some()
            {
                // Stopped against a wall: trigger the next step right away on open turn.
                self.elapsed = interval;
            }
        }
        true
    }

    fn interval_sec(&self) -> f32 {
        (130.0 - self.level as f32 * 5.0).max(75.0) / 1000.0
    }

    fn inside_pen(x: usize, y: usize) -> bool {
        (11..=16).contains(&x) && (13..=15).contains(&y)
    }

    fn walkable(&self, x: usize, y: usize, ghost: bool) -> bool {
        if x >= W || y >= H {
            return false;
        }
        let tile = self.tiles[y * W + x];
        tile != b'#' && tile != b'_' && (ghost || (tile != b'-' && !Self::inside_pen(x, y)))
    }

    fn destination(&self, x: usize, y: usize, dir: usize, ghost: bool) -> Option<(usize, usize)> {
        let (dx, dy) = DIRS[dir];
        let ny = y.checked_add_signed(dy)?;
        if ny >= H {
            return None;
        }
        let nx = if ny == TUNNEL_ROW {
            (x as isize + dx).rem_euclid(W as isize) as usize
        } else {
            let nx = x.checked_add_signed(dx)?;
            if nx >= W {
                return None;
            }
            nx
        };
        self.walkable(nx, ny, ghost).then_some((nx, ny))
    }

    fn move_actor(&self, actor: &mut Actor, dir: usize, ghost: bool) -> bool {
        let Some((nx, ny)) = self.destination(actor.x, actor.y, dir, ghost) else {
            return false;
        };
        actor.x = nx;
        actor.y = ny;
        actor.dir = dir;
        true
    }

    fn distances(&self, sx: usize, sy: usize) -> [u16; W * H] {
        let mut out = [u16::MAX; W * H];
        out[sy * W + sx] = 0;
        let mut q = VecDeque::with_capacity(W * H);
        q.push_back((sx, sy));
        while let Some((cx, cy)) = q.pop_front() {
            let d0 = out[cy * W + cx];
            for dir in 0..4 {
                if let Some((nx, ny)) = self.destination(cx, cy, dir, true) {
                    let ni = ny * W + nx;
                    if out[ni] == u16::MAX {
                        out[ni] = d0.saturating_add(1);
                        q.push_back((nx, ny));
                    }
                }
            }
        }
        out
    }

    fn nearest_target(&self, x: isize, y: isize, avoid_ghost_idx: Option<usize>) -> (usize, usize) {
        let sx = x.clamp(1, (W - 2) as isize) as usize;
        let sy = y.clamp(1, (H - 2) as isize) as usize;
        let mut seen = [false; W * H];
        let mut q = VecDeque::new();
        seen[sy * W + sx] = true;
        q.push_back((sx, sy));
        while let Some((cx, cy)) = q.pop_front() {
            let occupied = avoid_ghost_idx.is_some_and(|me| {
                self.ghosts
                    .iter()
                    .enumerate()
                    .any(|(i, other)| i != me && other.x == cx && other.y == cy)
            });
            if self.walkable(cx, cy, true) && !occupied {
                return (cx, cy);
            }
            for (dx, dy) in DIRS {
                let nx = cx as isize + dx;
                let ny = cy as isize + dy;
                if nx > 0 && nx < (W - 1) as isize && ny > 0 && ny < (H - 1) as isize {
                    let (ux, uy) = (nx as usize, ny as usize);
                    let ni = uy * W + ux;
                    if !seen[ni] {
                        seen[ni] = true;
                        q.push_back((ux, uy));
                    }
                }
            }
        }
        SPAWN
    }

    fn ghost_target(&self, index: usize) -> (usize, usize) {
        let cur = self.ghosts[index];
        if Self::inside_pen(cur.x, cur.y) || self.tiles[cur.y * W + cur.x] == b'-' {
            return (13, 11);
        }
        let right = W - 2;
        let bottom = H - 2;
        let corners = [(right, 1), (1, 1), (right, bottom), (1, bottom)];
        if self.ticks % 240 < 40 {
            return corners[index];
        }
        let p = self.player;
        let (dx, dy) = DIRS[p.dir];
        match index {
            0 => (p.x, p.y),
            1 => self.nearest_target(p.x as isize + dx * 4, p.y as isize + dy * 4, None),
            2 => {
                let bx = self.ghosts[0].x as isize;
                let by = self.ghosts[0].y as isize;
                let tx = (p.x as isize + dx * 2) * 2 - bx;
                let ty = (p.y as isize + dy * 2) * 2 - by;
                self.nearest_target(tx, ty, None)
            }
            _ => {
                let dist = cur.x.abs_diff(p.x) + cur.y.abs_diff(p.y);
                if dist > 8 { (p.x, p.y) } else { corners[index] }
            }
        }
    }

    fn begin(&mut self, volume: u8) {
        if self.status == VStatus::Starting {
            return;
        }
        match self.status {
            VStatus::Over => self.reset_level_keeping_textures(1, 0, 3),
            VStatus::Won => {
                let (lv, sc, li) = (self.level + 1, self.score, self.lives);
                self.reset_level_keeping_textures(lv, sc, li);
            }
            _ => {}
        }
        self.paused = false;
        self.status = VStatus::Starting;
        self.elapsed = 0.0;
        self.intro_remaining = 0.85;
        v_audio::stop_all();
        v_audio::play_once(v_audio::VSound::Start, volume);
    }

    pub fn tick(&mut self, dt: f64, volume: u8) -> bool {
        if self.paused {
            return false;
        }
        let dt = dt.min(0.05) as f32;
        if self.status == VStatus::Starting {
            self.intro_remaining -= dt;
            if self.intro_remaining <= 0.0 {
                self.status = VStatus::Running;
                self.elapsed = 0.0;
                v_audio::sync_loops(true, false, false, volume);
            }
            return true;
        }
        if self.status != VStatus::Running {
            return false;
        }
        self.elapsed += dt;
        let interval = self.interval_sec();
        while self.elapsed >= interval && self.status == VStatus::Running {
            self.elapsed -= interval;
            self.step(volume);
        }
        true
    }

    fn step(&mut self, volume: u8) {
        self.ticks = self.ticks.wrapping_add(1);
        self.frightened = self.frightened.saturating_sub(1);

        self.player.prev_x = self.player.x;
        self.player.prev_y = self.player.y;
        for g in &mut self.ghosts {
            g.prev_x = g.x;
            g.prev_y = g.y;
        }

        let mut player = self.player;
        let cur_dir = player.dir;
        if !self.move_actor(&mut player, self.desired, false) {
            self.move_actor(&mut player, cur_dir, false);
        }
        self.player = player;

        let pi = self.player.y * W + self.player.x;
        let ate_dot = self.dots[pi];
        if ate_dot {
            self.dots[pi] = false;
            self.dots_left = self.dots_left.saturating_sub(1);
            if self.power[pi] {
                self.power[pi] = false;
                self.score += 50;
                self.frightened = 70;
            } else {
                self.score += 10;
                self.munch_toggle = !self.munch_toggle;
            }
        }

        let chase = self.distances(self.player.x, self.player.y);
        for index in 0..4 {
            if self.ghosts[index].recovering > 0 {
                self.ghosts[index].recovering -= 1;
                continue;
            }
            let cadence = if self.frightened > 0 { 3 } else { 2 };
            if self.ticks < 12 + (index as u32) * 5 || (self.ticks + index as u32) % cadence != 0 {
                continue;
            }
            let target = self.ghost_target(index);
            let route = self.distances(target.0, target.1);
            let ghost = self.ghosts[index];
            let leaving_pen = Self::inside_pen(ghost.x, ghost.y) || self.tiles[ghost.y * W + ghost.x] == b'-';
            let rev = (ghost.dir + 2) % 4;

            let mut options = Vec::with_capacity(4);
            for dir in 0..4 {
                if let Some((nx, ny)) = self.destination(ghost.x, ghost.y, dir, true) {
                    if !leaving_pen && self.tiles[ny * W + nx] == b'-' {
                        continue;
                    }
                    let occupied = self
                        .ghosts
                        .iter()
                        .enumerate()
                        .any(|(j, other)| j != index && other.x == nx && other.y == ny);
                    if !occupied {
                        options.push((dir, nx, ny));
                    }
                }
            }
            let forward: Vec<_> = options.iter().copied().filter(|(d, _, _)| *d != rev).collect();
            let mut candidates = if !forward.is_empty() { forward } else { options };

            let score_opt = |(nx, ny): (usize, usize)| -> f32 {
                let dist = if self.frightened > 0 {
                    let d = chase[ny * W + nx];
                    if d == u16::MAX { 0.0 } else { -(d as f32) }
                } else {
                    let d = route[ny * W + nx];
                    if d == u16::MAX { 1000.0 } else { d as f32 }
                };
                let crowding: f32 = self
                    .ghosts
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != index)
                    .map(|(_, other)| {
                        let md = other.x.abs_diff(nx) + other.y.abs_diff(ny);
                        (3isize - md as isize).max(0) as f32
                    })
                    .sum();
                dist + crowding * if leaving_pen { 0.0 } else { 2.5 }
            };

            candidates.sort_by(|a, b| {
                score_opt((a.1, a.2))
                    .total_cmp(&score_opt((b.1, b.2)))
                    .then_with(|| ((a.0 + 4 - index) % 4).cmp(&((b.0 + 4 - index) % 4)))
            });
            if let Some(&(dir, _, _)) = candidates.first() {
                let mut g = self.ghosts[index];
                self.move_actor(&mut g, dir, true);
                self.ghosts[index] = g;
            }
        }

        // Collisions (same tile or crossed tiles)
        for index in 0..4 {
            let g = self.ghosts[index];
            if g.recovering > 0 {
                continue;
            }
            let collision = g.x == self.player.x && g.y == self.player.y;
            let crossed = g.prev_x == self.player.x
                && g.prev_y == self.player.y
                && g.x == self.player.prev_x
                && g.y == self.player.prev_y;
            if !collision && !crossed {
                continue;
            }
            if self.frightened > 0 {
                self.score += 200;
                v_audio::play_once(v_audio::VSound::Ghost, volume);
                let (hx, hy) = self.nearest_target(GHOST_HOME.0 as isize, GHOST_HOME.1 as isize, Some(index));
                self.ghosts[index] = Actor { recovering: 20, ..Actor::new(hx, hy, 0) };
            } else {
                self.lives = self.lives.saturating_sub(1);
                self.ticks = 0;
                self.reset_actors();
                self.status = if self.lives > 0 { VStatus::Ready } else { VStatus::Over };
                v_audio::sync_loops(false, false, false, volume);
                v_audio::play_once(v_audio::VSound::Death, volume);
                return;
            }
        }

        if self.dots_left == 0 {
            self.status = VStatus::Won;
            v_audio::sync_loops(false, false, false, volume);
            v_audio::play_once(v_audio::VSound::Level, volume);
        } else {
            v_audio::sync_loops(true, self.frightened > 0, ate_dot, volume);
        }
    }

    fn ensure_textures(&mut self, ctx: &egui::Context) {
        if self.sprites_tex.is_none()
            && let Ok(img) = image::load_from_memory(SPRITE_BYTES)
        {
            let rgba = img.to_rgba8();
            let sz = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(sz, rgba.as_raw());
            self.sprites_tex = Some(ctx.load_texture("v-game-sprites", ci, TextureOptions::NEAREST));
        }
        if self.walls_tex.is_none()
            && let Ok(img) = image::load_from_memory(WALLS_BYTES)
        {
            let rgba = img.to_rgba8();
            let sz = [rgba.width() as usize, rgba.height() as usize];
            self.walls_size = [rgba.width() as f32, rgba.height() as f32];
            let ci = egui::ColorImage::from_rgba_unmultiplied(sz, rgba.as_raw());
            self.walls_tex = Some(ctx.load_texture("v-game-walls", ci, TextureOptions::NEAREST));
        }
    }

    pub fn paint(&mut self, ui: &mut Ui, area: Rect, response: &Response, volume: u8) {
        self.ensure_textures(ui.ctx());

        let scale = ((area.width() - 12.0) / (BOARD_W + 4.0))
            .min((area.height() - 8.0) / FRAME_H)
            .max(0.1);
        let ox = area.left() + (area.width() - BOARD_W * scale) * 0.5;
        let oy = area.top() + (area.height() - FRAME_H * scale) * 0.5 + HUD_H * scale;

        // Input: click to start/resume (steering comes directly from WindowEvent::KeyboardInput)
        if response.clicked() {
            if self.paused {
                self.resume();
                ui.ctx().request_repaint();
            } else if !matches!(self.status, VStatus::Running | VStatus::Starting) {
                self.begin(volume);
                ui.ctx().request_repaint();
            }
        }

        let p = ui.painter().with_clip_rect(area);
        let to_pt = |bx: f32, by: f32| pos2(ox + bx * scale, oy + by * scale);
        let to_rect = |bx: f32, by: f32, bw: f32, bh: f32| {
            Rect::from_min_size(to_pt(bx, by), vec2(bw * scale, bh * scale))
        };

        // Dark arcade backdrop box
        p.rect_filled(to_rect(-2.0, -HUD_H, BOARD_W + 4.0, FRAME_H), 0.0, C::from_rgb(2, 2, 12));

        // HUD: score top-left + life sprites top-right
        let font = |sz: f32| FontId::new((sz * scale).max(7.0), FontFamily::Name("Silkscreen".into()));
        p.text(
            to_pt(0.0, -7.0),
            Align2::LEFT_BOTTOM,
            format!("{:05}", self.score),
            font(11.0),
            C::WHITE,
        );
        if let Some(sp) = &self.sprites_tex {
            let uv_life = Rect::from_min_max(pos2(0.0, 0.0), pos2(20.0 / 160.0, 20.0 / 180.0));
            for life in 0..self.lives {
                let r = to_rect(BOARD_W - 54.0 + life as f32 * 18.0, -17.0, 16.0, 16.0);
                p.image(sp.id(), r, uv_life, C::WHITE);
            }
        }

        // Exact arcade wall artwork (v-walls.png, 24 source px per tile, origin (5/12, -25/12))
        if let Some(wt) = &self.walls_tex {
            let wr = to_rect(
                5.0 / 12.0,
                -25.0 / 12.0,
                self.walls_size[0] / 2.4,
                self.walls_size[1] / 2.4,
            );
            p.image(wt.id(), wr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), C::WHITE);
        }

        // Pen gates (#ffb8ff)
        let gate_col = C::from_rgb(255, 184, 255);
        for &(gx, gy) in &self.gates {
            p.rect_filled(to_rect(gx as f32 * 10.0, gy as f32 * 10.0 + 5.0, 10.0, 1.0), 0.0, gate_col);
        }

        // Pellets & energizers (#ffd6a6)
        let dot_col = C::from_rgb(255, 214, 166);
        for y in 0..H {
            for x in 0..W {
                let i = y * W + x;
                if self.dots[i] {
                    let sz = if self.power[i] { 4.8 } else { 3.0 };
                    p.rect_filled(
                        to_rect(x as f32 * 10.0 + 5.0 - sz * 0.5, y as f32 * 10.0 + 5.0 - sz * 0.5, sz, sz),
                        0.0,
                        dot_col,
                    );
                }
            }
        }

        // Actors clipped strictly to board (0,0,BOARD_W,BOARD_H)
        let board_clip = to_rect(0.0, 0.0, BOARD_W, BOARD_H);
        let bp = p.with_clip_rect(area.intersect(board_clip));
        let interval_ms = self.interval_sec() * 1000.0;
        let fraction = if self.status == VStatus::Running {
            (self.elapsed / self.interval_sec()).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let anim_ms = self.ticks as f32 * interval_ms + self.elapsed * 1000.0;
        let frame = ((anim_ms / 120.0).floor() as usize) % 2;
        let mouth_phase = ((anim_ms / 70.0).floor() as usize) % 4;
        let mouth = if mouth_phase == 3 { 1 } else { mouth_phase };

        if let Some(sp) = &self.sprites_tex {
            let draw_actor = |actor: Actor, col: usize, row: usize, ghost_idx: Option<usize>| {
                let mut dx = actor.x as f32 - actor.prev_x as f32;
                if dx.abs() > (W as f32) * 0.5 {
                    dx -= dx.signum() * W as f32;
                }
                let ax = actor.prev_x as f32 + dx * fraction;
                let ay = actor.prev_y as f32 + (actor.y as f32 - actor.prev_y as f32) * fraction;
                let offsets: &[f32] = if actor.y == TUNNEL_ROW {
                    &[0.0, -(W as f32), W as f32]
                } else {
                    &[0.0]
                };
                let uv = Rect::from_min_max(
                    pos2((col * 20) as f32 / 160.0, (row * 20) as f32 / 180.0),
                    pos2(((col + 1) * 20) as f32 / 160.0, ((row + 1) * 20) as f32 / 180.0),
                );
                for &off in offsets {
                    let left = (ax + off) * 10.0 - 5.0;
                    let top = ay * 10.0 - 5.0;
                    bp.image(sp.id(), to_rect(left, top, 20.0, 20.0), uv, C::WHITE);
                    if let Some(gi) = ghost_idx {
                        draw_ghost_hat(&bp, ox, oy, scale, left, top, gi);
                    }
                }
            };

            // Player (:v) — atlas rows are LEFT(0), RIGHT(1), UP(2), DOWN(3)
            let p_row = [1, 2, 0, 3][self.player.dir];
            draw_actor(self.player, mouth, p_row, None);

            // 4 Ghosts with hats (blink between blue and normal during the final 2.5 s)
            let fright_remaining = (self.frightened as f32
                - if self.status == VStatus::Running { fraction } else { 0.0 })
            .max(0.0)
                * self.interval_sec();
            let fright_flash_normal =
                self.frightened > 0 && fright_remaining <= 2.5 && ((anim_ms / 180.0).floor() as usize) % 2 == 1;
            for (idx, &ghost) in self.ghosts.iter().enumerate() {
                let (col, row) = if self.frightened > 0 && !fright_flash_normal {
                    (frame, 8)
                } else {
                    ([6, 0, 4, 2][ghost.dir] + frame, 4 + idx)
                };
                draw_actor(ghost, col, row, Some(idx));
            }
        }

        // Status banner below the pen (y = 179 in board coordinates)
        if self.status != VStatus::Running {
            let txt = match self.status {
                VStatus::Starting => "PREPARADO",
                VStatus::Over => "GAME OVER",
                VStatus::Won => "NIVEL COMPLETADO",
                VStatus::Ready => "READY!",
                VStatus::Running => "",
            };
            p.text(
                to_pt(BOARD_W * 0.5, 177.0),
                Align2::CENTER_CENTER,
                txt,
                font(10.0),
                C::from_rgb(255, 230, 0),
            );
        }
    }
}

fn draw_ghost_hat(p: &Painter, ox: f32, oy: f32, scale: f32, left: f32, top: f32, gi: usize) {
    let rect = |x: f32, y: f32, w: f32, h: f32, col: C| {
        p.rect_filled(
            Rect::from_min_size(
                pos2(ox + (left + x) * scale, oy + (top + y) * scale),
                vec2(w * scale, h * scale),
            ),
            0.0,
            col,
        );
    };
    if gi == 2 {
        // Mexican sombrero: broad stepped brim, tapered crown & bright woven trim
        let dark = C::from_rgb(0x74, 0x35, 0x1f);
        rect(2.0, 4.0, 16.0, 2.0, dark);
        rect(0.0, 5.0, 20.0, 1.0, dark);
        rect(1.0, 4.0, 18.0, 1.0, C::from_rgb(0xf0, 0xb8, 0x3e));
        let red = C::from_rgb(0xc6, 0x4f, 0x32);
        rect(5.0, 1.0, 10.0, 3.0, red);
        rect(7.0, 0.0, 6.0, 1.0, red);
        rect(5.0, 3.0, 10.0, 1.0, C::from_rgb(0xff, 0xe6, 0x8a));
        let teal = C::from_rgb(0x42, 0xa8, 0x89);
        rect(6.0, 2.0, 2.0, 1.0, teal);
        rect(12.0, 2.0, 2.0, 1.0, teal);
        let trim = C::from_rgb(0xf8, 0xd7, 0x7a);
        rect(4.0, 5.0, 2.0, 1.0, trim);
        rect(9.0, 5.0, 2.0, 1.0, trim);
        rect(14.0, 5.0, 2.0, 1.0, trim);
    } else {
        let (color, band, crown, brim): (C, C, [f32; 4], [f32; 4]) = match gi {
            0 => (C::from_rgb(0x70, 0x3b, 0x26), C::from_rgb(0xff, 0xcf, 0x61), [6.0, 0.0, 8.0, 4.0], [3.0, 4.0, 14.0, 2.0]),
            1 => (C::from_rgb(0x8c, 0x52, 0xce), C::from_rgb(0xf9, 0xb8, 0xe6), [7.0, 1.0, 6.0, 3.0], [4.0, 4.0, 12.0, 2.0]),
            _ => (C::from_rgb(0xb4, 0x7b, 0x35), C::from_rgb(0xff, 0xe3, 0xa1), [7.0, 1.0, 6.0, 3.0], [3.0, 4.0, 14.0, 2.0]),
        };
        rect(crown[0], crown[1], crown[2], crown[3], color);
        rect(brim[0], brim[1], brim[2], brim[3], color);
        if gi == 3 {
            rect(3.0, 3.0, 2.0, 1.0, color);
            rect(15.0, 3.0, 2.0, 1.0, color);
        }
        rect(crown[0], 3.0, crown[2], 1.0, band);
    }
}

impl Drop for VGame {
    fn drop(&mut self) {
        v_audio::stop_all();
    }
}

#[allow(dead_code)]
fn _keep_shape_import(_: Shape, _: Stroke, _: Pos2) {}
