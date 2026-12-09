//! Interactive `Cuadrícula Grid` & Free Desktop Minecraft block-icon launcher view on Inicio.
//! Ported from legacy `index.html` + `src/style.css` (`#home-grid-instances-container` & `#modal-home-grid-group`).

use super::{
    appearance_ui::paint_card_god_border,
    ui_settings::{GridFlow, GridFolder, GridGroup, GridMode, GridSort, HomeGridSettings},
    windows_ui::shadow,
};
use crate::{
    home::{CollectionArt, Home},
    i18n::t,
    minecraft::Instance,
};
use egui::{
    Align2, Color32, FontFamily, FontId, Id, Order, Painter, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::time::Instant;
use winit::window::Window;

#[derive(Default)]
pub struct GridState {
    pub open_folder: Option<usize>,
    dragging_key: Option<String>,
    drag_offset: Vec2,
    drag_pos: Option<Pos2>,
    drag_moved: bool,
    /// The release that ended a drag: egui may still report it as a click this frame.
    release_after_drag: bool,
    drop_target: Option<String>,
    hovered_any: bool,
    folder_rect: Option<Rect>,
    /// The desktop's context menu (right click on the free background): where, and the open submenu.
    menu: Option<Pos2>,
    menu_sub: Option<u8>,
    /// The icon area of the last frame (right clicks on its free background open the menu).
    stage: Option<Rect>,
    /// Items in Ika's recycle folder, read again every few seconds.
    trash_count: Option<(Instant, usize)>,
    /// The open folder's animation: when it opened, when it started closing, the tile it grew
    /// from, its ⋮ menu and the name being edited.
    folder_opened: Option<Instant>,
    folder_closing: Option<Instant>,
    folder_origin: Option<Rect>,
    /// A member being dragged out of the open folder (its path).
    folder_drag: Option<String>,
    /// The recycle bin's context menu (where it was opened).
    trash_menu: Option<Pos2>,
    /// The grid's geometry of the last frame and every tile's place in it (normalised), so an
    /// icon dropped out of a folder lands where it was let go and the rest stay put.
    grid_geom: Option<(Rect, f32, f32, f32, f32, f32)>,
    last_targets: Vec<(String, [f32; 2])>,
    folder_editing: bool,
    folder_edit_focused: bool,
    /// Grid animations: when each icon first appeared (staggered entrance), the eased place of
    /// and when an icon was last clicked (bounce).
    bounce: Option<(String, Instant)>,
    /// Ver > Iconos grandes / medianos / pequeños: each icon glides from where it was to its new
    /// cell. The icon size of the last frame, the places then, and the glide in progress.
    last_size: Option<f32>,
    last_cells: std::collections::HashMap<String, Pos2>,
    resize_glide: Option<(Instant, std::collections::HashMap<String, Pos2>)>,
    /// The tile that just received a drop: it lands with a squash and a springy settle.
    land: Option<(String, Instant)>,
    /// Sharp icons for the grid (the atlas keeps 48 px cells): by instance path.
    hd: HdIcons,
}

/// Packed instance icons for the desktop grid:
/// - `blocks_tex`: the shared `blocks.png` atlas (`768×320`, `NEAREST`, 0 CPU RAM after upload)
/// - `custom_atlas`: all custom still icons packed into one `LINEAR` atlas
/// - `anims`: one sprite-sheet texture per animated GIF (max 48 frames)
#[derive(Default)]
struct HdIcons {
    blocks_tex: Option<egui::TextureHandle>,
    blocks_meta: Option<(u32, u32, [f32; 2])>,
    custom_atlas: Option<egui::TextureHandle>,
    custom_uvs: std::collections::HashMap<String, Rect>,
    anims: std::collections::HashMap<String, AnimSheet>,
    rx: Option<std::sync::mpsc::Receiver<CustomBatch>>,
    loading: bool,
    /// The instance list the faces were assigned for (paths in carousel order).
    faces: std::collections::HashMap<String, usize>,
    faces_sig: u64,
}

struct AnimSheet {
    tex: egui::TextureHandle,
    cols: u32,
    rows: u32,
    delays: Vec<f32>,
    total: f32,
}

struct CustomBatch {
    sig: u64,
    atlas: Option<(image::RgbaImage, std::collections::HashMap<String, Rect>)>,
    anims: Vec<(String, image::RgbaImage, u32, u32, Vec<f32>, f32)>,
}

fn nearest_options() -> egui::TextureOptions {
    egui::TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Nearest,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    }
}

fn linear_options() -> egui::TextureOptions {
    egui::TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    }
}

fn pack_custom_atlas(
    icons: Vec<(String, image::RgbaImage)>,
) -> Option<(image::RgbaImage, std::collections::HashMap<String, Rect>)> {
    if icons.is_empty() {
        return None;
    }
    let count = icons.len() as u32;
    let cols = (count as f32).sqrt().ceil() as u32;
    let rows = count.div_ceil(cols);
    let max_side = icons
        .iter()
        .map(|(_, img)| img.width().max(img.height()))
        .max()
        .unwrap_or(64);
    let cell = max_side
        .min(128)
        .min(2048 / cols.max(1))
        .min(2048 / rows.max(1))
        .max(1);
    let atlas_w = cols * cell;
    let atlas_h = rows * cell;
    let mut atlas = image::RgbaImage::new(atlas_w, atlas_h);
    let mut uvs = std::collections::HashMap::with_capacity(icons.len());
    let inset_x = 0.5 / atlas_w as f32;
    let inset_y = 0.5 / atlas_h as f32;
    for (slot, (path, img)) in icons.into_iter().enumerate() {
        let fitted = if img.width() == cell && img.height() == cell {
            img
        } else {
            image::DynamicImage::ImageRgba8(img)
                .resize_to_fill(cell, cell, image::imageops::FilterType::Triangle)
                .to_rgba8()
        };
        let c = slot as u32 % cols;
        let r = slot as u32 / cols;
        let px = c * cell;
        let py = r * cell;
        image::imageops::replace(&mut atlas, &fitted, i64::from(px), i64::from(py));
        let u0 = px as f32 / atlas_w as f32 + inset_x;
        let v0 = py as f32 / atlas_h as f32 + inset_y;
        let u1 = (px + cell) as f32 / atlas_w as f32 - inset_x;
        let v1 = (py + cell) as f32 / atlas_h as f32 - inset_y;
        uvs.insert(path, Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)));
    }
    Some((atlas, uvs))
}

impl HdIcons {
    fn sync(&mut self, ctx: &egui::Context, home: &Home) {
        if self.blocks_tex.is_none()
            && let Some((atlas, cols, px)) = crate::home::block_faces_atlas()
        {
            let size = [atlas.width() as usize, atlas.height() as usize];
            let ci = egui::ColorImage::from_rgba_premultiplied(size, atlas.as_raw());
            self.blocks_tex = Some(ctx.load_texture("grid-blocks-atlas", ci, nearest_options()));
            self.blocks_meta = Some((cols, px, [size[0] as f32, size[1] as f32]));
        }

        if let Some(rx) = &self.rx {
            while let Ok(batch) = rx.try_recv() {
                if batch.sig != self.faces_sig {
                    continue;
                }
                self.loading = false;
                if let Some((atlas, uvs)) = batch.atlas {
                    let ci = egui::ColorImage::from_rgba_premultiplied(
                        [atlas.width() as usize, atlas.height() as usize],
                        atlas.as_raw(),
                    );
                    self.custom_atlas = Some(ctx.load_texture("grid-custom-atlas", ci, linear_options()));
                    self.custom_uvs = uvs;
                }
                for (path, sheet, cols, rows, delays, total) in batch.anims {
                    let ci = egui::ColorImage::from_rgba_premultiplied(
                        [sheet.width() as usize, sheet.height() as usize],
                        sheet.as_raw(),
                    );
                    let tex = ctx.load_texture(format!("grid-anim-{path}"), ci, linear_options());
                    self.anims.insert(
                        path,
                        AnimSheet {
                            tex,
                            cols,
                            rows,
                            delays,
                            total,
                        },
                    );
                }
            }
        }

        let custom = home.custom_icons();
        let sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for i in home.collection() {
                i.path.hash(&mut h);
                i.icon_path.hash(&mut h);
            }
            for (k, v) in custom.iter() {
                k.hash(&mut h);
                v.hash(&mut h);
            }
            h.finish()
        };
        if sig == self.faces_sig {
            return;
        }

        self.faces_sig = sig;
        let list: Vec<Instance> = home.collection().cloned().collect();
        let faces = crate::home::block_faces_for(&list);
        self.faces = list
            .iter()
            .zip(faces)
            .map(|(i, f)| (i.path.clone(), f))
            .collect();
        self.custom_atlas = None;
        self.custom_uvs.clear();
        self.anims.clear();

        let wanted: Vec<Instance> = list
            .into_iter()
            .filter(|i| crate::home::has_custom_grid_icon(i, &custom))
            .collect();
        if wanted.is_empty() {
            self.rx = None;
            self.loading = false;
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        self.loading = true;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut stills = Vec::new();
            let mut anims = Vec::new();
            for inst in wanted {
                match crate::home::instance_custom_grid_icon(&inst, &custom, 128, 96) {
                    Some(crate::home::CustomGridIcon::Still(img)) => {
                        stills.push((inst.path, img));
                    }
                    Some(crate::home::CustomGridIcon::Anim {
                        sheet,
                        cols,
                        rows,
                        delays,
                        total,
                    }) => {
                        anims.push((inst.path, sheet, cols, rows, delays, total));
                    }
                    None => {}
                }
            }
            let atlas = pack_custom_atlas(stills);
            if tx
                .send(CustomBatch { sig, atlas, anims })
                .is_ok()
            {
                ctx.request_repaint();
            }
        });
    }

    fn clear(&mut self) {
        self.blocks_tex = None;
        self.blocks_meta = None;
        self.custom_atlas = None;
        self.custom_uvs.clear();
        self.anims.clear();
        self.rx = None;
        self.loading = false;
        self.faces.clear();
        self.faces_sig = 0;
    }

    /// The texture and UV rect to show now (animated GIF sprite sheet, custom atlas, or shared block face).
    fn get(&self, path: &str) -> Option<(egui::TextureId, Rect)> {
        if let Some(anim) = self.anims.get(path) {
            let mut t = (self.clock() % f64::from(anim.total)) as f32;
            let mut frame_idx = anim.delays.len().saturating_sub(1);
            for (idx, delay) in anim.delays.iter().enumerate() {
                if t < *delay {
                    frame_idx = idx;
                    break;
                }
                t -= delay;
            }
            let col = frame_idx as u32 % anim.cols;
            let row = frame_idx as u32 / anim.cols;
            let cw = 1.0 / anim.cols as f32;
            let ch = 1.0 / anim.rows as f32;
            let uv = Rect::from_min_max(
                pos2(col as f32 * cw, row as f32 * ch),
                pos2((col + 1) as f32 * cw, (row + 1) as f32 * ch),
            );
            return Some((anim.tex.id(), uv));
        }
        if let (Some(atlas), Some(&uv)) = (&self.custom_atlas, self.custom_uvs.get(path)) {
            return Some((atlas.id(), uv));
        }
        if let (Some(tex), Some((cols, px, [aw, ah])), Some(&face)) =
            (&self.blocks_tex, self.blocks_meta, self.faces.get(path))
        {
            let f = face as u32;
            let x = (f % cols * px) as f32;
            let y = (f / cols * px) as f32;
            let pxf = px as f32;
            let inset_x = 0.05 / aw;
            let inset_y = 0.05 / ah;
            let uv = Rect::from_min_max(
                pos2(x / aw + inset_x, y / ah + inset_y),
                pos2((x + pxf) / aw - inset_x, (y + pxf) / ah - inset_y),
            );
            return Some((tex.id(), uv));
        }
        None
    }

    fn clock(&self) -> f64 {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }

    /// The soonest an animated icon needs a new frame.
    fn next_frame_in(&self) -> Option<std::time::Duration> {
        (!self.anims.is_empty()).then(|| std::time::Duration::from_millis(40))
    }
}


