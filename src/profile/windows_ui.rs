//! Native versions of the WebView2 settings hub and friends dialog.
use super::*;
#[path = "skin_menu.rs"]
mod skin_menu;
#[path = "capes_ui.rs"]
mod capes_ui;
#[path = "skin_editor_ui.rs"]
mod skin_editor_ui;
#[path = "groups_ui.rs"]
mod groups_ui;
use egui::{
    Align, Align2, FontFamily, FontId, Mesh, Painter, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder,
};
pub(super) use capes_ui::{CapesActions, CapesState};
pub(super) use groups_ui::{GroupsActions, GroupsState, GroupsTab, GroupsView};
pub(super) use skin_editor_ui::{SkinEditorActions, SkinEditorState};
pub(super) use skin_menu::{SkinMenuActions, mode_pill_span};
use std::sync::Arc;

use crate::i18n::{Lang, t};
use super::{
    appearance_ui::{AppearanceSec, cyber_checkbox},
    ui_settings::CloseAction,
};

pub(super) const INK: Color32 = Color32::from_rgb(235, 240, 253);
pub(super) const MUTED: Color32 = Color32::from_rgb(159, 175, 196);
pub(super) const PLACEHOLDER: Color32 = Color32::from_rgb(107, 124, 151);
const SURFACE: Color32 = Color32::from_rgb(4, 4, 22);
const ROW: Color32 = Color32::from_rgb(15, 15, 33);
const CYAN: Color32 = Color32::from_rgb(0, 239, 226);
const PURPLE: Color32 = Color32::from_rgb(76, 21, 242);
const FIELD: Color32 = Color32::from_rgb(17, 13, 39);
const FIELD_EDGE: Color32 = Color32::from_rgb(72, 42, 116);

#[derive(Default)]
pub(super) struct Dialog {
    pub(super) page: Option<usize>,
    pub(super) appearance_sec: Option<AppearanceSec>,
    pub(super) theme_glide: Option<(Instant, f32)>,
    pub(super) account_dropdown: bool,
    pub(super) laika_started: Option<Instant>,
    pub(super) laika_skipped: bool,
    pub(super) confirm_reset: bool,
    search: String,
    focus_friend: bool,
    pub(super) account_add: bool,
    pub(super) focus_new_account: bool,
    pub(super) confirm_skin_delete: bool,
    avatar_menu: bool,
    pub(super) result_focus: Option<&'static str>,
    result_position: usize,
    pub(super) surface: Option<Rect>,
    generation: u64,
    target: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Actions {
    pub close: bool,
    pub cover: bool,
    pub cover_clear: bool,
    pub crop: bool,
    pub crop_done: bool,
    pub crop_cancel: bool,
    pub add: bool,
    pub identity_save: bool,
    pub avatar: bool,
    pub avatar_clear: bool,
    pub sign_out: bool,
    pub browse_instances: bool,
    pub save_geometry: bool,
    pub preview_window_anim: bool,
    pub select_account: Option<String>,
    pub delete_account: Option<String>,
    pub friend: Option<(&'static str, String)>,
    pub app: Option<AppAction>,
}

#[derive(Clone, Copy)]
pub enum AppAction {
    GameWindow(CloseAction),
    InstanceFolderChanged,
    ThemeChanged,
    ClockStyle(crate::home_widgets::Style),
    ClockScale(f32),
    Clock24h(bool),
    HomeAutohideChanged,
    ResetDefaults,
}

#[derive(Clone, Default)]
pub(super) struct Art {
    cover: std::cell::RefCell<Option<TextureHandle>>,
    icons: std::cell::RefCell<Option<TextureHandle>>,
    doodle: std::cell::RefCell<Option<TextureHandle>>,
    laika: std::cell::RefCell<Option<TextureHandle>>,
    laika2: std::cell::RefCell<Option<TextureHandle>>,
    laika_glow: std::cell::RefCell<Option<TextureHandle>>,
}
impl Art {
    pub(super) fn new() -> Self {
        Self::default()
    }

    fn load_bytes(
        slot: &std::cell::RefCell<Option<TextureHandle>>,
        ctx: &egui::Context,
        name: &str,
        data: &[u8],
        opts: egui::TextureOptions,
    ) -> TextureHandle {
        slot.borrow_mut()
            .get_or_insert_with(|| {
                let pixels = image::load_from_memory(data)
                    .expect("valid bundled profile artwork")
                    .into_rgba8();
                load_image(ctx, name, &pixels, opts)
            })
            .clone()
    }

    pub(super) fn cover(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.cover,
            ctx,
            "default-profile-cover",
            include_bytes!("art/default-cover.jpg"),
            egui::TextureOptions::LINEAR,
        )
    }

    pub(super) fn icons(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.icons,
            ctx,
            "profile-symbols",
            include_bytes!("art/icons.png"),
            egui::TextureOptions::LINEAR,
        )
    }

    pub(super) fn doodle(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.doodle,
            ctx,
            "profile-doodle",
            include_bytes!("art/doodle.png"),
            egui::TextureOptions::LINEAR_REPEAT,
        )
    }

    pub(super) fn laika(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.laika,
            ctx,
            "laika-portrait",
            include_bytes!("art/laika.webp"),
            egui::TextureOptions::LINEAR,
        )
    }

    pub(super) fn laika2(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.laika2,
            ctx,
            "laika-portrait-2",
            include_bytes!("art/laika-2.webp"),
            egui::TextureOptions::LINEAR,
        )
    }

    pub(super) fn laika_glow(&self, ctx: &egui::Context) -> TextureHandle {
        Self::load_bytes(
            &self.laika_glow,
            ctx,
            "laika-glow",
            include_bytes!("art/laika-glow.webp"),
            egui::TextureOptions::LINEAR,
        )
    }

    pub(super) fn release_panel_textures(&self, keep_cover: bool) -> bool {
        let mut freed = false;
        for slot in [
            &self.icons,
            &self.doodle,
            &self.laika,
            &self.laika2,
            &self.laika_glow,
        ] {
            if slot.borrow_mut().take().is_some() {
                freed = true;
            }
        }
        if !keep_cover && self.cover.borrow_mut().take().is_some() {
            freed = true;
        }
        freed
    }
}

impl Dialog {
    pub(super) fn open(&mut self, panel: Panel) {
        *self = Self {
            focus_friend: panel == Panel::Friends,
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
}

/// Map a read-only system font file directly into the address space so Windows
/// accounts for its pages as shareable clean file-backed pages instead of
/// Private Working Set (~5.5 MiB saved at startup across Segoe/Cascadia/Georgia).
fn mmap_system_font(path: &std::path::Path) -> Option<egui::FontData> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY},
    };
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if len == 0 {
        return None;
    }
    unsafe {
        let mapping = CreateFileMappingW(
            HANDLE(file.as_raw_handle()),
            None,
            PAGE_READONLY,
            0,
            0,
            None,
        )
        .ok()?;
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
        // Closing the section handle keeps the mapped view valid until process exit.
        let _ = CloseHandle(mapping);
        if view.Value.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(view.Value.cast::<u8>(), len);
        Some(egui::FontData::from_static(slice))
    }
}

pub(super) fn install_fonts(ctx: &egui::Context) {
    static SHARED_FONTS: std::sync::OnceLock<egui::FontDefinitions> = std::sync::OnceLock::new();
    let fonts = SHARED_FONTS.get_or_init(|| {
        let root = std::env::var_os("WINDIR").map(std::path::PathBuf::from);
        let mut fonts = egui::FontDefinitions::default();
        let strong = FontFamily::Name("ika-semibold".into());
        let black = FontFamily::Name("ika-heavy".into());
        let mono_bold = FontFamily::Name("ika-mono-bold".into());
        let mut heavy = fonts.families[&FontFamily::Proportional].clone();
        let mut mono_heavy = fonts.families[&FontFamily::Monospace].clone();
        let mut loaded_ui = false;
        let mut loaded_mono = false;
        if let Some(root) = &root {
            let dir = root.join("Fonts");
            for (file, family, list) in [
                (
                    "segoeui.ttf",
                    "ika-ui",
                    fonts.families.get_mut(&FontFamily::Proportional).unwrap(),
                ),
                ("segoeuib.ttf", "ika-bold", &mut heavy),
            ] {
                if let Some(data) = mmap_system_font(&dir.join(file)) {
                    fonts.font_data.insert(family.to_owned(), Arc::new(data));
                    list.insert(0, family.to_owned());
                    if family == "ika-ui" {
                        loaded_ui = true;
                    }
                }
            }
            let mut ultra = heavy.clone();
            if let Some(data) = mmap_system_font(&dir.join("seguibl.ttf")) {
                fonts.font_data.insert("ika-black".into(), Arc::new(data));
                ultra.insert(0, "ika-black".into());
            }
            fonts.families.insert(black, ultra);
            let mono_list = fonts.families.get_mut(&FontFamily::Monospace).unwrap();
            if let Some(data) = mmap_system_font(&dir.join("CascadiaMono.ttf")) {
                fonts.font_data.insert("ika-mono".into(), Arc::new(data));
                mono_list.insert(0, "ika-mono".into());
                mono_heavy.insert(0, "ika-mono".into());
                loaded_mono = true;
            } else {
                if let Some(data) = mmap_system_font(&dir.join("consola.ttf")) {
                    fonts.font_data.insert("ika-mono".into(), Arc::new(data));
                    mono_list.insert(0, "ika-mono".into());
                    loaded_mono = true;
                }
                if let Some(data) = mmap_system_font(&dir.join("consolab.ttf")) {
                    fonts
                        .font_data
                        .insert("ika-mono-bold".into(), Arc::new(data));
                    mono_heavy.insert(0, "ika-mono-bold".into());
                }
            }
        } else {
            fonts.families.insert(black, heavy.clone());
        }
        let mut serif_reg = fonts.families[&FontFamily::Proportional].clone();
        let mut serif_it = fonts.families[&FontFamily::Proportional].clone();
        if let Some(root) = &root {
            let dir = root.join("Fonts");
            if let Some(data) = mmap_system_font(&dir.join("georgia.ttf")) {
                fonts.font_data.insert("ika-georgia".into(), Arc::new(data));
                serif_reg.insert(0, "ika-georgia".into());
            }
            if let Some(data) = mmap_system_font(&dir.join("georgiai.ttf")) {
                fonts
                    .font_data
                    .insert("ika-georgia-i".into(), Arc::new(data));
                serif_it.insert(0, "ika-georgia-i".into());
            }
        }
        fonts
            .families
            .insert(FontFamily::Name("ika-serif".into()), serif_reg);
        fonts
            .families
            .insert(FontFamily::Name("ika-serif-italic".into()), serif_it);
        fonts.families.insert(strong.clone(), heavy);
        fonts.families.insert(mono_bold, mono_heavy);
        if let Some(root) = &root {
            let dir = root.join("Fonts");
            if let Some(data) = mmap_system_font(&dir.join("seguisym.ttf")) {
                let name = "ika-symbol";
                fonts.font_data.insert(name.to_owned(), Arc::new(data));
                for fam in [
                    FontFamily::Proportional,
                    FontFamily::Monospace,
                    strong.clone(),
                    FontFamily::Name("ika-heavy".into()),
                ] {
                    if let Some(list) = fonts.families.get_mut(&fam) {
                        list.push(name.to_owned());
                    }
                }
            }
        }
        // Drop egui's bundled Ubuntu-Light and Hack fallbacks when Windows
        // Segoe UI and Cascadia/Consolas loaded, avoiding duplicate ab_glyph tables.
        if loaded_ui {
            fonts.font_data.remove("Ubuntu-Light");
            for list in fonts.families.values_mut() {
                list.retain(|name| name != "Ubuntu-Light");
            }
        }
        if loaded_mono {
            fonts.font_data.remove("Hack");
            for list in fonts.families.values_mut() {
                list.retain(|name| name != "Hack");
            }
        }
        crate::home_widgets::add_font(&mut fonts);
        crate::comparador::install_fonts(&mut fonts);
        crate::gestor::install_fonts(&mut fonts);
        fonts
    });
    ctx.set_fonts(fonts.clone());
}

pub(super) fn font(size: f32, bold: bool) -> FontId {
    FontId::new(
        size,
        if bold {
            FontFamily::Name("ika-semibold".into())
        } else {
            FontFamily::Proportional
        },
    )
}

pub(super) fn label(
    p: &Painter,
    xy: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    bold: bool,
    color: Color32,
) -> Rect {
    p.text(xy, align, text, font(size, bold), color)
}
pub(super) fn text(text: &str, size: f32, bold: bool, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(font(size, bold))
        .color(color)
}
fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
pub(super) fn rect(xy: Pos2, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(xy + vec2(x, y), vec2(w.max(1.), h.max(1.)))
}
/// Preferences draws its panels, rows, chips and buttons without borders: only the fill.
fn fill_only(p: &Painter, rect: Rect, radius: f32, fill: Color32, _border: Color32) {
    p.rect_filled(rect, radius, fill);
}
pub(super) fn outline(p: &Painter, rect: Rect, radius: f32, fill: Color32, border: Color32) {
    p.rect(
        rect,
        radius,
        fill,
        Stroke::new(1., border),
        StrokeKind::Inside,
    );
}

