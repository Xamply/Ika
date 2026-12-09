use super::*;
use crate::profile::model::ModelParts;
use image::{Rgba, RgbaImage};

const SHELL: Color32 = Color32::from_rgb(4, 4, 22);
const CARD: Color32 = Color32::from_rgb(13, 12, 34);
const GLOW: Color32 = Color32::from_rgb(0, 245, 212);
const SLATE: Color32 = Color32::from_rgb(148, 163, 184);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::profile) enum EditorTool {
    #[default]
    Pencil,
    Eraser,
    Eyedropper,
    Bucket,
}

#[derive(Clone, Copy)]
struct FaceNet {
    label: &'static str,
    uv: [u32; 4],  // [u, v, w, h] in 64x64 units
    net: [u32; 2], // [nx, ny] in net units
}

struct PartLayout {
    net_w: u32,
    net_h: u32,
    base: [FaceNet; 6],
    overlay: [FaceNet; 6],
}

fn box_faces(u: u32, v: u32, w: u32, h: u32, d: u32) -> [FaceNet; 6] {
    [
        FaceNet { label: "Arriba", uv: [u + d, v, w, d], net: [d, 0] },
        FaceNet { label: "Izq", uv: [u, v + d, d, h], net: [0, d] },
        FaceNet { label: "Frente", uv: [u + d, v + d, w, h], net: [d, d] },
        FaceNet { label: "Der", uv: [u + d + w, v + d, d, h], net: [d + w, d] },
        FaceNet { label: "Atrás", uv: [u + 2 * d + w, v + d, w, h], net: [2 * d + w, d] },
        FaceNet { label: "Abajo", uv: [u + w + d, v, w, d], net: [d, d + h] },
    ]
}

fn part_layout(part: usize, slim: bool) -> PartLayout {
    let aw = if slim { 3 } else { 4 };
    match part {
        1 => PartLayout {
            net_w: 32,
            net_h: 24,
            base: box_faces(0, 0, 8, 8, 8),
            overlay: box_faces(32, 0, 8, 8, 8),
        },
        2 => PartLayout {
            net_w: 24,
            net_h: 20,
            base: box_faces(16, 16, 8, 12, 4),
            overlay: box_faces(16, 32, 8, 12, 4),
        },
        3 => PartLayout {
            net_w: 8 + 2 * aw,
            net_h: 20,
            base: box_faces(40, 16, aw, 12, 4),
            overlay: box_faces(40, 32, aw, 12, 4),
        },
        4 => PartLayout {
            net_w: 8 + 2 * aw,
            net_h: 20,
            base: box_faces(32, 48, aw, 12, 4),
            overlay: box_faces(48, 48, aw, 12, 4),
        },
        5 => PartLayout {
            net_w: 16,
            net_h: 20,
            base: box_faces(0, 16, 4, 12, 4),
            overlay: box_faces(0, 32, 4, 12, 4),
        },
        _ => PartLayout {
            net_w: 16,
            net_h: 20,
            base: box_faces(16, 48, 4, 12, 4),
            overlay: box_faces(0, 48, 4, 12, 4),
        },
    }
}

pub(in crate::profile) struct SkinEditorState {
    pub skin: RgbaImage,
    pub slim: bool,
    pub name: String,
    pub editing_id: Option<String>,
    pub tool: EditorTool,
    pub brush: u32,
    pub hsva: [f32; 4],
    pub color: Color32,
    pub hex_input: String,
    pub recent: Vec<Color32>,
    pub mirror_x: bool,
    pub show_grid: bool,
    pub view_part: usize, // 0: Todo, 1..=6: partes
    pub edit_overlay: bool,
    pub visibility: ModelParts,
    pub undo: Vec<RgbaImage>,
    pub redo: Vec<RgbaImage>,
    pub stroke_active: bool,
    pub last_px: Option<[i32; 2]>,
    pub tex_2d: Option<TextureHandle>,
    pub dirty_tex: bool,
    pub sv_tex: Option<TextureHandle>,
    pub sv_hue_cached: f32,
    pub hue_tex: Option<TextureHandle>,
}

impl SkinEditorState {
    pub fn open(skin: RgbaImage, slim: bool, name: String, editing_id: Option<String>) -> Self {
        let skin = normalize_square_skin(skin);
        let initial = Color32::from_rgb(0, 245, 212);
        let [h, s, v, a] = rgb_to_hsva(initial);
        Self {
            skin,
            slim,
            name,
            editing_id,
            tool: EditorTool::Pencil,
            brush: 1,
            hsva: [h, s, v, a],
            color: initial,
            hex_input: format_hex(initial),
            recent: vec![
                Color32::from_rgb(255, 255, 255),
                Color32::from_rgb(24, 24, 34),
                Color32::from_rgb(245, 194, 163),
                Color32::from_rgb(212, 146, 108),
                Color32::from_rgb(112, 70, 47),
                Color32::from_rgb(0, 245, 212),
                Color32::from_rgb(139, 92, 246),
                Color32::from_rgb(239, 68, 68),
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(34, 197, 94),
            ],
            mirror_x: false,
            show_grid: true,
            view_part: 1, // Empieza en Cabeza para edición cómoda inmediata
            edit_overlay: false,
            visibility: ModelParts::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            stroke_active: false,
            last_px: None,
            tex_2d: None,
            dirty_tex: true,
            sv_tex: None,
            sv_hue_cached: -1.0,
            hue_tex: None,
        }
    }

    pub fn tex_scale(&self) -> u32 {
        (self.skin.width() / 64).max(1)
    }

    fn set_color(&mut self, c: Color32) {
        self.color = c;
        self.hsva = rgb_to_hsva(c);
        self.hex_input = format_hex(c);
    }

    fn push_recent(&mut self, c: Color32) {
        if c.a() == 0 {
            return;
        }
        self.recent.retain(|&x| x != c);
        self.recent.insert(0, c);
        self.recent.truncate(10);
    }