#[derive(Default)]
pub struct GridOutput {
    pub select_index: Option<usize>,
    pub play_index: Option<usize>,
    pub context_menu: Option<(Instance, Pos2)>,
    pub settings_dirty: bool,
    /// "Nuevo" of the desktop menu: the create-instance window.
    pub create_instance: bool,
    /// "Cambiar a Carrusel": Inicio shows the 3D carousel again.
    pub switch_to_carousel: bool,
    /// "Ocultar automáticamente" of the grid's menu.
    pub toggle_autohide: bool,
    /// "Actualizar": read the instances again.
    pub refresh: bool,
    /// The recycle bin was opened.
    pub open_trash: bool,
    /// An instance dropped on the recycle bin (its path).
    pub trash_path: Option<String>,
    /// An instance taken out of the Favoritos folder: its star is removed.
    pub unfavorite: Option<String>,
}

impl GridOutput {
    pub fn any(&self) -> bool {
        self.select_index.is_some()
            || self.play_index.is_some()
            || self.context_menu.is_some()
            || self.create_instance
            || self.switch_to_carousel
            || self.toggle_autohide
            || self.refresh
            || self.open_trash
            || self.trash_path.is_some()
            || self.unfavorite.is_some()
    }
}

const TRASH_KEY: &str = "ika:trash";
/// The id of the folder that mirrors the carousel's favourites.
const FAVORITES_FOLDER: &str = "favoritos";

enum Tile<'a> {
    Single {
        idx: usize,
        inst: &'a Instance,
        icon: u32,
        key: String,
    },
    Folder {
        folder_idx: usize,
        members: Vec<(usize, &'a Instance, u32)>,
        key: String,
    },
}