fn rounded_arc(
    px: f32,
    rect: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
) -> Vec<Pos2> {
    let max_r = 0.5 * rect.width().min(rect.height());
    let [tl, tr, br, bl] = [tl, tr, br, bl].map(|r| r.clamp(0., max_r));
    let corners = [
        (pos2(rect.right() - tr, rect.top() + tr), tr, -90.0_f32),
        (pos2(rect.right() - br, rect.bottom() - br), br, 0.0_f32),
        (pos2(rect.left() + bl, rect.bottom() - bl), bl, 90.0_f32),
        (pos2(rect.left() + tl, rect.top() + tl), tl, 180.0_f32),
    ];
    let mut points = Vec::new();
    for (center, r, angle) in corners {
        if r <= 0.0 {
            points.push(center);
        } else {
            let steps = (r * px * 2.0).ceil().clamp(24., 96.) as u32;
            for step in 0..=steps {
                let unit = Vec2::angled((angle + 90. * step as f32 / steps as f32).to_radians());
                points.push(center + unit * r);
            }
        }
    }
    points
}
pub(super) fn circular_rounded(
    p: &Painter,
    rect: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
) -> Vec<Pos2> {
    let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
    let px = p.ctx().pixels_per_point() * scale;
    rounded_arc(px, rect, tl, tr, br, bl)
}
pub(super) fn rounded(rect: Rect, tl: f32, tr: f32, br: f32, bl: f32) -> Vec<Pos2> {
    rounded_arc(1.0, rect, tl, tr, br, bl)
}
pub(super) fn photo(p: &Painter, id: egui::TextureId, rect: Rect, uv: Rect, vs: &[Pos2], tint: Color32) {
    if !rect.is_positive() {
        return;
    }
    let mut clean: Vec<Pos2> = Vec::with_capacity(vs.len());
    for &pt in vs {
        if clean.last().is_none_or(|prev| (*prev - pt).length_sq() > 1e-6) {
            clean.push(pt);
        }
    }
    if clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_sq() <= 1e-6 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        return;
    }
    let mut signed_area = 0.0_f32;
    let mut center = Vec2::ZERO;
    for i in 0..n {
        let a = clean[i];
        let b = clean[(i + 1) % n];
        signed_area += a.x * b.y - b.x * a.y;
        center += a.to_vec2();
    }
    if signed_area.abs() <= 1e-4 {
        return;
    }
    let center = (center / n as f32).to_pos2();
    let sign = if signed_area > 0.0 { 1.0_f32 } else { -1.0_f32 };
    let edge_normal = |a: Pos2, b: Pos2| -> Vec2 {
        let d = b - a;
        let len = d.length().max(1e-6);
        vec2(d.y * sign / len, -d.x * sign / len)
    };
    let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
    let px = (p.ctx().pixels_per_point() * scale).max(0.5);
    let half_feather = 0.6 / px;
    let uv_at = |pos: Pos2| -> Pos2 {
        let rel = ((pos - rect.min) / rect.size()).clamp(Vec2::ZERO, Vec2::ONE);
        uv.min + uv.size() * rel
    };

    let mut mesh = Mesh::with_texture(id);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: uv_at(center),
        color: tint,
    });
    for i in 0..n {
        let prev = clean[(i + n - 1) % n];
        let curr = clean[i];
        let next = clean[(i + 1) % n];
        let n0 = edge_normal(prev, curr);
        let n1 = edge_normal(curr, next);
        let avg = n0 + n1;
        let len_sq = avg.length_sq();
        let miter = if len_sq > 1e-6 {
            let dir = avg / len_sq.sqrt();
            dir / dir.dot(n1).max(0.5)
        } else {
            n1
        };
        let max_in = (curr - center).length() * 0.45;
        let in_pos = curr - miter * half_feather.min(max_in);
        let out_pos = curr + miter * half_feather;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: in_pos,
            uv: uv_at(in_pos),
            color: tint,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: out_pos,
            uv: uv_at(out_pos),
            color: Color32::TRANSPARENT,
        });
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let a_in = 1 + (i * 2) as u32;
        let a_out = a_in + 1;
        let b_in = 1 + (j * 2) as u32;
        let b_out = b_in + 1;
        mesh.add_triangle(0, a_in, b_in);
        mesh.add_triangle(a_in, a_out, b_in);
        mesh.add_triangle(b_in, a_out, b_out);
    }
    p.add(egui::Shape::mesh(mesh));
}
fn head(p: &Painter, tex: &TextureHandle, rect: Rect, radius: f32) {
    photo(
        p,
        tex.id(),
        rect,
        FULL_UV,
        &circular_rounded(p, rect, radius, radius, radius, radius),
        Color32::WHITE,
    );
}
fn pixel_head_rect(rect: Rect, dpi: f32) -> Rect {
    let side = (rect.width().min(rect.height()) * dpi / 8.).round().max(1.) * 8.;
    let center = rect.center().to_vec2() * dpi;
    let min = (center - Vec2::splat(side * 0.5)).round() / dpi;
    Rect::from_min_size(min.to_pos2(), Vec2::splat(side / dpi))
}
fn pixel_head(p: &Painter, tex: &TextureHandle, rect: Rect, radius: f32) {
    head(p, tex, pixel_head_rect(rect, p.ctx().pixels_per_point()), radius);
}
fn icon(p: &Painter, art: &Art, index: usize, center: Pos2, size: f32, tint: Color32) {
    let icons = art.icons(p.ctx());
    let atlas_width = icons.size_vec2().x / 3.;
    let uv = Rect::from_min_max(
        pos2((index * 24 + 2) as f32 / atlas_width, 2. / 24.),
        pos2((index * 24 + 22) as f32 / atlas_width, 22. / 24.),
    );
    p.image(
        icons.id(),
        Rect::from_center_size(center, Vec2::splat(size)),
        uv,
        tint,
    );
}
pub(super) fn shadow(p: &Painter, rect: Rect, radius: f32, a: u8) {
    for i in (1..=6).rev() {
        p.rect_filled(
            rect.translate(vec2(0., 4.)).expand(i as f32 * 2.),
            radius + i as f32 * 2.,
            Color32::from_black_alpha(a),
        );
    }
}
pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}
fn mix_rgba(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0., 255.) as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}
pub(super) fn ring(p: &Painter, rect: Rect, radius: f32, width: f32, color: impl Fn(Pos2) -> Color32) {
    window_frame(p, rect, radius, Color32::TRANSPARENT, width, color);
}
/// Paint the fill and gradient stroke on the same circular outline. Meshes
/// do not get egui's edge feathering, so supply a one-pixel coverage ramp.
pub(super) fn window_frame(
    p: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    width: f32,
    stroke: impl Fn(Pos2) -> Color32,
) {
    let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
    let px = p.ctx().pixels_per_point() * scale;
    let radius = radius.min(0.5 * rect.width().min(rect.height()));
    let width = width.min(radius * 0.5);
    let feather = (0.75 / px).min(width * 0.45);
    let inset = [-feather, feather, width - feather, width + feather];
    let corner_box = rect.shrink(radius);
    let steps = (radius * px * 2.0).ceil().clamp(24., 96.) as u32;
    let mut mesh = Mesh::default();
    let corners = [
        (corner_box.right_top(), -90.0_f32),
        (corner_box.right_bottom(), 0.),
        (corner_box.left_bottom(), 90.),
        (corner_box.left_top(), 180.),
    ];
    let mut push = |band: [Pos2; 4]| {
        for (point, color) in band.into_iter().zip([
            Color32::TRANSPARENT, stroke(band[1]), stroke(band[2]), fill,
        ]) {
            mesh.colored_vertex(point, color);
        }
    };
    for (i, &(center, angle)) in corners.iter().enumerate() {
        for step in 0..=steps {
            let unit = Vec2::angled((angle + 90. * step as f32 / steps as f32).to_radians());
            push(inset.map(|d| center + unit * (radius - d)));
        }
        // Sample the same gradient along the straight segments as in the arcs.
        let (next, next_angle) = corners[(i + 1) % corners.len()];
        let spacing = (rect.width() / 40.).clamp(1., 14.);
        let line = ((next - center).length() / spacing).ceil().max(1.) as u32;
        let unit = Vec2::angled(next_angle.to_radians());
        for step in 1..line {
            let center = center.lerp(next, step as f32 / line as f32);
            push(inset.map(|d| center + unit * (radius - d)));
        }
    }
    let count = mesh.vertices.len() as u32 / 4;
    for i in 0..count {
        let a = i * 4;
        let b = ((i + 1) % count) * 4;
        for band in 0..3 {
            mesh.add_triangle(a + band, b + band, a + band + 1);
            mesh.add_triangle(a + band + 1, b + band, b + band + 1);
        }
    }
    if fill != Color32::TRANSPARENT {
        for i in 1..count - 1 {
            mesh.add_triangle(3, i * 4 + 3, (i + 1) * 4 + 3);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The WebView SVG translates one horizontal gradient to the right across
/// the entire frame. Sample it in window coordinates on every side and arc.
pub(super) fn dialog_frame(
    p: &Painter, rect: Rect, radius: f32, fill: Color32, width: f32, phase: f32,
) {
    window_frame(p, rect, radius, fill, width, |point| {
        let [r, g, b] = crate::dock::wallpaper_stroke_rgb(point.x - rect.left() - phase);
        Color32::from_rgb(r, g, b)
    });
}
pub(super) fn dialog_stroke(
    p: &Painter, rect: Rect, radius: f32, width: f32, phase: f32,
) {
    dialog_frame(p, rect, radius, Color32::TRANSPARENT, width, phase);
}
fn cross(p: &Painter, at: Pos2, size: f32, width: f32, color: Color32) {
    for sign in [-1., 1.] {
        let shift = vec2(size * 0.5, sign * size * 0.5);
        p.line_segment([at - shift, at + shift], Stroke::new(width, color));
    }
}
fn chevron(p: &Painter, center: Pos2, dir: f32, size: f32, color: Color32) {
    p.add(egui::Shape::line(
        vec![
            center + vec2(-dir * size * 0.30, -size / 2.),
            center + vec2(dir * size * 0.30, 0.),
            center + vec2(-dir * size * 0.30, size / 2.),
        ],
        Stroke::new(1.6, color),
    ));
}
fn click(ui: &Ui, rect: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(rect, ui.id().with(id), Sense::click())
}
fn close_x(ui: &Ui, rect: Rect) -> bool {
    let r = click(ui, rect, "close");
    if r.hovered() {
        ui.painter()
            .rect_filled(rect.shrink(4.), 7., rgba(225, 37, 90, 82));
    }
    cross(
        ui.painter(),
        rect.center(),
        11.,
        1.6,
        if r.hovered() { INK } else { MUTED },
    );
    r.clicked()
}
pub(super) fn button(ui: &Ui, rect: Rect, caption: &str, accent: bool) -> bool {
    let r = click(ui, rect, caption);
    let hot = r.hovered();
    let p = ui.painter();
    let fill = if accent {
        if hot {
            Color32::from_rgb(96, 43, 255)
        } else {
            PURPLE
        }
    } else if hot {
        Color32::from_rgb(41, 30, 64)
    } else {
        FIELD
    };
    if accent {
        for i in (1..=4).rev() {
            p.rect_filled(
                rect.expand(i as f32 * 1.8).translate(vec2(0., 2.)),
                12.,
                rgba(78, 22, 246, 11),
            );
        }
    }
    fill_only(
        p,
        rect,
        if accent { 12. } else { 8. },
        fill,
        if accent {
            Color32::TRANSPARENT
        } else {
            FIELD_EDGE
        },
    );
    label(
        p,
        rect.center(),
        Align2::CENTER_CENTER,
        &t(caption),
        14.,
        true,
        INK,
    );
    r.clicked()
}
fn edit(
    ui: &mut Ui,
    area: Rect,
    id: &'static str,
    value: &mut String,
    hint: &str,
    limit: usize,
    align: Align,
) -> Response {
    let empty = value.is_empty();
    let edit = egui::TextEdit::singleline(value)
        .id_salt(id)
        .char_limit(limit)
        .font(font(14., false))
        .text_color(INK)
        .horizontal_align(align)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::symmetric(2, 0))
        .desired_width(area.width())
        .min_size(area.size());
    let response = ui.place(area, edit);
    if empty {
        let p = ui.painter_at(area);
        let (at, alignment) = if align == Align::Center {
            (area.center(), Align2::CENTER_CENTER)
        } else {
            (area.left_center() + vec2(2., 0.), Align2::LEFT_CENTER)
        };
        label(&p, at, alignment, hint, 14., false, PLACEHOLDER);
    }
    response
}
fn skin_input_frame(ui: &Ui, area: Rect, border: Color32) {
    fill_only(ui.painter(), area, 8., FIELD, border);
}
fn inside<R>(
    ui: &mut Ui,
    area: Rect,
    id: impl std::hash::Hash,
    render: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(egui::Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(area));
            ui.set_max_width(area.width());
            render(ui)
        },
    )
    .inner
}