    fn push_undo(&mut self) {
        self.undo.push(self.skin.clone());
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn do_undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.skin.clone());
        self.skin = prev;
        self.dirty_tex = true;
        true
    }

    pub fn do_redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.skin.clone());
        self.skin = next;
        self.dirty_tex = true;
        true
    }

    fn apply_brush_pixel(&mut self, px: i32, py: i32, rgba: [u8; 4], bounds: [u32; 4]) {
        let half = (self.brush as i32 - 1) / 2;
        let max_b = self.brush as i32;
        for dy in 0..max_b {
            for dx in 0..max_b {
                let x = px - half + dx;
                let y = py - half + dy;
                if x >= bounds[0] as i32
                    && x < (bounds[0] + bounds[2]) as i32
                    && y >= bounds[1] as i32
                    && y < (bounds[1] + bounds[3]) as i32
                {
                    self.skin.put_pixel(x as u32, y as u32, Rgba(rgba));
                    if self.mirror_x {
                        let mx = bounds[0] as i32 + (bounds[2] as i32 - 1 - (x - bounds[0] as i32));
                        if mx >= bounds[0] as i32 && mx < (bounds[0] + bounds[2]) as i32 {
                            self.skin.put_pixel(mx as u32, y as u32, Rgba(rgba));
                        }
                    }
                }
            }
        }
    }

    pub fn paint_line(
        &mut self,
        from: [i32; 2],
        to: [i32; 2],
        rgba: [u8; 4],
        bounds: [u32; 4],
    ) {
        let mut x0 = from[0];
        let mut y0 = from[1];
        let (x1, y1) = (to[0], to[1]);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.apply_brush_pixel(x0, y0, rgba, bounds);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
        self.dirty_tex = true;
    }

    pub fn flood_fill(&mut self, sx: u32, sy: u32, fill: [u8; 4], bounds: [u32; 4]) {
        let [bx, by, bw, bh] = bounds;
        if sx < bx || sx >= bx + bw || sy < by || sy >= by + bh {
            return;
        }
        let target = self.skin.get_pixel(sx, sy).0;
        if target == fill {
            return;
        }
        let mut stack = vec![(sx, sy)];
        let mut visited = vec![false; (bw * bh) as usize];
        while let Some((x, y)) = stack.pop() {
            let idx = ((y - by) * bw + (x - bx)) as usize;
            if visited[idx] {
                continue;
            }
            visited[idx] = true;
            if self.skin.get_pixel(x, y).0 != target {
                continue;
            }
            self.skin.put_pixel(x, y, Rgba(fill));
            if x > bx {
                stack.push((x - 1, y));
            }
            if x + 1 < bx + bw {
                stack.push((x + 1, y));
            }
            if y > by {
                stack.push((x, y - 1));
            }
            if y + 1 < by + bh {
                stack.push((x, y + 1));
            }
        }
        self.dirty_tex = true;
    }

    fn ensure_textures(&mut self, ctx: &egui::Context) {
        if self.dirty_tex || self.tex_2d.is_none() {
            if let Some(handle) = &mut self.tex_2d {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [self.skin.width() as usize, self.skin.height() as usize],
                    self.skin.as_raw(),
                );
                handle.set(img, egui::TextureOptions::NEAREST);
            } else {
                self.tex_2d = Some(crate::profile::load_image(
                    ctx,
                    "skin-editor-2d",
                    &self.skin,
                    egui::TextureOptions::NEAREST,
                ));
            }
            self.dirty_tex = false;
        }
        if self.hue_tex.is_none() {
            let mut img = RgbaImage::new(1, 180);
            for y in 0..180 {
                let c = hsva_to_rgba(y as f32 / 179., 1.0, 1.0, 1.0);
                img.put_pixel(0, y, Rgba(c));
            }
            self.hue_tex = Some(crate::profile::load_image(
                ctx,
                "skin-editor-hue",
                &img,
                egui::TextureOptions::LINEAR,
            ));
        }
        if self.sv_tex.is_none() || (self.sv_hue_cached - self.hsva[0]).abs() > 0.002 {
            let h = self.hsva[0];
            let mut img = RgbaImage::new(96, 96);
            for y in 0..96 {
                let v = 1.0 - y as f32 / 95.;
                for x in 0..96 {
                    let s = x as f32 / 95.;
                    img.put_pixel(x, y, Rgba(hsva_to_rgba(h, s, v, 1.0)));
                }
            }
            if let Some(handle) = &mut self.sv_tex {
                let ci = egui::ColorImage::from_rgba_unmultiplied([96, 96], img.as_raw());
                handle.set(ci, egui::TextureOptions::LINEAR);
            } else {
                self.sv_tex = Some(crate::profile::load_image(
                    ctx,
                    "skin-editor-sv",
                    &img,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.sv_hue_cached = h;
        }
    }
}

fn normalize_square_skin(skin: RgbaImage) -> RgbaImage {
    let (w, h) = skin.dimensions();
    if w == h && w >= 64 {
        return skin;
    }
    let side = w.max(64);
    let mut out = RgbaImage::new(side, side);
    for y in 0..h.min(side) {
        for x in 0..w.min(side) {
            out.put_pixel(x, y, *skin.get_pixel(x, y));
        }
    }
    // Copy mirrored legs & arms into 1.8 bottom half if upgrading from legacy 64x32.
    if h == w / 2 {
        let s = side / 64;
        for (src_u, src_v, dst_u, dst_v) in [(0, 16, 16, 48), (40, 16, 32, 48)] {
            for dy in 0..16 * s {
                for dx in 0..16 * s {
                    out.put_pixel(
                        dst_u * s + dx,
                        dst_v * s + dy,
                        *skin.get_pixel(src_u * s + dx, src_v * s + dy),
                    );
                }
            }
        }
    }
    out
}

fn hsva_to_rgba(h: f32, s: f32, v: f32, a: f32) -> [u8; 4] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn rgb_to_hsva(c: Color32) -> [f32; 4] {
    let (r, g, b, a) = (
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < 1e-5 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max < 1e-5 { 0.0 } else { d / max };
    [h, s, max, a]
}

fn format_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

fn parse_hex(s: &str, alpha: u8) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgba_unmultiplied(r, g, b, alpha))
}

#[derive(Default)]
pub(in crate::profile) struct SkinEditorActions {
    pub close: bool,
    pub back_to_profile: bool,
    pub save: bool,
    pub save_as_new: bool,
    pub switch_skin: i32,
}

pub(in crate::profile) fn skin_editor_rect(bounds: Rect) -> Rect {
    Rect::from_center_size(
        bounds.center() - vec2(0., 22.),
        vec2(
            (bounds.width() - 24.).clamp(480., 1040.),
            (bounds.height() - 130.).clamp(380., 640.),
        ),
    )
}