impl GridState {
    pub fn covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = crate::ui_scale(window);
        let pt = pos2(p.x as f32 / dpi, p.y as f32 / dpi);
        if self.folder_rect.is_some_and(|r| r.contains(pt)) {
            return true;
        }
        // while the desktop menu is open every click goes to it (outside, it closes the menu)
        self.menu.is_some() || self.trash_menu.is_some() || self.hovered_any || self.dragging_key.is_some()
    }

    /// A right click on the free background of the icons (no icon, folder or bin under it).
    pub fn background_at(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = crate::ui_scale(window);
        let pt = pos2(p.x as f32 / dpi, p.y as f32 / dpi);
        self.open_folder.is_none()
            && self.dragging_key.is_none()
            && !self.hovered_any
            && self.stage.is_some_and(|s| s.contains(pt))
    }

    pub fn open_menu(&mut self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) {
        let dpi = crate::ui_scale(window);
        self.menu = Some(pos2(p.x as f32 / dpi, p.y as f32 / dpi));
        self.menu_sub = None;
    }

    fn trash_items(&mut self, now: Instant) -> usize {
        if let Some((at, n)) = self.trash_count
            && now.saturating_duration_since(at) < std::time::Duration::from_secs(3)
        {
            return n;
        }
        let n = std::fs::read_dir(crate::minecraft::ika_root().join("papelera")).map_or(0, |d| d.count());
        self.trash_count = Some((now, n));
        n
    }

    /// The sharp grid icons, kept out of the theme's recolouring like the atlas.
    pub fn preserve_textures(&self) -> Vec<egui::TextureId> {
        self.hd
            .blocks_tex
            .iter()
            .chain(self.hd.custom_atlas.iter())
            .chain(self.hd.anims.values().map(|a| &a.tex))
            .map(egui::TextureHandle::id)
            .collect()
    }

    pub fn clear_cache(&mut self) -> bool {
        let had = self.hd.blocks_tex.is_some()
            || self.hd.custom_atlas.is_some()
            || !self.hd.anims.is_empty()
            || !self.last_cells.is_empty()
            || !self.last_targets.is_empty();
        self.hd.clear();
        self.last_cells.clear();
        self.last_targets.clear();
        self.resize_glide = None;
        self.menu = None;
        self.menu_sub = None;
        self.trash_menu = None;
        self.open_folder = None;
        self.folder_opened = None;
        self.folder_closing = None;
        self.folder_rect = None;
        self.folder_drag = None;
        had
    }

    pub fn is_loading(&self) -> bool {
        self.hd.loading
    }

    /// The "Favoritos" folder mirrors the stars given in the carousel (and Mi Colección): it is
    /// created with the first favourite, follows the list, and goes away when none are left.
    /// Its name and place can be changed like any folder's.
    fn sync_favorites_folder(home: &Home, favorites: &[String], settings: &mut HomeGridSettings) -> bool {
        let key = |p: &str| crate::gestor::path_key(p);
        let fav_keys: std::collections::HashSet<String> = favorites.iter().map(|f| key(f)).collect();
        // instance paths that are favourites, in the collection's order
        let members: Vec<String> = home
            .collection()
            .filter(|i| fav_keys.contains(&key(&i.path)))
            .map(|i| i.path.clone())
            .collect();
        let idx = settings.folders.iter().position(|f| f.id == FAVORITES_FOLDER);
        match (idx, members.is_empty()) {
            (None, true) => false,
            (Some(i), true) => {
                settings.folders.remove(i);
                true
            }
            (Some(i), false) => {
                if settings.folders[i].members == members {
                    return false;
                }
                // a favourite leaves any other folder it was in
                for (j, f) in settings.folders.iter_mut().enumerate() {
                    if j != i {
                        f.members.retain(|m| !members.contains(m));
                    }
                }
                settings.folders.retain(|f| f.id == FAVORITES_FOLDER || f.members.len() > 1);
                if let Some(f) = settings.folders.iter_mut().find(|f| f.id == FAVORITES_FOLDER) {
                    f.members = members;
                }
                true
            }
            (None, false) => {
                for f in settings.folders.iter_mut() {
                    f.members.retain(|m| !members.contains(m));
                }
                settings.folders.retain(|f| f.members.len() > 1);
                settings.folders.push(GridFolder {
                    id: FAVORITES_FOLDER.to_owned(),
                    name: t("Favoritos").into_owned(),
                    members,
                    pos: None,
                });
                true
            }
        }
    }

    pub fn reset_free_positions(settings: &mut HomeGridSettings) {
        settings.free_positions.clear();
        for f in &mut settings.folders {
            f.pos = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        window: &Window,
        home: &Home,
        art: Option<CollectionArt>,
        favorites: &[String],
        settings: &mut HomeGridSettings,
        opacity: f32,
        border_phase: f32,
        reduced_motion: bool,
        now: Instant,
    ) -> GridOutput {
        let mut out = GridOutput::default();
        self.hovered_any = false;
        // a new frame: a click now is a real one, not the end of the last drag
        if !ctx.input(|i| i.pointer.any_released()) {
            self.release_after_drag = false;
        }
        self.folder_rect = None;
        if opacity <= 0.01 {
            return out;
        }

        let screen = ctx.content_rect();
        // below the titlebar's tab bar (it ends at y = 89)
        let top = 100.0_f32;
        // down to the dock (its real height at this window size), not a fixed margin
        let dock = crate::dock::reserved_height(window) / crate::ui_scale(window);
        let bottom = (screen.bottom() - dock - 8.0).max(top + 80.0);
        // one more row than fit before: rows start at the top and keep their places, the new one
        // goes below the last (up to the dock's top edge)
        let (step_y, gap_y) = {
            let size = settings.size as f32;
            (size + 42.0 + settings.gap as f32, settings.gap as f32)
        };
        let rows_now = ((bottom - top - 24.0 + gap_y) / step_y).floor().max(1.0);
        // the names may come closer to the dock: its reserved band includes some air above it
        let dock_top = screen.bottom() - dock + 14.0;
        let bottom = (top + 12.0 + (rows_now + 1.0) * step_y - gap_y + 4.0).min(dock_top).max(bottom);
        let stage = Rect::from_min_max(pos2(screen.left() + 24.0, top + 12.0), pos2(screen.right() - 24.0, bottom - 4.0));
        if !stage.is_positive() {
            return out;
        }
        self.stage = Some(stage);
        let trash_items = self.trash_items(now);
        if Self::sync_favorites_folder(home, favorites, settings) {
            out.settings_dirty = true;
        }
        self.hd.sync(ctx, home);
        if ctx.input(|i| i.focused)
            && let Some(d) = self.hd.next_frame_in()
        {
            ctx.request_repaint_after(d);
        }

        let total_cards = home.collection().len();
        let mut entries: Vec<(usize, &Instance, u32)> = (0..total_cards)
            .filter_map(|i| home.collection_card(i).map(|(inst, icon)| (i, inst, icon)))
            .collect();

        entries.sort_by(|a, b| match settings.sort {
            GridSort::NameAsc => cmp_ignore_case(&a.1.name, &b.1.name),
            GridSort::NameDesc => cmp_ignore_case(&b.1.name, &a.1.name),
            GridSort::Recent => b.1.total_time_played.cmp(&a.1.total_time_played).then_with(|| a.1.name.cmp(&b.1.name)),
            GridSort::Version => b.1.mc_version.cmp(&a.1.mc_version).then_with(|| a.1.name.cmp(&b.1.name)),
            GridSort::Mods => b.1.mod_count.cmp(&a.1.mod_count).then_with(|| a.1.name.cmp(&b.1.name)),
            GridSort::Date => a.0.cmp(&b.0),
        });

        let selected_idx = home.selected();
        let icon_size = settings.size as f32;
        let gap = settings.gap as f32;
        // every grid icon is a sharp square (as Mi Colección's tiles)
        let radius = 0.0_f32;
        let cell_w = (icon_size + 28.0).max(76.0);
        let cell_h = icon_size + 42.0;
        // the grid centred: exactly as wide as its whole columns, with the spare width split
        // equally on both sides (3 icons in the middle columns are then symmetric)
        let stage = {
            let step_x = cell_w + gap;
            let cols = ((stage.width() + gap) / step_x + 0.01).floor().max(1.0);
            let width = cols * step_x - gap;
            Rect::from_min_size(pos2(stage.center().x - width * 0.5, stage.top()), vec2(width, stage.height()))
        };
        self.stage = Some(stage);

        // Background: the floating console and the other windows stay above the icons
        let layer = egui::LayerId::new(Order::Background, Id::new("ika-home-grid-layer"));
        egui::Area::new(layer.id)
            .order(Order::Background)
            .fixed_pos(stage.min)
            .default_size(stage.size())
            .movable(false)
            .constrain(false)
            .interactable(self.open_folder.is_none())
            .show(ctx, |ui| {
                ui.set_clip_rect(stage);
                ui.set_min_size(stage.size());
                ui.set_max_size(stage.size());

                if entries.is_empty() {
                    let p = ui.painter();
                    p.text(
                        stage.center(),
                        Align2::CENTER_CENTER,
                        t("Todavía no tienes instancias instaladas."),
                        FontId::proportional(14.0),
                        Color32::from_rgb(148, 163, 184).gamma_multiply(opacity),
                    );
                    return;
                }

                // Both layouts let every icon be dragged to any row or column (snapped to the cells
                // in Cuadrícula) and dropped on another icon to make a folder, as on Android.
                // Only "auto arrange" keeps the sorted, grouped layout.
                if !settings.auto_arrange {
                    let grid = settings.mode == GridMode::Grid;
                    let snap = settings.snap;
                    settings.snap = snap || grid;
                    self.paint_free_desktop(
                        ui,
                        stage,
                        &entries,
                        art,
                        trash_items,
                        settings,
                        selected_idx,
                        icon_size,
                        cell_w,
                        cell_h,
                        gap,
                        radius,
                        opacity,
                        border_phase,
                        reduced_motion,
                        &mut out,
                    );
                    settings.snap = snap;
                } else {
                    self.paint_aligned_grid(
                        ui,
                        stage,
                        &entries,
                        art,
                        favorites,
                        settings,
                        selected_idx,
                        icon_size,
                        cell_w,
                        cell_h,
                        gap,
                        radius,
                        opacity,
                        border_phase,
                        reduced_motion,
                        &mut out,
                    );
                }
            });

        if let Some(folder_idx) = self.open_folder {
            if folder_idx >= settings.folders.len() || settings.folders[folder_idx].members.is_empty() {
                self.open_folder = None;
            } else {
                self.paint_folder_modal(
                    ctx,
                    screen,
                    folder_idx,
                    &entries,
                    art,
                    settings,
                    selected_idx,
                    border_phase,
                    reduced_motion,
                    now,
                    &mut out,
                );
            }
        }

        if let Some(at) = self.menu {
            self.paint_desktop_menu(ctx, screen, at, settings, &mut out);
        }

        out
    }

    /// The desktop's context menu, as Windows': Ver (icon size, auto arrange, align to grid),
    /// Ordenar por, Actualizar and Nuevo > Instancia.
    fn paint_desktop_menu(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        at: Pos2,
        settings: &mut HomeGridSettings,
        out: &mut GridOutput,
    ) {
        const ROW: f32 = 34.0;
        const W: f32 = 236.0;
        let autohide_label = if settings.autohide { "No ocultar automáticamente" } else { "Ocultar automáticamente" };
        let main: [(&str, Option<u8>); 6] = [("Ver", Some(0)), ("Ordenar por", Some(1)), ("Actualizar", None), ("Nuevo", Some(2)), (autohide_label, None), ("Cambiar a Carrusel", None)];
        let h = main.len() as f32 * ROW + 12.0 + 9.0;
        let mut menu = Rect::from_min_size(at, vec2(W, h));
        if menu.right() > screen.right() - 8.0 {
            menu = menu.translate(vec2(-W, 0.0));
        }
        if menu.bottom() > screen.bottom() - 8.0 {
            menu = menu.translate(vec2(0.0, -h));
        }
        let fill = Color32::from_rgba_unmultiplied(14, 10, 32, 246);
        let hover = Color32::from_rgba_unmultiplied(168, 85, 247, 46);
        let ink = Color32::from_rgb(236, 232, 255);
        let muted = Color32::from_rgb(150, 142, 182);
        let font = FontId::new(13.5, FontFamily::Name("ika-semibold".into()));
        let mut close = false;
        let mut sub_rect = None;
        egui::Area::new(Id::new("ika-desktop-menu"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                let p = ui.painter().clone();
                shadow(&p, menu, 12.0, 14);
                p.rect_filled(menu, 12.0, fill);
                for (i, (label, sub)) in main.iter().enumerate() {
                    let sep = if i >= 4 { 9.0 } else { 0.0 };
                    if i == 4 {
                        let y = menu.top() + 6.0 + 4.0 * ROW + 4.5;
                        p.hline((menu.left() + 14.0)..=(menu.right() - 14.0), y, Stroke::new(1.0, Color32::from_white_alpha(14)));
                    }
                    let r = Rect::from_min_size(pos2(menu.left() + 6.0, menu.top() + 6.0 + i as f32 * ROW + sep), vec2(W - 12.0, ROW));
                    let resp = ui.interact(r, Id::new(("ika-desktop-menu-row", i)), Sense::click());
                    if resp.hovered() {
                        self.menu_sub = *sub;
                    }
                    let open = sub.is_some() && self.menu_sub == *sub;
                    if resp.hovered() || open {
                        p.rect_filled(r, 8.0, hover);
                    }
                    menu_icon(&p, if i == 4 { 5 } else if i == 5 { 4 } else { i as u8 }, pos2(r.left() + 18.0, r.center().y), ink);
                    p.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, t(label), font.clone(), ink);
                    if sub.is_some() {
                        let c = pos2(r.right() - 14.0, r.center().y);
                        p.add(egui::Shape::line(vec![c + vec2(-2.5, -4.5), c + vec2(2.0, 0.0), c + vec2(-2.5, 4.5)], Stroke::new(1.6, muted)));
                    }
                    if open {
                        sub_rect = Some(r);
                    }
                    if resp.clicked() && sub.is_none() {
                        if i == 5 {
                            out.switch_to_carousel = true;
                        } else if i == 4 {
                            out.toggle_autohide = true;
                        } else {
                            out.refresh = true;
                        }
                        close = true;
                    }
                }
                let Some(row) = sub_rect else { return };
                // the submenu of the hovered row
                let items: Vec<(String, bool, bool)> = match self.menu_sub {
                    Some(0) => {
                        let size = settings.size;
                        vec![
                            (t("Iconos grandes").into_owned(), size >= 88, false),
                            (t("Iconos medianos").into_owned(), (60..88).contains(&size), false),
                            (t("Iconos pequeños").into_owned(), size < 60, true),
                            (t("Organizar iconos automáticamente").into_owned(), settings.auto_arrange, false),
                            (t("Alinear iconos a la cuadrícula").into_owned(), settings.snap || settings.mode == GridMode::Grid, true),
                            (t("Mostrar papelera").into_owned(), !settings.trash_hidden, false),
                        ]
                    }
                    Some(1) => crate::profile::ui_settings::GridSort::ALL
                        .iter()
                        .map(|(s, l)| (t(l).into_owned(), settings.sort == *s, false))
                        .collect(),
                    _ => vec![(t("Instancia").into_owned(), false, false)],
                };
                let sw = 300.0;
                let sh = items.len() as f32 * ROW + 12.0 + if self.menu_sub == Some(0) { 18.0 } else { 0.0 };
                let mut sub = Rect::from_min_size(pos2(menu.right() + 4.0, row.top() - 6.0), vec2(sw, sh));
                if sub.right() > screen.right() - 8.0 {
                    sub = sub.translate(vec2(-(sw + W + 8.0), 0.0));
                }
                if sub.bottom() > screen.bottom() - 8.0 {
                    sub = sub.translate(vec2(0.0, screen.bottom() - 8.0 - sub.bottom()));
                }
                shadow(&p, sub, 12.0, 14);
                p.rect_filled(sub, 12.0, fill);
                let mut y = sub.top() + 6.0;
                for (k, (label, checked, gap_after)) in items.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(sub.left() + 6.0, y), vec2(sw - 12.0, ROW));
                    let resp = ui.interact(r, Id::new(("ika-desktop-menu-sub", self.menu_sub, k)), Sense::click());
                    if resp.hovered() {
                        p.rect_filled(r, 8.0, hover);
                    }
                    if *checked {
                        let radio = self.menu_sub == Some(1) || (self.menu_sub == Some(0) && k < 3);
                        let c = pos2(r.left() + 16.0, r.center().y);
                        if radio {
                            p.circle_filled(c, 3.2, ink);
                        } else {
                            p.add(egui::Shape::line(vec![c + vec2(-4.5, 0.5), c + vec2(-1.2, 3.8), c + vec2(4.8, -3.8)], Stroke::new(1.7, ink)));
                        }
                    }
                    p.text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, font.clone(), ink);
                    if resp.clicked() {
                        match self.menu_sub {
                            Some(0) => match k {
                                0 => settings.size = 96,
                                1 => settings.size = 64,
                                2 => settings.size = 48,
                                3 => settings.auto_arrange = !settings.auto_arrange,
                                5 => settings.trash_hidden = !settings.trash_hidden,
                                _ => {
                                    settings.snap = !settings.snap;
                                    if settings.mode == GridMode::Grid {
                                        settings.mode = GridMode::Free;
                                        settings.snap = false;
                                    } else if settings.snap {
                                        settings.mode = GridMode::Grid;
                                    }
                                }
                            },
                            Some(1) => {
                                settings.sort = crate::profile::ui_settings::GridSort::ALL[k].0;
                                // sorting rearranges the icons, as Windows does
                                Self::reset_free_positions(settings);
                            }
                            _ => out.create_instance = true,
                        }
                        out.settings_dirty = true;
                        close = true;
                    }
                    y += ROW;
                    if *gap_after {
                        p.hline((r.left() + 8.0)..=(r.right() - 8.0), y + 4.0, Stroke::new(1.0, Color32::from_white_alpha(14)));
                        y += 9.0;
                    }
                }
                let _ = sub_rect.insert(sub);
            });
        let inside = |q: Pos2| menu.contains(q) || sub_rect.is_some_and(|r| r.expand(2.0).contains(q));
        let pressed_outside = ctx.input(|i| {
            (i.pointer.any_pressed()) && i.pointer.interact_pos().is_some_and(|q| !inside(q))
        });
        if close || pressed_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.menu = None;
            self.menu_sub = None;
        }
    }

    /// The recycle bin of the desktop: Ika's papelera folder. A click opens it; dropping an
    /// instance on it moves the instance there (recoverable).
    #[allow(clippy::too_many_arguments)]
    fn paint_trash_tile(
        &mut self,
        ui: &mut Ui,
        cell: Rect,
        items: usize,
        drop_target: bool,
        icon_size: f32,
        radius: f32,
        opacity: f32,
        titles: &mut Vec<DeferredTitle>,
    ) -> egui::Response {
        let resp = ui.interact(cell, ui.id().with("grid-trash"), Sense::click_and_drag());
        let hot = resp.hovered();
        if hot {
            self.hovered_any = true;
        }
        let (box_center, scale, angle) = self.tile_motion(ui, TRASH_KEY, cell, icon_size, hot, false, drop_target, resp.is_pointer_button_down_on());
        let b = Rect::from_center_size(box_center, Vec2::splat(icon_size * scale));
        let p = ui.painter();
        let tint = if drop_target {
            Color32::from_rgba_unmultiplied(239, 68, 68, (70.0 * opacity) as u8)
        } else {
            Color32::from_rgba_unmultiplied(30, 24, 54, (210.0 * opacity) as u8)
        };
        // the same tilt as a dragged instance: the square and the drawing turn around the centre
        let (sin, cos) = angle.sin_cos();
        let c = b.center();
        let turn = move |q: Pos2| {
            let d = q - c;
            pos2(c.x + d.x * cos - d.y * sin, c.y + d.x * sin + d.y * cos)
        };
        let _ = radius;
        p.add(egui::Shape::convex_polygon(vec![turn(b.left_top()), turn(b.right_top()), turn(b.right_bottom()), turn(b.left_bottom())], tint, Stroke::NONE));
        // the bin: lid, handle and a can with three ribs (full when it holds something)
        let s = b.width() / 24.0;
        let at = |x: f32, y: f32| turn(b.min + vec2(x, y) * s);
        let ink = if drop_target { Color32::WHITE } else { Color32::from_rgb(214, 206, 240) }.gamma_multiply(opacity);
        let st = Stroke::new(1.6 * s.max(0.8), ink);
        p.line_segment([at(6.0, 7.5), at(18.0, 7.5)], st);
        p.add(egui::Shape::line(vec![at(10.0, 7.5), at(10.0, 5.6), at(14.0, 5.6), at(14.0, 7.5)], st));
        p.add(egui::Shape::closed_line(vec![at(7.4, 7.5), at(8.3, 18.6), at(15.7, 18.6), at(16.6, 7.5)], st));
        for x in [10.2, 12.0, 13.8] {
            p.line_segment([at(x, 10.0), at(x, 16.4)], Stroke::new(1.1 * s.max(0.8), ink.gamma_multiply(0.8)));
        }
        if items > 0 {
            let dot = at(18.6, 5.4);
            p.circle_filled(dot, 4.6 * s.max(0.8), Color32::from_rgb(168, 85, 247).gamma_multiply(opacity));
            p.text(dot, Align2::CENTER_CENTER, items.min(99).to_string(), FontId::new((7.0 * s).clamp(8.0, 11.0), FontFamily::Name("ika-semibold".into())), Color32::WHITE.gamma_multiply(opacity));
        }
        let name_top = cell.top() + 4.0 + icon_size + 7.0;
        let font_sz = snap_title_font_size(icon_size);
        titles.push(DeferredTitle {
            top_center: pos2(cell.center().x, name_top),
            max_w: cell.width() - 4.0,
            title: t("Papelera").into_owned(),
            size: font_sz,
        });
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_aligned_grid(
        &mut self,
        ui: &mut Ui,
        stage: Rect,
        entries: &[(usize, &Instance, u32)],
        art: Option<CollectionArt>,
        favorites: &[String],
        settings: &HomeGridSettings,
        selected_idx: usize,
        icon_size: f32,
        cell_w: f32,
        cell_h: f32,
        gap: f32,
        radius: f32,
        opacity: f32,
        border_phase: f32,
        reduced_motion: bool,
        out: &mut GridOutput,
    ) {
        let auto_cols = ((stage.width() + gap) / (cell_w + gap) + 0.01).floor().max(1.0) as usize;
        let cols = if settings.cols == 0 {
            auto_cols
        } else {
            usize::from(settings.cols).max(1)
        };

        let is_fav = |inst: &Instance| {
            favorites.iter().any(|f| {
                f.eq_ignore_ascii_case(&inst.name) || f.eq_ignore_ascii_case(&inst.path)
            })
        };

        let mut groups: Vec<(String, Vec<(usize, &Instance, u32)>)> = Vec::new();
        match settings.group_by {
            GridGroup::None => groups.push((String::new(), entries.to_vec())),
            GridGroup::Version => {
                for &(idx, inst, icon) in entries {
                    let key = format!("Minecraft {}", inst.mc_version);
                    if let Some(g) = groups.iter_mut().find(|(k, _)| k == &key) {
                        g.1.push((idx, inst, icon));
                    } else {
                        groups.push((key, vec![(idx, inst, icon)]));
                    }
                }
            }
            GridGroup::Loader => {
                for &(idx, inst, icon) in entries {
                    let key = if inst.loader.is_empty() {
                        "Vanilla".to_owned()
                    } else {
                        inst.loader.clone()
                    };
                    if let Some(g) = groups.iter_mut().find(|(k, _)| k == &key) {
                        g.1.push((idx, inst, icon));
                    } else {
                        groups.push((key, vec![(idx, inst, icon)]));
                    }
                }
            }
            GridGroup::Category => {
                let mut favs = Vec::new();
                let mut rest = Vec::new();
                for &(idx, inst, icon) in entries {
                    if is_fav(inst) {
                        favs.push((idx, inst, icon));
                    } else {
                        rest.push((idx, inst, icon));
                    }
                }
                if !favs.is_empty() {
                    groups.push((t("Favoritas").into_owned(), favs));
                }
                if !rest.is_empty() {
                    groups.push((t("Otras instancias").into_owned(), rest));
                }
            }
        }

        egui::ScrollArea::both()
            .id_salt("ika-home-grid-scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                for (header, items) in groups {
                    if !header.is_empty() {
                        let (hdr, _) = ui.allocate_exact_size(vec2(stage.width(), 30.0), Sense::hover());
                        let p = ui.painter();
                        let title_rect = p.text(
                            pos2(hdr.left() + 8.0, hdr.center().y - 1.0),
                            Align2::LEFT_CENTER,
                            &header,
                            FontId::new(12.5, FontFamily::Name("ika-semibold".into())),
                            Color32::from_rgb(203, 213, 225).gamma_multiply(opacity),
                        );
                        let badge = Rect::from_min_size(
                            pos2(title_rect.right() + 8.0, hdr.center().y - 9.0),
                            vec2(24.0, 17.0),
                        );
                        outline(
                            p,
                            badge,
                            8.5,
                            Color32::from_rgba_unmultiplied(168, 85, 247, (40.0 * opacity) as u8),
                            Color32::from_rgba_unmultiplied(168, 85, 247, (72.0 * opacity) as u8),
                        );
                        p.text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            &items.len().to_string(),
                            FontId::new(10.0, FontFamily::Name("ika-semibold".into())),
                            Color32::from_rgb(192, 132, 252).gamma_multiply(opacity),
                        );
                        ui.add_space(6.0);
                    }

                    let max_rows = if settings.rows == 0 {
                        ((stage.height() + gap) / (cell_h + gap) + 0.01).floor().max(1.0) as usize
                    } else {
                        usize::from(settings.rows).max(1)
                    };
                    let total = items.len();
                    let (grid_cols, grid_rows) = if settings.rows == 1 {
                        (total.max(1), 1)
                    } else if settings.flow == GridFlow::Vertical {
                        let r = max_rows.min(total.max(1));
                        (total.div_ceil(r).max(1), r)
                    } else {
                        let c = cols.max(1);
                        let r = total.div_ceil(c).max(1);
                        let r = if settings.rows > 0 { r.min(max_rows) } else { r };
                        (c, r)
                    };

                    let content_w = grid_cols as f32 * cell_w + grid_cols.saturating_sub(1) as f32 * gap;
                    let content_h = grid_rows as f32 * cell_h + grid_rows.saturating_sub(1) as f32 * gap;
                    let (canvas, _) = ui.allocate_exact_size(vec2(content_w.max(stage.width()), content_h), Sense::hover());

                    let mut titles = Vec::with_capacity(items.len());
                    for (pos_i, &(idx, inst, icon)) in items.iter().enumerate() {
                        let (col, row) = if settings.rows == 1 {
                            (pos_i, 0)
                        } else if settings.flow == GridFlow::Vertical {
                            (pos_i / grid_rows, pos_i % grid_rows)
                        } else {
                            (pos_i % grid_cols, pos_i / grid_cols)
                        };
                        if settings.rows > 0 && row >= grid_rows {
                            continue;
                        }
                        let x = canvas.left() + col as f32 * (cell_w + gap);
                        let y = canvas.top() + row as f32 * (cell_h + gap);
                        let cell = Rect::from_min_size(pos2(x, y), vec2(cell_w, cell_h));
                        if !ui.is_rect_visible(cell) {
                            continue;
                        }
                        self.paint_single_tile(
                            ui,
                            cell,
                            idx,
                            inst,
                            icon,
                            art,
                            idx == selected_idx,
                            false,
                            icon_size,
                            radius,
                            opacity,
                            border_phase,
                            reduced_motion,
                            Sense::click(),
                            &mut titles,
                            out,
                        );
                    }
                    let name_color = Color32::WHITE.gamma_multiply(opacity);
                    let p = ui.painter();
                    for title in titles {
                        self.paint_shadowed_title(p, title.top_center, title.max_w, &title.title, title.size, name_color, opacity);
                    }
                    ui.add_space(10.0);
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_free_desktop(
        &mut self,
        ui: &mut Ui,
        stage: Rect,
        entries: &[(usize, &Instance, u32)],
        art: Option<CollectionArt>,
        trash_items: usize,
        settings: &mut HomeGridSettings,
        selected_idx: usize,
        icon_size: f32,
        cell_w: f32,
        cell_h: f32,
        gap: f32,
        radius: f32,
        opacity: f32,
        border_phase: f32,
        reduced_motion: bool,
        out: &mut GridOutput,
    ) {
        let mut folder_claimed = std::collections::HashSet::new();
        for f in &settings.folders {
            for m in &f.members {
                folder_claimed.insert(m.as_str());
            }
        }
        let mut tiles: Vec<Tile<'_>> = Vec::new();
        for (fi, f) in settings.folders.iter().enumerate() {
            let members: Vec<_> = f
                .members
                .iter()
                .filter_map(|path| {
                    entries
                        .iter()
                        .copied()
                        .find(|(_, inst, _)| inst.path == path.as_str())
                })
                .collect();
            if !members.is_empty() {
                tiles.push(Tile::Folder {
                    folder_idx: fi,
                    members,
                    key: format!("folder:{}", f.id),
                });
            }
        }
        for &(idx, inst, icon) in entries {
            let key = inst.path.clone();
            if !folder_claimed.contains(key.as_str()) {
                tiles.push(Tile::Single {
                    idx,
                    inst,
                    icon,
                    key,
                });
            }
        }

        let max_x = (stage.width() - cell_w).max(1.0);
        let max_y = (stage.height() - cell_h).max(1.0);
        let rows_fit = ((stage.height() + gap) / (cell_h + gap) + 0.01).floor().max(1.0) as usize;

        // Cuadrícula fills rows left to right; the free desktop fills columns top to bottom.
        let cols_fit = ((stage.width() + gap) / (cell_w + gap) + 0.01).floor().max(1.0) as usize;
        let row_major = settings.mode == GridMode::Grid;
        let step = vec2(cell_w + gap, cell_h + gap);
        // every icon sits exactly on a cell: same row = same height, always
        let cell_pos = |col: usize, row: usize| -> Pos2 {
            let col = col.min(cols_fit.saturating_sub(1));
            let row = row.min(rows_fit.saturating_sub(1));
            pos2(stage.left() + col as f32 * step.x, stage.top() + row as f32 * step.y)
        };
        let slot_cell = |slot: usize| if row_major { (slot % cols_fit, slot / cols_fit) } else { (slot / rows_fit, slot % rows_fit) };
        // icons without a saved place take the first free cell, never one an icon was dragged to
        let mut taken = std::collections::HashSet::new();
        // the recycle bin: in its saved cell, else the bottom right one (as on a desktop)
        let clamp_cell = |(c, r): (usize, usize)| (c.min(cols_fit.saturating_sub(1)), r.min(rows_fit.saturating_sub(1)));
        let trash_shown = !settings.trash_hidden;
        let trash_cell = settings
            .trash_pos
            .map_or((cols_fit.saturating_sub(1), rows_fit.saturating_sub(1)), |v| clamp_cell(saved_cell(v, max_x, max_y, step)));
        if trash_shown {
            taken.insert(trash_cell);
        }
        // Saved cells, one icon per cell: when a size change (Iconos grandes) or a smaller window
        // folds two places into one, the later icon moves to the nearest free cell instead of
        // landing on top of the other.
        let mut placed: std::collections::HashMap<String, (usize, usize)> = std::collections::HashMap::new();
        for tile in &tiles {
            let (key, saved) = match tile {
                Tile::Single { key, .. } => (key, settings.free_positions.get(key).copied()),
                Tile::Folder { key, folder_idx, .. } => (key, settings.folders[*folder_idx].pos),
            };
            let Some(v) = saved else { continue };
            let want = clamp_cell(saved_cell(v, max_x, max_y, step));
            let cell = if taken.contains(&want) {
                let mut best = None;
                let mut best_d = i64::MAX;
                for r in 0..rows_fit {
                    for c in 0..cols_fit {
                        if taken.contains(&(c, r)) {
                            continue;
                        }
                        let d = (c as i64 - want.0 as i64).pow(2) + (r as i64 - want.1 as i64).pow(2);
                        if d < best_d {
                            best_d = d;
                            best = Some((c, r));
                        }
                    }
                }
                best.unwrap_or(want)
            } else {
                want
            };
            taken.insert(cell);
            placed.insert(key.clone(), cell);
        }
        let mut next_slot = 0usize;
        let mut default_pos = |_slot: usize| -> Pos2 {
            loop {
                let c = slot_cell(next_slot);
                next_slot += 1;
                if !taken.contains(&c) || next_slot > 10_000 {
                    taken.insert(c);
                    return cell_pos(c.0, c.1);
                }
            }
        };

        let now = Instant::now();
        // a new icon size: every icon starts from where it was shown and glides to its cell
        if self.last_size.is_some_and(|s| (s - icon_size).abs() > 0.5) {
            self.resize_glide = Some((now, std::mem::take(&mut self.last_cells)));
        }
        self.last_size = Some(icon_size);
        let glide_k = self.resize_glide.as_ref().map(|(at, _)| ease_in_out(now.saturating_duration_since(*at).as_secs_f32() / 0.45));
        if glide_k.is_some_and(|k| k >= 1.0) {
            self.resize_glide = None;
        }
        let mut rects: Vec<(String, Rect)> = Vec::with_capacity(tiles.len());
        let mut targets: Vec<Pos2> = Vec::with_capacity(tiles.len());
        for (slot, tile) in tiles.iter().enumerate() {
            let saved_norm = match tile {
                Tile::Single { key, .. } => settings.free_positions.get(key).copied(),
                Tile::Folder { folder_idx, .. } => settings.folders[*folder_idx].pos,
            };
            let tile_key = match tile {
                Tile::Single { key, .. } | Tile::Folder { key, .. } => key,
            };
            let pos = if let Some(&(c, r)) = placed.get(tile_key).filter(|_| saved_norm.is_some()) {
                cell_pos(c, r)
            } else {
                default_pos(slot)
            };
            let key = match tile {
                Tile::Single { key, .. } | Tile::Folder { key, .. } => key.clone(),
            };
            targets.push(pos);
            let active_pos = if self.dragging_key.as_deref() == Some(key.as_str())
                && let Some(dp) = self.drag_pos
            {
                pos2(
                    dp.x.clamp(stage.left(), stage.left() + max_x),
                    dp.y.clamp(stage.top(), stage.top() + max_y),
                )
            } else if let (Some((_, from)), Some(k)) = (&self.resize_glide, glide_k)
                && let Some(start) = from.get(&key)
            {
                // only after Ver > a new icon size: a dropped icon never travels
                ui.ctx().request_repaint();
                start.lerp(pos, k)
            } else {
                pos
            };
            self.last_cells.insert(key.clone(), active_pos);
            rects.push((key, Rect::from_min_size(active_pos, vec2(cell_w, cell_h))));
        }

        // the recycle bin follows the pointer while dragged, and sits in its cell otherwise
        let trash_target = cell_pos(trash_cell.0, trash_cell.1);
        let trash_pos = if self.dragging_key.as_deref() == Some(TRASH_KEY)
            && let Some(dp) = self.drag_pos
        {
            pos2(dp.x.clamp(stage.left(), stage.left() + max_x), dp.y.clamp(stage.top(), stage.top() + max_y))
        } else if let (Some((_, from)), Some(k)) = (&self.resize_glide, glide_k)
            && let Some(start) = from.get(TRASH_KEY)
        {
            start.lerp(trash_target, k)
        } else {
            trash_target
        };
        self.last_cells.insert(TRASH_KEY.to_owned(), trash_pos);
        let trash_rect = Rect::from_min_size(trash_pos, vec2(cell_w, cell_h));
        self.grid_geom = Some((stage, cell_w, cell_h, gap, max_x, max_y));
        self.last_targets = rects
            .iter()
            .zip(targets.iter())
            .map(|((k, _), q)| (k.clone(), cell_key(((q.x - stage.left()) / step.x).round().max(0.0) as usize, ((q.y - stage.top()) / step.y).round().max(0.0) as usize)))
            .collect();
        self.drop_target = None;
        if let Some(drag_k) = &self.dragging_key
            && !drag_k.starts_with("folder:")
            && drag_k != TRASH_KEY
            && let Some((_, drag_r)) = rects.iter().find(|(k, _)| k == drag_k)
        {
            let center = drag_r.center();
            for (k, r) in &rects {
                if k != drag_k && r.center().distance(center) < icon_size * 0.58 {
                    self.drop_target = Some(k.clone());
                    break;
                }
            }
            if trash_shown && self.drop_target.is_none() && trash_rect.center().distance(center) < icon_size * 0.7 {
                self.drop_target = Some(TRASH_KEY.to_owned());
            }
        }

        let mut drop_merge: Option<(String, String)> = None;
        let mut moved_save: Option<(String, [f32; 2])> = None;
        let mut titles = Vec::with_capacity(tiles.len() + 1);

        for (tile, (key, cell)) in tiles.iter().zip(rects.iter()) {
            let is_drop = self.drop_target.as_deref() == Some(key.as_str());
            match tile {
                Tile::Single { idx, inst, icon, .. } => {
                    let resp = self.paint_single_tile(
                        ui,
                        *cell,
                        *idx,
                        inst,
                        *icon,
                        art,
                        *idx == selected_idx,
                        is_drop,
                        icon_size,
                        radius,
                        opacity,
                        border_phase,
                        reduced_motion,
                        Sense::click_and_drag(),
                        &mut titles,
                        out,
                    );
                    self.handle_free_drag(
                        ui,
                        &resp,
                        key,
                        *cell,
                        stage,
                        cell_w,
                        cell_h,
                        gap,
                        max_x,
                        max_y,
                        settings.snap,
                        &mut drop_merge,
                        &mut moved_save,
                    );
                }
                Tile::Folder {
                    folder_idx,
                    members,
                    ..
                } => {
                    let fname = &settings.folders[*folder_idx].name;
                    let any_sel = members.iter().any(|(i, _, _)| *i == selected_idx);
                    let resp = self.paint_folder_tile(
                        ui,
                        *cell,
                        *folder_idx,
                        fname,
                        members,
                        art,
                        any_sel,
                        is_drop,
                        icon_size,
                        radius,
                        opacity,
                        border_phase,
                        &mut titles,
                    );
                    if resp.clicked() && !self.drag_moved && !self.release_after_drag {
                        self.open_folder = Some(*folder_idx);
                        self.folder_origin = Some(*cell);
                        self.folder_opened = None;
                        self.folder_closing = None;
                    }
                    self.handle_free_drag(
                        ui,
                        &resp,
                        key,
                        *cell,
                        stage,
                        cell_w,
                        cell_h,
                        gap,
                        max_x,
                        max_y,
                        settings.snap,
                        &mut drop_merge,
                        &mut moved_save,
                    );
                }
            }
        }


        if (drop_merge.is_some() || moved_save.is_some()) && settings.trash_pos.is_none() && trash_shown {
            settings.trash_pos = Some(cell_key(trash_cell.0, trash_cell.1));
        }
        let trash_drop = self.drop_target.as_deref() == Some(TRASH_KEY);
        let mut trash_moved: Option<(String, [f32; 2])> = None;
        if trash_shown {
            let resp = self.paint_trash_tile(ui, trash_rect, trash_items, trash_drop, icon_size, radius, opacity, &mut titles);
            if resp.clicked() && !self.drag_moved && !self.release_after_drag {
                out.open_trash = true;
                self.bounce = Some((TRASH_KEY.to_owned(), Instant::now()));
            }
            if resp.secondary_clicked() {
                self.trash_menu = resp.interact_pointer_pos();
            }
            let mut none = None;
            self.handle_free_drag(ui, &resp, TRASH_KEY, trash_rect, stage, cell_w, cell_h, gap, max_x, max_y, true, &mut none, &mut trash_moved);
        }
        let name_color = Color32::WHITE.gamma_multiply(opacity);
        let p = ui.painter();
        for title in titles {
            self.paint_shadowed_title(p, title.top_center, title.max_w, &title.title, title.size, name_color, opacity);
        }
        if let Some((_, cell)) = trash_moved {
            self.land = Some((TRASH_KEY.to_owned(), Instant::now()));
            settings.trash_pos = Some(cell);
            out.settings_dirty = true;
        }
        if let Some(at) = self.trash_menu {
            // the bin's menu: Ocultar papelera
            let m = Rect::from_min_size(at, vec2(196.0, 46.0));
            let lp = ui.ctx().layer_painter(egui::LayerId::new(Order::Foreground, Id::new("trash-menu")));
            shadow(&lp, m, 12.0, 14);
            lp.rect_filled(m, 12.0, Color32::from_rgba_unmultiplied(14, 10, 32, 246));
            let row = m.shrink(6.0);
            let r = egui::Area::new(Id::new("trash-menu-row")).order(Order::Foreground).fixed_pos(row.min).show(ui.ctx(), |ui| ui.allocate_response(row.size(), Sense::click())).inner;
            if r.hovered() {
                lp.rect_filled(row, 8.0, Color32::from_rgba_unmultiplied(168, 85, 247, 46));
            }
            lp.text(pos2(row.left() + 14.0, row.center().y), Align2::LEFT_CENTER, t("Ocultar papelera"), FontId::new(13.5, FontFamily::Name("ika-semibold".into())), Color32::from_rgb(236, 232, 255));
            if r.clicked() {
                settings.trash_hidden = true;
                out.settings_dirty = true;
                self.trash_menu = None;
            } else if ui.input(|i| (i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|q| !m.contains(q))) || i.key_pressed(egui::Key::Escape)) {
                self.trash_menu = None;
            }
        }
        // Any change (a move, a folder, the bin) first pins every icon where it is now, so the
        // others never slide over to fill the cell that was left empty.
        if drop_merge.is_some() || moved_save.is_some() {
            for ((tile, (key, _)), target) in tiles.iter().zip(rects.iter()).zip(targets.iter()) {
                if self.dragging_key.as_deref() == Some(key.as_str()) || drop_merge.as_ref().is_some_and(|(s, _)| s == key) || moved_save.as_ref().is_some_and(|(s, _)| s == key) {
                    continue;
                }
                let norm = cell_key(((target.x - stage.left()) / step.x).round().max(0.0) as usize, ((target.y - stage.top()) / step.y).round().max(0.0) as usize);
                match tile {
                    Tile::Single { key, .. } => {
                        settings.free_positions.entry(key.clone()).or_insert(norm);
                    }
                    Tile::Folder { folder_idx, .. } => {
                        settings.folders[*folder_idx].pos.get_or_insert(norm);
                    }
                }
            }
            out.settings_dirty = true;
        }
        // the landing: the tile that received the drop pops in place (no travel from the start)
        let landed: Option<String> = match (&drop_merge, &moved_save) {
            (Some((_, dst)), _) if dst == TRASH_KEY => Some(TRASH_KEY.to_owned()),
            (Some((_, dst)), _) => match dst.strip_prefix("folder:") {
                Some(id) => settings.folders.iter().position(|f| f.id == id).map(|i| format!("folder-tile:{i}")),
                None => Some(format!("folder-tile:{}", settings.folders.len())),
            },
            (None, Some((k, _))) => Some(match k.strip_prefix("folder:") {
                Some(id) => settings.folders.iter().position(|f| f.id == id).map_or(k.clone(), |i| format!("folder-tile:{i}")),
                None => k.clone(),
            }),
            _ => None,
        };
        if let Some(k) = landed {
            self.land = Some((k, Instant::now()));
            ui.ctx().request_repaint();
        }
        if let Some((src, dst)) = drop_merge {
            if dst == TRASH_KEY {
                settings.free_positions.remove(&src);
                out.trash_path = Some(src);
                out.settings_dirty = true;
                self.trash_count = None;
            } else if let Some(rest) = dst.strip_prefix("folder:") {
                if let Some(f) = settings.folders.iter_mut().find(|f| f.id == rest)
                    && !f.members.contains(&src)
                {
                    f.members.push(src);
                    out.settings_dirty = true;
                }
            } else if src != dst {
                let dst_pos = settings.free_positions.get(&dst).copied();
                let id = format!("g{}", settings.folders.len() + 1);
                settings.folders.push(GridFolder {
                    id,
                    name: t("Carpeta").into_owned(),
                    members: vec![dst, src],
                    pos: dst_pos,
                });
                out.settings_dirty = true;
            }
        } else if let Some((k, norm)) = moved_save {
            if let Some(rest) = k.strip_prefix("folder:") {
                if let Some(f) = settings.folders.iter_mut().find(|f| f.id == rest) {
                    f.pos = Some(norm);
                    out.settings_dirty = true;
                }
            } else {
                settings.free_positions.insert(k, norm);
                out.settings_dirty = true;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_free_drag(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        key: &str,
        cell: Rect,
        stage: Rect,
        cell_w: f32,
        cell_h: f32,
        gap: f32,
        max_x: f32,
        max_y: f32,
        snap: bool,
        drop_merge: &mut Option<(String, String)>,
        moved_save: &mut Option<(String, [f32; 2])>,
    ) {
        if resp.drag_started() {
            self.dragging_key = Some(key.to_owned());
            self.drag_pos = Some(cell.min);
            self.drag_moved = false;
            self.drag_offset = resp
                .interact_pointer_pos()
                .map_or(Vec2::ZERO, |p| p - cell.min);
        }
        if self.dragging_key.as_deref() == Some(key) {
            // follow the pointer every frame of the drag (not only on frames egui reports a
            // drag delta), so the icon is always under the cursor
            if let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos())) {
                let p = ptr - self.drag_offset;
                if self.drag_pos.is_some_and(|d| d.distance(p) > 1.5) {
                    self.drag_moved = true;
                }
                self.drag_pos = Some(p);
            }
            if resp.dragged() && resp.drag_delta().length_sq() > 2.0 {
                self.drag_moved = true;
            }
        }
        if self.dragging_key.as_deref() == Some(key) && resp.drag_stopped() {
            if self.drag_moved {
                if let Some(target) = self.drop_target.take()
                    && !key.starts_with("folder:")
                {
                    *drop_merge = Some((key.to_owned(), target));
                } else if let Some(pos) = self.drag_pos {
                    // dropped on the nearest whole cell: every row the area can hold, the last one
                    // included, and always aligned with its row
                    let _ = snap;
                    let step_x = cell_w + gap;
                    let step_y = cell_h + gap;
                    let cols = ((stage.width() + gap) / step_x + 0.01).floor().max(1.0);
                    let rows = ((stage.height() + gap) / step_y + 0.01).floor().max(1.0);
                    let col = ((pos.x - stage.left()) / step_x).round().clamp(0.0, cols - 1.0) as usize;
                    let row = ((pos.y - stage.top()) / step_y).round().clamp(0.0, rows - 1.0) as usize;
                    let _ = (max_x, max_y);
                    *moved_save = Some((key.to_owned(), cell_key(col, row)));
                }
            }
            self.dragging_key = None;
            self.drag_pos = None;
            // the release that ends a drag is not a click; later clicks must work again
            self.drag_moved = false;
            self.release_after_drag = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_single_tile(
        &mut self,
        ui: &mut Ui,
        cell: Rect,
        idx: usize,
        inst: &Instance,
        icon: u32,
        art: Option<CollectionArt>,
        selected: bool,
        drop_target: bool,
        icon_size: f32,
        radius: f32,
        opacity: f32,
        _border_phase: f32,
        reduced_motion: bool,
        sense: Sense,
        titles: &mut Vec<DeferredTitle>,
        out: &mut GridOutput,
    ) -> egui::Response {
        let id = ui.id().with(("grid-inst", &inst.path));
        let resp = ui.interact(cell, id, sense);
        let hot = resp.hovered();
        if hot {
            self.hovered_any = true;
        }
        let (box_center, scale, angle) = self.tile_motion(ui, &inst.path, cell, icon_size, hot, selected, drop_target, resp.is_pointer_button_down_on());
        let icon_rect = Rect::from_center_size(box_center, Vec2::splat(icon_size * scale));
        let p = ui.painter();

        // Mi Colección's selected tile: its glows behind the square icon, its border over it
        let icon_radius = if selected { 0.0 } else { radius };
        if selected {
            crate::home_widgets::collection::selected_glow(p, icon_rect, opacity);
        }
        let tint = Color32::from_white_alpha((255.0 * opacity) as u8);
        let _ = icon_radius;
        if let Some((tex, uv)) = self.hd.get(&inst.path) {
            paint_icon(p, tex, uv, icon_rect, angle, tint);
        } else if let Some(art) = art {
            paint_icon(p, art.id, art.uv(icon), icon_rect, angle, tint);
        } else {
            outline(
                p,
                icon_rect,
                radius,
                Color32::from_rgba_unmultiplied(30, 24, 54, (220.0 * opacity) as u8),
                Color32::from_rgba_unmultiplied(168, 85, 247, (120.0 * opacity) as u8),
            );
        }

        // a pink ring while an icon is dragged onto this one (a folder will be made)
        let secs = (ui.input(|i| i.time) % 10.0) as f32;
        if selected {
            // exactly Mi Colección's: the gradient turns once every 10 s
            let phase = if reduced_motion {
                0.0
            } else {
                secs / 10.0
            };
            crate::home_widgets::collection::selected_border(p, icon_rect, phase, opacity);
            if !reduced_motion && ui.input(|i| i.focused) {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
            }
        }
        if drop_target {
            paint_card_god_border(p, icon_rect.expand(4.0), 0.0, 2.0, secs, crate::theme::ActiveTheme::Preset(0));
        }
        let name_top = cell.top() + 4.0 + icon_size + 7.0;
        let font_sz = snap_title_font_size(icon_size);
        titles.push(DeferredTitle {
            top_center: pos2(cell.center().x, name_top),
            max_w: cell.width() - 4.0,
            title: inst.name.clone(),
            size: font_sz,
        });

        if resp.double_clicked() {
            out.select_index = Some(idx);
            out.play_index = Some(idx);
        } else if resp.clicked() && !self.drag_moved && !self.release_after_drag {
            out.select_index = Some(idx);
            self.bounce = Some((inst.path.clone(), Instant::now()));
        }
        if resp.secondary_clicked() {
            out.select_index = Some(idx);
            let at = resp.interact_pointer_pos().unwrap_or(cell.center());
            out.context_menu = Some((inst.clone(), at));
        }
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_folder_tile(
        &mut self,
        ui: &mut Ui,
        cell: Rect,
        folder_idx: usize,
        name: &str,
        members: &[(usize, &Instance, u32)],
        art: Option<CollectionArt>,
        selected: bool,
        drop_target: bool,
        icon_size: f32,
        radius: f32,
        opacity: f32,
        _border_phase: f32,
        titles: &mut Vec<DeferredTitle>,
    ) -> egui::Response {
        let id = ui.id().with(("grid-folder", folder_idx));
        let resp = ui.interact(cell, id, Sense::click_and_drag());
        let hot = resp.hovered();
        if hot {
            self.hovered_any = true;
        }
        let key = format!("folder-tile:{folder_idx}");
        let (box_center, scale, _) = self.tile_motion(ui, &key, cell, icon_size, hot, selected, drop_target, resp.is_pointer_button_down_on());
        let box_rect = Rect::from_center_size(box_center, Vec2::splat(icon_size * scale));
        let r = radius;
        let p = ui.painter();
        outline(
            p,
            box_rect,
            r,
            Color32::from_rgba_unmultiplied(18, 14, 28, (200.0 * opacity) as u8),
            if hot || drop_target {
                Color32::from_rgba_unmultiplied(236, 72, 153, (195.0 * opacity) as u8)
            } else {
                Color32::from_rgba_unmultiplied(168, 85, 247, (110.0 * opacity) as u8)
            },
        );
        let secs = (ui.input(|i| i.time) % 10.0) as f32;
        if drop_target {
            paint_card_god_border(p, box_rect.expand(3.0), 0.0, 1.8, secs, crate::theme::ActiveTheme::Preset(0));
        }
        let inner = box_rect.shrink(5.0);
        let mini = (inner.width() - 3.0) * 0.5;
        for slot in 0..4 {
            let sub = Rect::from_min_size(
                pos2(
                    inner.left() + (slot % 2) as f32 * (mini + 3.0),
                    inner.top() + (slot / 2) as f32 * (mini + 3.0),
                ),
                Vec2::splat(mini.max(4.0)),
            );
            if slot == 3 && members.len() > 4 {
                outline(
                    p,
                    sub,
                    3.0,
                    Color32::from_rgba_unmultiplied(168, 85, 247, (105.0 * opacity) as u8),
                    Color32::from_white_alpha((64.0 * opacity) as u8),
                );
                p.text(
                    sub.center(),
                    Align2::CENTER_CENTER,
                    &format!("+{}", members.len() - 3),
                    FontId::new(9.5, FontFamily::Name("ika-semibold".into())),
                    Color32::WHITE.gamma_multiply(opacity),
                );
            } else if let Some(&(_, inst, icon)) = members.get(slot) {
                let tint = Color32::from_white_alpha((255.0 * opacity) as u8);
                if let Some((tex, uv)) = self.hd.get(&inst.path) {
                    p.add(egui::epaint::RectShape::filled(sub, 0.0, tint).with_texture(tex, uv));
                } else if let Some(art) = art {
                    p.add(egui::epaint::RectShape::filled(sub, 0.0, tint).with_texture(art.id, art.uv(icon)));
                }
            }
        }
        let name_top = cell.top() + 4.0 + icon_size + 7.0;
        let font_sz = snap_title_font_size(icon_size);
        titles.push(DeferredTitle {
            top_center: pos2(cell.center().x, name_top),
            max_w: cell.width() - 4.0,
            title: name.to_owned(),
            size: font_sz,
        });
        resp
    }

    /// The motion of one tile: it pops in (staggered) the first time it shows, lifts and grows on
    /// hover, squishes while pressed, bounces after a click, wobbles while it is being dragged
    /// and pulses when another icon hovers over it to make a folder. Returns the icon's centre,
    /// its scale and its tilt.
    #[allow(clippy::too_many_arguments)]
    fn tile_motion(&mut self, ui: &Ui, key: &str, cell: Rect, icon_size: f32, hot: bool, selected: bool, drop_target: bool, pressed: bool) -> (Pos2, f32, f32) {
        let ctx = ui.ctx();
        let now = Instant::now();
        let t = ctx.input(|i| i.time) as f32;
        let id = Id::new(("grid-motion", key));
        let hov = ctx.animate_bool_with_time(id.with("hov"), hot, 0.16);
        let sel = ctx.animate_bool_with_time(id.with("sel"), selected, 0.22);
        let press = ctx.animate_bool_with_time(id.with("press"), pressed, 0.08);
        let drop = ctx.animate_bool_with_time(id.with("drop"), drop_target, 0.14);
        let pop = 1.0_f32;
        // click bounce: a damped spring for 0.6 s
        let bounce = self.bounce.as_ref().filter(|(k, _)| k == key).map_or(0.0, |(_, at)| {
            let s = now.saturating_duration_since(*at).as_secs_f32();
            if s < 0.6 { (s * 22.0).sin() * (-s * 7.0).exp() * 0.12 } else { 0.0 }
        });
        // landing after a drop: drops in from slightly bigger, squashes and springs to rest
        let land = self.land.as_ref().filter(|(k, _)| k == key).map_or(0.0, |(_, at)| {
            let s = now.saturating_duration_since(*at).as_secs_f32();
            if s < 0.55 { (1.0 - s / 0.55) * ((s * 26.0).cos() * (-s * 6.5).exp()) * 0.16 } else { 0.0 }
        });
        let dragging = self.dragging_key.as_deref() == Some(key) && self.drag_moved;
        let wobble = if dragging { (t * 14.0).sin() * 0.06 } else { 0.0 };
        let pulse = drop * (1.0 + 0.04 * (t * 9.0).sin());
        let scale = (0.2 + 0.8 * pop) * (1.0 + 0.08 * hov + 0.03 * sel + 0.14 * pulse + if dragging { 0.12 } else { 0.0 }) * (1.0 - 0.07 * press) + bounce + land;
        let lift = 4.0 * hov + if dragging { 6.0 } else { 0.0 } + (1.0 - pop) * 10.0;
        let animating = pop < 1.0 || bounce != 0.0 || land != 0.0 || dragging || drop > 0.0 || (0.001..0.999).contains(&hov) || (0.001..0.999).contains(&press);
        if animating {
            ctx.request_repaint();
        }
        (pos2(cell.center().x, cell.top() + 4.0 + icon_size * 0.5 - lift), scale.max(0.05), wobble)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_shadowed_title(
        &self,
        p: &Painter,
        top_center: Pos2,
        max_w: f32,
        title: &str,
        size: f32,
        color: Color32,
        opacity: f32,
    ) {
        let mut job = egui::text::LayoutJob::single_section(
            title.to_owned(),
            egui::TextFormat {
                font_id: FontId::new(size, FontFamily::Name("ika-semibold".into())),
                color,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_w.max(24.0),
            max_rows: 2,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        job.halign = egui::Align::Center;
        let galley = p.ctx().fonts_mut(|f| f.layout_job(job));
        // centred rows are laid out around x = 0, so the galley goes at the cell's centre
        let pos = pos2(top_center.x, top_center.y);
        paint_soft_shadow(p, pos, &galley, opacity);
        p.galley(pos, galley, color);
    }

    /// The open folder, as on Android: a rounded dark panel that grows out of the folder's tile,
    /// its members in a grid of icons with their names, and "Editar nombre" plus a ⋮ menu below.
    #[allow(clippy::too_many_arguments)]
    fn paint_folder_modal(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        folder_idx: usize,
        entries: &[(usize, &Instance, u32)],
        art: Option<CollectionArt>,
        settings: &mut HomeGridSettings,
        selected_idx: usize,
        _border_phase: f32,
        reduced_motion: bool,
        now: Instant,
        out: &mut GridOutput,
    ) {
        let members: Vec<(usize, &Instance, u32)> = settings.folders[folder_idx]
            .members
            .iter()
            .filter_map(|path| entries.iter().copied().find(|(_, inst, _)| inst.path == path.as_str()))
            .collect();
        // up to 4 columns, as many rows as needed (scrolls past 3)
        let cols = members.len().clamp(1, 4);
        let rows = members.len().div_ceil(cols).max(1);
        let tile = 92.0_f32;
        let row_h = 116.0_f32;
        let pad = 26.0_f32;
        let foot = 58.0_f32;
        let w = cols as f32 * tile + (cols as f32 - 1.0) * 18.0 + pad * 2.0;
        let shown_rows = rows.min(3) as f32;
        let h = pad + shown_rows * row_h + foot;
        // as on Android, the panel opens where the folder is: centred on its tile, kept on screen
        let anchor = self.folder_origin.map_or(screen.center(), |r| r.center());
        let size = vec2(w.max(260.0), h);
        let mut target = Rect::from_center_size(anchor, size);
        let bounds = screen.shrink(12.0);
        target = target.translate(vec2(
            (bounds.left() - target.left()).max(0.0) + (bounds.right() - target.right()).min(0.0),
            (bounds.top() - target.top()).max(0.0) + (bounds.bottom() - target.bottom()).min(0.0),
        ));

        // grow out of the folder's tile with a soft overshoot; shrink back into it when closing
        let opened = self.folder_opened.get_or_insert(now);
        let k_in = (now.saturating_duration_since(*opened).as_secs_f32() / 0.34).clamp(0.0, 1.0);
        let k = match self.folder_closing {
            Some(at) => 1.0 - (now.saturating_duration_since(at).as_secs_f32() / 0.2).clamp(0.0, 1.0),
            None => k_in,
        };
        if self.folder_closing.is_some() && k <= 0.0 {
            self.open_folder = None;
            self.folder_closing = None;
            self.folder_opened = None;
            return;
        }
        let grow = if self.folder_closing.is_some() { ease_in_out(k) } else { back_out(k) };
        let from = self.folder_origin.unwrap_or(Rect::from_center_size(target.center(), vec2(64.0, 64.0)));
        let area = Rect::from_min_max(from.min.lerp(target.min, grow), from.max.lerp(target.max, grow));
        let fade = (k * 1.6).clamp(0.0, 1.0);
        let content = ease_out((k - 0.35) / 0.65);
        if k < 1.0 {
            ctx.request_repaint();
        }
        self.folder_rect = Some(target.union(area));

        let mut close = false;
        let mut extract_member: Option<(String, Option<Pos2>)> = None;
        if ctx.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| !area.contains(p)))
            || ctx.input(|i| i.key_pressed(egui::Key::Escape) && !self.folder_editing)
        {
            close = true;
        }

        egui::Area::new(Id::new("ika-home-grid-folder-modal"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                // the wallpaper dims behind the open folder
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha((90.0 * fade) as u8));
                let p = ui.painter().clone();
                let radius = 30.0 * grow.max(0.3);
                p.add(egui::epaint::RectShape::filled(area.translate(vec2(0.0, 10.0)), radius, Color32::from_black_alpha((120.0 * fade) as u8)).with_blur_width(40.0));
                p.rect_filled(area, radius, Color32::from_rgba_unmultiplied(22, 22, 26, (242.0 * fade) as u8));
                if content <= 0.0 {
                    return;
                }
                let mut p = p.with_clip_rect(area);
                p.multiply_opacity(content);

                // the members, each popping in a little after the previous one
                let grid_top = area.top() + pad;
                let grid_h = shown_rows * row_h;
                let scroll_id = Id::new(("ika-folder-scroll", folder_idx));
                let mut scroll: f32 = ui.data(|d| d.get_temp(scroll_id)).unwrap_or(0.0);
                let max_scroll = ((rows as f32 - shown_rows) * row_h).max(0.0);
                if ui.rect_contains_pointer(area) {
                    scroll = (scroll - ui.input(|i| i.smooth_scroll_delta.y)).clamp(0.0, max_scroll);
                }
                ui.data_mut(|d| d.insert_temp(scroll_id, scroll));
                let grid_clip = Rect::from_min_size(pos2(area.left(), grid_top - 8.0), vec2(area.width(), grid_h + 8.0));
                let inner_w = cols as f32 * tile + (cols as f32 - 1.0) * 18.0;
                let left = area.center().x - inner_w * 0.5;
                for (i, (idx, inst, icon)) in members.iter().enumerate() {
                    let (c, r) = (i % cols, i / cols);
                    let cell = Rect::from_min_size(pos2(left + c as f32 * (tile + 18.0), grid_top + r as f32 * row_h - scroll), vec2(tile, row_h));
                    if !cell.intersects(grid_clip) {
                        continue;
                    }
                    let delay = 0.12 + i as f32 * 0.035;
                    let pop = back_out(((now.saturating_duration_since(*opened).as_secs_f32() - delay) / 0.3).clamp(0.0, 1.0));
                    if pop < 1.0 {
                        ctx.request_repaint();
                    }
                    let resp = ui.interact(cell.intersect(grid_clip), ui.id().with(("folder-member", &inst.path)), Sense::click_and_drag());
                    let hov = ui.ctx().animate_bool_with_time(ui.id().with(("folder-member-hov", &inst.path)), resp.hovered(), 0.14);
                    let press = if resp.is_pointer_button_down_on() { 0.94 } else { 1.0 };
                    let bounce = self.bounce.as_ref().filter(|(k, _)| *k == inst.path).map_or(0.0, |(_, at)| {
                        let s = now.saturating_duration_since(*at).as_secs_f32();
                        if s < 0.6 { ui.ctx().request_repaint(); (s * 22.0).sin() * (-s * 7.0).exp() * 0.12 } else { 0.0 }
                    });
                    let size = 64.0 * ((0.4 + 0.6 * pop) * (1.0 + 0.08 * hov) * press + bounce);
                    let ic = Rect::from_center_size(pos2(cell.center().x, cell.top() + 38.0 - 3.0 * hov), Vec2::splat(size));
                    let gp = p.with_clip_rect(grid_clip.intersect(area));
                    let dragged_here = self.folder_drag.as_deref() == Some(inst.path.as_str());
                    let tint = Color32::from_white_alpha((255.0 * pop.clamp(0.0, 1.0) * if dragged_here { 0.3 } else { 1.0 }) as u8);
                    let is_selected = *idx == selected_idx;
                    // the selected member gets the same animated border as the loose icons
                    if is_selected {
                        crate::home_widgets::collection::selected_glow(&gp, ic, pop.clamp(0.0, 1.0));
                    }
                    if let Some((tex, uv)) = self.hd.get(&inst.path) {
                        gp.add(egui::epaint::RectShape::filled(ic, 0.0, tint).with_texture(tex, uv));
                    } else if let Some(art) = art {
                        gp.add(egui::epaint::RectShape::filled(ic, 0.0, tint).with_texture(art.id, art.uv(*icon)));
                    }
                    if is_selected {
                        let phase = if reduced_motion {
                            0.0
                        } else {
                            (ui.input(|i| i.time) % 10.0) as f32 / 10.0
                        };
                        crate::home_widgets::collection::selected_border(&gp, ic, phase, pop.clamp(0.0, 1.0));
                        if !reduced_motion && ui.input(|i| i.focused) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
                        }
                    }
                    let mut job = egui::text::LayoutJob::single_section(
                        inst.name.clone(),
                        egui::TextFormat { font_id: FontId::new(13.0, FontFamily::Name("ika-semibold".into())), color: Color32::WHITE, ..Default::default() },
                    );
                    job.wrap = egui::text::TextWrapping { max_width: tile + 8.0, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                    job.halign = egui::Align::Center;
                    let g = gp.ctx().fonts_mut(|f| f.layout_job(job));
                    gp.galley(pos2(cell.center().x, cell.top() + 80.0), g, Color32::from_rgb(230, 230, 236).gamma_multiply(pop.clamp(0.0, 1.0)));
                    if resp.double_clicked() {
                        out.select_index = Some(*idx);
                        out.play_index = Some(*idx);
                        close = true;
                    } else if resp.clicked() {
                        out.select_index = Some(*idx);
                        self.bounce = Some((inst.path.clone(), now));
                    }
                    if resp.secondary_clicked() {
                        extract_member = Some((inst.path.clone(), None));
                    }
                    if resp.drag_started() {
                        self.folder_drag = Some(inst.path.clone());
                    }
                }

                if let Some(path) = self.folder_drag.clone() {
                    let pointer = ui.input(|i| i.pointer.latest_pos());
                    if ui.input(|i| i.pointer.any_down()) {
                        if let (Some(at), Some((_, inst, icon))) = (pointer, members.iter().find(|(_, i, _)| i.path == path)) {
                            let r = Rect::from_center_size(at, Vec2::splat(70.0));
                            let lp = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::new("folder-drag-icon")));
                            let out_of_panel = !area.contains(at);
                            lp.add(egui::epaint::RectShape::filled(r.translate(vec2(0.0, 8.0)), 0.0, Color32::from_black_alpha(90)).with_blur_width(18.0));
                            if let Some((tex, uv)) = self.hd.get(&inst.path) {
                                lp.add(egui::epaint::RectShape::filled(r, 0.0, Color32::WHITE).with_texture(tex, uv));
                            } else if let Some(art) = art {
                                lp.add(egui::epaint::RectShape::filled(r, 0.0, Color32::WHITE).with_texture(art.id, art.uv(*icon)));
                            }
                            if out_of_panel {
                                lp.text(r.center_bottom() + vec2(0.0, 14.0), Align2::CENTER_CENTER, t("Soltar para sacar"), FontId::new(12.0, FontFamily::Name("ika-semibold".into())), Color32::WHITE);
                            }
                        }
                        ctx.request_repaint();
                    } else {
                        if let Some(at) = pointer
                            && !area.contains(at)
                        {
                            extract_member = Some((path, Some(at)));
                        }
                        self.folder_drag = None;
                    }
                }

                // footer: the name (click to edit) and the ⋮ menu
                let foot_r = Rect::from_min_max(pos2(area.left(), area.bottom() - foot), area.max);
                let name_r = Rect::from_center_size(foot_r.center(), vec2((foot_r.width() - 60.0).max(120.0), 34.0));
                let folder = &mut settings.folders[folder_idx];
                if self.folder_editing {
                    p.rect_filled(name_r, 10.0, Color32::from_white_alpha(14));
                    let te = ui.place(
                        name_r.shrink2(vec2(12.0, 6.0)),
                        egui::TextEdit::singleline(&mut folder.name)
                            .id_salt("grid-folder-title")
                            .char_limit(32)
                            .horizontal_align(egui::Align::Center)
                            .font(FontId::new(17.0, FontFamily::Name("ika-semibold".into())))
                            .text_color(Color32::WHITE)
                            .frame(egui::Frame::NONE),
                    );
                    if !self.folder_edit_focused {
                        te.request_focus();
                        self.folder_edit_focused = true;
                    }
                    if te.changed() {
                        out.settings_dirty = true;
                    }
                    if te.lost_focus() {
                        self.folder_editing = false;
                        self.folder_edit_focused = false;
                    }
                } else {
                    let resp = ui.interact(name_r, ui.id().with("folder-name"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
                    let hov = ui.ctx().animate_bool_with_time(ui.id().with("folder-name-hov"), resp.hovered(), 0.14);
                    if hov > 0.01 {
                        p.rect_filled(name_r, 10.0, Color32::from_white_alpha((12.0 * hov) as u8));
                    }
                    let label = if folder.name.trim().is_empty() || folder.name == t("Carpeta") { t("Editar nombre").into_owned() } else { folder.name.clone() };
                    let col = if label == t("Editar nombre") { Color32::from_rgb(140, 140, 150) } else { Color32::WHITE };
                    p.text(name_r.center(), Align2::CENTER_CENTER, label, FontId::new(17.0, FontFamily::Name("ika-semibold".into())), col);
                    if resp.clicked() {
                        self.folder_editing = true;
                        self.folder_edit_focused = false;
                    }
                }
            });

        if let Some((m_key, drop_at)) = extract_member {
            // first pin every tile where it is, so nothing slides into the gaps
            for (key, norm) in &self.last_targets {
                if let Some(rest) = key.strip_prefix("folder:") {
                    if let Some(f) = settings.folders.iter_mut().find(|f| f.id == rest) {
                        f.pos.get_or_insert(*norm);
                    }
                } else {
                    settings.free_positions.entry(key.clone()).or_insert(*norm);
                }
            }
            let folder_pos = settings.folders[folder_idx].pos;
            let is_favorites = settings.folders[folder_idx].id == FAVORITES_FOLDER;
            if is_favorites {
                out.unfavorite = Some(m_key.clone());
            }
            settings.folders[folder_idx].members.retain(|x| x != &m_key);
            // the icon lands in the cell where it was let go (or leaves the folder in place)
            match (drop_at, self.grid_geom) {
                (Some(at), Some((stage, cell_w, cell_h, gap, _, _))) => {
                    let step = vec2(cell_w + gap, cell_h + gap);
                    let q = at - vec2(cell_w * 0.5, cell_h * 0.4) - stage.min;
                    let cols = ((stage.width() + gap) / step.x + 0.01).floor().max(1.0);
                    let rows = ((stage.height() + gap) / step.y + 0.01).floor().max(1.0);
                    let col = (q.x / step.x).round().clamp(0.0, cols - 1.0) as usize;
                    let row = (q.y / step.y).round().clamp(0.0, rows - 1.0) as usize;
                    settings.free_positions.insert(m_key.clone(), cell_key(col, row));
                }
                _ => {
                    settings.free_positions.remove(&m_key);
                }
            }
            if settings.folders[folder_idx].members.len() <= usize::from(!is_favorites) {
                // a folder with one icon left becomes that icon again, in the folder's place
                if let (Some(last), Some(pos)) = (settings.folders[folder_idx].members.first().cloned(), folder_pos) {
                    settings.free_positions.insert(last, pos);
                }
                settings.folders.remove(folder_idx);
                self.open_folder = None;
                self.folder_opened = None;
                self.folder_closing = None;
            } else if drop_at.is_some() {
                self.folder_closing = Some(now);
            }
            out.settings_dirty = true;
        } else if close && self.folder_closing.is_none() {
            self.folder_closing = Some(now);
            self.folder_editing = false;
            ctx.request_repaint();
        }
    }
}

struct DeferredTitle {
    top_center: Pos2,
    max_w: f32,
    title: String,
    size: f32,
}

fn snap_title_font_size(icon_size: f32) -> f32 {
    ((icon_size * 0.17).clamp(10.5, 12.5) * 2.0).round() * 0.5
}

fn cmp_ignore_case(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().flat_map(char::to_lowercase);
    let mut bi = b.chars().flat_map(char::to_lowercase);
    loop {
        match (ai.next(), bi.next()) {
            (Some(ca), Some(cb)) => match ca.cmp(&cb) {
                std::cmp::Ordering::Equal => continue,
                ord => return ord,
            },
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
        }
    }
}

/// A soft, diffuse shadow under a text: a GPU-blurred dark pill behind each line plus a single
/// crisp drop-shadow copy.
fn paint_soft_shadow(p: &Painter, pos: Pos2, galley: &std::sync::Arc<egui::Galley>, opacity: f32) {
    let size = galley.rows.first().map_or(12.0, |r| r.row.size.y);
    let blur = size * 1.5;
    for row in &galley.rows {
        let r = row.rect_without_leading_space().translate(pos.to_vec2() + vec2(0.0, size * 0.22));
        if r.width() <= 0.0 {
            continue;
        }
        let core = r.expand2(vec2(size * 0.1, size * 0.05));
        p.add(egui::epaint::RectShape::filled(core, size * 0.3, Color32::from_black_alpha((120.0 * opacity) as u8)).with_blur_width(blur));
    }
    p.galley_with_override_text_color(
        pos + vec2(0.0, 1.5),
        galley.clone(),
        Color32::from_black_alpha((175.0 * opacity) as u8),
    );
}

/// The small glyphs of the desktop menu's rows (Ver, Ordenar por, Actualizar, Nuevo).
fn menu_icon(p: &Painter, kind: u8, c: Pos2, col: Color32) {
    let st = Stroke::new(1.5, col);
    match kind {
        5 => {
            // an eye with a stroke through it
            let top: Vec<Pos2> = (0..=16).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 16.0;
                c + vec2(-7.0 * a.cos(), -4.2 * a.sin())
            }).collect();
            let low: Vec<Pos2> = top.iter().map(|q| pos2(q.x, 2.0 * c.y - q.y)).collect();
            p.add(egui::Shape::line(top, st));
            p.add(egui::Shape::line(low, st));
            p.circle_stroke(c, 2.2, st);
            p.line_segment([c + vec2(-6.5, 6.5), c + vec2(6.5, -6.5)], st);
        }
        4 => {
            // the carousel: a big card between two smaller ones
            p.rect_stroke(Rect::from_center_size(c, vec2(7.0, 10.0)), 1.5, st, StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(c + vec2(-7.0, 0.0), vec2(3.5, 7.0)), 1.0, st, StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(c + vec2(7.0, 0.0), vec2(3.5, 7.0)), 1.0, st, StrokeKind::Middle);
        }
        0 => {
            for (dx, dy) in [(-3.5, -3.5), (3.5, -3.5), (-3.5, 3.5), (3.5, 3.5)] {
                p.rect_stroke(Rect::from_center_size(c + vec2(dx, dy), Vec2::splat(5.0)), 1.2, st, StrokeKind::Middle);
            }
        }
        1 => {
            p.line_segment([c + vec2(-3.5, -6.0), c + vec2(-3.5, 6.0)], st);
            p.add(egui::Shape::line(vec![c + vec2(-6.5, -3.0), c + vec2(-3.5, -6.0), c + vec2(-0.5, -3.0)], st));
            p.line_segment([c + vec2(3.5, -6.0), c + vec2(3.5, 6.0)], st);
            p.add(egui::Shape::line(vec![c + vec2(0.5, 3.0), c + vec2(3.5, 6.0), c + vec2(6.5, 3.0)], st));
        }
        2 => {
            let pts: Vec<Pos2> = (0..=20).map(|i| {
                let a = (40.0 + 300.0 * i as f32 / 20.0).to_radians();
                c + vec2(a.cos(), -a.sin()) * 6.0
            }).collect();
            let tip = pts[0];
            p.add(egui::Shape::line(pts, st));
            p.add(egui::Shape::line(vec![tip + vec2(-4.0, -0.5), tip, tip + vec2(0.5, -4.0)], st));
        }
        _ => {
            p.circle_stroke(c, 7.0, st);
            p.line_segment([c + vec2(-3.5, 0.0), c + vec2(3.5, 0.0)], st);
            p.line_segment([c + vec2(0.0, -3.5), c + vec2(0.0, 3.5)], st);
        }
    }
}

/// The grid's tiles, folders, badges and fields have no thin border: only the fill.
fn outline(p: &Painter, rect: Rect, radius: f32, fill: Color32, _border: Color32) {
    p.rect_filled(rect, radius, fill);
}

/// Ease-out with a small overshoot (a "pop").
fn back_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let c1 = 1.70158_f32;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

fn ease_in_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// An icon as a textured quad, turned by `angle` radians around its centre.
fn paint_icon(p: &Painter, tex: egui::TextureId, uv: Rect, r: Rect, angle: f32, tint: Color32) {
    if angle.abs() < 1e-4 {
        p.add(egui::epaint::RectShape::filled(r, 0.0, tint).with_texture(tex, uv));
        return;
    }
    let (s, c) = angle.sin_cos();
    let center = r.center();
    let corner = |q: Pos2| {
        let d = q - center;
        pos2(center.x + d.x * c - d.y * s, center.y + d.x * s + d.y * c)
    };
    let mut mesh = egui::Mesh::with_texture(tex);
    for (q, u) in [(r.left_top(), uv.left_top()), (r.right_top(), uv.right_top()), (r.right_bottom(), uv.right_bottom()), (r.left_bottom(), uv.left_bottom())] {
        mesh.vertices.push(egui::epaint::Vertex { pos: corner(q), uv: u, color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// Saved places are grid cells, so they never drift when the window or the dock changes size:
/// a cell is stored as [-1 - col, -1 - row] (negative, so it cannot be mistaken for the older
/// 0..1 fractions of the free area, which are still read).
fn cell_key(col: usize, row: usize) -> [f32; 2] {
    [-1.0 - col as f32, -1.0 - row as f32]
}

/// The cell of a saved place: a stored cell as is, an old fraction rounded to its nearest cell.
fn saved_cell(v: [f32; 2], max_x: f32, max_y: f32, step: Vec2) -> (usize, usize) {
    if v[0] < 0.0 || v[1] < 0.0 {
        ((-v[0] - 1.0).round().max(0.0) as usize, (-v[1] - 1.0).round().max(0.0) as usize)
    } else {
        (
            ((v[0].clamp(0.0, 1.0) * max_x) / step.x).round().max(0.0) as usize,
            ((v[1].clamp(0.0, 1.0) * max_y) / step.y).round().max(0.0) as usize,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmp_ignore_case_orders_without_allocating() {
        assert_eq!(cmp_ignore_case("Alpha", "alpha"), std::cmp::Ordering::Equal);
        assert_eq!(cmp_ignore_case("alpha", "Beta"), std::cmp::Ordering::Less);
        assert_eq!(cmp_ignore_case("zebra", "Alpha"), std::cmp::Ordering::Greater);
        assert_eq!(cmp_ignore_case("mod", "modpack"), std::cmp::Ordering::Less);
    }

    #[test]
    fn snap_title_font_size_quantizes_to_half_points() {
        assert_eq!(snap_title_font_size(44.0), 10.5);
        assert_eq!(snap_title_font_size(64.0), 11.0);
        assert_eq!(snap_title_font_size(120.0), 12.5);
        let s = snap_title_font_size(66.0);
        assert!((s * 2.0 - (s * 2.0).round()).abs() < 1e-6);
    }

    #[test]
    fn pack_custom_atlas_creates_atlas_and_non_overlapping_uvs() {
        assert!(pack_custom_atlas(Vec::new()).is_none());
        let a = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        let b = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 255, 0, 255]));
        let c = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 255, 255]));
        let (atlas, uvs) = pack_custom_atlas(vec![
            ("a".into(), a),
            ("b".into(), b),
            ("c".into(), c),
        ])
        .expect("non-empty atlas");
        assert_eq!(atlas.dimensions(), (256, 256));
        assert_eq!(uvs.len(), 3);
        let uv_a = uvs["a"];
        let uv_b = uvs["b"];
        let uv_c = uvs["c"];
        assert!(!uv_a.intersects(uv_b));
        assert!(!uv_a.intersects(uv_c));
        assert!(!uv_b.intersects(uv_c));
    }
}