impl Profile {
    pub(super) fn paint_dock(&self, ui: &Ui, window: &Window) {
        let ([x, y, w, h], s) = crate::dock::profile_rect(window);
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let p = ui.painter_at(rect);
        let at = |x, y| rect.min + vec2(x, y) * s;
        // Exact silhouette of the WebView2 profile clip, inset inside DOCK_EDGES so circular corners never clip the border.
        let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
        let px = p.ctx().pixels_per_point() * scale;
        let arc_steps = (27. * s * px * 2.0).ceil().clamp(24., 64.) as u32;
        let mut points = Vec::with_capacity(arc_steps as usize * 2 + 8);
        for step in 0..=arc_steps {
            let angle = (180.0 + 90.0 * step as f32 / arc_steps as f32).to_radians();
            points.push(at(30., 30.) + Vec2::angled(angle) * (26.8 * s));
        }
        points.extend([at(273.5, 3.2), at(296.3, 26.), at(229.5, 92.8)]);
        for step in 0..=arc_steps {
            let angle = (90.0 + 90.0 * step as f32 / arc_steps as f32).to_radians();
            points.push(at(30., 66.) + Vec2::angled(angle) * (26.8 * s));
        }
        let art = self.art.as_ref().unwrap();
        let default_cover;
        let (tex, crop) = match self.image.as_ref() {
            Some(i) => (i, self.data.crop),
            None => {
                default_cover = art.cover(ui.ctx());
                (&default_cover, Crop::default())
            }
        };
        photo(
            &p,
            tex.id(),
            rect,
            cover_uv(rect.size(), tex.size_vec2(), crop),
            &points,
            Color32::WHITE,
        );
        let y_mid = rect.top() + rect.height() * 0.35;
        let mut fade_pts = Vec::with_capacity(points.len() + 2);
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let a_in = a.y >= y_mid;
            let b_in = b.y >= y_mid;
            if a_in {
                fade_pts.push(a);
            }
            if a_in != b_in {
                let t = (y_mid - a.y) / (b.y - a.y);
                fade_pts.push(pos2(a.x + (b.x - a.x) * t, y_mid));
            }
        }
        if fade_pts.len() >= 3 {
            let mut mesh = egui::Mesh::default();
            let span = (rect.bottom() - y_mid).max(1.);
            for pt in &fade_pts {
                let t = ((pt.y - y_mid) / span).clamp(0., 1.);
                let alpha = (218. * t).round() as u8;
                mesh.colored_vertex(*pt, Color32::from_rgba_unmultiplied(4, 4, 22, alpha));
            }
            for i in 1..(fade_pts.len() - 1) {
                mesh.add_triangle(0, i as u32, (i + 1) as u32);
            }
            p.add(mesh);
        }
        let mut avatar = Rect::from_min_size(at(19., 19.), Vec2::splat(58. * s));
        if let Some(t) = &self.avatar {
            if self.avatar_is_skin {
                avatar = pixel_head_rect(avatar, p.ctx().pixels_per_point());
            }
            head(&p, t, avatar, 15. * s);
        }
        p.circle_filled(
            avatar.right_bottom() - vec2(3., 3.) * s,
            7. * s,
            Color32::from_rgb(7, 18, 29),
        );
        p.circle_filled(
            avatar.right_bottom() - vec2(3., 3.) * s,
            5. * s,
            Color32::from_rgb(84, 230, 160),
        );
        if let Some(a) = self
            .data
            .accounts
            .iter()
            .find(|a| a.username == self.data.active)
        {
            let names = p.with_clip_rect(rect.with_max_x(at(242., 0.).x));
            label(
                &names,
                at(88., 37.),
                Align2::LEFT_CENTER,
                a.label(),
                19. * s,
                true,
                Color32::WHITE,
            );
            label(
                &names,
                at(88., 60.),
                Align2::LEFT_CENTER,
                &format!("@{}", a.username),
                13.5 * s,
                false,
                MUTED,
            );
        }
    }

    pub(super) fn paint_dialog(
        &mut self,
        ctx: &egui::Context,
        ui: &Ui,
        window: &Window,
        gpu: &PaintGpu,
        panel: Panel,
        dim: f32,
        border_phase: f32,
        backdrop: f32,
    ) -> Actions {
        let bounds = ui.max_rect();
        let friends = panel == Panel::Friends;
        let area = if friends {
            Rect::from_center_size(
                bounds.center() - vec2(0., 25.5),
                vec2(
                    (bounds.width() - 20.).clamp(1., 880.),
                    (bounds.height() - 165.).clamp(140., 532.),
                ),
            )
        } else {
            preferences_rect(bounds, self.data.preferences_geometry)
        };
        self.dialog.surface = Some(area);
        // Preferences is a floating panel. Friends keeps its own backdrop.
        if friends {
            paint_modal_backdrop(ui, window, backdrop, 199.);
        }
        let mut cmd = Actions::default();
        if ui.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer.interact_pos().is_some_and(|p| !area.contains(p))
        }) {
            cmd.close = true;
        }

        egui::Area::new(preferences_layer().id)
            .order(preferences_layer().order)
            .fixed_pos(area.min)
            .default_size(area.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(area.size());
                ui.spacing_mut().item_spacing = vec2(6., 8.);
                ui.visuals_mut().override_text_color = Some(INK);
                let r = if friends { 15. } else { 21. };
                shadow(ui.painter(), area, r, 19);
                dialog_frame(ui.painter(), area, r, SURFACE, if friends { 1.6 } else { 1.8 }, border_phase);
                if friends {
                    self.friends_ui(ui, area, &mut cmd);
                } else {
                    self.settings_ui(ui, area, gpu, dim, border_phase, &mut cmd);
                    self.resize_preferences(ui, area, bounds, &mut cmd);
                }
            });
        cmd
    }
}

pub(super) fn preferences_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("ika-settings-window"))
}

pub(super) fn modal_backdrop_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("ika-modal-backdrop"))
}

pub(super) fn paint_modal_backdrop(ui: &Ui, window: &Window, backdrop: f32, max_alpha: f32) {
    let bounds = ui.max_rect();
    let painter = ui.painter().clone().with_layer_id(modal_backdrop_layer());
    crate::dock::paint_backdrop_above_dock(
        &painter,
        bounds,
        window,
        bounds.top(),
        Color32::from_black_alpha((max_alpha * backdrop.clamp(0., 1.)).round() as u8),
    );
}

fn preferences_rect(bounds: Rect, geometry: storage::PreferencesGeometry) -> Rect {
    let max = (bounds.size() - Vec2::splat(12.)).max(Vec2::splat(1.));
    let height = geometry
        .height
        .unwrap_or(720_f32.min(bounds.height() * 0.9))
        .clamp(480_f32.min(max.y), max.y);
    let size = vec2((bounds.width() * 0.94).min(640.).min(max.x), height);
    let centered = bounds.center() - size * 0.5;
    let origin = geometry.origin.map_or(centered, |[x, y]| pos2(x, y));
    let limit = bounds.min + Vec2::splat(6.);
    let far = (bounds.max - size - Vec2::splat(6.)).max(limit);
    Rect::from_min_size(origin.clamp(limit, far), size)
}

impl Profile {
    fn resize_preferences(&mut self, ui: &Ui, area: Rect, bounds: Rect, cmd: &mut Actions) {
        // Resize from either horizontal edge, keeping the opposite edge anchored.
        for top in [true, false] {
            let y = if top { area.top() } else { area.bottom() - 8. };
            let grip = rect(pos2(area.left(), y), 0., 0., area.width(), 8.);
            let response = ui
                .interact(
                    grip,
                    ui.id().with(("resize-preferences", top)),
                    Sense::drag(),
                )
                .on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical);
            if response.dragged() {
                let d = response.drag_delta().y;
                let min_h = 480_f32.min(area.height());
                let (t, b) = if top {
                    (
                        (area.top() + d).clamp(bounds.top() + 6., area.bottom() - min_h),
                        area.bottom(),
                    )
                } else {
                    (
                        area.top(),
                        (area.bottom() + d).clamp(
                            area.top() + min_h,
                            (bounds.bottom() - 6.).max(area.top() + min_h),
                        ),
                    )
                };
                self.data.preferences_geometry.height = Some(b - t);
                self.data.preferences_geometry.origin = Some([area.left(), t]);
                self.dirty = true;
            }
            cmd.save_geometry |= response.drag_stopped();
        }
    }
}

const NAV: [(&str, &str, &str); 6] = [
    (
        "Cuenta",
        "Gestión de usuario, sesión activa, apodo y frase de estado",
        "nombre handle avatar skin perfil portada encuadre",
    ),
    (
        "Perfiles de Instancias",
        "Directorio de Minecraft (.minecraft), carpetas y arranque",
        "ram java memoria directorio ruta inicio recursos carpetas",
    ),
    (
        "Aspecto Visual",
        "Intensidad de neón cyber, wallpapers, reloj pixel",
        "fondo fondos transparencia blur desenfoque color temas apariencia",
    ),
    (
        "Sistema",
        "Inicio automático con Windows",
        "autostart inicio arrancar ordenador",
    ),
    (
        "Idioma",
        "Idioma de la interfaz del lanzador (Español / English)",
        "language español inglés",
    ),
    (
        "Acerca de Ika Launcher",
        "La historia detrás de Ika",
        "laika créditos version acerca",
    ),
];

fn normal(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            c => c,
        })
        .collect()
}
#[derive(Clone, Copy)]
struct SettingResult {
    page: usize,
    sub_sec: Option<AppearanceSec>,
    title: &'static str,
    key: &'static str,
    aliases: &'static str,
}
const RESULTS: &[SettingResult] = &[
    SettingResult { page: 0, sub_sec: None, title: "Nombre para Mostrar (Display Name)", key: "display-name", aliases: "nombre apodo perfil display name" },
    SettingResult { page: 0, sub_sec: None, title: "Nombre de Usuario / Handle", key: "handle", aliases: "usuario username cuenta identificador handle" },
    SettingResult { page: 0, sub_sec: None, title: "Frase de Estado", key: "status-quote", aliases: "mensaje bocadillo perfil quote status" },
    SettingResult { page: 0, sub_sec: None, title: "Cambiar avatar", key: "avatar", aliases: "foto imagen perfil skin avatar" },
    SettingResult { page: 1, sub_sec: None, title: "Carpeta raíz de Instancias / Minecraft", key: "instance-folder", aliases: "instalaciones directorio ruta carpetas recursos perfiles" },
    SettingResult { page: 1, sub_sec: None, title: "Al iniciar el juego", key: "launch-window-action", aliases: "arranque ocultar cerrar mantener ventana minecraft" },
    SettingResult { page: 2, sub_sec: None, title: "Temas de Color de la Interfaz", key: "themes", aliases: "color colores temas indigo crimson sakura esmeralda celeste magma aurora" },
    SettingResult { page: 2, sub_sec: None, title: "Tema según el fondo", key: "theme-auto", aliases: "auto automatico colores fondo wallpaper tema" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Inicio), title: "Reloj (Estilo, Escala y Formato)", key: "clock", aliases: "reloj clock pixel minecraft ios oneui mond palabras anillo 12h 24h ampm fecha" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Inicio), title: "Escala del reloj", key: "clock-scale", aliases: "tamaño zoom reloj clock scale" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Inicio), title: "Visor de instancias y Cuadrícula Grid", key: "home-instances", aliases: "carrusel coverflow cuadricula grid bloques escritorio libre carpetas" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Inicio), title: "Ocultar visor automáticamente", key: "autohide-instances", aliases: "autohide ocultar carrusel inicio" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Inicio), title: "Animación de las ventanas", key: "window-anim", aliases: "crt tubo suave deslizar despliegue 3d holograma portal animacion ventanas" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Consola), title: "Consola · Efecto de desenfoque (Blur)", key: "console-blur", aliases: "consola blur desenfoque cristal" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Consola), title: "Consola · Auto-scroll en vivo", key: "console-autoscroll", aliases: "consola autoscroll desplazamiento lineas" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Consola), title: "Consola · Coloreado de sintaxis arcade", key: "console-colors", aliases: "consola colores sintaxis arcade errores" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Comparador), title: "Comparador · Destacar diferencias con neón", key: "diff-glow", aliases: "comparador neon diferencias mods" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Comparador), title: "Comparador · Vista compacta de mods", key: "diff-compact", aliases: "comparador compacta filas mods" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Gestor), title: "Gestor · Insignias de versión y loader", key: "inst-badges", aliases: "gestor insignias etiquetas fabric forge neoforge" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Gestor), title: "Gestor · Efecto 3D tilt en tarjetas", key: "inst-tilt", aliases: "gestor tilt 3d inclinacion tarjetas" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Servidores), title: "Servidores · Indicador de latencia (Ping)", key: "server-ping", aliases: "servidores ping latencia multijugador" },
    SettingResult { page: 2, sub_sec: Some(AppearanceSec::Servidores), title: "Servidores · Formato de colores Minecraft en MOTD", key: "server-motd", aliases: "servidores motd colores formato" },
    SettingResult { page: 3, sub_sec: None, title: "Abrir Ika automáticamente al arrancar el ordenador", key: "autostart", aliases: "windows sistema inicio arranque autostart" },
    SettingResult { page: 3, sub_sec: None, title: "Oneko · Mascota de escritorio", key: "oneko", aliases: "oneko gato gatito pet mascota kyrie25 cursor" },
    SettingResult { page: 4, sub_sec: None, title: "Idioma de la interfaz", key: "language", aliases: "idioma español inglés language english traducción" },
    SettingResult { page: 5, sub_sec: None, title: "Acerca de Ika Launcher", key: "about", aliases: "laika créditos historia restablecer reset version" },
];
fn match_rank(query: &str, item: &SettingResult) -> Option<u16> {
    let words = |s: &str| {
        normal(s)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let title = words(item.title);
    let alias = words(item.aliases);
    let mut rank = 0;
    for part in words(query) {
        let score = title
            .iter()
            .chain(&alias)
            .enumerate()
            .filter_map(|(idx, word)| {
                let exact = word == &part;
                let prefix = word.starts_with(&part);
                let typo = part.len() >= 4 && one_edit_apart(word.as_bytes(), part.as_bytes());
                let penalty = u16::from(idx >= title.len());
                if exact {
                    Some(penalty)
                } else if prefix {
                    Some(2 + penalty)
                } else if typo {
                    Some(4 + penalty)
                } else {
                    None
                }
            })
            .min()?;
        rank += score;
    }
    Some(rank)
}
fn one_edit_apart(a: &[u8], b: &[u8]) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    if long.len() - short.len() > 1 {
        return false;
    }
    let at = long
        .iter()
        .zip(short)
        .position(|(a, b)| a != b)
        .unwrap_or(short.len());
    if at == short.len() {
        return true;
    }
    if long.len() != short.len() {
        long[at + 1..] == short[at..]
    } else if long[at + 1..] == short[at + 1..] {
        true
    } else {
        at + 1 < short.len()
            && long[at] == short[at + 1]
            && long[at + 1] == short[at]
            && long[at + 2..] == short[at + 2..]
    }
}
fn results(query: &str) -> Vec<&'static SettingResult> {
    if !query.chars().any(char::is_alphanumeric) {
        return Vec::new();
    }
    let mut matches = RESULTS
        .iter()
        .filter_map(|item| match_rank(query, item).map(|rank| (rank, item)))
        .collect::<Vec<_>>();
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, item)| item).collect()
}