impl Profile {
    pub(in crate::profile) fn paint_skin_editor(
        &mut self,
        ctx: &egui::Context,
        ui: &Ui,
        window: &Window,
        border_phase: f32,
        backdrop: f32,
    ) -> SkinEditorActions {
        let Some(mut editor) = self.skin_editor.take() else {
            return SkinEditorActions::default();
        };
        editor.ensure_textures(ctx);

        let bounds = ui.max_rect();
        let area = skin_editor_rect(bounds);
        self.dialog.surface = Some(area);
        paint_modal_backdrop(ui, window, backdrop, 205.);

        let mut action = SkinEditorActions::default();
        let mut dirty = false;
        let mut invalidate_model = false;
        let mut drag_delta: Option<(Pos2, Vec2)> = None;

        // Keyboard shortcuts (Ctrl+Z, Ctrl+Y, tool keys when not typing in text input)
        if !ctx.egui_wants_keyboard_input() {
            let (undo, redo, key_tool) = ui.input(|i| {
                let undo = i.modifiers.ctrl && i.key_pressed(egui::Key::Z) && !i.modifiers.shift;
                let redo = i.modifiers.ctrl
                    && (i.key_pressed(egui::Key::Y)
                        || (i.modifiers.shift && i.key_pressed(egui::Key::Z)));
                let tool = if i.key_pressed(egui::Key::B) {
                    Some(EditorTool::Pencil)
                } else if i.key_pressed(egui::Key::E) {
                    Some(EditorTool::Eraser)
                } else if i.key_pressed(egui::Key::I) {
                    Some(EditorTool::Eyedropper)
                } else if i.key_pressed(egui::Key::G) {
                    Some(EditorTool::Bucket)
                } else {
                    None
                };
                (undo, redo, tool)
            });
            if undo && editor.do_undo() {
                invalidate_model = true;
                dirty = true;
            }
            if redo && editor.do_redo() {
                invalidate_model = true;
                dirty = true;
            }
            if let Some(tl) = key_tool {
                editor.tool = tl;
                dirty = true;
            }
        }

        let model_id = self.model.as_ref().map(|m| m.id());
        let reduced_motion = self.reduced_motion;
        let dragging_rot = self.rotation.dragging();
        let interval = Self::model_frame_interval(window);

        egui::Area::new(preferences_layer().id)
            .order(egui::Order::Foreground)
            .fixed_pos(area.min)
            .default_size(area.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(area.size());
                ui.visuals_mut().override_text_color = Some(INK);
                shadow(ui.painter(), area, 16., 19);
                dialog_frame(ui.painter(), area, 16., SHELL, 1.8, border_phase);

                let origin = area.min;
                let w = area.width();
                let h = area.height();
                let p = &ui.painter().clone();

                // Header bar: Title pill + Borderless centered skin name with skin-switch arrows + Undo/Redo + Close
                let title_r = rect(origin, 16., 14., 148., 34.);
                borderless(p, title_r, 12., rgba(0, 245, 212, 26), rgba(0, 245, 212, 95));
                label(
                    p,
                    title_r.center() - vec2(0., 0.5),
                    Align2::CENTER_CENTER,
                    &t("EDITOR DE SKINS"),
                    11.,
                    true,
                    CYAN,
                );

                let arrow_sz = 28.;
                let arrow_gap = 6.;
                let side_space = (w * 0.5 - 172.).min(w * 0.5 - 134.).max(60.);
                let name_w = (side_space * 2. - 2. * (arrow_sz + arrow_gap)).clamp(100., 170.);
                let header_cy = origin.y + 31.;
                let name_r = Rect::from_center_size(pos2(origin.x + w * 0.5, header_cy), vec2(name_w, 32.));
                let _ = edit(
                    ui,
                    rect(name_r.min, 4., 4., name_r.width() - 8., 24.),
                    "skin-editor-name-input",
                    &mut editor.name,
                    &t("Nombre de la skin"),
                    32,
                    Align::Center,
                );
                for (dir, step, id, _tip, cx) in [
                    (-1.0_f32, -1, "editor-skin-prev", "Skin anterior", name_r.left() - arrow_gap - arrow_sz * 0.5),
                    (1.0_f32, 1, "editor-skin-next", "Siguiente skin", name_r.right() + arrow_gap + arrow_sz * 0.5),
                ] {
                    let ar = Rect::from_center_size(pos2(cx, header_cy), vec2(arrow_sz, 28.));
                    let hit = click(ui, ar, id);
                    if hit.hovered() {
                        p.rect_filled(ar, 8., rgba(168, 85, 247, 50));
                    }
                    chevron(p, ar.center(), dir, 8., if hit.hovered() { GLOW } else { INK });
                    if hit.clicked() {
                        action.switch_skin = step;
                    }
                }

                // Icon-only Undo / Redo buttons
                let undo_r = rect(origin, w - 126., 15., 32., 32.);
                let redo_r = rect(origin, w - 88., 15., 32., 32.);
                let undo_hit = click(ui, undo_r, "editor-undo");
                let redo_hit = click(ui, redo_r, "editor-redo");
                for (is_undo, r, hit, enabled) in [
                    (true, undo_r, undo_hit, !editor.undo.is_empty()),
                    (false, redo_r, redo_hit, !editor.redo.is_empty()),
                ] {
                    borderless(
                        p,
                        r,
                        8.,
                        if enabled && hit.hovered() { rgba(168, 85, 247, 50) } else { FIELD },
                        if enabled && hit.hovered() { GLOW } else { FIELD_EDGE },
                    );
                    let fg = if enabled { INK } else { SLATE };
                    paint_undo_redo_icon(p, r.center(), 15., fg, is_undo);
                    if enabled && hit.clicked() {
                        if is_undo {
                            if editor.do_undo() {
                                invalidate_model = true;
                            }
                        } else if editor.do_redo() {
                            invalidate_model = true;
                        }
                        dirty = true;
                    }
                }

                if settings_close_btn(ui, rect(origin, w - 50., 13., 32., 32.)) {
                    action.close = true;
                }

                let top_y = origin.y + 58.;

                // 3-Pane Body: [Left Icon Tools + Color] | [CENTER PROTAGONIST: 3D MODEL] | [Right 2D Precision Canvas]
                let body_top = top_y + 10.;
                let footer_line_y = origin.y + h - 58.;
                let body_bot = footer_line_y - 8.;
                let tools_w = 198.;
                let inner_w = (w - 32. - tools_w - 20.).max(320.);
                let model_w = (inner_w * 0.54).clamp(240., 460.);

                let tools_r = Rect::from_min_max(pos2(origin.x + 16., body_top), pos2(origin.x + 16. + tools_w, body_bot));
                let preview_r = Rect::from_min_max(pos2(tools_r.right() + 10., body_top), pos2(tools_r.right() + 10. + model_w, body_bot));
                let canvas_pane = Rect::from_min_max(pos2(preview_r.right() + 10., body_top), pos2(origin.x + w - 16., body_bot));

                borderless(p, tools_r, 12., CARD, rgba(168, 85, 247, 45));
                borderless(p, preview_r, 14., rgba(14, 10, 36, 220), rgba(168, 85, 247, 88));
                borderless(p, canvas_pane, 12., CARD, rgba(168, 85, 247, 45));

                // --- LEFT PANE: Icon-only Tools + Brush/Options Icons + HSV Color Picker ---
                let tx = tools_r.left() + 10.;
                let mut ty = tools_r.top() + 10.;
                let tw = tools_r.width() - 20.;

                let tbtn = (tw - 18.) / 4.;
                for (i, (tl, _tip)) in [
                    (EditorTool::Pencil, "Lápiz (B)"),
                    (EditorTool::Eraser, "Borrador (E)"),
                    (EditorTool::Bucket, "Relleno (G)"),
                    (EditorTool::Eyedropper, "Cuentagotas (I)"),
                ]
                .into_iter()
                .enumerate()
                {
                    let br = Rect::from_min_size(pos2(tx + i as f32 * (tbtn + 6.), ty), vec2(tbtn, 36.));
                    let active = editor.tool == tl;
                    let r = click(ui, br, ("editor-tool", i));
                    borderless(
                        p,
                        br,
                        9.,
                        if active { GLOW } else if r.hovered() { rgba(168, 85, 247, 50) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    let fg = if active { SHELL } else { INK };
                    paint_tool_icon(p, br.center(), 17., fg, tl);
                    if r.clicked() {
                        editor.tool = tl;
                        dirty = true;
                    }
                }
                ty += 44.;

                let mbtn = (tw - 16.) / 5.;
                for (i, sz) in [1_u32, 2, 3].into_iter().enumerate() {
                    let br = Rect::from_min_size(pos2(tx + i as f32 * (mbtn + 4.), ty), vec2(mbtn, 30.));
                    let active = editor.brush == sz;
                    let r = click(ui, br, ("editor-brush", sz));
                    borderless(
                        p,
                        br,
                        7.,
                        if active { rgba(0, 245, 212, 42) } else if r.hovered() { rgba(168, 85, 247, 36) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    let dot_r = match sz { 1 => 2.4, 2 => 4.2, _ => 6.2 };
                    p.circle_filled(br.center(), dot_r, if active { GLOW } else { INK });
                    if r.clicked() {
                        editor.brush = sz;
                        dirty = true;
                    }
                }
                {
                    let br = Rect::from_min_size(pos2(tx + 3. * (mbtn + 4.), ty), vec2(mbtn, 30.));
                    let flag = editor.mirror_x;
                    let r = click(ui, br, "editor-mirror-x");
                    borderless(
                        p,
                        br,
                        7.,
                        if flag { rgba(0, 245, 212, 38) } else if r.hovered() { rgba(168, 85, 247, 36) } else { FIELD },
                        if flag { GLOW } else { FIELD_EDGE },
                    );
                    paint_mirror_icon(p, br.center(), 14., if flag { GLOW } else { INK });
                    if r.clicked() {
                        editor.mirror_x = !editor.mirror_x;
                        dirty = true;
                    }
                }
                {
                    let br = Rect::from_min_size(pos2(tx + 4. * (mbtn + 4.), ty), vec2(mbtn, 30.));
                    let flag = editor.show_grid;
                    let r = click(ui, br, "editor-grid");
                    borderless(
                        p,
                        br,
                        7.,
                        if flag { rgba(0, 245, 212, 38) } else if r.hovered() { rgba(168, 85, 247, 36) } else { FIELD },
                        if flag { GLOW } else { FIELD_EDGE },
                    );
                    paint_grid_icon(p, br.center(), 13., if flag { GLOW } else { INK });
                    if r.clicked() {
                        editor.show_grid = !editor.show_grid;
                        dirty = true;
                    }
                }
                ty += 40.;

                ty += 4.;

                let sv_size = (tw - 28.)
                    .min((tools_r.bottom() - ty - 110.).max(68.))
                    .min(144.);
                let sv_r = Rect::from_min_size(pos2(tx, ty), vec2(sv_size, sv_size));
                let hue_r = Rect::from_min_size(pos2(sv_r.right() + 8., ty), vec2(20., sv_size));
                if let Some(sv_tex) = &editor.sv_tex {
                    p.image(sv_tex.id(), sv_r, FULL_UV, Color32::WHITE);
                }
                borderless(p, sv_r, 4., Color32::TRANSPARENT, FIELD_EDGE);
                let sv_drag = ui.interact(sv_r, ui.id().with("editor-sv-pick"), Sense::click_and_drag());
                if sv_drag.dragged() || sv_drag.clicked() {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let s = ((pos.x - sv_r.left()) / sv_r.width()).clamp(0., 1.);
                        let v = (1.0 - (pos.y - sv_r.top()) / sv_r.height()).clamp(0., 1.);
                        editor.hsva[1] = s;
                        editor.hsva[2] = v;
                        let [r, g, b, a] = hsva_to_rgba(editor.hsva[0], s, v, editor.hsva[3]);
                        editor.color = Color32::from_rgba_unmultiplied(r, g, b, a);
                        editor.hex_input = format_hex(editor.color);
                        dirty = true;
                    }
                }
                let sv_pt = pos2(
                    sv_r.left() + editor.hsva[1] * sv_r.width(),
                    sv_r.top() + (1.0 - editor.hsva[2]) * sv_r.height(),
                );
                p.circle_stroke(sv_pt, 5., Stroke::new(1.5, Color32::WHITE));
                p.circle_stroke(sv_pt, 6., Stroke::new(1., Color32::BLACK));

                if let Some(hue_tex) = &editor.hue_tex {
                    p.image(hue_tex.id(), hue_r, FULL_UV, Color32::WHITE);
                }
                borderless(p, hue_r, 4., Color32::TRANSPARENT, FIELD_EDGE);
                let hue_drag = ui.interact(hue_r, ui.id().with("editor-hue-pick"), Sense::click_and_drag());
                if hue_drag.dragged() || hue_drag.clicked() {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let h_val = ((pos.y - hue_r.top()) / hue_r.height()).clamp(0., 1.);
                        editor.hsva[0] = h_val;
                        let [r, g, b, a] = hsva_to_rgba(h_val, editor.hsva[1], editor.hsva[2], editor.hsva[3]);
                        editor.color = Color32::from_rgba_unmultiplied(r, g, b, a);
                        editor.hex_input = format_hex(editor.color);
                        dirty = true;
                    }
                }
                let hy = hue_r.top() + editor.hsva[0] * hue_r.height();
                p.line_segment(
                    [pos2(hue_r.left() - 2., hy), pos2(hue_r.right() + 2., hy)],
                    Stroke::new(2., Color32::WHITE),
                );
                ty += sv_size + 10.;

                let swatch_r = Rect::from_min_size(pos2(tx, ty), vec2(26., 26.));
                p.rect_filled(swatch_r, 6., editor.color);
                borderless(p, swatch_r, 6., Color32::TRANSPARENT, Color32::WHITE);
                let hex_r = Rect::from_min_size(pos2(swatch_r.right() + 8., ty), vec2(tw - 34., 26.));
                borderless(p, hex_r, 6., FIELD, FIELD_EDGE);
                let hex_ed = edit(
                    ui,
                    rect(hex_r.min, 8., 2., hex_r.width() - 16., 22.),
                    "skin-editor-hex",
                    &mut editor.hex_input,
                    "#00F5D4",
                    7,
                    Align::Min,
                );
                if hex_ed.changed()
                    && let Some(c) = parse_hex(&editor.hex_input, (editor.hsva[3] * 255.0).round() as u8)
                {
                    editor.color = c;
                    editor.hsva = rgb_to_hsva(c);
                    dirty = true;
                }
                ty += 34.;

                let sw_size = ((tw - 16.) / 5.).min(28.);
                for (i, &c) in editor.recent.clone().iter().take(10).enumerate() {
                    let sr = Rect::from_min_size(
                        pos2(tx + (i % 5) as f32 * (sw_size + 4.), ty + (i / 5) as f32 * (sw_size + 4.)),
                        vec2(sw_size, sw_size),
                    );
                    p.rect_filled(sr, 5., c);
                    borderless(
                        p,
                        sr,
                        5.,
                        Color32::TRANSPARENT,
                        if editor.color == c { Color32::WHITE } else { rgba(255, 255, 255, 40) },
                    );
                    if click(ui, sr, ("editor-swatch", i)).clicked() {
                        editor.set_color(c);
                        dirty = true;
                    }
                }

                // --- CENTER PROTAGONIST PANE: Large Live 3D Model Stage + Bottom Icon Dock ---
                let dock_h = 46.;
                let p_stage = Rect::from_min_max(
                    preview_r.min + vec2(6., 8.),
                    pos2(preview_r.right() - 6., preview_r.bottom() - dock_h - 8.),
                );

                let pivot = pos2(p_stage.center().x, p_stage.top() + p_stage.height() * 0.30);
                self.rotation.set_head_pivot(pivot);
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    self.rotation.aim_head(pos, interval, Instant::now());
                    if p_stage.contains(pos) {
                        let wheel = ui.input(|i| {
                            i.events
                                .iter()
                                .map(|ev| match ev {
                                    egui::Event::MouseWheel { unit, delta, .. } => match unit {
                                        egui::MouseWheelUnit::Line => delta.y,
                                        egui::MouseWheelUnit::Page => delta.y * 4.0,
                                        egui::MouseWheelUnit::Point => delta.y / 40.0,
                                    },
                                    _ => 0.0,
                                })
                                .sum::<f32>()
                        });
                        if wheel != 0.0 {
                            self.rotation.zoom_by(wheel, interval, reduced_motion, Instant::now());
                        }
                    }
                }
                let p_drag = ui.interact(p_stage, ui.id().with("editor-model-drag"), Sense::drag());
                if p_drag.dragged() {
                    if !dragging_rot
                        && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                    {
                        drag_delta = Some((pos, p_drag.drag_delta()));
                    }
                } else {
                    self.rotation.end();
                }

                if let Some(tid) = model_id {
                    let side = p_stage.width().min(p_stage.height()) * 1.18;
                    let box_ = Rect::from_center_size(p_stage.center(), Vec2::splat(side));
                    p.with_clip_rect(p_stage).image(tid, box_, FULL_UV, Color32::WHITE);
                }

                let icon_sz = 32.;
                let gap = 5.;
                let total_dock_w: f32 = 2. * icon_sz + gap + 12. + 5. * icon_sz + 4. * gap + 16.;
                let dock_r = Rect::from_center_size(
                    pos2(preview_r.center().x, preview_r.bottom() - dock_h * 0.5 - 4.),
                    vec2(total_dock_w.min(preview_r.width() - 16.), 40.),
                );
                borderless(p, dock_r, 12., rgba(18, 14, 42, 236), rgba(168, 85, 247, 72));

                let mut dx = dock_r.left() + 8.;
                let dy = dock_r.center().y - icon_sz * 0.5;
                for (is_slim, _tip) in [(false, "Modelo Clásico (Steve)"), (true, "Modelo Delgado (Alex)")] {
                    let br = Rect::from_min_size(pos2(dx, dy), vec2(icon_sz, icon_sz));
                    let active = editor.slim == is_slim;
                    let r = click(ui, br, ("editor-model-slim", is_slim));
                    borderless(
                        p,
                        br,
                        8.,
                        if active { GLOW } else if r.hovered() { rgba(168, 85, 247, 45) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    paint_body_silhouette_icon(p, br.center(), 18., if active { SHELL } else { INK }, is_slim);
                    if r.clicked() {
                        editor.slim = is_slim;
                        invalidate_model = true;
                        dirty = true;
                    }
                    dx += icon_sz + gap;
                }
                dx += 10.;

                let mut vis_changed = false;
                for (idx, (_tip, flag)) in [
                    ("Capa externa (Sombrero/Ropa)", &mut editor.visibility.outer),
                    ("Mostrar/Ocultar Cabeza", &mut editor.visibility.head),
                    ("Mostrar/Ocultar Torso", &mut editor.visibility.body),
                    ("Mostrar/Ocultar Brazos", &mut editor.visibility.arms),
                    ("Mostrar/Ocultar Piernas", &mut editor.visibility.legs),
                ]
                .into_iter()
                .enumerate()
                {
                    let br = Rect::from_min_size(pos2(dx, dy), vec2(icon_sz, icon_sz));
                    let r = click(ui, br, ("editor-vis", idx));
                    borderless(
                        p,
                        br,
                        8.,
                        if *flag { rgba(0, 245, 212, 34) } else if r.hovered() { rgba(168, 85, 247, 36) } else { FIELD },
                        if *flag { GLOW } else { FIELD_EDGE },
                    );
                    let fg = if *flag { GLOW } else { SLATE };
                    if idx == 0 {
                        paint_layers_icon(p, br.center(), 15., fg, true);
                    } else {
                        paint_part_vis_icon(p, br.center(), 17., fg, idx);
                    }
                    if r.clicked() {
                        *flag = !*flag;
                        vis_changed = true;
                    }
                    dx += icon_sz + gap;
                }
                if vis_changed {
                    invalidate_model = true;
                    dirty = true;
                }

                // --- RIGHT PANE: Icon-only Part/Layer Selector + Precision 2D Pixel Canvas ---
                let cy = canvas_pane.top() + 10.;
                let pbtn = 28.;
                let mut cx = canvas_pane.left() + 10.;
                for (idx, _tip) in [
                    (0, "Todo el mapa UV"),
                    (1, "Cabeza"),
                    (2, "Torso"),
                    (3, "Brazo derecho"),
                    (4, "Brazo izquierdo"),
                    (5, "Pierna derecha"),
                    (6, "Pierna izquierda"),
                ] {
                    let br = Rect::from_min_size(pos2(cx, cy), vec2(pbtn, pbtn));
                    let active = editor.view_part == idx;
                    let r = click(ui, br, ("editor-part-tab", idx));
                    borderless(
                        p,
                        br,
                        7.,
                        if active { GLOW } else if r.hovered() { rgba(168, 85, 247, 45) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    let fg = if active { SHELL } else { INK };
                    paint_uv_part_icon(p, br.center(), 16., fg, idx);
                    if r.clicked() {
                        editor.view_part = idx;
                        dirty = true;
                    }
                    cx += pbtn + 4.;
                }
                if editor.view_part != 0 {
                    let lay_r = Rect::from_min_size(pos2(canvas_pane.right() - 38., cy), vec2(28., pbtn));
                    let active = editor.edit_overlay;
                    let _tip = if active { "Editando: Capa externa (clic para Base)" } else { "Editando: Capa base (clic para Externa)" };
                    let r = click(ui, lay_r, "editor-layer-toggle");
                    borderless(
                        p,
                        lay_r,
                        7.,
                        if active { rgba(168, 85, 247, 100) } else if r.hovered() { rgba(168, 85, 247, 40) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    paint_layers_icon(p, lay_r.center(), 15., if active { GLOW } else { INK }, active);
                    if r.clicked() {
                        editor.edit_overlay = !editor.edit_overlay;
                        dirty = true;
                    }
                }

                let stage = Rect::from_min_max(
                    pos2(canvas_pane.left() + 10., cy + pbtn + 10.),
                    pos2(canvas_pane.right() - 10., canvas_pane.bottom() - 10.),
                );
                let scale = editor.tex_scale();
                let tex_id = editor.tex_2d.as_ref().unwrap().id();
                let skin_size_f = editor.skin.width() as f32;

                let mut hovered_cell: Option<([i32; 2], [u32; 4], Pos2, f32)> = None;

                if editor.view_part == 0 {
                    let cell = (stage.width().min(stage.height()) / skin_size_f).max(2.0);
                    let draw_side = cell * skin_size_f;
                    let img_r = Rect::from_center_size(stage.center(), Vec2::splat(draw_side));
                    paint_checkerboard(p, img_r, 8.);
                    p.image(tex_id, img_r, FULL_UV, Color32::WHITE);
                    if editor.show_grid && cell >= 4.0 {
                        let grid_c = rgba(255, 255, 255, 22);
                        for i in 0..=editor.skin.width() {
                            let gx = img_r.left() + i as f32 * cell;
                            p.line_segment([pos2(gx, img_r.top()), pos2(gx, img_r.bottom())], Stroke::new(0.5, grid_c));
                        }
                        for j in 0..=editor.skin.height() {
                            let gy = img_r.top() + j as f32 * cell;
                            p.line_segment([pos2(img_r.left(), gy), pos2(img_r.right(), gy)], Stroke::new(0.5, grid_c));
                        }
                    }
                    borderless(p, img_r, 2., Color32::TRANSPARENT, FIELD_EDGE);
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                        && img_r.contains(pos)
                    {
                        let px = ((pos.x - img_r.left()) / cell).floor() as i32;
                        let py = ((pos.y - img_r.top()) / cell).floor() as i32;
                        hovered_cell = Some((
                            [px, py],
                            [0, 0, editor.skin.width(), editor.skin.height()],
                            img_r.min,
                            cell,
                        ));
                    }
                } else {
                    let lay = part_layout(editor.view_part, editor.slim);
                    let faces = if editor.edit_overlay { lay.overlay } else { lay.base };
                    let unit = ((stage.width() / lay.net_w as f32)
                        .min((stage.height() - 16.) / lay.net_h as f32)
                        / scale as f32)
                        .max(2.0);
                    let cell = unit;
                    let net_px_w = lay.net_w as f32 * scale as f32 * cell;
                    let net_px_h = lay.net_h as f32 * scale as f32 * cell;
                    let net_origin = pos2(
                        stage.center().x - net_px_w * 0.5,
                        stage.center().y - net_px_h * 0.5 + 6.,
                    );

                    for face in faces {
                        let fr = Rect::from_min_size(
                            net_origin + vec2(face.net[0] as f32, face.net[1] as f32) * scale as f32 * cell,
                            vec2(face.uv[2] as f32, face.uv[3] as f32) * scale as f32 * cell,
                        );
                        paint_checkerboard(p, fr, 8.);
                        let uv_rect = Rect::from_min_max(
                            pos2(face.uv[0] as f32 * scale as f32 / skin_size_f, face.uv[1] as f32 * scale as f32 / skin_size_f),
                            pos2((face.uv[0] + face.uv[2]) as f32 * scale as f32 / skin_size_f, (face.uv[1] + face.uv[3]) as f32 * scale as f32 / skin_size_f),
                        );
                        p.image(tex_id, fr, uv_rect, Color32::WHITE);
                        if editor.show_grid && cell >= 4.0 {
                            let grid_c = rgba(255, 255, 255, 26);
                            for i in 0..=(face.uv[2] * scale) {
                                let gx = fr.left() + i as f32 * cell;
                                p.line_segment([pos2(gx, fr.top()), pos2(gx, fr.bottom())], Stroke::new(0.5, grid_c));
                            }
                            for j in 0..=(face.uv[3] * scale) {
                                let gy = fr.top() + j as f32 * cell;
                                p.line_segment([pos2(fr.left(), gy), pos2(fr.right(), gy)], Stroke::new(0.5, grid_c));
                            }
                        }
                        borderless(p, fr, 0., Color32::TRANSPARENT, FIELD_EDGE);
                        label(p, pos2(fr.center().x, fr.top() - 7.), Align2::CENTER_CENTER, face.label, 8.5, true, SLATE);

                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                            && fr.contains(pos)
                        {
                            let lx = ((pos.x - fr.left()) / cell).floor() as i32;
                            let ly = ((pos.y - fr.top()) / cell).floor() as i32;
                            let bounds = [
                                face.uv[0] * scale,
                                face.uv[1] * scale,
                                face.uv[2] * scale,
                                face.uv[3] * scale,
                            ];
                            hovered_cell = Some((
                                [bounds[0] as i32 + lx, bounds[1] as i32 + ly],
                                bounds,
                                fr.min - vec2(bounds[0] as f32, bounds[1] as f32) * cell,
                                cell,
                            ));
                        }
                    }
                }

                let canvas_resp = ui.interact(stage, ui.id().with("skin-editor-canvas-hit"), Sense::click_and_drag());
                let (down, right_click, released) = ui.input(|i| {
                    (
                        i.pointer.primary_down(),
                        i.pointer.secondary_clicked(),
                        i.pointer.primary_released(),
                    )
                });
                if released {
                    editor.stroke_active = false;
                    editor.last_px = None;
                }
                if let Some(([px, py], bounds_px, origin_px, cell)) = hovered_cell {
                    let hr = Rect::from_min_size(
                        origin_px + vec2(px as f32 * cell, py as f32 * cell),
                        Vec2::splat(cell),
                    );
                    p.rect_stroke(hr, 0., Stroke::new(1.5, GLOW), StrokeKind::Outside);
                    if editor.mirror_x {
                        let mx = bounds_px[0] as i32 + (bounds_px[2] as i32 - 1 - (px - bounds_px[0] as i32));
                        let mr = Rect::from_min_size(
                            origin_px + vec2(mx as f32 * cell, py as f32 * cell),
                            Vec2::splat(cell),
                        );
                        p.rect_stroke(mr, 0., Stroke::new(1.0, rgba(0, 245, 212, 140)), StrokeKind::Outside);
                    }
                    if right_click && px >= 0 && py >= 0 {
                        let sampled = editor.skin.get_pixel(px as u32, py as u32).0;
                        if sampled[3] > 0 {
                            editor.set_color(Color32::from_rgba_unmultiplied(
                                sampled[0], sampled[1], sampled[2], sampled[3],
                            ));
                            dirty = true;
                        }
                    } else if down && (canvas_resp.hovered() || canvas_resp.dragged() || canvas_resp.clicked()) {
                        match editor.tool {
                            EditorTool::Eyedropper => {
                                if px >= 0 && py >= 0 {
                                    let sampled = editor.skin.get_pixel(px as u32, py as u32).0;
                                    editor.set_color(Color32::from_rgba_unmultiplied(
                                        sampled[0], sampled[1], sampled[2], sampled[3].max(255),
                                    ));
                                    dirty = true;
                                }
                            }
                            EditorTool::Bucket => {
                                if !editor.stroke_active && px >= 0 && py >= 0 {
                                    editor.push_undo();
                                    editor.stroke_active = true;
                                    let rgba_col = [editor.color.r(), editor.color.g(), editor.color.b(), editor.color.a()];
                                    editor.push_recent(editor.color);
                                    editor.flood_fill(px as u32, py as u32, rgba_col, bounds_px);
                                    invalidate_model = true;
                                    dirty = true;
                                }
                            }
                            EditorTool::Pencil | EditorTool::Eraser => {
                                if !editor.stroke_active {
                                    editor.push_undo();
                                    editor.stroke_active = true;
                                }
                                let rgba_col = if editor.tool == EditorTool::Eraser {
                                    [0, 0, 0, 0]
                                } else {
                                    [editor.color.r(), editor.color.g(), editor.color.b(), editor.color.a()]
                                };
                                let prev = editor.last_px.unwrap_or([px, py]);
                                if editor.tool == EditorTool::Pencil { editor.push_recent(editor.color); }
                                editor.paint_line(prev, [px, py], rgba_col, bounds_px);
                                editor.last_px = Some([px, py]);
                                invalidate_model = true;
                                dirty = true;
                            }
                        }
                    }
                }

                // --- BOTTOM FOOTER BAR ---
                let footer_btn_y = h - 48.;
                if editor.editing_id.is_some() {
                    if button(ui, rect(origin, w - 148., footer_btn_y, 132., 34.), "Guardar", true) {
                        action.save = true;
                    }
                } else if button(ui, rect(origin, w - 164., footer_btn_y, 148., 34.), "Guardar skin", true) {
                    action.save_as_new = true;
                }
            });

        self.skin_editor = Some(editor);
        if let Some((pos, d)) = drag_delta {
            self.start_model_drag(window, pos, d);
        }
        if invalidate_model {
            self.model = None;
            dirty = true;
        }
        if dirty {
            self.dirty = true;
        }
        action
    }
}


fn paint_undo_redo_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, is_undo: bool) {
    let dir = if is_undo { -1.0_f32 } else { 1.0_f32 };
    let r = sz * 0.34;
    let st = Stroke::new(1.7, col);
    let mut pts = Vec::with_capacity(11);
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        let ang = if is_undo {
            -std::f32::consts::FRAC_PI_2 * 1.15 + t * std::f32::consts::PI * 1.15
        } else {
            -std::f32::consts::FRAC_PI_2 * 0.85 - t * std::f32::consts::PI * 1.15
        };
        pts.push(pos2(c.x + ang.cos() * r, c.y + 1.0 + ang.sin() * r));
    }
    p.add(egui::Shape::line(pts, st));
    let tip = pos2(c.x + dir * r * 0.72, c.y - r * 0.58);
    p.line_segment([tip, tip + vec2(-dir * 4.2, -0.8)], st);
    p.line_segment([tip, tip + vec2(-dir * 0.6, 4.2)], st);
}

fn paint_tool_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, tool: EditorTool) {
    let s = sz / 24.0;
    let pt = |x: f32, y: f32| pos2(c.x + (x - 12.0) * s, c.y + (y - 12.0) * s);
    let st = Stroke::new(1.7, col);
    match tool {
        EditorTool::Pencil => {
            p.add(egui::Shape::closed_line(
                vec![pt(4.0, 20.0), pt(5.5, 14.5), pt(16.0, 4.0), pt(20.0, 8.0), pt(9.5, 18.5)],
                st,
            ));
            p.line_segment([pt(13.5, 6.5), pt(17.5, 10.5)], st);
        }
        EditorTool::Eraser => {
            p.add(egui::Shape::closed_line(
                vec![pt(3.5, 15.0), pt(13.5, 5.0), pt(20.5, 12.0), pt(13.0, 19.5), pt(8.0, 19.5)],
                st,
            ));
            p.line_segment([pt(9.5, 9.0), pt(16.5, 16.0)], st);
            p.line_segment([pt(7.5, 19.5), pt(20.5, 19.5)], st);
        }
        EditorTool::Bucket => {
            p.add(egui::Shape::closed_line(
                vec![pt(4.5, 12.0), pt(11.5, 5.0), pt(18.0, 11.5), pt(11.0, 18.5)],
                st,
            ));
            p.line_segment([pt(7.5, 4.0), pt(12.5, 9.0)], st);
            p.circle_filled(pt(19.5, 16.5), 2.2 * s, col);
        }
        EditorTool::Eyedropper => {
            p.line_segment([pt(4.5, 19.5), pt(13.5, 10.5)], st);
            p.line_segment([pt(6.5, 17.5), pt(9.5, 20.5)], st);
            p.add(egui::Shape::closed_line(
                vec![pt(11.5, 8.5), pt(15.5, 12.5), pt(19.5, 8.5), pt(15.5, 4.5)],
                st,
            ));
            p.line_segment([pt(10.0, 7.0), pt(17.0, 14.0)], st);
        }
    }
}

fn paint_mirror_icon(p: &Painter, c: Pos2, sz: f32, col: Color32) {
    let s = sz * 0.5;
    p.line_segment([pos2(c.x, c.y - s), pos2(c.x, c.y + s)], Stroke::new(1.4, col));
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c.x - 2.2, c.y - s * 0.72), pos2(c.x - 2.2, c.y + s * 0.72), pos2(c.x - s, c.y + s * 0.72)],
        col,
        Stroke::NONE,
    ));
    p.add(egui::Shape::closed_line(
        vec![pos2(c.x + 2.2, c.y - s * 0.72), pos2(c.x + 2.2, c.y + s * 0.72), pos2(c.x + s, c.y + s * 0.72)],
        Stroke::new(1.3, col),
    ));
}