fn pill(p: &Painter, area: Rect, title: &str, friends: bool) {
    let title_tr = t(title);
    let r = if friends { 8. } else { 12. };
    p.rect_filled(area, r, rgba(0, 245, 212, 26));
    if friends {
        ring(p, area, r, 1.2, |xy| {
            let k = (xy.x - area.left()) / area.width();
            mix(
                Color32::from_rgb(7, 56, 67),
                Color32::from_rgb(0, 235, 226),
                k,
            )
        });
    }
    label(
        p,
        area.center() + vec2(0., -0.5),
        Align2::CENTER_CENTER,
        &title_tr,
        if friends { 14. } else { 11. },
        true,
        CYAN,
    );
}

fn settings_close_btn(ui: &Ui, rect: Rect) -> bool {
    let r = click(ui, rect, "settings-top-close");
    let hot = r.hovered();
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, 8.0, Color32::from_rgb(232, 17, 35));
    }
    cross(
        p,
        rect.center(),
        11.2,
        2.0,
        if hot { Color32::WHITE } else { Color32::from_white_alpha(230) },
    );
    r.clicked()
}

impl Profile {
    fn settings_ui(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        gpu: &PaintGpu,
        _dim: f32,
        border_phase: f32,
        cmd: &mut Actions,
    ) {
        if self.dialog.page == Some(5) {
            self.laika_ui(ui, area, border_phase, cmd);
            return;
        }
        let art = self.art.as_ref().unwrap();
        let w = area.width();
        let origin = area.min;
        let shrink = (area.height() / 560.).clamp(0.58, 1.);
        let cover_h = (260. * shrink).round();
        let cover_inset = 1.4;
        let cover_r = 21.0 - cover_inset;
        let cover = rect(origin, cover_inset, cover_inset, w - cover_inset * 2., cover_h - cover_inset);
        let media = self
            .image
            .as_ref()
            .map(|t| (t.id(), t.size_vec2()))
            .or_else(|| {
                gpu.cover
                    .as_ref()
                    .map(|c| (c.id, vec2(c.width as f32, c.height as f32)))
            });
        let crop = self.crop_edit.unwrap_or(self.data.crop);
        let vp = circular_rounded(ui.painter(), cover, cover_r, cover_r, 0., 0.);
        let uv = if let Some((id, size)) = media {
            let uv = cover_uv(cover.size(), size, crop);
            photo(ui.painter(), id, cover, uv, &vp, Color32::WHITE);
            uv
        } else {
            ui.painter().add(egui::Shape::convex_polygon(
                vp.clone(),
                Color32::from_rgb(12, 18, 38),
                Stroke::NONE,
            ));
            let doodle = art.doodle(ui.ctx());
            let tiling = cover.size() / 220.;
            let uv = Rect::from_center_size(pos2(0.5, 0.5), tiling);
            photo(
                ui.painter(),
                doodle.id(),
                cover,
                uv,
                &vp,
                Color32::WHITE,
            );
            FULL_UV
        };
        dialog_stroke(ui.painter(), area, 21.0, 1.8, border_phase);
        let hovered = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| cover.contains(p)));

        if let Some(crop) = &mut self.crop_edit {
            let drag = ui
                .interact(cover, ui.id().with("crop-cover"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::Move);
            let d = drag.drag_delta();
            let overflow = cover.size() * ((Vec2::splat(1.) / uv.size()) - Vec2::splat(1.));
            if overflow.x > 0. && d.x != 0. {
                crop.pos_x = (crop.pos_x - d.x * 100. / overflow.x).clamp(0., 100.);
                self.dirty = true;
            }
            if overflow.y > 0. && d.y != 0. {
                crop.pos_y = (crop.pos_y - d.y * 100. / overflow.y).clamp(0., 100.);
                self.dirty = true;
            }
            if hovered {
                let y = ui.input(|i| i.smooth_scroll_delta.y);
                if y != 0. {
                    crop.zoom = (crop.zoom * (y * 0.0016).exp()).clamp(1., 12.);
                    self.dirty = true;
                }
            }
        } else {
            let drag = ui.interact(cover, ui.id().with("settings-grip"), Sense::drag());
            if drag.dragged() {
                let bounds = ui.ctx().content_rect();
                let lower = bounds.min + Vec2::splat(6.);
                let upper = (bounds.max - area.size() - Vec2::splat(6.)).max(lower);
                let position = (area.min + drag.drag_delta()).clamp(lower, upper);
                self.data.preferences_geometry.origin = Some([position.x, position.y]);
                self.dirty = true;
            }
            cmd.save_geometry |=
                drag.drag_stopped() && self.data.preferences_geometry.origin.is_some();
            let grip_zone = rect(origin, w * 0.5 - 40., 4., 80., 14.);
            let grip_hot = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| grip_zone.contains(p)));
            let bar_w = if grip_hot { 62.0 } else { 46.0 };
            let bar_r = rect(origin, (w - bar_w) * 0.5, 8., bar_w, 4.);
            if grip_hot {
                ui.painter().rect_filled(bar_r.expand(2.0), 4., Color32::from_white_alpha(38));
            }
            ui.painter().rect_filled(
                bar_r,
                3.,
                Color32::from_white_alpha(if grip_hot { 195 } else { 85 }),
            );
        }

        let badge_w = if self.ui_settings.language == Lang::En { 126. } else { 132. };
        pill(
            ui.painter(),
            rect(origin, 20., 16., badge_w, 25.),
            "PREFERENCIAS",
            false,
        );
        cmd.close |= settings_close_btn(ui, rect(origin, w - 50., 13., 32., 32.));

        if (hovered || self.cover_importing) && self.crop_edit.is_none() {
            let enabled = self.loaded && !self.cover_importing;
            let edit_lbl = if self.cover_importing {
                t("Cargando…")
            } else {
                t("Cambiar portada")
            };
            let eg = ui.painter().layout_no_wrap(edit_lbl.clone().into_owned(), font(11.5, true), CYAN);
            let btn_w = eg.size().x + 40.0;
            let replace = rect(origin, w - 18. - btn_w, cover_h - 40., btn_w, 28.);
            let rep_r = click(ui, replace, "btn-cover-edit");
            fill_only(
                ui.painter(),
                replace,
                8.0,
                if rep_r.hovered() {
                    rgba(0, 245, 212, 58)
                } else {
                    rgba(10, 15, 30, 220)
                },
                if rep_r.hovered() { CYAN } else { rgba(0, 245, 212, 115) },
            );
            let cam_col = if rep_r.hovered() { Color32::WHITE } else { CYAN };
            icon(ui.painter(), art, 7, pos2(replace.left() + 16.0, replace.center().y), 14.5, cam_col);
            label(
                ui.painter(),
                pos2(replace.left() + 29.0, replace.center().y),
                Align2::LEFT_CENTER,
                &edit_lbl,
                11.5,
                true,
                cam_col,
            );
            cmd.cover |= rep_r.clicked() && enabled;
        }

        let dia = (104. * shrink.max(0.76)).round();
        let avatar = Rect::from_center_size(pos2(area.center().x, cover.bottom()), Vec2::splat(dia));
        let avatar_border = 5.0;
        let avatar_inner_r = 18.0 - avatar_border;
        ui.painter()
            .rect_filled(avatar, 18., SURFACE);
        if let Some(tex) = &self.avatar {
            let draw = if self.avatar_is_skin { pixel_head } else { head };
            draw(ui.painter(), tex, avatar.shrink(avatar_border), avatar_inner_r);
        } else {
            icon(ui.painter(), art, 8, avatar.center(), dia * 0.43, MUTED);
        }
        ring(ui.painter(), avatar, 18., avatar_border, |_| SURFACE);

        let account = self
            .data
            .accounts
            .iter()
            .find(|a| a.username == self.data.active);
        let avatar_response = click(ui, avatar, "avatar-cover");
        if account.is_some() && avatar_response.hovered() {
            ui.painter()
                .rect_filled(avatar.shrink(avatar_border), avatar_inner_r, rgba(10, 14, 26, 196));
            icon(ui.painter(), art, 7, avatar.center() - vec2(0.0, 7.0), 21., CYAN);
            label(
                ui.painter(),
                avatar.center() + vec2(0.0, 13.0),
                Align2::CENTER_CENTER,
                &t("Cambiar").to_uppercase(),
                10.0,
                true,
                CYAN,
            );
        }
        if account.is_some() && avatar_response.clicked() {
            self.dialog.avatar_menu = !self.dialog.avatar_menu;
            self.dialog.account_dropdown = false;
        }

        let display = account.map_or_else(
            || {
                if self.loaded {
                    t("Invitado").into_owned()
                } else {
                    t("Cargando…").into_owned()
                }
            },
            |a| a.label().to_owned(),
        );
        let name_y = avatar.bottom() + 20.0 * shrink;
        let handle_y = name_y + 22.0;
        let name_rect = label(
            ui.painter(),
            pos2(area.center().x, name_y),
            Align2::CENTER_CENTER,
            &display,
            21.,
            true,
            Color32::WHITE,
        );
        let sw_rect = Rect::from_min_size(pos2(name_rect.right() + 6.0, name_y - 12.0), vec2(24.0, 24.0));
        let sw_resp = click(ui, sw_rect, "btn-switch-account-chev");
        if sw_resp.hovered() {
            ui.painter().rect_filled(sw_rect, 6.0, Color32::from_white_alpha(20));
        }
        let sc = sw_rect.center();
        ui.painter().add(egui::Shape::line(
            vec![sc + vec2(-4.2, -2.0), sc + vec2(0.0, 2.5), sc + vec2(4.2, -2.0)],
            Stroke::new(1.8, if sw_resp.hovered() { CYAN } else { MUTED }),
        ));
        if sw_resp.clicked() {
            self.dialog.account_dropdown = !self.dialog.account_dropdown;
            self.dialog.avatar_menu = false;
            self.dirty = true;
        }

        let handle_str = account.map_or_else(
            || "@invitado".to_owned(),
            |a| format!("@{}", a.username.to_lowercase()),
        );
        label(
            ui.painter(),
            pos2(area.center().x, handle_y),
            Align2::CENTER_CENTER,
            &handle_str,
            13.5,
            false,
            Color32::from_rgb(56, 189, 248),
        );

        let search_top = handle_y - origin.y + 14.0;
        let search_w = (w - 40.0).min(480.0);
        let search = rect(origin, (w - search_w) * 0.5, search_top, search_w, 37.0);
        for g in [6.0, 3.0] {
            ui.painter().rect_filled(search.expand(g), 10.0 + g, rgba(0, 245, 212, 5));
        }
        let field = rect(search.min, 36., 7., search.width() - 66., 23.);
        let search_hint = t("Buscar en ajustes (RAM, Java, idioma, neón...)");
        fill_only(
            ui.painter(),
            search,
            10.,
            rgba(10, 15, 30, 232),
            rgba(0, 245, 212, 96),
        );
        crate::search_icon::draw(ui.painter(), pos2(search.left() + 19., search.center().y), 15., CYAN);
        let query = edit(
            ui,
            field,
            "settings-query",
            &mut self.dialog.search,
            &search_hint,
            100,
            Align::Min,
        );
        if query.changed() {
            self.dialog.result_position = 0;
            self.dirty = true;
        }
        if !self.dialog.search.is_empty() {
            let clear = rect(search.right_top(), -32., 4., 26., 29.);
            let clr_r = click(ui, clear, "clear-settings-search");
            cross(
                ui.painter(),
                clear.center(),
                8.,
                1.4,
                if clr_r.hovered() { Color32::from_rgb(248, 113, 113) } else { PLACEHOLDER },
            );
            if clr_r.clicked() {
                self.dialog.search.clear();
                query.request_focus();
                self.dirty = true;
            }
        }

        let mut body_y = search.bottom() + 10.0;
        let query_str = self.dialog.search.trim().to_owned();
        if query_str.is_empty()
            && let Some(page) = self.dialog.page
        {
            let nav_bar = Rect::from_min_size(pos2(area.left() + 14.0, body_y), vec2(w - 28.0, 32.0));
            let back_hit = Rect::from_min_size(nav_bar.min, vec2(22.0, 26.0));
            let back_r = click(ui, back_hit, "settings-bc-back");
            let bc_center = back_hit.center() + if back_r.hovered() { vec2(-1.5, 0.0) } else { Vec2::ZERO };
            ui.painter().add(egui::Shape::line(
                vec![bc_center + vec2(3.0, -5.2), bc_center + vec2(-2.5, 0.0), bc_center + vec2(3.0, 5.2)],
                Stroke::new(2.1, Color32::WHITE),
            ));
            if back_r.clicked() {
                if self.dialog.appearance_sec.is_some() {
                    self.dialog.appearance_sec = None;
                } else {
                    self.dialog.page = None;
                    self.dialog.account_add = false;
                }
                self.dialog.result_focus = None;
                self.dirty = true;
            }

            let mut bx = back_hit.right() + 4.0;
            let by = back_hit.center().y;
            let root_txt = t("Ajustes");
            let rg = ui.painter().layout_no_wrap(root_txt.clone().into_owned(), font(15.0, false), Color32::WHITE);
            let root_hit = Rect::from_min_size(pos2(bx, by - 11.0), vec2(rg.size().x + 4.0, 22.0));
            let root_resp = click(ui, root_hit, "settings-bc-root");
            label(
                ui.painter(),
                pos2(bx, by),
                Align2::LEFT_CENTER,
                &root_txt,
                15.0,
                false,
                Color32::from_white_alpha(if root_resp.hovered() { 255 } else { 230 }),
            );
            if root_resp.hovered() {
                ui.painter().hline(bx..=bx + rg.size().x, by + 9.0, Stroke::new(1.0, Color32::WHITE));
            }
            if root_resp.clicked() {
                self.dialog.page = None;
                self.dialog.appearance_sec = None;
                self.dialog.result_focus = None;
                self.dialog.account_add = false;
                self.dirty = true;
            }
            bx += rg.size().x + 7.0;
            let sep1 = label(ui.painter(), pos2(bx, by), Align2::LEFT_CENTER, "\\", 15.0, true, Color32::WHITE);
            bx = sep1.right() + 7.0;

            let panel_txt = t(NAV[page].0);
            if let Some(sec) = self.dialog.appearance_sec {
                let pg = ui.painter().layout_no_wrap(panel_txt.clone().into_owned(), font(15.0, false), Color32::WHITE);
                let p_hit = Rect::from_min_size(pos2(bx, by - 11.0), vec2(pg.size().x + 4.0, 22.0));
                let p_resp = click(ui, p_hit, "settings-bc-panel");
                label(
                    ui.painter(),
                    pos2(bx, by),
                    Align2::LEFT_CENTER,
                    &panel_txt,
                    15.0,
                    false,
                    Color32::from_white_alpha(if p_resp.hovered() { 255 } else { 230 }),
                );
                if p_resp.hovered() {
                    ui.painter().hline(bx..=bx + pg.size().x, by + 9.0, Stroke::new(1.0, Color32::WHITE));
                }
                if p_resp.clicked() {
                    self.dialog.appearance_sec = None;
                    self.dialog.result_focus = None;
                    self.dirty = true;
                }
                bx += pg.size().x + 7.0;
                let sep2 = label(ui.painter(), pos2(bx, by), Align2::LEFT_CENTER, "\\", 15.0, true, Color32::WHITE);
                bx = sep2.right() + 7.0;
                label(ui.painter(), pos2(bx, by), Align2::LEFT_CENTER, &t(sec.title()), 15.0, true, Color32::WHITE);
            } else {
                label(ui.painter(), pos2(bx, by), Align2::LEFT_CENTER, &panel_txt, 15.0, true, Color32::WHITE);
            }

            body_y = nav_bar.bottom() + 10.0;
        }

        let body = Rect::from_min_max(
            pos2(area.left() + 14., body_y.min(area.bottom() - 12.)),
            area.right_bottom() - vec2(14., 8.),
        );
        let submit = query.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if query.has_focus() {
            if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                self.dialog.result_position = self.dialog.result_position.saturating_add(1);
                self.dirty = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                self.dialog.result_position = self.dialog.result_position.saturating_sub(1);
                self.dirty = true;
            }
        }
        let page = self.dialog.page;
        let sub = self.dialog.appearance_sec;
        inside(ui, body, "settings-body", |ui| {
            egui::ScrollArea::vertical()
                .id_salt((
                    self.dialog.generation,
                    page,
                    sub.map(|s| s as u8),
                    !query_str.is_empty(),
                    self.crop_edit.is_some(),
                ))
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_height(body.height())
                .show(ui, |ui| {
                    ui.set_max_width(body.width());
                    ui.spacing_mut().item_spacing.y = 4.;
                    ui.add_space(2.);
                    if self.crop_edit.is_some() {
                        self.crop_controls(ui, cmd);
                    } else if query_str.is_empty() && page.is_some() {
                        self.settings_detail(ui, page.unwrap(), border_phase, cmd);
                    } else if !query_str.is_empty() {
                        self.search_ui(ui, &query_str, submit);
                    } else {
                        for (index, (title, desc, _)) in NAV.iter().enumerate() {
                            let (row_base, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 66.),
                                Sense::click(),
                            );
                            let hot = response.hovered() || response.has_focus();
                            let raw_t = ui.ctx().animate_bool_with_time(
                                response.id.with("nav-hover"),
                                hot,
                                if self.reduced_motion { 0.0 } else { 0.20 },
                            );
                            let t_hover = raw_t * raw_t * (3.0 - 2.0 * raw_t);
                            let shift = 4.0 * t_hover;
                            let row = row_base.translate(vec2(shift, 0.0));
                            if t_hover > 0.01 {
                                fill_only(
                                    ui.painter(),
                                    row_base,
                                    12.,
                                    Color32::from_white_alpha((11.0 * t_hover).round() as u8),
                                    rgba(0, 245, 212, (64.0 * t_hover).round() as u8),
                                );
                            }
                            let badge = rect(row.min, 14., 12., 42., 42.);
                            if t_hover > 0.01 {
                                ui.painter().rect_filled(
                                    badge.expand(3.0),
                                    14.,
                                    rgba(0, 245, 212, (16.0 * t_hover).round() as u8),
                                );
                            }
                            fill_only(
                                ui.painter(),
                                badge,
                                11.,
                                mix_rgba(Color32::from_white_alpha(10), rgba(0, 245, 212, 32), t_hover),
                                mix_rgba(Color32::from_white_alpha(21), rgba(0, 245, 212, 115), t_hover),
                            );
                            icon(
                                ui.painter(),
                                self.art.as_ref().unwrap(),
                                index,
                                badge.center(),
                                20.,
                                mix(MUTED, CYAN, t_hover),
                            );
                            let right_reserve = if index == 4 && row_base.width() > 380. { 116. } else { 34. };
                            let content = ui.painter().with_clip_rect(Rect::from_min_max(
                                row.min + vec2(70., 0.),
                                row_base.max - vec2(right_reserve, 0.),
                            ));
                            let at = row.min + vec2(70., 23.);
                            label(&content, at, Align2::LEFT_CENTER, &t(title), 14.5, true, INK);
                            label(
                                &content,
                                at + vec2(0., 19.),
                                Align2::LEFT_CENTER,
                                &t(desc),
                                12.0,
                                false,
                                MUTED,
                            );
                            if index == 4 && row_base.width() > 380. {
                                let chip = rect(row_base.right_top(), -108., 21., 76., 24.);
                                fill_only(ui.painter(), chip, 12., rgba(0, 245, 212, 30), rgba(0, 245, 212, 92));
                                label(
                                    ui.painter(),
                                    chip.center(),
                                    Align2::CENTER_CENTER,
                                    self.ui_settings.language.pill_label(),
                                    11.,
                                    true,
                                    CYAN,
                                );
                            }
                            chevron(
                                ui.painter(),
                                pos2(row_base.right() - 19. + shift, row_base.center().y),
                                1.,
                                8.,
                                mix(PLACEHOLDER, CYAN, t_hover),
                            );
                            if response.clicked() {
                                self.dialog.page = Some(index);
                                self.dialog.appearance_sec = None;
                                self.dialog.result_focus = None;
                                if index == 5 {
                                    self.dialog.laika_started = Some(Instant::now());
                                    self.dialog.laika_skipped = false;
                                }
                                self.dirty = true;
                            }
                        }
                    }
                    if let Some(e) = self.profile_error.as_ref().or(self.data.error.as_ref()) {
                        ui.label(text(e, 13., false, Color32::LIGHT_RED));
                    }
                });
        });

        if self.dialog.avatar_menu {
            let menu = rect(
                origin,
                (w * 0.5 + dia * 0.5 - 8.).min(w - 182.),
                cover_h + 10.,
                168.,
                78.,
            );
            shadow(ui.painter(), menu, 10., 14);
            fill_only(ui.painter(), menu, 10., SURFACE, FIELD_EDGE);
            cmd.avatar |= button(ui, rect(menu.min, 6., 5., 156., 31.), "Cambiar avatar", false);
            cmd.avatar_clear |= button(ui, rect(menu.min, 6., 41., 156., 31.), "Restaurar avatar", false);
            if cmd.avatar || cmd.avatar_clear {
                self.dialog.avatar_menu = false;
                self.dirty = true;
            }
        }

        if self.dialog.account_dropdown {
            self.account_dropdown_ui(ui, pos2(area.center().x, handle_y + 12.0), cmd);
        }
    }

    fn account_dropdown_ui(&mut self, ui: &mut Ui, anchor_top: Pos2, cmd: &mut Actions) {
        let count = self.data.accounts.len().max(1);
        let list_h = (count as f32 * 36.0).min(180.0);
        let total_h = 28.0 + list_h + 12.0 + 34.0 + if self.data.active.is_empty() { 0.0 } else { 34.0 } + 12.0;
        let pop = Rect::from_min_size(pos2(anchor_top.x - 135.0, anchor_top.y), vec2(270.0, total_h));
        shadow(ui.painter(), pop, 12.0, 20);
        fill_only(ui.painter(), pop, 12.0, Color32::from_rgb(13, 20, 42), rgba(0, 245, 212, 95));
        label(
            ui.painter(),
            pop.min + vec2(14.0, 14.0),
            Align2::LEFT_CENTER,
            &t("CUENTAS").to_uppercase(),
            10.5,
            true,
            PLACEHOLDER,
        );
        let list_box = Rect::from_min_size(pop.min + vec2(8.0, 26.0), vec2(254.0, list_h));
        let accounts_snapshot = self.data.accounts.clone();
        inside(ui, list_box, "acct-drop-list", |ui| {
            egui::ScrollArea::vertical()
                .id_salt("acct-drop-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if accounts_snapshot.is_empty() {
                        ui.label(text(&t("No hay otras cuentas registradas"), 11.5, false, MUTED));
                    }
                    for acc in &accounts_snapshot {
                        let is_cur = acc.username.eq_ignore_ascii_case(&self.data.active);
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                        let del_r = Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(22.0));
                        let sel_r = Rect::from_min_max(row.min, pos2(del_r.left() - 2.0, row.bottom()));
                        let sel_resp = click(ui, sel_r, ("acct-sel", &acc.username));
                        let del_resp = click(ui, del_r, ("acct-del", &acc.username));
                        if is_cur || sel_resp.hovered() {
                            fill_only(
                                ui.painter(),
                                row,
                                8.0,
                                rgba(0, 245, 212, if is_cur { 36 } else { 24 }),
                                rgba(0, 245, 212, if is_cur { 125 } else { 76 }),
                            );
                        }
                        label(
                            &ui.painter().with_clip_rect(sel_r.with_max_x(sel_r.right() - if is_cur { 58.0 } else { 6.0 })),
                            row.left_center() + vec2(10.0, 0.0),
                            Align2::LEFT_CENTER,
                            acc.label(),
                            13.0,
                            is_cur,
                            if is_cur || sel_resp.hovered() { CYAN } else { INK },
                        );
                        if is_cur {
                            label(ui.painter(), pos2(del_r.left() - 6.0, row.center().y), Align2::RIGHT_CENTER, &t("● Activo"), 10.0, true, CYAN);
                        }
                        cross(
                            ui.painter(),
                            del_r.center(),
                            7.5,
                            1.4,
                            if del_resp.hovered() { Color32::from_rgb(248, 113, 113) } else { PLACEHOLDER },
                        );
                        if sel_resp.clicked() && !is_cur {
                            cmd.select_account = Some(acc.username.clone());
                            self.dialog.account_dropdown = false;
                            self.dirty = true;
                        }
                        if del_resp.clicked() {
                            cmd.delete_account = Some(acc.username.clone());
                            self.dialog.account_dropdown = false;
                            self.dirty = true;
                        }
                    }
                });
        });
        let div_y = list_box.bottom() + 6.0;
        let add_btn = Rect::from_min_size(pos2(pop.left() + 8.0, div_y + 6.0), vec2(254.0, 30.0));
        if button(ui, add_btn, "+ Agregar otra cuenta", false) {
            self.dialog.page = Some(0);
            self.dialog.appearance_sec = None;
            self.dialog.account_add = true;
            self.dialog.account_dropdown = false;
            self.dirty = true;
        }
        if !self.data.active.is_empty() {
            let out_btn = Rect::from_min_size(pos2(pop.left() + 8.0, add_btn.bottom() + 4.0), vec2(254.0, 30.0));
            let or = click(ui, out_btn, "drop-logout");
            fill_only(
                ui.painter(),
                out_btn,
                8.0,
                if or.hovered() { rgba(239, 68, 68, 52) } else { Color32::TRANSPARENT },
                if or.hovered() { rgba(239, 68, 68, 120) } else { Color32::TRANSPARENT },
            );
            label(ui.painter(), out_btn.center(), Align2::CENTER_CENTER, &t("Cerrar sesión"), 12.5, true, Color32::from_rgb(248, 113, 113));
            if or.clicked() {
                cmd.sign_out = true;
                self.dialog.account_dropdown = false;
                self.dirty = true;
            }
        }
    }

    fn search_ui(&mut self, ui: &mut Ui, query: &str, submit: bool) {
        let found = results(query);
        if found.is_empty() {
            ui.label(text(
                &t("No encontramos ajustes para esta búsqueda."),
                14.,
                false,
                MUTED,
            ));
            return;
        }
        self.dialog.result_position = self.dialog.result_position.min(found.len() - 1);
        let active = self.dialog.result_position;
        let mut picked = submit.then(|| found[active]);
        for (idx, item) in found.into_iter().enumerate() {
            let (area, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 51.), Sense::click());
            let hot = response.hovered() || idx == active;
            let raw_t = ui.ctx().animate_bool_with_time(
                response.id.with("search-hover"),
                hot,
                if self.reduced_motion { 0.0 } else { 0.16 },
            );
            let t_hover = raw_t * raw_t * (3.0 - 2.0 * raw_t);
            let shift = 3.0 * t_hover;
            if t_hover > 0.01 {
                fill_only(
                    ui.painter(),
                    area,
                    9.,
                    Color32::from_rgba_premultiplied(
                        (ROW.r() as f32 * t_hover).round() as u8,
                        (ROW.g() as f32 * t_hover).round() as u8,
                        (ROW.b() as f32 * t_hover).round() as u8,
                        (ROW.a() as f32 * t_hover).round() as u8,
                    ),
                    Color32::from_rgba_premultiplied(
                        (40.0 * t_hover).round() as u8,
                        (38.0 * t_hover).round() as u8,
                        (77.0 * t_hover).round() as u8,
                        (255.0 * t_hover).round() as u8,
                    ),
                );
            }
            let p = ui.painter_at(area.shrink2(vec2(8., 0.)));
            label(
                &p,
                area.min + vec2(13. + shift, 15.),
                Align2::LEFT_CENTER,
                &t(item.title),
                14.,
                true,
                INK,
            );
            let sub_lbl = if let Some(sec) = item.sub_sec {
                format!("{} \\ {}", t(NAV[item.page].0), t(sec.title()))
            } else {
                t(NAV[item.page].0).into_owned()
            };
            label(
                &p,
                area.min + vec2(13. + shift, 34.),
                Align2::LEFT_CENTER,
                &sub_lbl,
                12.,
                false,
                MUTED,
            );
            chevron(
                &p,
                area.right_center() - vec2(12. - shift, 0.),
                1.,
                8.,
                mix(MUTED, CYAN, t_hover),
            );
            if response.clicked() {
                picked = Some(item);
            }
            if idx == active
                && ui.input(|i| {
                    i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowUp)
                })
            {
                response.scroll_to_me(None);
            }
        }
        if let Some(item) = picked {
            self.dialog.page = Some(item.page);
            self.dialog.appearance_sec = item.sub_sec;
            if item.page == 5 {
                self.dialog.laika_started = Some(Instant::now());
                self.dialog.laika_skipped = false;
            }
            self.dialog.search.clear();
            self.dialog.result_focus = Some(item.key);
            if item.key == "avatar" {
                self.dialog.avatar_menu = true;
            }
            self.dirty = true;
        }
    }

    fn crop_controls(&mut self, ui: &mut Ui, cmd: &mut Actions) {
        let Some(crop) = &mut self.crop_edit else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.label(text(&t("AJUSTAR ENCUADRE DE PORTADA"), 14.5, true, CYAN));
        ui.label(text(
            &t("Arrastra con el ratón para reposicionar y desliza el zoom para encuadrar la imagen antes de aplicarla."),
            12.0,
            false,
            MUTED,
        ));

        let panel = egui::Frame::NONE
            .fill(rgba(15, 22, 42, 185))
            .stroke(Stroke::new(1.0, Color32::from_white_alpha(22)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 12));
        panel.show(ui, |ui| {
            ui.set_width((ui.available_width() - 2.0).max(120.0));
            ui.horizontal(|ui| {
                ui.label(text(&t("Zoom"), 12.5, true, INK));
                let out_r = ui.allocate_space(vec2(28.0, 28.0)).1;
                if button(ui, out_r, "−", false) {
                    crop.zoom = (crop.zoom - 0.20).clamp(1.0, 6.0);
                    self.dirty = true;
                }
                let mut z_pct = (crop.zoom * 100.0).round() as i32;
                if ui
                    .add(egui::Slider::new(&mut z_pct, 100..=300).show_value(false))
                    .changed()
                {
                    crop.zoom = (z_pct as f32 / 100.0).clamp(1.0, 6.0);
                    self.dirty = true;
                }
                let in_r = ui.allocate_space(vec2(28.0, 28.0)).1;
                if button(ui, in_r, "+", false) {
                    crop.zoom = (crop.zoom + 0.20).clamp(1.0, 6.0);
                    self.dirty = true;
                }
                ui.label(text(&format!("{}%", (crop.zoom * 100.0).round() as i32), 12.0, true, CYAN));
            });

            if matches!(self.data.cover, Some(Cover::Video(_))) {
                ui.horizontal(|ui| {
                    ui.label(text("Inicio (s)", 12.0, false, MUTED));
                    ui.add(egui::DragValue::new(&mut crop.start_time).range(0. ..=86400.).speed(0.1));
                    ui.label(text("Duración (s)", 12.0, false, MUTED));
                    ui.add(egui::DragValue::new(&mut crop.duration).range(0.1..=86400.).speed(0.1));
                });
            }

            ui.horizontal_wrapped(|ui| {
                let r1 = ui.allocate_space(vec2(96.0, 30.0)).1;
                if button(ui, r1, "Centrar", false) {
                    crop.pos_x = 50.0;
                    crop.pos_y = 50.0;
                    self.dirty = true;
                }
                let r2 = ui.allocate_space(vec2(168.0, 30.0)).1;
                cmd.cover |= button(ui, r2, "Seleccionar otra imagen", false);
                let r3 = ui.allocate_space(vec2(124.0, 30.0)).1;
                let del = click(ui, r3, "btn-cover-remove");
                fill_only(
                    ui.painter(),
                    r3,
                    7.0,
                    if del.hovered() { rgba(239, 68, 68, 48) } else { Color32::from_white_alpha(12) },
                    if del.hovered() { rgba(239, 68, 68, 110) } else { Color32::from_white_alpha(25) },
                );
                label(
                    ui.painter(),
                    r3.center(),
                    Align2::CENTER_CENTER,
                    &t("Quitar portada"),
                    11.5,
                    true,
                    if del.hovered() { Color32::from_rgb(248, 113, 113) } else { MUTED },
                );
                cmd.cover_clear |= del.clicked();
            });
        });

        ui.horizontal(|ui| {
            let r = ui.allocate_space(vec2(102., 36.)).1;
            cmd.crop_cancel |= button(ui, r, "Cancelar", false);
            let r = ui.allocate_space(vec2(204., 36.)).1;
            cmd.crop_done |= button(ui, r, "Guardar y Aplicar Portada", true);
        });
    }

    fn settings_detail(
        &mut self,
        ui: &mut Ui,
        page: usize,
        border_phase: f32,
        cmd: &mut Actions,
    ) {
        ui.spacing_mut().item_spacing.y = 8.;
        match page {
            0 => {
                if !self.loaded {
                    ui.spinner();
                    return;
                }
                if let Some(a) = self
                    .data
                    .accounts
                    .iter()
                    .find(|a| a.username == self.data.active)
                {
                    let edit = self.identity_edit.get_or_insert_with(|| storage::Identity {
                        display_name: a.display_name.clone(),
                        status_quote: a.status_quote.clone(),
                    });
                    setting_anchor(
                        ui,
                        &mut self.dialog.result_focus,
                        "display-name",
                        "Nombre para Mostrar (Display Name)",
                        13.,
                    );
                    let area = ui.allocate_space(vec2(ui.available_width(), 36.)).1;
                    skin_input_frame(ui, area, FIELD_EDGE);
                    let name = edit_field_in(
                        ui,
                        area,
                        "display-name",
                        &mut edit.display_name,
                        &t("Apodo"),
                        35,
                    );
                    ui.label(text(
                        &t("Tu nombre visible en la interfaz del lanzador y en la cabecera."),
                        11.5,
                        false,
                        PLACEHOLDER,
                    ));

                    setting_anchor(
                        ui,
                        &mut self.dialog.result_focus,
                        "handle",
                        "Nombre de Usuario / Handle",
                        13.,
                    );
                    let area = ui.allocate_space(vec2(ui.available_width(), 36.)).1;
                    skin_input_frame(ui, area, FIELD_EDGE);
                    label(
                        ui.painter(),
                        area.left_center() + vec2(12., 0.),
                        Align2::LEFT_CENTER,
                        &a.username,
                        14.,
                        false,
                        INK,
                    );
                    ui.label(text(
                        &t("Tu identificador de jugador (@handle) para servidores y amigos."),
                        11.5,
                        false,
                        PLACEHOLDER,
                    ));

                    setting_anchor(
                        ui,
                        &mut self.dialog.result_focus,
                        "status-quote",
                        "Frase de Estado (Bocadillo de perfil)",
                        13.,
                    );
                    let area = ui.allocate_space(vec2(ui.available_width(), 64.)).1;
                    skin_input_frame(ui, area, FIELD_EDGE);
                    let quote = ui.place(
                        area.shrink(6.),
                        egui::TextEdit::multiline(&mut edit.status_quote)
                            .id_salt("status-quote")
                            .hint_text(t("Escribe tu frase de estado..."))
                            .font(font(14., false))
                            .frame(egui::Frame::NONE)
                            .char_limit(120)
                            .desired_rows(2)
                            .desired_width(area.width() - 12.),
                    );
                    ui.label(text(
                        &t("Aparece en el bocadillo de pensamiento sobre tu avatar."),
                        11.5,
                        false,
                        PLACEHOLDER,
                    ));

                    let changed = (edit.display_name != a.display_name)
                        || (edit.status_quote != a.status_quote);
                    if changed {
                        let save = ui.allocate_space(vec2(146., 35.)).1;
                        cmd.identity_save |= button(ui, save, "Guardar perfil", true)
                            || (name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    } else if quote.changed() || name.changed() {
                        self.dirty = true;
                    }
                }

                ui.add_space(6.0);
                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    let r = ui.allocate_space(vec2(168., 34.)).1;
                    if button(ui, r, "+ Agregar otra cuenta", false) {
                        self.dialog.account_add = !self.dialog.account_add;
                        self.dirty = true;
                    }
                    if !self.data.active.is_empty() {
                        let r = ui.allocate_space(vec2(130., 34.)).1;
                        let lo = click(ui, r, "acct-logout-danger");
                        fill_only(
                            ui.painter(),
                            r,
                            8.0,
                            if lo.hovered() { rgba(239, 68, 68, 64) } else { rgba(239, 68, 68, 38) },
                            if lo.hovered() { rgba(239, 68, 68, 155) } else { rgba(239, 68, 68, 90) },
                        );
                        label(
                            ui.painter(),
                            r.center(),
                            Align2::CENTER_CENTER,
                            &t("Cerrar sesión"),
                            13.0,
                            true,
                            if lo.hovered() { Color32::WHITE } else { Color32::from_rgb(252, 165, 165) },
                        );
                        if lo.clicked() {
                            self.remove_confirm = !self.remove_confirm;
                            self.dirty = true;
                        }
                    }
                });
                if self.remove_confirm && !self.data.active.is_empty() {
                    ui.label(text(
                        &t("¿Cerrar la sesión de esta cuenta en el launcher?"),
                        13.,
                        false,
                        MUTED,
                    ));
                    let r = ui.allocate_space(vec2(132., 34.)).1;
                    cmd.sign_out |= button(ui, r, "Cerrar sesión", true);
                }
                if self.dialog.account_add || self.data.active.is_empty() {
                    ui.horizontal(|ui| {
                        let area = ui
                            .allocate_space(vec2((ui.available_width() - 112.).max(92.), 36.))
                            .1;
                        skin_input_frame(ui, area, FIELD_EDGE);
                        let input = edit_field_in(
                            ui,
                            area,
                            "new-account",
                            &mut self.new_account,
                            &t("Nombre de Minecraft"),
                            16,
                        );
                        let add = ui.allocate_space(vec2(100., 36.)).1;
                        cmd.add |= button(ui, add, "Agregar", true)
                            || (input.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    });
                }
                if self.data.accounts.len() > 1 || self.data.active.is_empty() {
                    for a in &self.data.accounts {
                        if a.username == self.data.active {
                            continue;
                        }
                        let r = ui.allocate_space(vec2(ui.available_width(), 36.)).1;
                        if button(ui, r, &format!("{}  @{}", a.label(), a.username), false) {
                            cmd.select_account = Some(a.username.clone());
                        }
                    }
                }
            }
            1 => self.instances_ui(ui, cmd),
            2 => self.appearance_ui(ui, border_phase, cmd),
            3 => self.system_ui(ui),
            4 => {
                setting_anchor(
                    ui,
                    &mut self.dialog.result_focus,
                    "language",
                    "Idioma de la interfaz",
                    13.5,
                );
                let mut lang = self.ui_settings.language;
                let prev = lang;
                egui::ComboBox::from_id_salt("setting-launcher-language")
                    .width(ui.available_width())
                    .selected_text(match lang {
                        Lang::Es => "Español (Latinoamérica / España)",
                        Lang::En => "English (US)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut lang, Lang::Es, "Español (Latinoamérica / España)");
                        ui.selectable_value(&mut lang, Lang::En, "English (US)");
                    });
                if lang != prev {
                    self.ui_settings.language = lang;
                    self.save_ui_settings();
                    self.dirty = true;
                }
                ui.label(text(
                    &t("Cambia el idioma de los menús, diálogos y notificaciones del lanzador."),
                    12.0,
                    false,
                    MUTED,
                ));
            }
            _ => {}
        }
    }
}