fn paint_grid_icon(p: &Painter, c: Pos2, sz: f32, col: Color32) {
    let r = Rect::from_center_size(c, Vec2::splat(sz));
    let st = Stroke::new(1.25, col);
    p.rect_stroke(r, 1.5, st, StrokeKind::Inside);
    let step = sz / 3.0;
    for i in 1..3 {
        let d = step * i as f32;
        p.line_segment([pos2(r.left() + d, r.top()), pos2(r.left() + d, r.bottom())], st);
        p.line_segment([pos2(r.left(), r.top() + d), pos2(r.right(), r.top() + d)], st);
    }
}

fn paint_layers_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, outer_on: bool) {
    let s = sz * 0.48;
    let st = Stroke::new(1.4, col);
    let top = vec![
        pos2(c.x, c.y - s),
        pos2(c.x + s, c.y - s * 0.25),
        pos2(c.x, c.y + s * 0.35),
        pos2(c.x - s, c.y - s * 0.25),
    ];
    if outer_on {
        p.add(egui::Shape::convex_polygon(top.clone(), rgba(col.r(), col.g(), col.b(), 85), st));
    } else {
        p.add(egui::Shape::closed_line(top, st));
    }
    p.add(egui::Shape::line(
        vec![pos2(c.x - s, c.y + s * 0.35), pos2(c.x, c.y + s * 0.95), pos2(c.x + s, c.y + s * 0.35)],
        st,
    ));
}