fn edit_field_in(
    ui: &mut Ui,
    field: Rect,
    id: &'static str,
    value: &mut String,
    hint: &str,
    limit: usize,
) -> Response {
    edit(
        ui,
        Rect::from_center_size(field.center(), vec2(field.width() - 20., 23.)),
        id,
        value,
        hint,
        limit,
        Align::Min,
    )
}

impl Profile {
    fn friends_ui(&mut self, ui: &mut Ui, area: Rect, cmd: &mut Actions) {
        let art = self.art.as_ref().unwrap();
        let origin = area.min;
        let w = area.width();
        let h = area.height();
        let p = ui.painter();
        pill(p, rect(origin, 24., 16., 89., 34.), "AMIGOS", true);
        cmd.close |= close_x(ui, rect(origin, w - 48., 9., 43., 35.));

        let pad = if w > 625. { 24. } else { 12. };
        let gap = if w > 625. { 32. } else { 15. };
        let content_w = w - pad * 2. - gap;
        let left_w = content_w * 5. / 9.;
        let right_w = content_w - left_w;
        let left = rect(origin, pad, 70., left_w, h - 87.);
        let right = rect(origin, pad + left_w + gap, 70., right_w, h - 87.);
        let title = label(
            ui.painter(),
            left.min,
            Align2::LEFT_TOP,
            "Tus amigos",
            20.,
            true,
            INK,
        );
        if let Some(count) = self
            .friends
            .as_ref()
            .map(|s| s.friends.len())
            .filter(|n| *n != 0)
        {
            label(
                ui.painter(),
                pos2(title.right() + 5., title.top() + 5.),
                Align2::LEFT_TOP,
                &format!("({count})"),
                15.,
                false,
                MUTED,
            );
        }
        label(
            ui.painter(),
            right.min,
            Align2::LEFT_TOP,
            "Agregar amigo",
            20.,
            true,
            INK,
        );
        let primed = self.loaded && !self.data.active.is_empty();
        inside(
            ui,
            left.shrink2(vec2(0., 1.)).with_min_y(left.top() + 38.),
            "friends-list",
            |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                egui::ScrollArea::vertical()
                    .id_salt(("list", self.dialog.generation))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.loaded || (self.friends.is_none() && self.friend_pending) {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(text("Cargando amigos…", 13., false, MUTED));
                            });
                            return;
                        }
                        if !primed {
                            ui.label(text(
                                "Inicia sesión con una cuenta para usar Amigos.",
                                14.,
                                false,
                                MUTED,
                            ));
                            return;
                        }
                        let Some(state) = &self.friends else { return };
                        if !state.requests.is_empty() {
                            ui.label(text("Quieren ser tus amigos", 13., true, MUTED));
                        }
                        for req in &state.requests {
                            friend_row(
                                ui,
                                art,
                                &self.friend_heads,
                                &req.from,
                                &[("Aceptar", "accept"), ("Rechazar", "decline")],
                                self.friend_pending,
                                cmd,
                            );
                        }
                        if state.friends.is_empty() {
                            let (box_, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 120.),
                                Sense::hover(),
                            );
                            fill_only(ui.painter(), box_, 13., ROW, Color32::from_rgb(32, 31, 52));
                            icon(
                                ui.painter(),
                                art,
                                9,
                                pos2(box_.center().x, box_.top() + 35.),
                                27.,
                                PLACEHOLDER,
                            );
                            let message = "Todavía no tienes amigos en Ika";
                            label(
                                ui.painter(),
                                pos2(box_.center().x, box_.top() + 68.),
                                Align2::CENTER_CENTER,
                                message,
                                14.,
                                true,
                                INK,
                            );
                            label(
                                ui.painter(),
                                pos2(box_.center().x, box_.top() + 93.),
                                Align2::CENTER_CENTER,
                                "Agrega a alguien a la derecha.",
                                13.,
                                false,
                                MUTED,
                            );
                        }
                        for who in &state.friends {
                            friend_row(
                                ui,
                                art,
                                &self.friend_heads,
                                who,
                                &[("Quitar", "remove")],
                                self.friend_pending || self.friend_remove.is_some(),
                                cmd,
                            );
                        }
                    });
            },
        );

        let check = rect(right.min, 0., right.height() - 22., right.width(), 22.);
        let strip = rect(
            right.min,
            0.,
            34.,
            right.width(),
            (right.height() - 56.).max(1.),
        );
        inside(ui, strip, "friend-form-scroll", |ui| {
            egui::ScrollArea::vertical().id_salt(("form",self.dialog.generation)).auto_shrink([false,false]).show(ui,|ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                ui.add(egui::Label::new(text("Escribe su nombre de jugador. Le llegará una notificación al instante.",13.,false,MUTED)).wrap());
                ui.add_space(10.);
                let card = ui.allocate_space(vec2(ui.available_width(),239.)).1;
                fill_only(ui.painter(),card,16.,Color32::from_rgb(14,9,37),Color32::from_rgb(43,26,77));
                let icon_box = Rect::from_center_size(pos2(card.center().x,card.top()+65.),Vec2::splat(84.));
                ui.painter().rect_filled(icon_box,20.,Color32::from_rgb(22,18,48));
                let target_key = self.friend_target.trim().to_ascii_lowercase();
                if let Some(Some(head_tex)) = self.friend_heads.get(&target_key) {
                    pixel_head(ui.painter(),head_tex,icon_box.shrink(6.),15.);
                } else {
                    icon(ui.painter(),art,8,icon_box.center(),40.,Color32::from_rgb(113,98,171));
                }
                let input = rect(card.min,21.,123.,card.width()-42.,41.);
                skin_input_frame(ui,input,FIELD_EDGE);
                let response = edit(ui,Rect::from_center_size(input.center(),vec2(input.width()-10.,22.)),"friend-name",&mut self.friend_target,"Nombre de jugador",16,Align::Center);
                if self.dialog.focus_friend && primed {
                    response.request_focus();
                    self.dialog.focus_friend = false;
                    self.dirty = true;
                }
                if response.changed() {
                    self.friend_error = None;
                    self.dialog.target = Some(Instant::now()+Duration::from_millis(350));
                }
                let send = rect(card.min,21.,174.,card.width()-42.,44.);
                let caption = if self.friend_mutating { "Enviando…" } else { "Enviar solicitud" };
                if (button(ui,send,caption,true) || (response.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter))))
                      && primed && !self.friend_pending && self.friend_remove.is_none() {
                    let target = self.friend_target.trim();
                    let error = if !crate::minecraft::valid_username(target) {
                        Some("Escribe un nombre de jugador de 2 a 16 caracteres.")
                    } else if target.eq_ignore_ascii_case(&self.data.active) {
                        Some("No puedes añadirte a ti mismo.")
                    } else if self.friends.as_ref().is_some_and(|s| s.friends.iter().any(|n|n.eq_ignore_ascii_case(target))) {
                        Some("Ese jugador ya está en tus amigos.")
                    } else if self.friends.as_ref().is_some_and(|s| s.sent.iter().any(|n|n.eq_ignore_ascii_case(target))) {
                        Some("Ya enviaste una solicitud a ese jugador.")
                    } else { None };
                    if let Some(error) = error { self.friend_error = Some(error.into()); self.dirty = true; }
                    else { cmd.friend=Some(("request",target.to_owned())); }
                }
                if let Some(error) = &self.friend_error { ui.label(text(error,13.,false,Color32::LIGHT_RED)); }
                if let Some(state) = &self.friends && !state.sent.is_empty() {
                    ui.label(text("Esperando respuesta",13.,true,MUTED));
                    for who in &state.sent {
                        friend_row(ui,art,&self.friend_heads,who,&[("Cancelar","cancel")],self.friend_pending,cmd);
                    }
                }
            });
        });
        let response = ui
            .interact(check, ui.id().with("instance-autoaccept"), Sense::hover())
            ;
        let _ = response;
        let mark = rect(check.min, 0., 5., 12., 12.);
        fill_only(
            ui.painter(),
            mark,
            2.,
            Color32::from_rgb(222, 222, 234),
            Color32::from_rgb(134, 135, 161),
        );
        if self.data.friends_autoaccept {
            ui.painter().add(egui::Shape::line(
                vec![
                    mark.min + vec2(2.5, 5.5),
                    mark.min + vec2(5., 8.),
                    mark.min + vec2(9.5, 3.),
                ],
                Stroke::new(1.5, Color32::from_rgb(73, 36, 143)),
            ));
        }
        label(
            &ui.painter_at(check),
            check.left_center() + vec2(21., 0.),
            Align2::LEFT_CENTER,
            "Instalar sin preguntar las instancias que me envíen mis amigos",
            12.,
            false,
            MUTED,
        );

        if cmd
            .friend
            .as_ref()
            .is_some_and(|(action, _)| *action == "remove")
        {
            self.friend_remove = cmd.friend.take().map(|(_, who)| who);
            self.dirty = true;
        }
        if let Some(who) = self.friend_remove.clone() {
            let r = Rect::from_center_size(area.center(), vec2((w - 30.).min(392.), 162.));
            ui.painter()
                .rect_filled(area.shrink(2.), 14., Color32::from_black_alpha(145));
            shadow(ui.painter(), r, 14., 16);
            fill_only(ui.painter(), r, 14., SURFACE, FIELD_EDGE);
            label(
                ui.painter(),
                r.min + vec2(17., 22.),
                Align2::LEFT_TOP,
                "QUITAR AMIGO",
                14.,
                true,
                CYAN,
            );
            label(
                ui.painter(),
                r.min + vec2(17., 58.),
                Align2::LEFT_TOP,
                &format!("¿Quitar a {who} de tus amigos?"),
                16.,
                true,
                INK,
            );
            if button(
                ui,
                rect(r.right_bottom(), -111., -50., 93., 35.),
                "Quitar",
                true,
            ) {
                cmd.friend = Some(("remove", who));
                self.friend_remove = None;
                self.dirty = true;
            }
            if button(
                ui,
                rect(r.right_bottom(), -222., -50., 102., 35.),
                "Cancelar",
                false,
            ) {
                self.friend_remove = None;
                self.dirty = true;
            }
        }
    }
}

fn friend_row(
    ui: &mut Ui,
    art: &Art,
    heads: &std::collections::BTreeMap<String, Option<TextureHandle>>,
    who: &str,
    buttons: &[(&str, &'static str)],
    busy: bool,
    cmd: &mut Actions,
) {
    let (row, hover) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::hover());
    let hovered = hover.contains_pointer();
    ui.painter().rect_filled(
        row,
        12.,
        if hovered {
            Color32::from_rgb(20, 19, 43)
        } else {
            ROW
        },
    );
    let icon_box = rect(row.min, 8., 8., 36., 36.);
    if let Some(Some(tex)) = heads.get(&who.to_ascii_lowercase()) {
        pixel_head(ui.painter(), tex, icon_box, 8.);
    } else {
        icon(
            ui.painter(),
            art,
            8,
            icon_box.center(),
            24.,
            Color32::from_rgb(112, 96, 168),
        );
    }
    let show_actions = hovered || buttons[0].1 != "remove";
    let compact = row.width() < 290.;
    let bw = if compact { 62. } else { 78. };
    let text_right = row.right()
        - 8.
        - if show_actions {
            buttons.len() as f32 * (bw + 4.)
        } else {
            0.
        };
    let clip = Rect::from_min_max(row.min + vec2(53., 0.), pos2(text_right, row.bottom()));
    let painter = ui.painter_at(clip);
    label(
        &painter,
        row.left_center() + vec2(56., 0.),
        Align2::LEFT_CENTER,
        who,
        15.5,
        true,
        INK,
    );
    if show_actions && !busy {
        ui.push_id((who, buttons[0].1), |ui| {
            for (index, &(title, action)) in buttons.iter().rev().enumerate() {
                let r = rect(
                    row.right_top(),
                    -8. - (bw + 4.) * index as f32 - bw,
                    11.,
                    bw,
                    30.,
                );
                if button(ui, r, title, action == "accept") {
                    cmd.friend = Some((action, who.to_owned()));
                }
            }
        });
    }
}

impl Dialog {
    pub(super) fn contains(&self, point: Pos2) -> bool {
        self.surface.is_none_or(|rect| rect.contains(point))
    }
    pub(super) fn target_deadline(&self) -> Option<Instant> {
        self.target
    }
    pub(super) fn take_target(&mut self, now: Instant) -> bool {
        if self.target.is_some_and(|t| t <= now) {
            self.target = None;
            true
        } else {
            false
        }
    }
}

impl Profile {
    fn instances_ui(&mut self, ui: &mut Ui, cmd: &mut Actions) {
        let path = crate::minecraft::instances_root();
        setting_anchor(
            ui,
            &mut self.dialog.result_focus,
            "instance-folder",
            "Carpeta raíz de Instancias / Minecraft",
            13.,
        );
        ui.horizontal(|ui| {
            let r = ui
                .allocate_space(vec2((ui.available_width() - 178.).max(95.), 36.))
                .1;
            skin_input_frame(ui, r, FIELD_EDGE);
            label(
                &ui.painter_at(r.shrink(5.)),
                r.left_center() + vec2(10., 0.),
                Align2::LEFT_CENTER,
                &path.to_string_lossy(),
                13.5,
                false,
                INK,
            );
            let apply = ui.allocate_space(vec2(92., 36.)).1;
            cmd.browse_instances |= button(ui, apply, "Explorar...", false);
            let open = ui.allocate_space(vec2(72., 36.)).1;
            let op_r = click(ui, open, "btn-open-inst-root");
            fill_only(
                ui.painter(),
                open,
                8.0,
                if op_r.hovered() { rgba(0, 245, 212, 58) } else { rgba(0, 245, 212, 28) },
                if op_r.hovered() { CYAN } else { rgba(0, 245, 212, 110) },
            );
            label(
                ui.painter(),
                open.center(),
                Align2::CENTER_CENTER,
                &t("Abrir"),
                13.5,
                true,
                if op_r.hovered() { Color32::WHITE } else { CYAN },
            );
            if op_r.clicked() {
                let wide = windows::core::HSTRING::from(path.as_os_str());
                crate::dock::open_url(windows::core::PCWSTR(wide.as_ptr()));
            }
        });
        ui.label(text(
            &t("Ubicación donde se almacenan las instancias, recursos y configuraciones."),
            12.,
            false,
            MUTED,
        ));
        ui.add_space(10.);
        setting_anchor(
            ui,
            &mut self.dialog.result_focus,
            "launch-window-action",
            "Al iniciar el juego",
            13.,
        );
        let mut action = self.ui_settings.close_action;
        let old = action;
        egui::ComboBox::from_id_salt("launch-window-action")
            .width(ui.available_width())
            .selected_text(t(action.label()).into_owned())
            .show_ui(ui, |ui| {
                for cand in [CloseAction::Keep, CloseAction::Hide, CloseAction::Close] {
                    ui.selectable_value(&mut action, cand, t(cand.label()).into_owned());
                }
            });
        if action != old {
            self.ui_settings.close_action = action;
            self.save_ui_settings();
            cmd.app = Some(AppAction::GameWindow(action));
            self.dirty = true;
        }
        ui.label(text(
            &t("Acción que realiza el launcher al ejecutar Minecraft."),
            12.,
            false,
            MUTED,
        ));
    }

    fn system_ui(&mut self, ui: &mut Ui) {
        let state = self.system_autostart.get_or_insert_with(autostart_state);
        let width = ui.available_width();
        let r = ui.allocate_space(vec2(width, 68.)).1;
        scroll_to(ui, &mut self.dialog.result_focus, "autostart", r);
        fill_only(ui.painter(), r, 10., Color32::from_white_alpha(8), Color32::from_white_alpha(20));
        label(
            &ui.painter_at(r.shrink2(vec2(13., 0.))),
            r.min + vec2(14., 13.),
            Align2::LEFT_TOP,
            &t("Abrir Ika automáticamente al arrancar el ordenador"),
            13.5,
            true,
            INK,
        );
        label(
            &ui.painter_at(r.shrink2(vec2(13., 0.))),
            r.min + vec2(14., 36.),
            Align2::LEFT_TOP,
            &t("Ika se abre solo cuando inicias sesión en Windows."),
            11.5,
            false,
            MUTED,
        );
        match state {
            Ok(on) => {
                let mut want = *on;
                let cb = Rect::from_center_size(pos2(r.right() - 24., r.center().y), Vec2::splat(20.));
                if cyber_checkbox(ui, cb, "cb-autostart", &mut want) {
                    match set_autostart(want) {
                        Ok(()) => {
                            *on = want;
                            self.profile_error = None;
                        }
                        Err(e) => self.profile_error = Some(e),
                    }
                    self.dirty = true;
                }
            }
            Err(e) => {
                ui.label(text(e, 13., false, MUTED));
            }
        }

        ui.add_space(6.);
        let r = ui.allocate_space(vec2(width, 68.)).1;
        scroll_to(ui, &mut self.dialog.result_focus, "oneko", r);
        fill_only(ui.painter(), r, 10., Color32::from_white_alpha(8), Color32::from_white_alpha(20));
        label(
            &ui.painter_at(r.shrink2(vec2(13., 0.))),
            r.min + vec2(14., 13.),
            Align2::LEFT_TOP,
            &t("Oneko · Mascota de escritorio"),
            13.5,
            true,
            INK,
        );
        label(
            &ui.painter_at(r.shrink2(vec2(13., 0.))),
            r.min + vec2(14., 36.),
            Align2::LEFT_TOP,
            &t("Gatito de kyrie25 que sigue el cursor. Clic derecho cambia color, doble clic duerme."),
            11.5,
            false,
            MUTED,
        );
        let mut oneko_enabled = self.oneko.config.enabled;
        let cb = Rect::from_center_size(pos2(r.right() - 24., r.center().y), Vec2::splat(20.));
        if cyber_checkbox(ui, cb, "cb-oneko", &mut oneko_enabled) {
            self.oneko.config.enabled = oneko_enabled;
            self.oneko.save();
            self.dirty = true;
        }
        if self.oneko.config.enabled {
            ui.add_space(2.);
            let sub_w = (width - 20.0).max(80.0);
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                let r_color = ui.allocate_space(vec2(sub_w, 66.)).1;
                ui.painter().rect_filled(r_color, 10.0, Color32::from_rgba_unmultiplied(168, 85, 247, 13));
                ui.painter().line_segment(
                    [r_color.left_top() + vec2(0.0, 4.0), r_color.left_bottom() - vec2(0.0, 4.0)],
                    Stroke::new(2.5, Color32::from_rgba_unmultiplied(168, 85, 247, 120)),
                );
                label(
                    ui.painter(),
                    r_color.min + vec2(14., 12.),
                    Align2::LEFT_TOP,
                    "↳",
                    13.5,
                    true,
                    Color32::from_rgb(192, 132, 252),
                );
                label(
                    &ui.painter_at(r_color.shrink2(vec2(13., 0.))),
                    r_color.min + vec2(32., 12.),
                    Align2::LEFT_TOP,
                    &t("Oneko negro · Pelaje oscuro"),
                    13.5,
                    true,
                    INK,
                );
                let desc = if self.oneko.config.black {
                    "Pelaje negro activo. Desmarca para volver al blanco clásico (o clic derecho)."
                } else {
                    "Pelaje blanco clásico. Marca para usar la variante negra (o clic derecho)."
                };
                label(
                    &ui.painter_at(r_color.shrink2(vec2(13., 0.))),
                    r_color.min + vec2(32., 35.),
                    Align2::LEFT_TOP,
                    &t(desc),
                    11.5,
                    false,
                    MUTED,
                );
                let mut oneko_black = self.oneko.config.black;
                let cb_b = Rect::from_center_size(pos2(r_color.right() - 24., r_color.center().y), Vec2::splat(20.));
                if cyber_checkbox(ui, cb_b, "cb-oneko-black", &mut oneko_black) {
                    self.oneko.config.black = oneko_black;
                    self.oneko.save();
                    self.dirty = true;
                }
            });
        }
    }
}