fn paint_body_silhouette_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, slim: bool) {
    let s = sz / 18.0;
    let arm_w = if slim { 2.4 } else { 3.5 };
    let head = Rect::from_center_size(pos2(c.x, c.y - 5.5 * s), vec2(5.2 * s, 5.2 * s));
    let torso = Rect::from_center_size(pos2(c.x, c.y + 0.3 * s), vec2(5.6 * s, 6.2 * s));
    let l_arm = Rect::from_min_size(pos2(torso.left() - arm_w * s - 0.7 * s, torso.top()), vec2(arm_w * s, 6.0 * s));
    let r_arm = Rect::from_min_size(pos2(torso.right() + 0.7 * s, torso.top()), vec2(arm_w * s, 6.0 * s));
    let l_leg = Rect::from_min_size(pos2(torso.left(), torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    let r_leg = Rect::from_min_size(pos2(torso.right() - 2.5 * s, torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    for r in [head, torso, l_arm, r_arm, l_leg, r_leg] {
        p.rect_filled(r, 1.0, col);
    }
}

fn paint_part_vis_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, idx: usize) {
    let s = sz / 18.0;
    let dim = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 55);
    let head = Rect::from_center_size(pos2(c.x, c.y - 5.5 * s), vec2(5.2 * s, 5.2 * s));
    let torso = Rect::from_center_size(pos2(c.x, c.y + 0.3 * s), vec2(5.6 * s, 6.2 * s));
    let l_arm = Rect::from_min_size(pos2(torso.left() - 3.6 * s, torso.top()), vec2(3.0 * s, 6.0 * s));
    let r_arm = Rect::from_min_size(pos2(torso.right() + 0.6 * s, torso.top()), vec2(3.0 * s, 6.0 * s));
    let l_leg = Rect::from_min_size(pos2(torso.left(), torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    let r_leg = Rect::from_min_size(pos2(torso.right() - 2.5 * s, torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    p.rect_filled(head, 1.0, if idx == 1 { col } else { dim });
    p.rect_filled(torso, 1.0, if idx == 2 { col } else { dim });
    p.rect_filled(l_arm, 1.0, if idx == 3 { col } else { dim });
    p.rect_filled(r_arm, 1.0, if idx == 3 { col } else { dim });
    p.rect_filled(l_leg, 1.0, if idx == 4 { col } else { dim });
    p.rect_filled(r_leg, 1.0, if idx == 4 { col } else { dim });
}

fn paint_uv_part_icon(p: &Painter, c: Pos2, sz: f32, col: Color32, idx: usize) {
    if idx == 0 {
        paint_grid_icon(p, c, sz * 0.82, col);
        return;
    }
    let s = sz / 18.0;
    let dim = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 58);
    let head = Rect::from_center_size(pos2(c.x, c.y - 5.5 * s), vec2(5.2 * s, 5.2 * s));
    let torso = Rect::from_center_size(pos2(c.x, c.y + 0.3 * s), vec2(5.6 * s, 6.2 * s));
    let r_arm = Rect::from_min_size(pos2(torso.left() - 3.6 * s, torso.top()), vec2(3.0 * s, 6.0 * s));
    let l_arm = Rect::from_min_size(pos2(torso.right() + 0.6 * s, torso.top()), vec2(3.0 * s, 6.0 * s));
    let r_leg = Rect::from_min_size(pos2(torso.left(), torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    let l_leg = Rect::from_min_size(pos2(torso.right() - 2.5 * s, torso.bottom() + 0.7 * s), vec2(2.5 * s, 5.4 * s));
    p.rect_filled(head, 1.0, if idx == 1 { col } else { dim });
    p.rect_filled(torso, 1.0, if idx == 2 { col } else { dim });
    p.rect_filled(r_arm, 1.0, if idx == 3 { col } else { dim });
    p.rect_filled(l_arm, 1.0, if idx == 4 { col } else { dim });
    p.rect_filled(r_leg, 1.0, if idx == 5 { col } else { dim });
    p.rect_filled(l_leg, 1.0, if idx == 6 { col } else { dim });
}

fn paint_checkerboard(p: &Painter, area: Rect, cell: f32) {
    let cp = p.with_clip_rect(area);
    cp.rect_filled(area, 0., Color32::from_rgb(20, 18, 42));
    let dark = Color32::from_rgb(30, 28, 56);
    let cols = (area.width() / cell).ceil() as i32;
    let rows = (area.height() / cell).ceil() as i32;
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 1 {
                let r = Rect::from_min_size(
                    area.min + vec2(x as f32 * cell, y as f32 * cell),
                    Vec2::splat(cell),
                );
                cp.rect_filled(r, 0., dark);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_painting_mirror_and_undo_redo_work() {
        let mut img = RgbaImage::new(64, 32);
        img.put_pixel(1, 2, Rgba([255, 0, 0, 255]));
        let mut st = SkinEditorState::open(img, false, "Test".into(), None);
        assert_eq!(st.skin.dimensions(), (64, 64));
        st.mirror_x = true;
        st.push_undo();
        let bounds = [8, 8, 8, 8];
        st.paint_line([9, 10], [9, 10], [0, 255, 0, 255], bounds);
        assert_eq!(st.skin.get_pixel(9, 10).0, [0, 255, 0, 255]);
        assert_eq!(st.skin.get_pixel(14, 10).0, [0, 255, 0, 255]);
        assert!(st.do_undo());
        assert_eq!(st.skin.get_pixel(9, 10).0, [0, 0, 0, 0]);
        assert!(st.do_redo());
        assert_eq!(st.skin.get_pixel(14, 10).0, [0, 255, 0, 255]);
    }
}

/// This window draws its panels, cards, fields and chips without the thin border: only the
/// fill. Frames with no fill (the colour picker, the pixel canvas) keep their edge.
fn borderless(p: &Painter, rect: Rect, radius: f32, fill: Color32, border: Color32) {
    if fill.a() == 0 {
        outline(p, rect, radius, fill, border);
    } else {
        p.rect_filled(rect, radius, fill);
    }
}