pub fn game_window_mode() -> u8 {
    match std::fs::read_to_string(storage::native_dir().join("game-window.txt"))
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some("hide") => 1,
        Some("close") => 2,
        _ => 0,
    }
}
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "IkaLauncherNative";
fn reg() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg.exe");
    cmd.creation_flags(0x08000000);
    cmd
}
fn autostart_command() -> Result<String, String> {
    // The Rust bridge (bridge-rs) passes its own path; it opens without a console.
    let bridge = std::env::var_os("IKA_BRIDGE_EXE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file());
    match bridge {
        Some(bridge) => Ok(format!("\"{}\" --no-build", bridge.display())),
        None => Err("Abre el launcher con ika-bridge.exe.".into()),
    }
}
fn autostart_state() -> Result<bool, String> {
    autostart_command()?;
    reg()
        .args(["query", RUN_KEY, "/v", RUN_NAME])
        .output()
        .map(|o| o.status.success())
        .map_err(|_| "No se pudo consultar el inicio de Windows.".into())
}
fn set_autostart(want: bool) -> Result<(), String> {
    let output = if want {
        let cmd = autostart_command()?;
        reg()
            .args([
                "add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &cmd, "/f",
            ])
            .output()
    } else {
        reg()
            .args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"])
            .output()
    };
    if output.is_ok_and(|o| o.status.success()) {
        Ok(())
    } else {
        Err("No se pudo actualizar el inicio de Windows.".into())
    }
}

fn setting_anchor(
    ui: &mut Ui,
    focus: &mut Option<&'static str>,
    key: &str,
    title: &str,
    size: f32,
) {
    let label = ui.label(text(&t(title), size, true, INK));
    scroll_to(ui, focus, key, label.rect);
}
pub(super) fn scroll_to(ui: &Ui, focus: &mut Option<&'static str>, key: &str, rect: Rect) {
    if *focus == Some(key) {
        *focus = None;
        ui.scroll_to_rect(rect.expand(10.), Some(Align::Min));
    }
}
