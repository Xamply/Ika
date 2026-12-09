mod appearance_ui;
mod capes;
mod groups;
pub mod home_grid;
mod laika_ui;
mod model;
mod console;
pub(crate) mod egui_gpu;
mod oneko;
mod paint;
mod share;
mod social;
mod storage;
mod tube;
pub mod ui_settings;
mod windows_ui;
mod instance_ui;
mod specs;
pub(crate) use specs::java as specs_java;
pub(crate) mod instance_menu;
mod clock_blend;
pub use capes::active_cape_png;
pub use instance_menu::Action as MenuAction;
pub use instance_ui::Mode as InstanceMode;
pub use paint::PaintGpu;
pub use ui_settings::{ClockDateFormat, CloseAction, InstancePreset, UiSettings};
pub use windows_ui::{AppAction, game_window_mode};
pub use console::{Action as ConsoleAction, View as ConsoleView};
pub use oneko::Oneko;

pub(super) struct ClockSnapshot {
    pub style: crate::home_widgets::Style,
    pub scale: f32,
    pub clock_24h: bool,
}

impl Default for ClockSnapshot {
    fn default() -> Self {
        Self {
            style: crate::home_widgets::Style::Pixel,
            scale: 1.0,
            clock_24h: false,
        }
    }
}

use self::social::State;
use crate::{bridge_signal::Wake, home_widgets::ClockOcclusion, minecraft::Skin, shared::Source};
use egui::{Color32, Pos2, Rect, TextureHandle, Vec2, pos2, vec2};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use storage::{Cover, Crop};
use winit::{event::WindowEvent, event_loop::EventLoopProxy, window::Window};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Profile,
    Preferences,
    Friends,
    Groups,
    Instance,
    Capes,
    SkinEditor,
}

enum Update {
    Data(storage::Data),
    Skin(String, Option<Skin>),
    Social(String, Result<State, String>),
    Cover(Result<(Cover, Crop), String>),
    Heads(Vec<(String, Option<image::RgbaImage>)>),
    GroupsMine(Result<Vec<groups::Group>, String>),
    GroupsDiscover(Result<Vec<groups::Group>, String>),
    GroupsCoded(Result<(groups::Group, String), String>),
    GroupsCreated(Result<groups::Group, String>),
    GroupsActed {
        gid: String,
        action: &'static str,
        result: Result<groups::Group, String>,
    },
    GroupsProgress {
        key: String,
        label: Option<String>,
    },
    GroupsPublished {
        key: String,
        gid: String,
        result: Result<(groups::Group, String, String, bool), String>,
    },
    GroupsInstalled {
        key: String,
        ver: String,
        result: Result<(String, String, bool), String>,
    },
    GroupsChanges(String, Vec<(String, Option<bool>)>),
    GroupsImage(String, Option<image::RgbaImage>),
    GroupsVerified(Vec<String>),
    GroupsInstances(Vec<crate::minecraft::Instance>),
    IncomingInvite(Option<share::IncomingInvite>),
    IncomingProgress(String),
    IncomingDone(Result<(String, String), String>),
}

fn take_layer(ctx: &egui::Context, layer: egui::LayerId) -> Vec<egui::epaint::ClippedShape> {
    let mut shapes: Vec<_> = ctx.graphics_mut(|graphics| {
        std::mem::take(graphics.entry(layer)).all_entries().cloned().collect()
    });
    if let Some(transform) = ctx.layer_transform_to_global(layer) {
        for shape in &mut shapes {
            shape.transform(transform);
        }
    }
    shapes
}

pub enum WallpaperDetailsAction {
    Close,
    Reset,
    Set(usize, serde_json::Value),
    /// A slider being dragged: applied to the running wallpaper, not saved.
    Preview(usize, serde_json::Value),
}

pub struct Profile {
    data: storage::Data,
    tx: mpsc::Sender<Update>,
    rx: mpsc::Receiver<Update>,
    wake: EventLoopProxy<()>,
    loaded: bool,
    pub panel: Option<Panel>,
    instance_dialog: Option<instance_ui::Dialog>,
    instance_saved: Option<(std::path::PathBuf, String)>,
    ctx: egui::Context,
    input: Option<egui_winit::State>,
    dirty: bool,
    /// Opacity of Home's clock and floating console during a section change.
    home_opacity: f32,
    specs: specs::Specs,
    instance_menu: Option<instance_menu::Menu>,
    menu_action: Option<(MenuAction, String)>,
    wallpaper_menu: Option<instance_menu::Menu>,
    wallpaper_menu_action: Option<(MenuAction, crate::wallpapers::ContextInfo)>,
    wallpaper_details: Option<crate::wallpapers::DetailsView>,
    wallpaper_details_action: Option<WallpaperDetailsAction>,
    wallpaper_details_input: Option<egui_winit::State>,
    wallpaper_ctx: Option<egui::Context>,
    dock_visible: bool,
    clock_occlusion: ClockOcclusion,
    console: Option<console::Console>,
    console_action: Option<ConsoleAction>,
    console_pointer_active: bool,
    comparador: crate::comparador::Comparador,
    comparador_pointer_active: bool,
    pub gestor: crate::gestor::Gestor,
    gestor_pointer_active: bool,
    pub servidores: crate::servidores::Servidores,
    servidores_pointer_active: bool,
    incoming_invite: Option<share::IncomingInvite>,
    incoming_status: Option<String>,
    incoming_busy: bool,
    incoming_polling: bool,
    incoming_card_rect: Rect,
    pub oneko: Oneko,
    skin_pending: Option<String>,
    avatar: Option<TextureHandle>,
    avatar_is_skin: bool,
    skin_image: Option<(image::RgbaImage, bool)>,
    model: Option<model::PreviewTexture>,
    model_scratch: model::Scratch,
    rotation: model::Rotation,
    profile_rotation: ([f32; 2], f32),
    profile_head_armed: bool,
    profile_stage_rect: Option<Rect>,
    preview_skin: storage::SkinSelection,
    preview_image: Option<image::RgbaImage>,
    preview_empty: bool,
    pub(in crate::profile) pending_skin_upload: Option<PendingSkinUpload>,
    image: Option<TextureHandle>,
    friends: Option<State>,
    friend_target: String,
    friend_error: Option<String>,
    friend_pending: bool,
    profile_error: Option<String>,
    new_account: String,
    identity_edit: Option<storage::Identity>,
    remove_confirm: bool,
    cover_token: u64,
    cover_running: Option<(u64, Instant)>,
    cover_failed: bool,
    cover_importing: bool,
    cover_restart: bool,
    crop_edit: Option<Crop>,
    dialog: windows_ui::Dialog,
    art: Option<windows_ui::Art>,
    friend_heads: std::collections::BTreeMap<String, Option<TextureHandle>>,
    friend_mutating: bool,
    friend_remove: Option<String>,
    app_action: Option<AppAction>,
    system_autostart: Option<Result<bool, String>>,
    pub(in crate::profile) capes: capes::CapeStore,
    pub(in crate::profile) capes_state: windows_ui::CapesState,
    pub(in crate::profile) skin_editor: Option<windows_ui::SkinEditorState>,
    pub(in crate::profile) groups: windows_ui::GroupsState,
    pub(in crate::profile) skin_mode_glider: crate::titlebar::Glider,
    next_paint: Option<Instant>,
    border_tick: Option<Instant>,
    preferences_tube: Option<crate::crt::Tube>,
    tube_tick: Option<Instant>,
    reduced_motion: bool,
    pub ui_settings: UiSettings,
    ui_settings_native: bool,
    pub(super) clock_snapshot: ClockSnapshot,
    pub home_grid: home_grid::GridState,
    grid_output: home_grid::GridOutput,
    grid_trim_pending: bool,
}
pub(in crate::profile) struct PendingSkinUpload {
    pub slot: storage::SkinSlot,
    pub name: String,
    pub focus: bool,
}
impl Profile {
    pub fn has_account(&self) -> bool {
        !self.data.active.is_empty()
    }
    pub fn new(wake: EventLoopProxy<()>, enabled: bool, reduced_motion: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        if enabled {
            let (tx, wake) = (tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let result =
                    std::panic::catch_unwind(storage::load).unwrap_or_else(|_| storage::Data {
                        error: Some("No se pudieron leer los perfiles de WebView2.".into()),
                        ..Default::default()
                    });
                let _ = tx.send(Update::Data(result));
                let _ = wake.send_event(());
            });
        }
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        // no grey tooltips anywhere in the launcher
        ctx.all_styles_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
        windows_ui::install_fonts(&ctx);
        let mut out = Self {
            data: Default::default(),
            tx,
            rx,
            wake: wake.clone(),
            loaded: !enabled,
            panel: None,
            instance_dialog: None,
            instance_saved: None,
            ctx,
            input: None,
            dirty: false,
            home_opacity: 1.0,
            specs: specs::Specs::new(reduced_motion),
            instance_menu: None,
            menu_action: None,
            wallpaper_menu: None,
            wallpaper_menu_action: None,
            wallpaper_details: None,
            wallpaper_details_action: None,
            wallpaper_details_input: None,
            wallpaper_ctx: None,
            dock_visible: false,
            clock_occlusion: ClockOcclusion::default(),
            console: None,
            console_action: None,
            console_pointer_active: false,
            comparador: crate::comparador::Comparador::new(wake.clone(), reduced_motion),
            comparador_pointer_active: false,
            servidores: crate::servidores::Servidores::new(wake.clone(), reduced_motion),
            servidores_pointer_active: false,
            gestor: crate::gestor::Gestor::new(wake, reduced_motion),
            gestor_pointer_active: false,
            incoming_invite: None,
            incoming_status: None,
            incoming_busy: false,
            incoming_polling: false,
            incoming_card_rect: Rect::NOTHING,
            oneko: Oneko::new(),
            skin_pending: None,
            avatar: None,
            avatar_is_skin: false,
            skin_image: None,
            model: None,
            model_scratch: Default::default(),
            rotation: model::Rotation::profile_default(),
            profile_rotation: ([0.28, -1.02], 1.38),
            profile_head_armed: false,
            profile_stage_rect: None,
            preview_skin: storage::SkinSelection {
                id: String::new(),
                slim: false,
            },
            preview_image: None,
            preview_empty: false,
            pending_skin_upload: None,
            image: None,
            friends: None,
            friend_target: String::new(),
            friend_error: None,
            friend_pending: false,
            profile_error: None,
            cover_token: 0,
            cover_running: None,
            cover_failed: false,
            cover_importing: false,
            cover_restart: false,
            crop_edit: None,
            new_account: String::new(),
            identity_edit: None,
            remove_confirm: false,
            dialog: Default::default(),
            art: None,
            friend_heads: Default::default(),
            friend_mutating: false,
            friend_remove: None,
            app_action: None,
            system_autostart: None,
            capes: capes::CapeStore::load(),
            capes_state: Default::default(),
            skin_editor: None,
            groups: Default::default(),
            skin_mode_glider: crate::titlebar::Glider::new(
                windows_ui::mode_pill_span(false),
                Instant::now(),
            ),
            next_paint: None,
            border_tick: None,
            preferences_tube: None,
            tube_tick: None,
            reduced_motion,
            ui_settings: UiSettings::default(),
            ui_settings_native: false,
            clock_snapshot: ClockSnapshot::default(),
            home_grid: home_grid::GridState::default(),
            grid_output: home_grid::GridOutput::default(),
            grid_trim_pending: false,
        };
        let (ui_settings, ui_native) = UiSettings::load_native();
        out.ui_settings = ui_settings;
        out.ui_settings_native = ui_native;
        if enabled {
            let mut c = console::Console::new();
            c.set_appearance(out.ui_settings.console_autoscroll, out.ui_settings.console_colors);
            out.console = Some(c);
        }
        out
    }
    pub fn loading(&self) -> bool {
        !self.loaded
    }
    pub fn dock_ready(&self) -> bool {
        // A pending skin only changes the dock when no custom avatar is set.
        self.loaded
            && (self.skin_pending.as_ref() != Some(&self.data.active)
                || self.data.accounts.iter().any(|a| {
                    a.username == self.data.active && !a.custom_avatar_url.is_empty()
                }))
    }
    pub fn open_instance(&mut self, mode: InstanceMode, source: Option<crate::minecraft::Instance>) {
        if mode != InstanceMode::Create && source.is_none() { return; }
        if mode == InstanceMode::Export && self.friends.is_none() && !self.friend_pending {
            self.social(None);
        }
        self.open(Panel::Instance);
        self.instance_dialog = Some(instance_ui::Dialog::new(mode, source, self.data.active.clone(), self.wake.clone()));
        if self.has_tube() && !self.reduced_motion {
            self.preferences_tube = Some(crate::crt::Tube::new(false));
        }
    }
    pub fn take_instance_saved(&mut self) -> Option<(std::path::PathBuf, String)> {
        self.instance_saved.take()
    }
    fn has_tube(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Preferences | Panel::Friends | Panel::Capes | Panel::SkinEditor | Panel::Groups)
        ) || self.instance_dialog.is_some()
    }
    fn modal_has_backdrop(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Friends | Panel::Groups | Panel::Capes | Panel::SkinEditor)
        ) || self.instance_dialog.is_some()
    }
    pub fn open(&mut self, panel: Panel) {
        if let Some(console) = &mut self.console { console.pause_game(); }
        self.instance_dialog = None;
        self.panel = Some(panel);
        self.preferences_tube = (matches!(
            panel,
            Panel::Preferences | Panel::Friends | Panel::Capes | Panel::SkinEditor | Panel::Groups
        ) && !self.reduced_motion)
            .then(|| crate::crt::Tube::new(false));
        self.tube_tick = None;
        self.dialog.open(panel);
        self.friend_remove = None;
        self.dirty = true;
        self.cover_failed = false;
        self.crop_edit = None;
        self.identity_edit = None;
        self.remove_confirm = false;
        if panel == Panel::Profile {
            self.reset_preview();
            self.profile_head_armed = false;
            self.profile_stage_rect = None;
            self.rotation.cancel();
            self.rotation.restore_profile_state(self.profile_rotation.0, self.profile_rotation.1);
            self.rotation.set_idle_active(!self.reduced_motion, Instant::now());
        }
        if panel == Panel::Capes {
            self.rotation = model::Rotation::default();
            self.rotation.angles = [std::f32::consts::PI - 0.34, 0.12];
            self.rotation.set_idle_active(!self.reduced_motion, Instant::now());
            self.model = None;
        }
        if panel == Panel::SkinEditor {
            self.rotation = model::Rotation::default();
            self.rotation.set_idle_active(!self.reduced_motion, Instant::now());
            self.model = None;
        }
        if panel == Panel::Friends {
            self.social(None);
            self.check_incoming_invite();
        }
        if panel == Panel::Groups {
            self.open_groups_panel();
        }
    }
    pub(super) fn save_ui_settings(&mut self) {
        if let Err(err) = self.ui_settings.save() {
            self.profile_error = Some(err);
        } else {
            self.ui_settings_native = true;
            self.profile_error = None;
        }
        self.dirty = true;
    }

    /// Inicio's instances as the 3D carousel or the desktop grid (the context menus switch it).
    pub fn set_instance_preset(&mut self, grid: bool) {
        let next = if grid { InstancePreset::Grid } else { InstancePreset::Coverflow };
        if self.ui_settings.instance_preset == next {
            return;
        }
        if !grid {
            let _ = self.home_grid.clear_cache();
        }
        self.ui_settings.instance_preset = next;
        self.grid_trim_pending = true;
        self.save_ui_settings();
        self.dirty = true;
    }

    pub fn check_incoming_invite(&mut self) {
        if self.incoming_polling
            || self.incoming_busy
            || !crate::minecraft::valid_username(&self.data.active)
        {
            return;
        }
        self.incoming_polling = true;
        let me = self.data.active.clone();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let inv = share::poll_incoming(&me);
            let _ = tx.send(Update::IncomingInvite(inv));
            let _ = wake.send_event(());
        });
    }

    pub fn take_grid_trim_request(&mut self) -> bool {
        std::mem::take(&mut self.grid_trim_pending)
    }

    pub fn grid_loading(&self) -> bool {
        (self.grid_active_on_home() && self.home_grid.is_loading())
            || (self.gestor.active && crate::gestor::stage::shared().is_loading())
    }

    /// Auto-hide of the mode shown on Inicio: the carousel's or the grid's own setting.
    pub fn autohide_active(&self) -> bool {
        if self.ui_settings.instance_preset == InstancePreset::Grid {
            self.ui_settings.grid.autohide
        } else {
            self.ui_settings.autohide_home_instances
        }
    }

    pub fn toggle_grid_autohide(&mut self) {
        self.ui_settings.grid.autohide = !self.ui_settings.grid.autohide;
        self.save_ui_settings();
        self.dirty = true;
    }

    pub fn toggle_carousel_autohide(&mut self) {
        self.ui_settings.autohide_home_instances = !self.ui_settings.autohide_home_instances;
        self.save_ui_settings();
        self.dirty = true;
    }

    pub fn take_grid_output(&mut self) -> home_grid::GridOutput {
        std::mem::take(&mut self.grid_output)
    }

    pub fn grid_active_on_home(&self) -> bool {
        self.ui_settings.show_home_instances
            && self.ui_settings.instance_preset == InstancePreset::Grid
    }

    pub fn grid_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        self.grid_active_on_home() && self.home_grid.covers(window, p)
    }

    /// A right click on the free background of the desktop grid opens its context menu.
    pub fn grid_background_menu(&mut self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        if self.grid_active_on_home() && self.panel.is_none() && self.home_grid.background_at(window, p) {
            self.home_grid.open_menu(window, p);
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn close(&mut self) {
        if self.panel == Some(Panel::Profile) {
            self.profile_rotation = self.rotation.saved_state();
        }
        if self.panel == Some(Panel::Preferences) && self.identity_edit.is_some() {
            self.save_identity();
        }
        if self.instance_dialog.take().is_some() {
            self.ctx.set_transform_layer(windows_ui::preferences_layer(), egui::emath::TSTransform::IDENTITY);
        }
        self.panel = None;
        self.profile_head_armed = false;
        self.profile_stage_rect = None;
        self.skin_editor = None;
        self.preferences_tube = None;
        self.tube_tick = None;
        self.rotation.cancel();
        self.model = None;
        self.model_scratch = Default::default();
        self.preview_image = None;
        self.friend_remove = None;
        self.next_paint = None;
        self.border_tick = None;
        if let Some(art) = &self.art
            && art.release_panel_textures(self.image.is_none())
        {
            self.grid_trim_pending = true;
        }
        self.dirty = true;
    }
    pub fn dismiss(&mut self, now: Instant) {
        if self.instance_dialog.as_ref().is_some_and(instance_ui::Dialog::busy) { return; }
        if self.panel == Some(Panel::Preferences) && self.identity_edit.is_some() {
            self.save_identity();
        }
        if self.has_tube() && !self.reduced_motion {
            self.preferences_tube
                .get_or_insert_with(|| crate::crt::Tube::new(false))
                .close(now);
            self.tube_tick = None;
            self.dirty = true;
        } else {
            self.close();
        }
    }

    pub fn presented(&mut self, now: Instant) {
        if self.panel == Some(Panel::Profile) {
            self.rotation.presented(now);
        }
        if let Some(tube) = &mut self.preferences_tube {
            tube.presented(now);
        }
        if let Some(dialog) = &mut self.instance_dialog {
            dialog.picker_presented(now);
        }
    }
    pub fn account(&self) -> Option<(String, Option<Skin>)> {
        let n = &self.data.active;
        (!n.is_empty()).then(|| (n.clone(), self.data.skins.get(n).cloned()))
    }
    fn reset_skin(&mut self) {
        self.avatar = None;
        self.model = None;
        self.skin_image = None;
        if self.panel == Some(Panel::Profile) {
            self.profile_rotation = self.rotation.saved_state();
        }
        self.rotation = model::Rotation::profile_default();
        self.rotation.restore_profile_state(self.profile_rotation.0, self.profile_rotation.1);
        if self.panel == Some(Panel::Profile) {
            self.rotation.set_idle_active(!self.reduced_motion, Instant::now());
        }
        self.reset_preview();
        self.dirty = true;
    }
    fn reset_preview(&mut self) {
        self.preview_empty = false;
        self.pending_skin_upload = None;
        self.preview_skin = self.data.selection(&self.data.active);
        self.skin_mode_glider.select(
            windows_ui::mode_pill_span(self.preview_skin.slim),
            Instant::now(),
            true,
        );
        self.preview_image = None;
        self.model = None;
    }
    fn slot(&mut self, step: i32) {
        let name = &self.data.active;
        let list = self
            .data
            .wardrobe
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let current = if self.preview_empty {
            list.len() + 1
        } else {
            list.iter()
                .position(|s| s.id == self.preview_skin.id)
                .map_or(0, |n| n + 1)
        };
        let next = (current as i32 + step).rem_euclid(list.len() as i32 + 2) as usize;
        self.preview_empty = next == list.len() + 1;
        self.pending_skin_upload = None;
        self.dialog.confirm_skin_delete = false;
        self.preview_skin = if self.preview_empty || next == 0 {
            storage::SkinSelection {
                id: String::new(),
                slim: self.data.official.get(name).is_some_and(|s| s.slim),
            }
        } else {
            let slot = &list[next - 1];
            storage::SkinSelection {
                id: slot.id.clone(),
                slim: slot.model_type == "slim",
            }
        };
        self.skin_mode_glider.select(
            windows_ui::mode_pill_span(self.preview_skin.slim),
            Instant::now(),
            self.reduced_motion,
        );
        self.preview_image = None;
        self.model = None;
        self.activate_skin();
        self.dirty = true;
    }
    fn activate_skin(&mut self) {
        let name = self.data.active.clone();
        if name.is_empty() || self.preview_empty {
            return;
        }
        let key = name.to_ascii_lowercase();
        let old = self
            .data
            .edits
            .selected_skins
            .insert(key.clone(), self.preview_skin.clone());
        if let Err(e) = self.data.edits.save() {
            if let Some(old) = old {
                self.data.edits.selected_skins.insert(key, old);
            } else {
                self.data.edits.selected_skins.remove(&key);
            }
            self.profile_error = Some(e);
        } else {
            self.data.apply_skin(&name, &self.preview_skin.clone());
            self.profile_error = None;
            self.avatar = None;
            self.skin_image = None;
            self.preview_image = None;
            self.model = None;
        }
        self.dirty = true;
    }
    fn upload_skin(&mut self, window: &Window) {
        let name = self.data.active.clone();
        if name.is_empty() {
            return;
        }
        let Some(path) = file_dialog(window, false) else {
            return;
        };
        let Some(slot) = storage::SkinSlot::read_file(&path) else {
            self.profile_error = Some("Elige una textura PNG de Minecraft válida.".into());
            self.dirty = true;
            return;
        };
        if self
            .data
            .wardrobe
            .get(&name)
            .is_some_and(|list| list.iter().any(|x| x.id == slot.id))
        {
            self.pending_skin_upload = None;
            self.preview_empty = false;
            self.preview_skin = storage::SkinSelection {
                id: slot.id,
                slim: false,
            };
            self.activate_skin();
            return;
        }
        self.pending_skin_upload = Some(PendingSkinUpload {
            slot,
            name: String::new(),
            focus: true,
        });
        self.profile_error = None;
        self.preview_image = None;
        self.model = None;
        self.dirty = true;
    }
    fn commit_skin_upload(&mut self) {
        let name = self.data.active.clone();
        if name.is_empty() {
            self.pending_skin_upload = None;
            return;
        }
        let Some(mut pending) = self.pending_skin_upload.take() else {
            return;
        };
        let chosen: String = pending.name.trim().chars().take(32).collect();
        if chosen.is_empty() {
            pending.focus = true;
            self.pending_skin_upload = Some(pending);
            self.dirty = true;
            return;
        }
        let mut slot = pending.slot.clone();
        slot.name = chosen;
        slot.model_type = if self.preview_skin.slim {
            "slim".into()
        } else {
            "default".into()
        };
        let old_edits = self.data.edits.clone();
        let key = name.to_ascii_lowercase();
        if let Some(removed) = self.data.edits.hidden_skins.get_mut(&key) {
            removed.retain(|id| *id != slot.id);
        }
        let list = self.data.wardrobe.entry(name.clone()).or_default();
        if !list.iter().any(|x| x.id == slot.id) {
            let added = self
                .data
                .edits
                .uploaded_skins
                .entry(key)
                .or_default();
            added.push(slot.clone());
            if let Err(e) = self.data.edits.save() {
                self.data.edits = old_edits;
                self.pending_skin_upload = Some(pending);
                self.profile_error = Some(e);
                self.dirty = true;
                return;
            }
            list.push(slot.clone());
        }
        self.preview_empty = false;
        self.preview_skin = storage::SkinSelection {
            id: slot.id,
            slim: self.preview_skin.slim,
        };
        self.activate_skin();
    }
    fn delete_preview_skin(&mut self) {
        let name = self.data.active.clone();
        let key = name.to_ascii_lowercase();
        let id = self.preview_skin.id.clone();
        if name.is_empty() || id.is_empty() || self.preview_empty {
            return;
        }
        let was_active = self.data.selection(&name).id == id;
        let original = self.data.edits.clone();
        self.data
            .edits
            .hidden_skins
            .entry(key.clone())
            .or_default()
            .push(id.clone());
        if let Some(list) = self.data.edits.uploaded_skins.get_mut(&key) {
            list.retain(|s| s.id != id);
        }
        let official = storage::SkinSelection {
            id: String::new(),
            slim: self.data.official.get(&name).is_some_and(|skin| skin.slim),
        };
        if was_active {
            self.data.edits.selected_skins.insert(key, official.clone());
        }
        match self.data.edits.save() {
            Ok(()) => {
                if let Some(list) = self.data.wardrobe.get_mut(&name) {
                    list.retain(|s| s.id != id);
                }
                if was_active {
                    self.data.apply_skin(&name, &official);
                }
                self.profile_error = None;
                self.reset_skin();
            }
            Err(error) => {
                self.data.edits = original;
                self.profile_error = Some(error);
            }
        }
        self.dirty = true;
    }
    fn upload_cover(&mut self, window: &Window) {
        if self.cover_importing || !self.loaded {
            return;
        }
        let Some(path) = file_dialog(window, true) else {
            return;
        };
        self.cover_importing = true;
        self.dirty = true;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = storage::import_cover(&path);
            let _ = tx.send(Update::Cover(result));
            let _ = wake.send_event(());
        });
    }
    fn load_public_skin(&mut self) {
        let n = &self.data.active;
        if n.is_empty() || self.data.skins.contains_key(n) || self.skin_pending.as_ref() == Some(n)
        {
            return;
        }
        if let Some(a) = self
            .data
            .accounts
            .iter()
            .find(|a| a.username == *n)
            .cloned()
        {
            self.skin_pending = Some(n.clone());
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            std::thread::spawn(move || {
                let skin = storage::public_skin(&a);
                let _ = tx.send(Update::Skin(a.username, skin));
                let _ = wake.send_event(());
            });
        }
    }
    fn select(&mut self, n: String) {
        if self.data.active == n {
            return;
        }
        if let Err(e) = storage::save_selection(&n) {
            self.profile_error = Some(format!("No se pudo guardar la cuenta seleccionada: {e}"));
            self.dirty = true;
            return;
        }
        self.selected(n);
    }
    fn selected(&mut self, n: String) {
        self.data.active = n;
        self.identity_edit = None;
        self.remove_confirm = false;
        self.profile_error = None;
        self.friends = None;
        self.friend_pending = false;
        self.friend_mutating = false;
        self.friend_error = None;
        self.reset_skin();
        self.load_public_skin();
    }
    fn add_account(&mut self) {
        let name = self.new_account.trim().to_string();
        if !crate::minecraft::valid_username(&name) {
            self.profile_error = Some("Usa de 2 a 16 letras, números o guiones bajos.".into());
            self.dirty = true;
            return;
        }
        if let Some(existing) = self
            .data
            .accounts
            .iter()
            .find(|a| a.username.eq_ignore_ascii_case(&name))
        {
            self.select(existing.username.clone());
            return;
        }
        let original = self.data.edits.clone();
        self.data
            .edits
            .removed
            .retain(|n| !n.eq_ignore_ascii_case(&name));
        let account = storage::Account {
            username: name.clone(),
            ..Default::default()
        };
        if !self
            .data
            .edits
            .added
            .iter()
            .any(|a| a.username.eq_ignore_ascii_case(&name))
        {
            self.data.edits.added.push(account.clone());
        }
        if let Err(e) = self.data.edits.save() {
            self.data.edits = original;
            self.profile_error = Some(e);
            self.dirty = true;
            return;
        }
        self.data.accounts.push(account);
        self.new_account.clear();
        self.select(name);
        self.dirty = true;
    }
    fn delete_account(&mut self, username: String) {
        if username.trim().is_empty() {
            return;
        }
        self.data.edits.added.retain(|a| !a.username.eq_ignore_ascii_case(&username));
        if !self.data.edits.removed.iter().any(|n| n.eq_ignore_ascii_case(&username)) {
            self.data.edits.removed.push(username.clone());
        }
        self.data.accounts.retain(|a| !a.username.eq_ignore_ascii_case(&username));
        let _ = self.data.edits.save();
        if self.data.active.eq_ignore_ascii_case(&username) {
            let next = self.data.accounts.first().map(|a| a.username.clone()).unwrap_or_default();
            self.select(next);
        }
        self.dirty = true;
    }

    fn save_identity(&mut self) {
        let Some(a) = self
            .data
            .accounts
            .iter_mut()
            .find(|a| a.username == self.data.active)
        else {
            return;
        };
        let Some(mut edit) = self.identity_edit.take() else {
            return;
        };
        edit.display_name = edit.display_name.trim().to_owned();
        edit.status_quote = edit.status_quote.trim().to_owned();
        let name = a.username.to_ascii_lowercase();
        let old = self.data.edits.identity.insert(name.clone(), edit.clone());
        match self.data.edits.save() {
            Ok(()) => {
                a.display_name = edit.display_name;
                a.status_quote = edit.status_quote;
                self.profile_error = None;
            }
            Err(e) => {
                if let Some(old) = old {
                    self.data.edits.identity.insert(name, old);
                } else {
                    self.data.edits.identity.remove(&name);
                }
                self.identity_edit = Some(edit);
                self.profile_error = Some(e);
            }
        }
        self.dirty = true;
    }
    fn social(&mut self, action: Option<(&'static str, String)>) {
        if self.friend_pending || self.data.active.is_empty() {
            return;
        }
        self.friend_pending = true;
        self.friend_mutating = action.is_some();
        self.friend_error = None;
        self.dirty = true;
        let (name, tx, wake) = (self.data.active.clone(), self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = match action {
                Some((action, who)) => social::friend(&name, action, &who),
                None => social::sync(&name),
            };
            let _ = tx.send(Update::Social(name, result));
            let _ = wake.send_event(());
        });
    }
    pub fn poll(
        &mut self,
        now: Instant,
        visible: bool,
        bridge: Option<&Path>,
        wake: Option<&Wake>,
        gpu: &mut PaintGpu,
    ) -> bool {
        let mut changed = false;
        if let Some(dialog) = self.instance_dialog.as_mut() {
            let (dirty, saved) = dialog.poll();
            let dirty = dialog.tick_picker(now) || dirty;
            changed |= dirty;
            self.dirty |= dirty;
            if saved.is_some() {
                self.instance_saved = saved;
                self.dismiss(now);
            }
        }
        for msg in self.rx.try_iter().collect::<Vec<_>>() {
            changed = true;
            self.dirty = true;
            match msg {
                Update::Data(data) => {
                    self.loaded = true;
                    if !self.ui_settings_native && !data.webview_ui_keys.is_empty() {
                        self.ui_settings.migrate_webview(&data.webview_ui_keys);
                        if let Some(c) = &mut self.console {
                            c.set_appearance(self.ui_settings.console_autoscroll, self.ui_settings.console_colors);
                        }
                        self.app_action.get_or_insert(AppAction::ThemeChanged);
                    }
                    self.servidores.import_webview(data.server_catalog.as_deref());
                    self.data = data;
                    self.reset_skin();
                    self.load_public_skin();
                    if self.panel == Some(Panel::Friends) {
                        self.social(None);
                    }
                }
                Update::Skin(n, skin) => {
                    if self.skin_pending.as_ref() == Some(&n) {
                        self.skin_pending = None;
                    }
                    if let Some(mut skin) = skin {
                        self.data.official.insert(n.clone(), skin.clone());
                        let selection = self.data.selection(&n);
                        if selection.id.is_empty() || !self.data.skins.contains_key(&n) {
                            if self
                                .data
                                .edits
                                .selected_skins
                                .contains_key(&n.to_ascii_lowercase())
                            {
                                skin.slim = selection.slim;
                            }
                            self.data.skins.insert(n.clone(), skin);
                        }
                        if n == self.data.active {
                            self.reset_skin();
                        }
                    }
                }
                Update::Social(n, result) if n == self.data.active => {
                    self.friend_pending = false;
                    self.friend_mutating = false;
                    match result {
                        Ok(mut state) => {
                            state
                                .friends
                                .sort_unstable_by_key(|s| s.to_ascii_lowercase());
                            if state
                                .sent
                                .iter()
                                .any(|s| s.eq_ignore_ascii_case(self.friend_target.trim()))
                            {
                                self.friend_target.clear();
                            }
                            let names = state
                                .friends
                                .iter()
                                .chain(&state.sent)
                                .chain(state.requests.iter().map(|r| &r.from))
                                .cloned()
                                .collect();
                            self.friends = Some(state);
                            self.load_friend_heads(names);
                            self.friend_error = None;
                        }
                        Err(e) => self.friend_error = Some(e),
                    }
                }
                Update::Social(..) => {}
                Update::Heads(heads) => {
                    for (name, avatar) in heads {
                        if let Some(slot) = self.friend_heads.get_mut(&name) {
                            *slot = avatar.map(|a| {
                                load_image(
                                    &self.ctx,
                                    "friend-head",
                                    &a,
                                    egui::TextureOptions::NEAREST,
                                )
                            });
                        }
                    }
                }
                Update::Cover(result) => {
                    self.cover_importing = false;
                    match result {
                        Ok((cover, crop)) => {
                            self.data.cover = Some(cover);
                            self.data.crop = crop;
                            self.crop_edit = None;
                            self.profile_error = storage::save_crop(crop).err();
                            self.cover_restart = true;
                            self.image = None;
                        }
                        Err(e) => self.profile_error = Some(e),
                    }
                }
                Update::GroupsMine(result) => match result {
                    Ok(list) => {
                        self.groups.groups = list.into_iter().map(|g| (g.id.clone(), g)).collect();
                        self.groups.groups_loaded = true;
                    }
                    Err(e) => self.groups.error = Some(e),
                },
                Update::GroupsDiscover(result) => {
                    self.groups.loading_discover = false;
                    match result {
                        Ok(list) => {
                            self.groups.found = list;
                        }
                        Err(e) => self.groups.error = Some(e),
                    }
                }
                Update::GroupsCoded(result) => match result {
                    Ok((g, code)) => {
                        let me_lower = self.data.active.to_ascii_lowercase();
                        self.groups.coded = Some((g.clone(), code));
                        self.groups.code_input.clear();
                        self.groups.open_detail(&g, &me_lower, self.reduced_motion);
                        self.check_group_changes(&g);
                    }
                    Err(e) => self.groups.error = Some(e),
                },
                Update::GroupsCreated(result) => {
                    self.groups.creating = false;
                    match result {
                        Ok(g) => {
                            let me_lower = self.data.active.to_ascii_lowercase();
                            self.groups.create_name.clear();
                            self.groups.create_desc.clear();
                            self.groups.last_tab = windows_ui::GroupsTab::Mine;
                            self.groups.groups.insert(g.id.clone(), g.clone());
                            self.groups.open_detail(&g, &me_lower, self.reduced_motion);
                            if g.mode == "open" {
                                self.discover_groups(&self.groups.query.clone());
                            }
                        }
                        Err(e) => self.groups.error = Some(e),
                    }
                }
                Update::GroupsActed { gid, action, result } => match result {
                    Ok(g) => {
                        let role = g.role.as_deref().unwrap_or("none");
                        if action == "leave" || action == "delete" || role == "none" {
                            self.groups.groups.remove(&gid);
                            if self.groups.detail_id.as_deref() == Some(gid.as_str()) {
                                self.groups.leave_detail(self.reduced_motion);
                            }
                        } else {
                            self.groups.groups.insert(g.id.clone(), g.clone());
                            for f in &mut self.groups.found {
                                if f.id == g.id {
                                    *f = g.clone();
                                }
                            }
                            if action == "update" {
                                self.groups.set_notice("Cambios guardados.");
                                self.groups.leave_detail(self.reduced_motion);
                            }
                        }
                        self.groups.error = None;
                    }
                    Err(e) => self.groups.error = Some(e),
                },
                Update::GroupsProgress { key, label } => {
                    if let Some(l) = label {
                        self.groups.tasks.insert(key, l);
                    } else {
                        self.groups.tasks.remove(&key);
                    }
                }
                Update::GroupsPublished { key, gid, result } => {
                    self.groups.tasks.remove(&key);
                    match result {
                        Ok((g, pid, inst_path, was_update)) => {
                            self.groups.groups.insert(g.id.clone(), g.clone());
                            self.groups.pack_changed.insert(format!("{gid}:{pid}"), Some(false));
                            self.groups.disk.published.insert(format!("{gid}:{pid}"), inst_path);
                            self.groups.save_disk();
                            self.groups.set_notice(if was_update {
                                format!("Versión nueva publicada en {}.", g.name)
                            } else {
                                format!("Instancia publicada en {}.", g.name)
                            });
                            self.groups.error = None;
                        }
                        Err(e) => self.groups.error = Some(e),
                    }
                }
                Update::GroupsInstalled {
                    key,
                    ver,
                    result,
                } => {
                    self.groups.tasks.remove(&key);
                    match result {
                        Ok((path, inst_name, was_update)) => {
                            self.groups.disk.installs.insert(
                                key.clone(),
                                groups::InstalledPack {
                                    ver,
                                    path: path.clone(),
                                },
                            );
                            self.groups.save_disk();
                            self.refresh_group_instances(true);
                            let msg = if was_update {
                                format!("«{inst_name}» actualizada.")
                            } else {
                                format!("«{inst_name}» instalada. Ya está en tus instancias.")
                            };
                            self.groups.set_notice(msg.clone());
                            self.instance_saved = Some((std::path::PathBuf::from(path), msg));
                            self.app_action = Some(AppAction::InstanceFolderChanged);
                            self.groups.error = None;
                        }
                        Err(e) => self.groups.error = Some(e),
                    }
                }
                Update::GroupsChanges(gid, pairs) => {
                    for (pid, state) in pairs {
                        self.groups.pack_changed.insert(format!("{gid}:{pid}"), state);
                    }
                }
                Update::GroupsImage(key, img) => {
                    self.groups.pending_images.remove(&key);
                    let tex = img.map(|i| {
                        load_image(
                            &self.ctx,
                            "groups-art",
                            &i,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.groups.images.insert(key, tex);
                }
                Update::GroupsInstances(list) => {
                    self.groups.instances_loading = false;
                    self.groups.instances = list;
                }
                Update::GroupsVerified(names) => {
                    self.groups.verified = names.into_iter().collect();
                    self.groups.save_disk();
                }
                Update::IncomingInvite(inv) => {
                    self.incoming_polling = false;
                    if !self.incoming_busy && self.incoming_invite != inv {
                        self.incoming_invite = inv;
                        self.incoming_status = None;
                        self.dirty = true;
                    }
                }
                Update::IncomingProgress(msg) => {
                    self.incoming_status = Some(msg);
                    self.dirty = true;
                }
                Update::IncomingDone(res) => {
                    self.incoming_busy = false;
                    match res {
                        Ok((path, name)) => {
                            let msg = format!("«{name}» instalada desde tu amigo.");
                            self.incoming_invite = None;
                            self.incoming_status = None;
                            self.instance_saved = Some((std::path::PathBuf::from(path), msg));
                            self.app_action = Some(AppAction::InstanceFolderChanged);
                        }
                        Err(err) => {
                            self.incoming_status = Some(err);
                        }
                    }
                    self.dirty = true;
                }
            }
        }
        if visible && self.panel == Some(Panel::Friends) && self.dialog.take_target(now) {
            self.load_friend_heads(vec![self.friend_target.trim().to_owned()]);
        }
        if self.next_paint.is_some_and(|t| t <= now) {
            self.next_paint = None;
            if visible
                && (self.panel.is_some()
                    || self.comparador.active
                    || self.gestor.active
                    || self.servidores.active
                    || self.console.as_ref().is_some_and(|c| c.view() != ConsoleView::Hidden))
            {
                self.dirty = true;
                changed = true;
            }
        }
        if visible && self.rotation.deadline().is_some_and(|t| t <= now) {
            self.dirty = true;
            changed = true;
        }
        if let Some(tube) = &self.preferences_tube {
            if tube.finished(now) {
                self.close();
                changed = true;
            } else if visible && self.tube_tick.is_none_or(|t| t <= now) {
                let animating = tube.animating(now, 0.9);
                self.tube_tick = animating.then_some(now + Duration::from_millis(4));
                if !animating {
                    self.preferences_tube = None;
                }
                self.dirty = true;
                changed = true;
            }
        }
        if visible
            && self.panel == Some(Panel::Profile)
            && self.skin_mode_glider.running(now)
        {
            self.dirty = true;
            changed = true;
        }
        if visible
            && self.panel == Some(Panel::Groups)
            && (self.groups.tab_glider.running(now)
                || self.groups.detail_mode_glider.running(now)
                || self.groups.query_dirty_at.is_some()
                || self.groups.animating(now))
        {
            self.dirty = true;
            changed = true;
        }
        if visible && (self.has_tube() || matches!(self.panel, Some(Panel::Friends | Panel::Profile | Panel::Capes | Panel::SkinEditor))) && !self.reduced_motion {
            if self.border_tick.is_none_or(|tick| tick <= now) {
                let frame = crate::COMPOSITOR_FRAME_INTERVAL;
                self.border_tick = Some(self.border_tick.map_or(now + frame, |tick| {
                    (tick + frame).max(now + Duration::from_millis(1))
                }));
                self.dirty = true;
                changed = true;
            }
        } else {
            self.border_tick = None;
        }
        let playing = visible && self.panel == Some(Panel::Preferences) && !self.cover_failed;
        if std::mem::take(&mut self.cover_restart) {
            self.cover_failed = false;
            if self.cover_running.take().is_some() {
                if let Some(folder) = bridge {
                    let _ = send_cover(folder, 0);
                }
                if let Some(w) = wake {
                    w.request();
                }
                gpu.clear_cover();
            }
            self.dirty = true;
            changed = true;
        }
        if playing && bridge.is_none() && matches!(self.data.cover, Some(Cover::Video(_))) {
            self.cover_failed = true;
            self.dirty = true;
            changed = true;
        }
        if let (true, Some(folder), Some(Cover::Video(path))) = (playing, bridge, &self.data.cover)
        {
            if let Some((token, started)) = self.cover_running {
                if gpu.cover.is_none() {
                    let result =
                        std::fs::read_to_string(folder.join(format!("profile-result-{token}.txt")));
                    if result.as_deref().is_ok_and(|x| x.starts_with("worker ")) {
                        let attached =
                            Source::read(&folder.join(format!("surface-profile-{token}.txt")))
                                .and_then(|s| gpu.attach_cover(s));
                        if attached.is_err() {
                            self.cover_failed = true;
                        }
                        self.dirty = true;
                        changed = true;
                    } else if result.is_ok() || now - started > Duration::from_secs(12) {
                        self.cover_failed = true;
                        self.dirty = true;
                        changed = true;
                    }
                }
                if gpu.cover_ready() {
                    changed = true;
                }
            } else {
                self.cover_token += 1;
                let token = self.cover_token;
                let data = serde_json::json!({"path":path,"start":self.data.crop.start_time,"duration":self.data.crop.duration});
                let requested = std::fs::write(
                    folder.join(format!("profile-cover-{token}.json")),
                    data.to_string(),
                )
                .and_then(|()| send_cover(folder, token));
                if requested.is_ok() {
                    self.cover_running = Some((token, now));
                    if let Some(w) = wake {
                        w.request();
                    }
                } else {
                    self.cover_failed = true;
                }
                self.dirty = true;
                changed = true;
            }
        }
        if (!playing || bridge.is_none()) && self.cover_running.take().is_some() {
            if let Some(folder) = bridge {
                let _ = send_cover(folder, 0);
            }
            if let Some(w) = wake {
                w.request();
            }
            gpu.clear_cover();
            self.dirty = true;
            changed = true;
        }
        changed
    }
    pub fn deadline(&self) -> Option<Instant> {
        let modal = if self.panel == Some(Panel::Friends) {
            self.dialog.target_deadline()
        } else {
            self.cover_running
                .map(|(_, t)| t + Duration::from_secs(12))
                .filter(|&t| t > Instant::now())
        };
        let oneko_wake = self.oneko.config.enabled.then(|| self.oneko.next_tick_deadline());
        modal
            .into_iter()
            .chain(self.next_paint)
            .chain(self.border_tick)
            .chain(self.tube_tick)
            .chain(self.rotation.deadline())
            .chain(self.console.as_ref().and_then(console::Console::deadline))
            .chain(self.comparador.deadline())
            .chain(self.gestor.deadline())
            .chain(self.servidores.deadline())
            .chain(oneko_wake)
            .min()
    }

    fn profile_perch(&self, window: &Window) -> Option<Pos2> {
        if self.panel != Some(Panel::Profile) {
            return None;
        }
        let size = window.inner_size();
        let dpi = crate::ui_scale(window);
        let bounds = Rect::from_min_size(
            Pos2::ZERO,
            vec2(size.width as f32 / dpi, size.height as f32 / dpi),
        );
        let (r, _) = self.skin_menu_rect(bounds, window);
        Some(pos2(r.center().x, (r.top() - 22.0).max(25.0)))
    }

    fn oneko_perch(&self, window: &Window) -> Option<Pos2> {
        self.profile_perch(window)
            .or_else(|| self.console.as_ref()?.minigame_perch(window))
    }

    pub fn poll_oneko(&mut self, window: &Window, now: Instant) -> bool {
        if !self.oneko.config.enabled {
            return false;
        }
        let popup_open = egui::Popup::is_any_open(&self.ctx);
        let perch = self.oneko_perch(window);
        if popup_open {
            if self.oneko.is_anchored()
                && let Some(target) = perch
                && self.oneko.update_minigame_perch(Some(target))
            {
                self.dirty = true;
                return true;
            }
            return false;
        }
        if self.oneko.update_minigame_perch(perch) {
            self.dirty = true;
            return true;
        }
        let size = window.inner_size();
        let dpi = crate::ui_scale(window);
        if self.oneko.tick(now, size.width as f32 / dpi, size.height as f32 / dpi) {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn oneko_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        if !self.oneko.config.enabled {
            return false;
        }
        let dpi = f64::from(crate::ui_scale(window));
        let logical = pos2((p.x / dpi) as f32, (p.y / dpi) as f32);
        self.oneko.covers(logical)
    }

    pub fn oneko_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
    ) -> bool {
        if !self.oneko.config.enabled {
            return false;
        }
        let dpi = crate::ui_scale(window);
        let size = window.inner_size();
        let win_w = size.width as f32 / dpi;
        let win_h = size.height as f32 / dpi;

        let popup_open = egui::Popup::is_any_open(&self.ctx);
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                if popup_open && !self.oneko.is_dragging() {
                    return false;
                }
                if !popup_open {
                    let perch = self.oneko_perch(window);
                    self.oneko.update_minigame_perch(perch);
                }
                let logical = pos2(position.x as f32 / dpi, position.y as f32 / dpi);
                let (consumed, redraw) = self.oneko.on_cursor_moved(logical, win_w, win_h);
                if consumed {
                    if redraw {
                        self.dirty = true;
                        window.request_redraw();
                    }
                    return true;
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(p) = pointer else { return false };
                // a walking Oneko can be grabbed too (it used to ignore clicks while moving)
                if !self.oneko.is_dragging() && (popup_open || self.console_covers(window, p)) {
                    return false;
                }
                let logical = pos2(p.x as f32 / dpi, p.y as f32 / dpi);
                let handled = self.oneko.on_mouse_input(state.is_pressed(), *button, logical);
                if handled {
                    self.dirty = true;
                    window.request_redraw();
                    return true;
                }
            }
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => {
                if self.oneko.on_lost_capture() {
                    window.set_cursor(winit::window::CursorIcon::Default);
                    self.dirty = true;
                    window.request_redraw();
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    pub fn poll_console(
        &mut self,
        view: ConsoleView,
        home: Option<&crate::home::Home>,
        game_frame: Duration,
        now: Instant,
    ) -> bool {
        let changed = self.console.as_mut().is_some_and(|console| {
            console.set_game_frame(game_frame);
            console.tick(view, home.and_then(crate::home::Home::console_instance), now)
        });
        self.dirty |= changed;
        changed
    }

    pub fn step_console_minigame(&mut self, game_frame: Duration, now: Instant) {
        let changed = self.console.as_mut().is_some_and(|console| {
            console.set_game_frame(game_frame);
            console.step_minigame(now)
        });
        self.dirty |= changed;
    }

    pub fn console_glass(&self, window: &Window, view: ConsoleView) -> Option<(Rect, f32)> {
        if !self.ui_settings.console_blur {
            return None;
        }
        self.console.as_ref()?.glass(window, view)
    }

    pub fn console_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        self.console.as_ref().is_some_and(|console| {
            console.contains(pos2((p.x / dpi) as f32, (p.y / dpi) as f32))
        })
    }

    pub fn console_wheel(&mut self, window: &Window, p: winit::dpi::PhysicalPosition<f64>, steps: f32) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        let at = pos2((p.x / dpi) as f32, (p.y / dpi) as f32);
        let Some(console) = &mut self.console else { return false };
        if console.wheel(at, steps) {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn console_captured(&self) -> bool {
        self.console.as_ref().is_some_and(|c| c.captured())
    }

    pub fn console_minigame_running(&self) -> bool {
        self.console.as_ref().is_some_and(console::Console::minigame_running)
    }

    pub fn take_console_action(&mut self) -> Option<ConsoleAction> {
        self.console_action.take()
    }

    pub fn sync_section_resources(
        &mut self,
        gpu: &mut PaintGpu,
        on_home: bool,
        on_comparador: bool,
        on_gestor: bool,
        on_servidores: bool,
    ) {
        if on_gestor {
            gpu.ensure_gestor_loaded(&self.wake);
        }
        let mut any_released = false;
        if !on_home && self.home_grid.clear_cache() {
            any_released = true;
        }
        if !on_comparador {
            let released_gpu = gpu.release_comparador();
            let released_cpu = self.comparador.release_caches();
            if released_gpu || released_cpu {
                any_released = true;
            }
        }
        if !on_gestor {
            let released_gpu = gpu.release_gestor();
            let released_cpu = self.gestor.release_caches();
            if released_gpu || released_cpu {
                any_released = true;
            }
        }
        if !on_servidores && self.servidores.release_caches() {
            any_released = true;
        }
        if !on_home
            && !on_comparador
            && !on_gestor
            && !on_servidores
        {
            // On Consola: keep detail caches live.
        } else if let Some(console) = self.console.as_mut()
            && console.view() != ConsoleView::Detail
            && console.release_detail_caches()
        {
            any_released = true;
        }
        if any_released {
            gpu.shrink_idle_buffers();
            crate::resident_memory::collect_heap();
            self.grid_trim_pending = true;
            self.dirty = true;
        }
    }

    pub fn comparador_loading(&self) -> bool {
        self.comparador.weighing || self.comparador.icons_loading()
    }

    pub fn comparador_active_input(&self) -> bool {
        self.comparador.scrolling || self.comparador.modal_open
    }

    pub fn gestor_loading(&self) -> bool {
        !self.gestor.assets.ready() || self.gestor.is_loading()
    }

    pub fn gestor_active_input(&self) -> bool {
        self.gestor.drag.is_some() || self.gestor.modal_open || self.gestor.scrolling
    }

    pub fn sync_comparador_active(&mut self, active: bool, home: Option<&crate::home::Home>, now: Instant) {
        if self.comparador.set_active(active, home, now) {
            self.dirty = true;
        }
    }

    pub fn poll_comparador(&mut self, active: bool, home: Option<&crate::home::Home>, now: Instant) -> bool {
        let a = self.comparador.set_active(active, home, now);
        let b = self.comparador.poll(&self.ctx, home, now);
        if a || b {
            self.dirty = true;
        }
        a || b
    }

    pub fn comparador_active(&self) -> bool {
        self.comparador.active
    }

    pub fn comparador_slide(&mut self, window: &Window, arrived: f32, direction: f32) {
        let width = window.inner_size().width as f32 / crate::ui_scale(window);
        let offset = (1.0 - arrived) * direction * width * 0.42;
        let opacity = arrived.clamp(0.0, 1.0).powf(0.65);
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("comparador-section"));
        let transform = egui::emath::TSTransform::from_translation(vec2(offset, 0.0));
        let current = self.ctx.layer_transform_to_global(layer).unwrap_or_default();
        if current != transform
            || (self.comparador.slide_offset - offset).abs() > 0.05
            || (self.comparador.opacity - opacity).abs() > 0.002
        {
            self.ctx.set_transform_layer(layer, transform);
            self.comparador.slide_offset = offset;
            self.comparador.opacity = opacity;
            self.dirty = true;
        }
    }

    pub fn comparador_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        self.comparador.covers(pos2((p.x / dpi) as f32, (p.y / dpi) as f32))
    }

    pub fn invite_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        if self.incoming_invite.is_none() || !self.incoming_card_rect.is_positive() {
            return false;
        }
        let dpi = f64::from(crate::ui_scale(window));
        self.incoming_card_rect.contains(pos2((p.x / dpi) as f32, (p.y / dpi) as f32))
    }

    pub fn invite_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
    ) -> bool {
        if self.incoming_invite.is_none() || !self.incoming_card_rect.is_positive() {
            return false;
        }
        let over = pointer.is_some_and(|p| self.invite_covers(window, p));
        let pointer_ev = matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. }
        );
        if !pointer_ev || !over {
            return false;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self.input.get_or_insert_with(|| Self::input(&self.ctx, window));
        if state.on_window_event(window, event).repaint {
            self.dirty = true;
            window.request_redraw();
        }
        true
    }

    pub fn poll_gestor(
        &mut self,
        active: bool,
        home: Option<&crate::home::Home>,
        widgets: Option<&crate::home_widgets::Widgets>,
        now: Instant,
    ) -> bool {
        if active {
            self.gestor.sync(home, widgets);
        }
        let a = self.gestor.set_active(active, now);
        let b = self.gestor.poll(&self.ctx, now);
        if a || b {
            self.dirty = true;
        }
        a || b
    }

    pub fn gestor_wheel(&mut self, window: &Window, p: winit::dpi::PhysicalPosition<f64>, steps: f32) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        if self.gestor.zoom_wheel(pos2((p.x / dpi) as f32, (p.y / dpi) as f32), steps) {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn gestor_active(&self) -> bool {
        self.gestor.active
    }

    pub fn gestor_slide(&mut self, window: &Window, arrived: f32, direction: f32) {
        let width = window.inner_size().width as f32 / crate::ui_scale(window);
        let offset = (1.0 - arrived) * direction * width * 0.42;
        let opacity = arrived.clamp(0.0, 1.0).powf(0.65);
        let transform = egui::emath::TSTransform::from_translation(vec2(offset, 0.0));
        let mut moved = false;
        for id in ["gestor-section", "mgr-pop"] {
            let order = if id == "mgr-pop" { egui::Order::Foreground } else { egui::Order::Middle };
            let layer = egui::LayerId::new(order, egui::Id::new(id));
            if self.ctx.layer_transform_to_global(layer).unwrap_or_default() != transform {
                self.ctx.set_transform_layer(layer, transform);
                moved = true;
            }
        }
        if moved || (self.gestor.slide_offset - offset).abs() > 0.05 || (self.gestor.opacity - opacity).abs() > 0.002 {
            self.gestor.slide_offset = offset;
            self.gestor.opacity = opacity;
            self.dirty = true;
        }
    }

    pub fn gestor_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        self.gestor.covers(pos2((p.x / dpi) as f32, (p.y / dpi) as f32))
    }

    pub fn poll_servidores(&mut self, active: bool, now: Instant) -> bool {
        let a = self.servidores.set_active(active, now);
        let b = self.servidores.poll(&self.ctx, now);
        if a || b {
            self.dirty = true;
        }
        a || b
    }

    pub fn servidores_active(&self) -> bool {
        self.servidores.active
    }

    pub fn servidores_slide(&mut self, window: &Window, arrived: f32, direction: f32) {
        let width = window.inner_size().width as f32 / crate::ui_scale(window);
        let offset = (1.0 - arrived) * direction * width * 0.42;
        let opacity = arrived.clamp(0.0, 1.0).powf(0.65);
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("servidores-section"));
        let transform = egui::emath::TSTransform::from_translation(vec2(offset, 0.0));
        if self.ctx.layer_transform_to_global(layer).unwrap_or_default() != transform
            || (self.servidores.slide_offset - offset).abs() > 0.05
            || (self.servidores.opacity - opacity).abs() > 0.002
        {
            self.ctx.set_transform_layer(layer, transform);
            self.servidores.slide_offset = offset;
            self.servidores.opacity = opacity;
            self.dirty = true;
        }
    }

    pub fn servidores_covers(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        self.servidores.covers(pos2((p.x / dpi) as f32, (p.y / dpi) as f32))
    }

    pub fn servidores_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
        pointer_obscured: bool,
        allow_egui_keys: bool,
    ) -> bool {
        if !self.servidores.active || matches!(event, WindowEvent::RedrawRequested) {
            self.servidores_pointer_active = false;
            return false;
        }
        let over = !pointer_obscured && pointer.is_some_and(|p| self.servidores_covers(window, p));
        let pointer_event = matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
        );
        let keyboard = matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_));
        let dragging = self.ctx.dragged_id().is_some();
        let modal = self.servidores.wants_keyboard();
        let handle = (pointer_event && (over || dragging || modal))
            || (allow_egui_keys && keyboard && (self.ctx.egui_wants_keyboard_input() || modal));
        if pointer_event {
            self.servidores_pointer_active = over || dragging || modal;
        } else if matches!(event, WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false)) {
            self.servidores_pointer_active = false;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self.input.get_or_insert_with(|| Self::input(&self.ctx, window));
        if pointer_obscured && !dragging && !modal {
            if let WindowEvent::CursorMoved { device_id, .. } = event {
                let leave = WindowEvent::CursorLeft { device_id: *device_id };
                if state.on_window_event(window, &leave).repaint {
                    self.dirty = true;
                    window.request_redraw();
                }
            }
            return false;
        }
        if handle
            || matches!(
                event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::Focused(_)
                    | WindowEvent::ModifiersChanged(_)
            )
            || (matches!(event, WindowEvent::MouseInput { .. }) && self.ctx.egui_wants_keyboard_input())
        {
            let ev = state.on_window_event(window, event);
            if ev.repaint {
                self.dirty = true;
                window.request_redraw();
            }
        }
        handle
    }

    pub fn take_gestor_actions(&mut self) -> Vec<crate::gestor::Action> {
        self.gestor.take_actions()
    }

    pub fn gestor_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
        pointer_obscured: bool,
        allow_egui_keys: bool,
    ) -> bool {
        if !self.gestor.active || matches!(event, WindowEvent::RedrawRequested) {
            self.gestor_pointer_active = false;
            return false;
        }
        let over = !pointer_obscured && pointer.is_some_and(|p| self.gestor_covers(window, p));
        let pointer_event = matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
        );
        let keyboard = matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_));
        // a drag (window, splitter, scroll) keeps the pointer until it is released
        let dragging = self.ctx.dragged_id().is_some() || self.gestor.drag.is_some();
        let handle = (pointer_event && (over || dragging))
            || (allow_egui_keys && keyboard && (self.ctx.egui_wants_keyboard_input() || self.gestor.menu.is_some() || self.gestor.detail.is_some() || self.gestor.cfg.is_some()));
        if pointer_event {
            self.gestor_pointer_active = over || dragging;
        } else if matches!(event, WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false)) {
            self.gestor_pointer_active = false;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self.input.get_or_insert_with(|| Self::input(&self.ctx, window));
        if pointer_obscured && !dragging {
            if let WindowEvent::CursorMoved { device_id, .. } = event {
                let leave = WindowEvent::CursorLeft { device_id: *device_id };
                if state.on_window_event(window, &leave).repaint {
                    self.dirty = true;
                    window.request_redraw();
                }
            }
            return false;
        }
        if handle
            || matches!(
                event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::Focused(_)
                    | WindowEvent::ModifiersChanged(_)
            )
            || (matches!(event, WindowEvent::MouseInput { .. }) && self.ctx.egui_wants_keyboard_input())
        {
            let ev = state.on_window_event(window, event);
            if ev.repaint {
                self.dirty = true;
                window.request_redraw();
            }
        }
        handle
    }

    pub fn take_comparador_reload(&mut self) -> bool {
        self.comparador.take_reload_request()
    }

    pub fn comparador_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
        pointer_obscured: bool,
        allow_egui_keys: bool,
    ) -> bool {
        if !self.comparador.active || matches!(event, WindowEvent::RedrawRequested) {
            self.comparador_pointer_active = false;
            return false;
        }
        let over = !pointer_obscured && pointer.is_some_and(|p| self.comparador_covers(window, p));
        let pointer_event = matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }
        );
        let keyboard = matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_));
        let handle = (pointer_event && over)
            || (allow_egui_keys && keyboard && (self.ctx.egui_wants_keyboard_input() || self.comparador.modal_open));
        if pointer_event {
            self.comparador_pointer_active = over;
        } else if matches!(event, WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false)) {
            self.comparador_pointer_active = false;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self.input.get_or_insert_with(|| Self::input(&self.ctx, window));
        if pointer_obscured {
            if let WindowEvent::CursorMoved { device_id, .. } = event {
                let leave = WindowEvent::CursorLeft { device_id: *device_id };
                if state.on_window_event(window, &leave).repaint {
                    self.dirty = true;
                    window.request_redraw();
                }
            }
            return false;
        }
        if handle
            || matches!(
                event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::Focused(_)
                    | WindowEvent::ModifiersChanged(_)
            )
            || (matches!(event, WindowEvent::MouseInput { .. }) && self.ctx.egui_wants_keyboard_input())
        {
            let ev = state.on_window_event(window, event);
            if ev.repaint {
                self.dirty = true;
                window.request_redraw();
            }
        }
        handle
    }

    pub fn console_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
        pointer_obscured: bool,
        allow_dino_keys: bool,
        allow_egui_keys: bool,
    ) -> bool {
        let grid_over = !pointer_obscured
            && (pointer.is_some_and(|p| self.grid_covers(window, p))
                || (self.grid_active_on_home() && self.home_grid.open_folder.is_some()));
        let profile_perch = self.profile_perch(window);
        let over = grid_over || (!pointer_obscured && pointer.is_some_and(|p| self.console_covers(window, p)));
        let Some(console) = &mut self.console else { return false };
        if console.view() == ConsoleView::Hidden || matches!(event, WindowEvent::RedrawRequested) {
            self.console_pointer_active = false;
            return false;
        }
        let captured = console.captured();
        let popup = egui::Popup::is_any_open(&self.ctx);
        let logical = (!pointer_obscured).then_some(pointer).flatten().map(|p| {
            let dpi = f64::from(crate::ui_scale(window));
            pos2((p.x/dpi) as f32, (p.y/dpi) as f32)
        });
        if (!pointer_obscured || captured)
            && console.dino_event(window, logical, event, allow_dino_keys && !self.ctx.egui_wants_keyboard_input(), popup)
        {
            let perch = profile_perch.or_else(|| console.minigame_perch(window));
            self.oneko.update_minigame_perch(perch);
            self.dirty = true;
            window.request_redraw();
            return true;
        }
        let pointer_event = matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. });
        let keyboard = matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_));
        let handle = (pointer_event && (over || captured || popup))
            || (allow_egui_keys && keyboard && (self.ctx.egui_wants_keyboard_input() || popup || console.view() == ConsoleView::Detail || console.maze_active()));
        if pointer_event {
            self.console_pointer_active = over || captured || popup;
        } else if matches!(event, WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false)) {
            self.console_pointer_active = false;
        }
        if (matches!(event, WindowEvent::Focused(false)) || !handle && matches!(event, WindowEvent::MouseInput { state, .. } if state.is_pressed()))
            && console.pause_game()
        {
            let perch = profile_perch.or_else(|| console.minigame_perch(window));
            self.oneko.update_minigame_perch(perch);
            self.dirty = true;
            window.request_redraw();
        }
        if let WindowEvent::MouseInput { state, .. } = event {
            console.capture(state.is_pressed() && handle);
            self.console_pointer_active = over || console.captured() || popup;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self.input.get_or_insert_with(|| Self::input(&self.ctx, window));
        // When Wallpapers covers the console at the cursor, clear egui hover without
        // passing the obscured coordinates through.
        if pointer_obscured && !captured {
            if let WindowEvent::CursorMoved { device_id, .. } = event {
                let leave = WindowEvent::CursorLeft { device_id: *device_id };
                if state.on_window_event(window, &leave).repaint {
                    self.dirty = true;
                    window.request_redraw();
                }
            } else if matches!(event, WindowEvent::MouseInput { .. }) && self.ctx.egui_wants_keyboard_input() {
                if state.on_window_event(window, event).repaint {
                    self.dirty = true;
                    window.request_redraw();
                }
            }
            return false;
        }
        // Feed pointer exit and focus changes as well so hover, selection and
        // pressed state are cleared when the launcher takes the next event.
        if handle || matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::CursorLeft { .. } | WindowEvent::Focused(_) | WindowEvent::ModifiersChanged(_))
            || matches!(event, WindowEvent::MouseInput { .. }) && self.ctx.egui_wants_keyboard_input()
        {
            let event = state.on_window_event(window, event);
            if event.repaint {
                self.dirty = true;
                window.request_redraw();
            }
        }
        handle
    }
    fn load_friend_heads(&mut self, names: Vec<String>) {
        let mut fetch = Vec::new();
        for name in names {
            let key = name.to_ascii_lowercase();
            if self.friend_heads.len() >= 160
                || !crate::minecraft::valid_username(&name)
                || self.friend_heads.contains_key(&key)
            {
                continue;
            }
            self.friend_heads.insert(key.clone(), None);
            fetch.push((key, name));
        }
        if fetch.is_empty() {
            return;
        }
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            for (key, name) in fetch {
                let _ = tx.send(Update::Heads(vec![(key, social::public_head(&name))]));
                let _ = wake.send_event(());
            }
        });
    }
    pub fn exposes_chrome_at(&self, window: &Window, p: winit::dpi::PhysicalPosition<f64>) -> bool {
        let dpi = crate::ui_scale(window);
        matches!(
            self.panel,
            Some(Panel::Preferences | Panel::Friends | Panel::Groups | Panel::Capes | Panel::SkinEditor)
        )
            && !self
                .dialog
                .contains(pos2(p.x as f32 / dpi, p.y as f32 / dpi))
            && !self.ctx.egui_is_using_pointer()
    }
    pub fn take_app_action(&mut self) -> Option<AppAction> {
        self.app_action.take()
    }
    fn change_avatar(&mut self, window: &Window, restore: bool) {
        let Some(a) = self
            .data
            .accounts
            .iter_mut()
            .find(|a| a.username == self.data.active)
        else {
            return;
        };
        let value = if restore {
            String::new()
        } else {
            let Some(path) = file_dialog_for(window, FileKind::Avatar) else {
                return;
            };
            let bytes = path
                .metadata()
                .ok()
                .filter(|m| m.len() <= 4 * 1024 * 1024)
                .and_then(|_| std::fs::read(path).ok())
                .filter(|b| storage::rgba(b, 1024).is_some());
            let Some(bytes) = bytes else {
                self.profile_error =
                    Some("Elige una imagen PNG, JPG o WebP de hasta 4 MB y 1024 píxeles.".into());
                self.dirty = true;
                return;
            };
            use base64::Engine;
            format!(
                "data:image/unknown;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )
        };
        let key = a.username.to_ascii_lowercase();
        let old = self.data.edits.avatars.insert(key.clone(), value.clone());
        match self.data.edits.save() {
            Ok(()) => {
                a.custom_avatar_url = value;
                self.avatar = None;
                self.profile_error = None;
            }
            Err(error) => {
                if let Some(old) = old {
                    self.data.edits.avatars.insert(key, old);
                } else {
                    self.data.edits.avatars.remove(&key);
                }
                self.profile_error = Some(error);
            }
        }
        self.dirty = true;
    }

    pub fn event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        use winit::keyboard::{Key, NamedKey};
        // egui-winit reports repaint=true for RedrawRequested. Forwarding
        // that event would make each draw queue another draw with a panel open.
        if matches!(event, WindowEvent::RedrawRequested) {
            return false;
        }
        if self.panel.is_none() {
            if matches!(
                event,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
            ) {
                self.dirty = true;
            }
            return false;
        }
        if matches!(event,WindowEvent::KeyboardInput{event,..}
            if event.state.is_pressed() && event.logical_key==Key::Named(NamedKey::Escape))
        {
            if self.friend_remove.take().is_some() || self.crop_edit.take().is_some()
                || self.instance_dialog.as_mut().is_some_and(instance_ui::Dialog::close_art_picker)
            {
                self.dirty = true;
            } else if self.panel == Some(Panel::Groups) {
                if self.groups.confirm_delete.take().is_some()
                    || self.groups.context_menu.take().is_some()
                    || self.groups.picker.take().is_some()
                {
                    self.dirty = true;
                } else if self.groups.view == windows_ui::GroupsView::Detail {
                    self.groups.leave_detail(self.reduced_motion);
                    self.dirty = true;
                } else if self.groups.view == windows_ui::GroupsView::Create {
                    self.groups.set_tab(self.groups.last_tab, self.reduced_motion);
                    self.dirty = true;
                } else {
                    self.dismiss(Instant::now());
                }
            } else {
                self.dismiss(Instant::now());
            }
            window.request_redraw();
            return true;
        }
        if (self.preferences_tube.as_ref().is_some_and(|tube| {
            tube.closing() || tube.opening_before(Instant::now(), 0.42)
        }) || self.instance_dialog.as_ref().is_some_and(|dialog| dialog.picker_blocks_input(Instant::now()))) && matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
        ) {
            return true;
        }
        Self::sync_egui_scale(&self.ctx, window);
        let state = self
            .input
            .get_or_insert_with(|| Self::input(&self.ctx, window));
        let mut defer = false;
        let mut head_moved = false;
        if self.panel == Some(Panel::Profile) {
            match event {
                WindowEvent::CursorMoved { position, .. } => {
                    let now = Instant::now();
                    let dpi = f64::from(crate::ui_scale(window));
                    let cursor = pos2((position.x / dpi) as f32, (position.y / dpi) as f32);
                    if self.profile_stage_rect.is_some_and(|r| r.contains(cursor)) {
                        self.profile_head_armed = true;
                    }
                    if self.profile_head_armed {
                        self.rotation
                            .aim_head(cursor, Self::model_frame_interval(window), now);
                    }
                    if self.rotation.dragging() {
                        self.rotation.move_to(cursor, now);
                        // All motion updates the pose, but egui only needs the most recent
                        // position to paint hover state at the next visible frame.
                        let events = &mut state.egui_input_mut().events;
                        if matches!(events.last(), Some(egui::Event::PointerMoved(_))) {
                            events.pop();
                        }
                    }
                    defer = self.rotation.deadline().is_some_and(|t| t > now);
                    head_moved = self.rotation.deadline().is_some_and(|t| t <= now);
                }
                WindowEvent::CursorLeft { .. } => {
                    if self.profile_head_armed {
                        let now = Instant::now();
                        self.rotation
                            .reset_head_target(Self::model_frame_interval(window), now);
                        head_moved = self.rotation.deadline().is_some_and(|t| t <= now);
                    }
                }
                WindowEvent::MouseInput {
                    state: winit::event::ElementState::Released,
                    button: winit::event::MouseButton::Left,
                    ..
                }
                | WindowEvent::Focused(false)
                | WindowEvent::ScaleFactorChanged { .. }
                    if self.rotation.dragging() =>
                {
                    self.rotation.end();
                }
                _ => {}
            }
        } else if self.rotation.dragging() {
            self.rotation.end();
        }
        let result = state.on_window_event(window, event);
        if (result.repaint || head_moved) && !defer {
            self.dirty = true;
            window.request_redraw();
        }
        matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
        )
    }
    fn sync_egui_scale(ctx: &egui::Context, window: &Window) {
        let native = window.scale_factor() as f32;
        let target = crate::ui_scale(window);
        let zoom = (target / native.max(f32::EPSILON)).max(0.1);
        if (ctx.zoom_factor() - zoom).abs() > 1e-4 {
            ctx.set_zoom_factor(zoom);
        }
    }
    fn input(ctx: &egui::Context, window: &Window) -> egui_winit::State {
        Self::sync_egui_scale(ctx, window);
        egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(4096),
        )
    }
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Opens the WebView2 right-click menu of a carousel card at `at`.
    pub fn open_carousel_menu(&mut self, window: &Window, instance: &crate::minecraft::Instance, running: bool, at: winit::dpi::PhysicalPosition<f64>) {
        let dpi = f64::from(crate::ui_scale(window));
        let p = pos2((at.x / dpi) as f32, (at.y / dpi) as f32);
        self.instance_menu = Some(instance_menu::Menu::carousel_with(instance, running, self.ui_settings.autohide_home_instances, p, Instant::now(), self.reduced_motion));
        self.dirty = true;
    }

    /// Opens (or closes) the dock's "⋮" menu above `above` (logical point).
    pub fn toggle_dock_menu(&mut self, instance: &crate::minecraft::Instance, running: bool, above: Pos2) {
        let now = Instant::now();
        match &mut self.instance_menu {
            Some(menu) if menu.kind == instance_menu::Kind::Dock && !menu.closing() => menu.close(now),
            _ => self.instance_menu = Some(instance_menu::Menu::dock(instance, running, above, now, self.reduced_motion)),
        }
        self.dirty = true;
    }

    /// Opens the Wallpapers right-click context menu at `at`.
    pub fn open_wallpaper_menu(&mut self, window: &Window, info: crate::wallpapers::ContextInfo, at: winit::dpi::PhysicalPosition<f64>) {
        let dpi = f64::from(crate::ui_scale(window));
        let p = pos2((at.x / dpi) as f32, (at.y / dpi) as f32);
        self.wallpaper_menu = Some(instance_menu::Menu::wallpaper(info, p, Instant::now(), self.reduced_motion));
        self.dirty = true;
    }

    pub fn close_wallpaper_menu(&mut self) {
        if self.wallpaper_menu.take().is_some() {
            self.dirty = true;
        }
    }

    pub fn take_wallpaper_menu_action(&mut self) -> Option<(MenuAction, crate::wallpapers::ContextInfo)> {
        self.wallpaper_menu_action.take()
    }

    pub fn set_wallpaper_details(&mut self, details: Option<crate::wallpapers::DetailsView>) {
        let changed = match (&self.wallpaper_details, &details) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                a.index != b.index
                    || a.loading != b.loading
                    || a.rows != b.rows
                    || a.rect != b.rect
            }
            _ => true,
        };
        if changed {
            self.wallpaper_details = details;
            self.dirty = true;
        }
    }

    pub fn take_wallpaper_details_action(&mut self) -> Option<WallpaperDetailsAction> {
        self.wallpaper_details_action.take()
    }

    fn wallpaper_details_rect(details: &crate::wallpapers::DetailsView, window: &Window) -> Rect {
        let dpi = crate::ui_scale(window);
        let [l, t, s, h] = details.rect;
        let x = l / dpi + 840.0 * (s / dpi);
        let y = t / dpi + 190.0 * (s / dpi);
        let w = 400.0 * (s / dpi);
        let height = (h - 232.0).max(180.0) * (s / dpi);
        Rect::from_min_size(pos2(x, y), vec2(w, height))
    }

    pub fn wallpaper_details_event(
        &mut self,
        window: &Window,
        pointer: Option<winit::dpi::PhysicalPosition<f64>>,
        event: &WindowEvent,
    ) -> bool {
        let Some(details) = &self.wallpaper_details else {
            return false;
        };
        if let WindowEvent::KeyboardInput { event: key, .. } = event
            && key.state.is_pressed()
            && key.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
        {
            self.wallpaper_details_action = Some(WallpaperDetailsAction::Close);
            self.dirty = true;
            return true;
        }
        let rect = Self::wallpaper_details_rect(details, window);
        let dpi = crate::ui_scale(window);
        let over = pointer.is_some_and(|p| rect.contains(pos2(p.x as f32 / dpi, p.y as f32 / dpi)));
        let using_pointer = self
            .wallpaper_ctx
            .as_ref()
            .is_some_and(egui::Context::egui_is_using_pointer);
        if !over && !using_pointer && !matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::CursorLeft { .. }) {
            return false;
        }
        let wctx = self.wallpaper_ctx.get_or_insert_with(|| {
            let c = egui::Context::default();
            c.set_visuals(egui::Visuals::dark());
            c.all_styles_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
            windows_ui::install_fonts(&c);
            c
        });
        Self::sync_egui_scale(wctx, window);
        let state = self
            .wallpaper_details_input
            .get_or_insert_with(|| Self::input(wctx, window));
        if state.on_window_event(window, event).repaint {
            self.dirty = true;
            window.request_redraw();
        }
        (over || using_pointer)
            && matches!(
                event,
                WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
            )
    }

    pub fn copy_text(&self, text: &str) {
        self.ctx.copy_text(text.to_owned());
    }

    pub fn menu_animating(&self, now: Instant) -> bool {
        self.instance_menu.as_ref().is_some_and(|m| m.animating(now))
            || self.wallpaper_menu.as_ref().is_some_and(|m| m.animating(now))
    }

    pub fn take_menu_action(&mut self) -> Option<(MenuAction, String)> {
        self.menu_action.take()
    }

    /// Pointer input while a menu is open. Returns true when consumed.
    pub fn menu_event(&mut self, window: &Window, pointer: Option<winit::dpi::PhysicalPosition<f64>>, event: &WindowEvent) -> bool {
        let now = Instant::now();
        if self.instance_menu.as_ref().is_some_and(|m| m.finished(now)) {
            self.instance_menu = None;
        }
        if self.wallpaper_menu.as_ref().is_some_and(|m| m.finished(now)) {
            self.wallpaper_menu = None;
        }
        let dpi = crate::ui_scale(window);
        let size = window.inner_size();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(size.width as f32 / dpi, size.height as f32 / dpi));
        let p = pointer.map(|p| pos2(p.x as f32 / dpi, p.y as f32 / dpi));
        if let Some(menu) = &mut self.wallpaper_menu
            && !menu.closing()
        {
            match event {
                WindowEvent::CursorMoved { .. } => {
                    if menu.pointer(screen, p, now) {
                        self.dirty = true;
                    }
                    return p.is_some_and(|p| menu.contains(screen, p));
                }
                WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, .. } => {
                    let inside = p.is_some_and(|p| menu.contains(screen, p));
                    if let Some(p) = p.filter(|_| inside) {
                        if let Some(action) = menu.click(screen, p, now)
                            && let Some(info) = menu.wallpaper.clone()
                        {
                            self.wallpaper_menu_action = Some((action, info));
                        }
                    } else {
                        menu.close(now);
                    }
                    self.dirty = true;
                    return true;
                }
                WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                    return p.is_some_and(|p| menu.contains(screen, p));
                }
                WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() && event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) => {
                    menu.close(now);
                    self.dirty = true;
                    return true;
                }
                _ => return false,
            }
        }
        let Some(menu) = &mut self.instance_menu else { return false };
        if menu.closing() {
            return false;
        }
        match event {
            WindowEvent::CursorMoved { .. } => {
                if menu.pointer(screen, p, now) {
                    self.dirty = true;
                }
                p.is_some_and(|p| menu.contains(screen, p))
            }
            WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, .. } => {
                let inside = p.is_some_and(|p| menu.contains(screen, p));
                if let Some(p) = p.filter(|_| inside) {
                    if let Some(action) = menu.click(screen, p, now) {
                        self.menu_action = Some((action, menu.path.clone()));
                    }
                } else {
                    menu.close(now);
                }
                self.dirty = true;
                // A press outside closes the menu without reaching what is under it.
                true
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => p.is_some_and(|p| menu.contains(screen, p)),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() && event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) => {
                menu.close(now);
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Shows the selected instance in the specs strip under Play.
    pub fn set_specs(&mut self, instance: Option<&crate::minecraft::Instance>, now: Instant) {
        if self.specs.update(instance, now) {
            self.dirty = true;
        }
        if self.specs.animating(now) {
            self.dirty = true;
        }
    }

    pub fn specs_animating(&self, now: Instant) -> bool {
        self.specs.animating(now)
    }

    /// Ctrl + wheel over the specs strip. Returns whether it was used.
    pub fn specs_wheel(&mut self, window: &Window, p: winit::dpi::PhysicalPosition<f64>, steps: f32) -> bool {
        let dpi = f64::from(crate::ui_scale(window));
        let at = pos2((p.x / dpi) as f32, (p.y / dpi) as f32);
        if !self.specs.bounds(window).contains(at) {
            return false;
        }
        self.specs.wheel(steps, Instant::now());
        self.dirty = true;
        true
    }

    /// Slides Home's clock and floating console with the carousel: `out` is how
    /// far Home has left (0 in place), `direction` +1 when it leaves left.
    pub fn home_slide(&mut self, window: &Window, out: f32, direction: f32) {
        let width = window.inner_size().width as f32 / crate::ui_scale(window);
        let transform = egui::emath::TSTransform::from_translation(vec2(-direction * width * 0.55 * out, 0.0));
        let opacity = (1.0 - out).clamp(0.0, 1.0);
        let mut changed = false;
        for id in [HOME_CLOCK_LAYER, "floating-instance-console"] {
            let order = if id == HOME_CLOCK_LAYER { egui::Order::Background } else { egui::Order::Middle };
            let layer = egui::LayerId::new(order, egui::Id::new(id));
            if self.ctx.layer_transform_to_global(layer).unwrap_or_default() != transform {
                self.ctx.set_transform_layer(layer, transform);
                changed = true;
            }
        }
        if self.home_opacity != opacity {
            self.home_opacity = opacity;
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
    }

    /// Slides the detailed Console in from `direction` (+1: from the right).
    /// `arrived` is 0 when it starts off screen and 1 when it is in place; it
    /// may pass 1 and settle back, following the tab pill. The layer moves on
    /// the GPU; its content is laid out as usual.
    pub fn console_slide(&mut self, window: &Window, arrived: f32, direction: f32) {
        let width = window.inner_size().width as f32 / crate::ui_scale(window);
        let offset = (1.0 - arrived) * direction * width * 0.42;
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("instance-console-detail"));
        let transform = egui::emath::TSTransform::from_translation(vec2(offset, 0.0));
        let opacity = arrived.clamp(0.0, 1.0).powf(0.7);
        let current = self.ctx.layer_transform_to_global(layer).unwrap_or_default();
        if let Some(console) = &mut self.console
            && (current != transform || console.detail_opacity != opacity)
        {
            self.ctx.set_transform_layer(layer, transform);
            console.detail_opacity = opacity;
            self.dirty = true;
        }
    }

    pub fn webview_clock(&self) -> Option<(crate::home_widgets::Style, bool)> {
        self.data.origin_found.then_some((self.data.clock_style, self.data.clock_24h))
    }

    pub fn webview_favorites(&self) -> Option<&[String]> {
        self.data.origin_found.then_some(self.data.favorites.as_slice())
    }

    /// Recientes of the WebView2 Gestor, for the first native run.
    pub fn webview_recents(&self) -> Option<&[String]> {
        self.data.origin_found.then_some(self.data.launched.as_slice())
    }

    /// Icons chosen per instance in the WebView2 launcher, once loaded.
    pub fn webview_instance_icons(&self) -> Option<&std::collections::BTreeMap<String, String>> {
        (self.loaded && self.data.origin_found).then_some(&self.data.instance_icons)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        window: &Window,
        gpu: &mut PaintGpu,
        show_dock: bool,
        dim: f32,
        elapsed: Duration,
        widgets: Option<(&crate::home_widgets::Widgets, &crate::home::Home)>,
        show_panels: bool,
        clock_occlusion: ClockOcclusion,
        console_glass: bool,
        viewer_opacity: f32,
    ) {
        if let Some((w, _)) = widgets {
            let snap = (w.style(), w.scale(), w.clock_24h());
            if (self.clock_snapshot.style, self.clock_snapshot.scale, self.clock_snapshot.clock_24h) != snap {
                self.clock_snapshot.style = snap.0;
                self.clock_snapshot.scale = snap.1;
                self.clock_snapshot.clock_24h = snap.2;
                if self.panel == Some(Panel::Preferences) {
                    self.dirty = true;
                }
            }
        }
        // The specs strip belongs to the dock; the profile card needs an account.
        let show_specs = show_dock;
        let show_dock = show_dock && !self.data.active.is_empty();
        if self.dock_visible != show_dock {
            self.dock_visible = show_dock;
            self.dirty = true;
        }
        if self.clock_occlusion != clock_occlusion {
            self.clock_occlusion = clock_occlusion;
            self.dirty = true;
        }
        let now = Instant::now();
        // An open/closing instance menu animates every frame, not only on input.
        if self.instance_menu.as_ref().is_some_and(|m| m.finished(now)) {
            self.instance_menu = None;
            self.dirty = true;
        }
        if self.wallpaper_menu.as_ref().is_some_and(|m| m.finished(now)) {
            self.wallpaper_menu = None;
            self.dirty = true;
        }
        if self.instance_menu.as_ref().is_some_and(|m| m.animating(now))
            || self.wallpaper_menu.as_ref().is_some_and(|m| m.animating(now))
        {
            self.dirty = true;
        }
        let has_3d = matches!(
            self.panel,
            Some(Panel::Profile | Panel::Capes | Panel::SkinEditor)
        );
        let new_pose = has_3d && self.rotation.take_frame(now);
        if !self.dirty && !new_pose {
            return;
        }
        self.dirty = false;
        if !show_dock && !show_specs && self.panel.is_none() && widgets.is_none()
            && !self.comparador.active
            && !self.gestor.active
            && !self.servidores.active
            && self.incoming_invite.is_none()
            && self.wallpaper_menu.is_none()
            && self.wallpaper_details.is_none()
            && self.console.as_ref().is_none_or(|console| console.view() == ConsoleView::Hidden)
        {
            gpu.clear();
            return;
        }
        if self.art.is_none() {
            self.art = Some(windows_ui::Art::new());
        }
        if self.avatar.is_none()
            && let Some(a) = self
                .data
                .accounts
                .iter()
                .find(|a| a.username == self.data.active)
        {
            let (png, slim) = self.data.skins.get(&a.username).map_or(
                (include_bytes!("profile/steve.png").as_slice(), false),
                |s| (s.png.as_slice(), s.slim),
            );
            if let Some(skin) = storage::rgba(png, 1024) {
                let custom = storage::data_url(&a.custom_avatar_url, 4 * 1024 * 1024)
                    .and_then(|b| storage::rgba(&b, 1024));
                self.avatar_is_skin = custom.is_none();
                let avatar = custom.unwrap_or_else(|| model::head(&skin));
                self.avatar = Some(load_image(
                    &self.ctx,
                    "profile-head",
                    &avatar,
                    if self.avatar_is_skin {
                        egui::TextureOptions::NEAREST
                    } else {
                        egui::TextureOptions::LINEAR
                    },
                ));
                self.skin_image = Some((skin, slim));
            }
        }
        if matches!(
            self.panel,
            Some(Panel::Profile | Panel::Capes | Panel::SkinEditor)
        ) && (self.model.is_none() || new_pose)
        {
            self.draw_model();
        }
        if (self.panel == Some(Panel::Preferences) || show_dock)
            && self.image.is_none()
            && let Some(Cover::Image(image)) = &self.data.cover
        {
            self.image = Some(load_image(
                &self.ctx,
                "preferences-cover",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        let ctx = self.ctx.clone();
        Self::sync_egui_scale(&ctx, window);
        let mut input = self
            .input
            .get_or_insert_with(|| Self::input(&ctx, window))
            .take_egui_input(window);
        input.focused = window.has_focus();
        let mut commands = windows_ui::Actions::default();
        let mut skin_menu = windows_ui::SkinMenuActions::default();
        let mut capes_act = windows_ui::CapesActions::default();
        let mut editor_act = windows_ui::SkinEditorActions::default();
        let mut groups_act = windows_ui::GroupsActions::default();
        let animation = self
            .preferences_tube
            .as_ref()
            .map(|tube| tube.frame(Instant::now()));
        let mut preferences_shapes = Vec::new();
        let mut swatches_shapes = Vec::new();
        let mut laika_shapes = Vec::new();
        let mut picker_shapes = Vec::new();
        let mut picker_surface = None;
        let picker_animation = self.instance_dialog.as_ref().and_then(|d| d.picker_frame(Instant::now()));
        let mut close_instance = false;
        let collection_art = gpu.collection_art;
        let elapsed = if self.reduced_motion { Duration::ZERO } else { elapsed };
        let border_phase = crate::dock::wallpaper_stroke_phase(elapsed);
        let is_laika_page = self.panel == Some(Panel::Preferences) && self.dialog.page == Some(5);
        let mut modal_backdrop_shapes = Vec::new();
        let mut underlay_shapes = Vec::new();
        let mut clock_blend_shapes = Vec::new();
        let modal_backdrop = if self.modal_has_backdrop() {
            animation.as_ref().map_or(1.0, |frame| frame.backdrop).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut output = ctx.run_ui(input, |ui| {
            if let Some((widgets, home)) = widgets {
                let now = Instant::now();
                let mut clock = ui.painter().clone().with_layer_id(egui::LayerId::new(
                    egui::Order::Background,
                    egui::Id::new(HOME_CLOCK_LAYER),
                ));
                clock.multiply_opacity(self.home_opacity);
                widgets.paint_home_clock(&clock, window, now, show_panels, clock_occlusion);
                if widgets.clock_blends_with_wallpaper(now) {
                    clock_blend_shapes = take_layer(&ctx, clock.layer_id());
                }

                if show_specs && self.grid_active_on_home() {
                    // the stars of the carousel / Mi Colección (the live list)
                    let favorites: Vec<String> = widgets.favorites().cloned().collect();
                    let g_out = self.home_grid.paint(
                        &ctx,
                        window,
                        home,
                        collection_art,
                        &favorites,
                        &mut self.ui_settings.grid,
                        (self.home_opacity * viewer_opacity).clamp(0.0, 1.0),
                        border_phase,
                        self.reduced_motion,
                        now,
                    );
                    if g_out.settings_dirty {
                        self.save_ui_settings();
                    }
                    if g_out.any() {
                        self.grid_output = g_out;
                    }
                }
            }
            if show_dock {
                self.paint_dock(ui, window);
            }
            if show_specs {
                let active_theme = self.ui_settings.active_theme();
                let layer = egui::LayerId::new(egui::Order::Background, egui::Id::new("instance-specs"));
                self.specs.paint(&ui.painter().clone().with_layer_id(layer), window, active_theme, Instant::now());
            }
            if let Some(console) = &mut self.console {
                console.home_opacity = self.home_opacity;
                self.console_action = console.paint(ui, window, console_glass, Instant::now()).or(self.console_action.take());
            }
            if self.comparador.active {
                let active_theme = self.ui_settings.active_theme();
                self.comparador.paint(&ctx, window, collection_art, active_theme, Instant::now());
            }
            if self.gestor.active {
                self.gestor.paint(&ctx, window, collection_art, Instant::now());
            }
            if self.servidores.active {
                self.servidores.paint(&ctx, window, Instant::now());
            }
            if let Some((widgets, home)) = widgets {
                let now = Instant::now();
                if show_panels {
                    let panels_layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("home-sliding-panels"));
                    let panels_painter = ui.painter().clone().with_layer_id(panels_layer);
                    widgets.paint(&panels_painter, window, home, collection_art, now);
                    widgets.paint_front_clock(&panels_painter, window, now, self.home_opacity);
                    let clock_menu = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("home-clock-menu"));
                    widgets.paint_clock_menu(&ui.painter().clone().with_layer_id(clock_menu), window, now);
                }
            }
            if let Some(menu) = &self.instance_menu {
                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("instance-menu"));
                menu.paint(&ui.painter().clone().with_layer_id(layer), Instant::now());
            }
            if let Some(inv) = self.incoming_invite.clone() {
                let win_w = ctx.content_rect().width();
                let card_w = 340.0_f32.min((win_w - 32.0).max(240.0));
                let card_h = if self.incoming_status.is_some() { 116.0 } else { 102.0 };
                let card_r = Rect::from_min_size(pos2(win_w - card_w - 18.0, 64.0), vec2(card_w, card_h));
                self.incoming_card_rect = card_r;
                let mut accept = false;
                let mut reject = false;
                egui::Area::new(egui::Id::new("incoming-friend-invite"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(card_r.min)
                    .default_size(card_r.size())
                    .fade_in(false)
                    .movable(false)
                    .show(&ctx, |ui| {
                        ui.set_min_size(card_r.size());
                        let p = ui.painter().clone();
                        p.rect(
                            card_r,
                            14.0,
                            Color32::from_rgba_unmultiplied(12, 10, 34, 246),
                            egui::Stroke::new(1.5, Color32::from_rgb(56, 189, 248)),
                            egui::StrokeKind::Inside,
                        );
                        let tfont = egui::FontId::new(13.0, egui::FontFamily::Name("ika-semibold".into()));
                        let sfont = egui::FontId::new(11.5, egui::FontFamily::Proportional);
                        p.text(
                            pos2(card_r.left() + 14.0, card_r.top() + 14.0),
                            egui::Align2::LEFT_TOP,
                            format!("{} te envió «{}»", inv.sender, inv.name),
                            tfont.clone(),
                            Color32::WHITE,
                        );
                        let meta = format!(
                            "MC {} · {} · {} mods · {}",
                            inv.mc,
                            inv.loader,
                            inv.mods,
                            groups::mb_label(inv.size),
                        );
                        p.text(
                            pos2(card_r.left() + 14.0, card_r.top() + 34.0),
                            egui::Align2::LEFT_TOP,
                            meta,
                            sfont.clone(),
                            Color32::from_rgb(165, 180, 252),
                        );
                        if let Some(st) = &self.incoming_status {
                            p.text(
                                pos2(card_r.left() + 14.0, card_r.top() + 52.0),
                                egui::Align2::LEFT_TOP,
                                st,
                                sfont,
                                Color32::from_rgb(110, 231, 183),
                            );
                        }
                        let by = card_r.bottom() - 36.0;
                        let acc_r = Rect::from_min_size(pos2(card_r.left() + 14.0, by), vec2(176.0, 26.0));
                        let rej_r = Rect::from_min_size(pos2(acc_r.right() + 8.0, by), vec2(100.0, 26.0));
                        let acc_resp = ui
                            .interact(acc_r, egui::Id::new("inc-accept"), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let rej_resp = ui
                            .interact(rej_r, egui::Id::new("inc-reject"), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        p.rect_filled(
                            acc_r,
                            8.0,
                            if self.incoming_busy {
                                Color32::from_rgba_unmultiplied(99, 102, 241, 110)
                            } else if acc_resp.hovered() {
                                Color32::from_rgb(124, 58, 237)
                            } else {
                                Color32::from_rgb(99, 102, 241)
                            },
                        );
                        p.text(
                            acc_r.center(),
                            egui::Align2::CENTER_CENTER,
                            if self.incoming_busy { "Instalando…" } else { "Aceptar e instalar" },
                            egui::FontId::new(11.5, egui::FontFamily::Name("ika-semibold".into())),
                            Color32::WHITE,
                        );
                        p.rect_filled(
                            rej_r,
                            8.0,
                            if rej_resp.hovered() {
                                Color32::from_rgba_unmultiplied(239, 68, 68, 120)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 18)
                            },
                        );
                        p.text(
                            rej_r.center(),
                            egui::Align2::CENTER_CENTER,
                            "Rechazar",
                            egui::FontId::new(11.5, egui::FontFamily::Name("ika-semibold".into())),
                            Color32::from_rgb(226, 232, 240),
                        );
                        if !self.incoming_busy && acc_resp.clicked() {
                            accept = true;
                        }
                        if !self.incoming_busy && rej_resp.clicked() {
                            reject = true;
                        }
                    });
                if accept {
                    self.incoming_busy = true;
                    self.incoming_status = Some("Conectando…".into());
                    let (tx, wake) = (self.tx.clone(), self.wake.clone());
                    std::thread::spawn(move || {
                        let tx_p = tx.clone();
                        let wake_p = wake.clone();
                        let res = share::accept_invite(&inv, |msg| {
                            let _ = tx_p.send(Update::IncomingProgress(msg.to_owned()));
                            let _ = wake_p.send_event(());
                        });
                        let _ = tx.send(Update::IncomingDone(res));
                        let _ = wake.send_event(());
                    });
                } else if reject {
                    let code = inv.code.clone();
                    self.incoming_invite = None;
                    self.incoming_status = None;
                    self.incoming_card_rect = Rect::NOTHING;
                    std::thread::spawn(move || share::reject_invite(&code));
                }
            } else {
                self.incoming_card_rect = Rect::NOTHING;
            }
            if self.oneko.config.enabled {
                let popup_open = egui::Popup::is_any_open(&ctx);
                let perch = self.oneko_perch(window);
                if (!popup_open || (self.oneko.is_anchored() && perch.is_some()))
                    && self.oneko.update_minigame_perch(perch)
                {
                    self.dirty = true;
                }
                self.oneko.paint(ui);
            }
            let Some(panel) = self.panel else { return };
            if let Some(instance) = self.instance_dialog.as_mut() {
                let friends = self
                    .friends
                    .as_ref()
                    .map_or(&[][..], |s| s.friends.as_slice());
                let (close, surface, picker) = instance.paint(
                    &ctx, ui, window, border_phase, elapsed, self.reduced_motion,
                    animation.as_ref().map_or(1., |frame| frame.backdrop),
                    friends,
                    &self.friend_heads,
                );
                self.dialog.surface = Some(surface);
                close_instance = close;
                picker_surface = picker;
                if picker.is_some() {
                    picker_shapes = take_layer(&ctx, instance_ui::Dialog::picker_layer());
                }
            } else if panel == Panel::Profile {
                skin_menu = self.paint_skin_menu(&ctx, ui, window, border_phase, elapsed);
            } else if panel == Panel::Groups {
                groups_act = self.paint_groups_window(
                    &ctx,
                    ui,
                    window,
                    border_phase,
                    animation.as_ref().map_or(1., |frame| frame.backdrop),
                );
            } else if panel == Panel::Capes {
                capes_act = self.paint_capes_window(
                    &ctx,
                    ui,
                    window,
                    border_phase,
                    animation.as_ref().map_or(1., |frame| frame.backdrop),
                );
            } else if panel == Panel::SkinEditor {
                editor_act = self.paint_skin_editor(
                    &ctx,
                    ui,
                    window,
                    border_phase,
                    animation.as_ref().map_or(1., |frame| frame.backdrop),
                );
            } else {
                commands = self.paint_dialog(
                    &ctx,
                    ui,
                    window,
                    gpu,
                    panel,
                    dim,
                    border_phase,
                    animation.as_ref().map_or(1., |frame| frame.backdrop),
                );
            }
            swatches_shapes = take_layer(&ctx, appearance_ui::theme_swatches_layer());
            if animation.is_some() {
                preferences_shapes = take_layer(&ctx, windows_ui::preferences_layer());
            } else if is_laika_page {
                laika_shapes = take_layer(&ctx, windows_ui::preferences_layer());
            }
            modal_backdrop_shapes = take_layer(&ctx, windows_ui::modal_backdrop_layer());
            if modal_backdrop > 0.0 {
                for (order, id) in [
                    (egui::Order::Background, HOME_CLOCK_LAYER),
                    (egui::Order::Background, "instance-specs"),
                    (egui::Order::Background, "ika-home-grid-layer"),
                    (egui::Order::Middle, "floating-instance-console"),
                    (egui::Order::Foreground, "home-sliding-panels"),
                ] {
                    underlay_shapes.extend(take_layer(&ctx, egui::LayerId::new(order, egui::Id::new(id))));
                }
            }
        });
        // A rebuilt font atlas can move glyphs. Cached console text must use
        // the new atlas on the next repaint.
        if output.textures_delta.set.iter().any(|(id, delta)| *id == egui::TextureId::default() && delta.pos.is_none())
            && let Some(console) = &mut self.console
        {
            console.clear_file_layouts();
        }
        let console_visible = self.console.as_ref().is_some_and(|console| console.view() != ConsoleView::Hidden);
        let cmp_active = self.comparador.active || self.gestor.active || self.servidores.active;
        let cmp_pointer = self.comparador_pointer_active || self.gestor_pointer_active || self.servidores_pointer_active;
        if let Some(input) = self.input.as_mut() {
            if self.panel.is_some()
                || (cmp_active && (cmp_pointer || !output.platform_output.commands.is_empty()))
                || (console_visible && (self.console_pointer_active || !output.platform_output.commands.is_empty()))
            {
                if matches!(
                    output.platform_output.cursor_icon,
                    egui::CursorIcon::PointingHand
                        | egui::CursorIcon::Grab
                        | egui::CursorIcon::Grabbing
                ) {
                    output.platform_output.cursor_icon = egui::CursorIcon::Default;
                }
                input.handle_platform_output(window, output.platform_output);
            }
        }
        let active_theme = self.ui_settings.active_theme();
        let mut preserve = self.comparador.preserve_textures(collection_art);
        preserve.extend(self.gestor.preserve_textures());
        preserve.extend(self.servidores.preserve_textures());
        preserve.extend(self.home_grid.preserve_textures());
        if (self.gestor.active || self.grid_active_on_home())
            && let Some(a) = collection_art
        {
            preserve.push(a.id);
        }
        let mut underlay_jobs = if underlay_shapes.is_empty() {
            Vec::new()
        } else {
            let mut ujobs = ctx.tessellate(underlay_shapes, output.pixels_per_point);
            crate::theme::apply_to_primitives(&mut ujobs, active_theme, &preserve);
            ujobs
        };
        let mut backdrop_jobs = if modal_backdrop_shapes.is_empty() {
            Vec::new()
        } else {
            let mut bjobs = ctx.tessellate(std::mem::take(&mut modal_backdrop_shapes), output.pixels_per_point);
            crate::theme::apply_to_primitives(&mut bjobs, active_theme, &[]);
            bjobs
        };
        let mut jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        crate::theme::apply_to_primitives(&mut jobs, active_theme, &preserve);
        if !laika_shapes.is_empty() {
            jobs.extend(ctx.tessellate(laika_shapes, output.pixels_per_point));
        }
        let mut swatch_jobs = ctx.tessellate(swatches_shapes, output.pixels_per_point);
        let mut tube: Option<tube::Paint> = None;
        let mut tube_jobs: Vec<egui::ClippedPrimitive> = Vec::new();
        if let Some((frame, area)) = animation.zip(self.dialog.surface) {
            let mut panel = ctx.tessellate(preferences_shapes, output.pixels_per_point);
            if !is_laika_page {
                crate::theme::apply_to_primitives(&mut panel, active_theme, &[]);
            }
            panel.append(&mut swatch_jobs);
            if frame.is_rest() {
                jobs.extend(panel);
            } else {
                tube_jobs = panel;
                tube = Some(tube::Paint::new(area, output.pixels_per_point, frame.layers));
            }
        }
        if !swatch_jobs.is_empty() {
            jobs.extend(swatch_jobs);
        }
        if let Some(area) = picker_surface {
            let screen = ctx.content_rect();
            let backdrop = picker_animation.as_ref().map_or(1., |f| f.backdrop);
            let veil = egui::epaint::ClippedShape {
                clip_rect: screen,
                shape: egui::Shape::rect_filled(screen, 0., Color32::from_black_alpha((166. * backdrop).round() as u8)),
            };
            jobs.extend(ctx.tessellate(vec![veil], output.pixels_per_point));
            let mut panel = ctx.tessellate(picker_shapes, output.pixels_per_point);
            crate::theme::apply_to_primitives(&mut panel, active_theme, &[]);
            if let Some(frame) = picker_animation
                && !frame.is_rest()
            {
                if !tube_jobs.is_empty() {
                    jobs.extend(std::mem::take(&mut tube_jobs));
                }
                tube_jobs = panel;
                tube = Some(tube::Paint::new(area, output.pixels_per_point, frame.layers));
            } else {
                jobs.extend(panel);
            }
        }
        gpu.set_tube(tube, tube_jobs);
        gpu.set_clock_blend(ctx.tessellate(clock_blend_shapes, output.pixels_per_point));
        if self.wallpaper_menu.is_some()
            || self.wallpaper_details.is_some()
        {
            let wctx = self.wallpaper_ctx.get_or_insert_with(|| {
                let c = egui::Context::default();
                c.set_visuals(egui::Visuals::dark());
                c.all_styles_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
                windows_ui::install_fonts(&c);
                c
            });
            Self::sync_egui_scale(wctx, window);
            let mut overlay_input = self
                .wallpaper_details_input
                .get_or_insert_with(|| Self::input(wctx, window))
                .take_egui_input(window);
            overlay_input.focused = window.has_focus();
            let details_snap = self.wallpaper_details.clone();
            let menu_ref = &self.wallpaper_menu;
            let mut next_action: Option<WallpaperDetailsAction> = None;
            let menu_out = wctx.run_ui(overlay_input, |ui| {
                if let Some(details) = &details_snap {
                    let panel_rect = Self::wallpaper_details_rect(details, window);
                    next_action = paint_wallpaper_details(ui.ctx(), details, panel_rect);
                }
                if let Some(menu) = menu_ref {
                    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("wallpaper-context-menu"));
                    menu.paint(&ui.painter().clone().with_layer_id(layer), Instant::now());
                }
            });
            if let Some(act) = next_action {
                self.wallpaper_details_action = Some(act);
            }
            let overlay_jobs = wctx.tessellate(menu_out.shapes, menu_out.pixels_per_point);
            gpu.set_overlay(overlay_jobs, menu_out.textures_delta);
        } else {
            if self.wallpaper_ctx.take().is_some() {
                self.wallpaper_details_input = None;
                crate::resident_memory::collect_heap();
            }
            gpu.set_overlay(Vec::new(), Default::default());
        }
        let model = matches!(
            self.panel,
            Some(Panel::Profile | Panel::Capes | Panel::SkinEditor)
        )
        .then(|| self.model.as_ref().map(model::PreviewTexture::id))
        .flatten();
        let top_y = ctx.content_rect().top();
        gpu.update(
            jobs,
            std::mem::take(&mut underlay_jobs),
            std::mem::take(&mut backdrop_jobs),
            modal_backdrop,
            top_y,
            output.textures_delta,
            output.pixels_per_point,
            model,
        );
        gpu.set_dragging_model(skin_menu.dragging);
        if close_instance {
            self.dismiss(Instant::now());
            window.request_redraw();
        }
        if (self.panel.is_some() || console_visible || cmp_active)
            && let Some(root) = output.viewport_output.get(&egui::ViewportId::ROOT)
        {
            if root.repaint_delay < Duration::from_secs(10) {
                let cap = Duration::from_millis(16);
                self.next_paint = Instant::now().checked_add(root.repaint_delay.max(cap));
            }
        }
        if let Some(n) = commands.select_account.take() {
            self.select(n);
        }
        if let Some(n) = commands.delete_account.take() {
            self.delete_account(n);
        }
        if commands.preview_window_anim && !self.reduced_motion {
            self.preferences_tube = Some(crate::crt::Tube::with_style(
                false,
                self.ui_settings.window_anim,
            ));
            self.tube_tick = None;
            self.dirty = true;
        }
        if commands.cover_clear {
            if let Err(e) = storage::clear_cover() {
                self.profile_error = Some(e);
            } else {
                self.data.cover = None;
                self.data.crop = Crop::default();
                self.crop_edit = None;
                self.image = None;
                self.cover_restart = true;
                self.profile_error = None;
            }
            self.dirty = true;
        }
        if commands.avatar || commands.avatar_clear {
            self.change_avatar(window, commands.avatar_clear);
        }
        if commands.sign_out {
            self.select(String::new());
        }
        if commands.save_geometry
            && let Err(error) = self.data.preferences_geometry.save()
        {
            self.profile_error = Some(error);
            self.dirty = true;
        }
        if commands.app.is_some() {
            self.app_action = commands.app;
        }
        if commands.browse_instances
            && let Some(path) = pick_instance_folder(window)
        {
            self.profile_error =
                storage::save_native("instance-folder.txt", path.to_string_lossy().as_bytes())
                    .err();
            if self.profile_error.is_none() {
                self.app_action = Some(AppAction::InstanceFolderChanged);
            }
            self.dirty = true;
        }
        if let Some(n) = skin_menu.select {
            self.select(n);
        }
        if skin_menu.sign_out {
            self.select(String::new());
        }
        if skin_menu.slide != 0 {
            self.slot(skin_menu.slide);
        }
        if let Some(slim) = skin_menu.slim {
            self.preview_skin.slim = slim;
            self.skin_mode_glider.select(
                windows_ui::mode_pill_span(slim),
                Instant::now(),
                self.reduced_motion,
            );
            self.preview_image = None;
            self.model = None;
            self.activate_skin();
            self.dirty = true;
        }
        if skin_menu.capes {
            if self.has_account() {
                self.open(Panel::Capes);
            } else {
                self.dialog.account_add = true;
                self.dialog.focus_new_account = true;
                self.dirty = true;
            }
        }
        if skin_menu.edit {
            self.open_skin_editor();
        }
        if capes_act.back_to_profile {
            self.open(Panel::Profile);
        }
        if let Some(sel) = capes_act.select {
            self.select_cape(sel);
        }
        if capes_act.upload {
            self.upload_cape(window);
        }
        if let Some(cid) = capes_act.delete_custom {
            self.delete_custom_cape(&cid);
        }
        if editor_act.back_to_profile {
            self.skin_editor = None;
            self.open(Panel::Profile);
        }
        if editor_act.switch_skin != 0 {
            self.switch_editor_skin(editor_act.switch_skin);
        }
        if editor_act.save {
            self.save_edited_skin(false);
        } else if editor_act.save_as_new {
            self.save_edited_skin(true);
        }
        if skin_menu.delete_skin {
            self.delete_preview_skin();
        }
        if skin_menu.upload {
            self.upload_skin(window);
        }
        if skin_menu.save_upload {
            self.commit_skin_upload();
        }
        if commands.cover {
            self.upload_cover(window);
        }
        if commands.crop {
            self.crop_edit = Some(self.data.crop);
            self.dirty = true;
        }
        if commands.crop_cancel {
            self.crop_edit = None;
            self.dirty = true;
        }
        if commands.crop_done
            && let Some(crop) = self.crop_edit.take()
        {
            match storage::save_crop(crop) {
                Ok(()) => {
                    self.cover_restart = self.data.crop.start_time != crop.start_time
                        || self.data.crop.duration != crop.duration;
                    self.data.crop = crop;
                    self.profile_error = None;
                }
                Err(e) => {
                    self.crop_edit = Some(crop);
                    self.profile_error = Some(e);
                }
            }
            self.dirty = true;
        }
        if skin_menu.add_account || commands.add {
            self.add_account();
        }
        if commands.identity_save {
            self.save_identity();
        }
        if let Some(action) = commands.friend {
            self.social(Some(action));
        }
        if let Some(q) = groups_act.discover {
            self.discover_groups(&q);
        }
        if let Some(code) = groups_act.enter_code {
            self.enter_group_code(&code);
        }
        if let Some((name, desc, mode)) = groups_act.create {
            self.create_group(&name, &desc, &mode);
        }
        if let Some((gid, code)) = groups_act.join {
            self.act_group(&gid, "join", serde_json::json!({ "code": code }));
        }
        if let Some(gid) = groups_act.leave {
            self.act_group(&gid, "leave", serde_json::json!({}));
        }
        if let Some(gid) = groups_act.delete {
            self.act_group(&gid, "delete", serde_json::json!({}));
        }
        if let Some((gid, mode)) = groups_act.update_mode {
            self.act_group(&gid, "update", serde_json::json!({ "mode": mode }));
        }
        if let Some(gid) = groups_act.new_code {
            self.act_group(&gid, "newcode", serde_json::json!({}));
        }
        if let Some((gid, pid)) = groups_act.unpublish {
            self.act_group(&gid, "unpublish", serde_json::json!({ "pid": pid }));
        }
        if let Some((gid, inst, existing)) = groups_act.publish {
            self.publish_group_pack(&gid, inst, existing);
        }
        if let Some((gid, pack, existing_path)) = groups_act.install {
            self.install_group_pack(&gid, pack, existing_path);
        }
        if let Some((gid, pid, kind, path)) = groups_act.edit_pack_art {
            self.upload_group_art(&gid, &pid, &kind, path);
        }
        if let Some(gid) = groups_act.check_changes
            && let Some(g) = self.groups.group_by_id(&gid).cloned()
        {
            self.check_group_changes(&g);
        }
        if skin_menu.close || commands.close || capes_act.close || editor_act.close || groups_act.close {
            self.dismiss(Instant::now());
        }
        if self.dirty {
            window.request_redraw();
        }
    }
    pub fn model_animating(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Profile | Panel::Capes | Panel::SkinEditor)
        ) && self.rotation.animating()
    }

    pub fn window_motion(&self, now: Instant) -> bool {
        self.preferences_tube
            .as_ref()
            .is_some_and(|tube| tube.animating(now, 0.9))
            || self.ctx.dragged_id().is_some()
            || self.oneko.is_dragging()
            || (self.panel == Some(Panel::Profile) && self.skin_mode_glider.running(now))
            || (self.panel == Some(Panel::Groups)
                && (self.groups.tab_glider.running(now)
                    || self.groups.detail_mode_glider.running(now)
                    || self.groups.animating(now)))
    }

    pub fn model_frame_interval(window: &Window) -> Duration {
        crate::refresh_rate_millihertz(window)
            .filter(|&rate| rate >= 30_000)
            .map_or(Duration::from_millis(8), |rate| {
                let refresh_ns = 1.0e12 / f64::from(rate);
                Duration::from_nanos((refresh_ns * 0.9).clamp(3_800_000.0, 10_000_000.0) as u64)
            })
    }

    fn start_model_drag(&mut self, window: &Window, position: Pos2, delta: Vec2) {
        let interval = Self::model_frame_interval(window);
        let now = Instant::now();
        self.rotation.begin(position, interval);
        self.rotation.add(delta, now);
        if self.rotation.take_frame(now) {
            self.draw_model();
        }
    }

    fn select_cape(&mut self, sel: Option<String>) {
        let name = self.data.active.clone();
        if name.is_empty() {
            return;
        }
        let key = name.to_ascii_lowercase();
        let prev = self.capes.selected.clone();
        match sel {
            Some(id) => {
                self.capes.selected.insert(key, id);
            }
            None => {
                self.capes.selected.remove(&key);
            }
        }
        if let Err(e) = self.capes.save() {
            self.capes.selected = prev;
            self.profile_error = Some(e);
        } else {
            self.capes_state.invalidate();
            self.profile_error = None;
            self.model = None;
        }
        self.dirty = true;
    }

    fn upload_cape(&mut self, window: &Window) {
        let name = self.data.active.clone();
        if name.is_empty() {
            return;
        }
        let Some(path) = file_dialog_for(window, FileKind::Cape) else {
            return;
        };
        let Some(cape) = capes::read_cape_file(&path) else {
            self.profile_error = Some("Elige una textura PNG de capa válida (64x32).".into());
            self.dirty = true;
            return;
        };
        let key = name.to_ascii_lowercase();
        let prev = self.capes.clone();
        let list = self.capes.custom.entry(key.clone()).or_default();
        if !list.iter().any(|c| c.id == cape.id) {
            list.push(cape.clone());
        }
        self.capes.selected.insert(key, format!("custom:{}", cape.id));
        if let Err(e) = self.capes.save() {
            self.capes = prev;
            self.profile_error = Some(e);
        } else {
            self.capes_state.invalidate();
            self.profile_error = None;
            self.model = None;
        }
        self.dirty = true;
    }

    fn delete_custom_cape(&mut self, cid: &str) {
        let name = self.data.active.clone();
        if name.is_empty() {
            return;
        }
        let key = name.to_ascii_lowercase();
        let prev = self.capes.clone();
        if let Some(list) = self.capes.custom.get_mut(&key) {
            list.retain(|c| c.id != cid);
        }
        if self.capes.selected.get(&key).map(String::as_str) == Some(&format!("custom:{cid}")) {
            self.capes.selected.remove(&key);
        }
        if let Err(e) = self.capes.save() {
            self.capes = prev;
            self.profile_error = Some(e);
        } else {
            self.capes_state.invalidate();
            self.profile_error = None;
            self.model = None;
        }
        self.dirty = true;
    }

    fn load_editor_skin(&self, slot_id: Option<&str>) -> windows_ui::SkinEditorState {
        let name = &self.data.active;
        let list = self.data.wardrobe.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let custom = slot_id.and_then(|id| list.iter().find(|s| s.id == id));
        let slim = if let Some(slot) = custom {
            slot.model_type == "slim"
        } else {
            self.data
                .official
                .get(name)
                .map_or(self.preview_skin.slim, |s| s.slim)
        };
        let img = if let Some(slot) = custom {
            slot.decode(slim)
                .and_then(|s| storage::rgba(&s.png, 1024))
        } else if !self.preview_empty || slot_id.is_none() {
            self.data
                .official
                .get(name)
                .and_then(|s| storage::rgba(&s.png, 1024))
                .or_else(|| self.skin_image.as_ref().map(|(i, _)| i.clone()))
        } else {
            None
        }
        .unwrap_or_else(|| {
            storage::rgba(include_bytes!("profile/steve.png"), 1024)
                .expect("bundled steve skin")
        });
        let label = if let Some(slot) = custom {
            slot.name.clone()
        } else if name.is_empty() {
            "Mi Skin".into()
        } else {
            name.to_owned()
        };
        let editing_id = custom.map(|s| s.id.clone());
        windows_ui::SkinEditorState::open(img, slim, label, editing_id)
    }

    fn open_skin_editor(&mut self) {
        let slot_id = (!self.preview_empty && !self.preview_skin.id.is_empty())
            .then(|| self.preview_skin.id.clone());
        self.skin_editor = Some(self.load_editor_skin(slot_id.as_deref()));
        self.open(Panel::SkinEditor);
    }

    fn switch_editor_skin(&mut self, step: i32) {
        let current_id = self
            .skin_editor
            .as_ref()
            .and_then(|e| e.editing_id.as_deref());
        let name = &self.data.active;
        let list = self.data.wardrobe.get(name).map(Vec::as_slice).unwrap_or(&[]);
        let total = 1 + list.len();
        let current = current_id
            .and_then(|id| list.iter().position(|s| s.id == id))
            .map_or(0, |n| n + 1);
        let next = (current as i32 + step).rem_euclid(total as i32) as usize;
        let next_id = (next > 0).then(|| list[next - 1].id.clone());
        self.skin_editor = Some(self.load_editor_skin(next_id.as_deref()));
        self.model = None;
        self.dirty = true;
    }

    fn save_edited_skin(&mut self, as_new: bool) {
        let Some(editor) = self.skin_editor.take() else {
            return;
        };
        let name = self.data.active.clone();
        if name.is_empty() {
            self.dialog.account_add = true;
            self.dialog.focus_new_account = true;
            self.open(Panel::Profile);
            return;
        }
        let mut png = Vec::new();
        {
            use image::ImageEncoder;
            let enc = image::codecs::png::PngEncoder::new(&mut png);
            if enc
                .write_image(
                    editor.skin.as_raw(),
                    editor.skin.width(),
                    editor.skin.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .is_err()
            {
                self.profile_error = Some("No se pudo guardar la textura PNG.".into());
                self.open(Panel::Profile);
                return;
            }
        }
        use base64::Engine;
        use sha2::{Digest, Sha256};
        let id = format!("native-{:x}", Sha256::digest(&png));
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        let chosen: String = editor.name.trim().chars().take(32).collect();
        let slot = storage::SkinSlot {
            id: id.clone(),
            name: if chosen.is_empty() { "Editada".into() } else { chosen },
            data_url,
            model_type: if editor.slim { "slim" } else { "default" }.into(),
        };
        let old_edits = self.data.edits.clone();
        let key = name.to_ascii_lowercase();
        if let Some(removed) = self.data.edits.hidden_skins.get_mut(&key) {
            removed.retain(|x| *x != id);
        }
        let edited_list = self.data.edits.uploaded_skins.entry(key.clone()).or_default();
        let ward_list = self.data.wardrobe.entry(name.clone()).or_default();
        if !as_new && let Some(old_id) = &editor.editing_id {
            if let Some(pos) = edited_list.iter().position(|x| &x.id == old_id) {
                edited_list[pos] = slot.clone();
            } else {
                edited_list.push(slot.clone());
            }
            if let Some(pos) = ward_list.iter().position(|x| &x.id == old_id) {
                ward_list[pos] = slot.clone();
            } else {
                ward_list.push(slot.clone());
            }
        } else if !ward_list.iter().any(|x| x.id == id) {
            edited_list.push(slot.clone());
            ward_list.push(slot.clone());
        }
        if let Err(e) = self.data.edits.save() {
            self.data.edits = old_edits;
            self.profile_error = Some(e);
            self.dirty = true;
            return;
        }
        self.preview_empty = false;
        self.preview_skin = storage::SkinSelection {
            id,
            slim: editor.slim,
        };
        self.activate_skin();
        self.open(Panel::Profile);
    }

    fn draw_model(&mut self) {
        if self.panel == Some(Panel::SkinEditor)
            && let Some(editor) = &self.skin_editor
        {
            let cape = self
                .capes_state
                .active_cape_image(&self.capes, &self.data.active)
                .cloned();
            let frame = model::render_with_scratch(
                &editor.skin,
                editor.slim,
                self.rotation.pose(),
                256,
                false,
                cape.as_ref(),
                editor.visibility,
                &mut self.model_scratch,
            );
            if let Some(model) = &mut self.model {
                model.update(frame);
            } else {
                self.model = Some(model::PreviewTexture::new(&self.ctx, frame));
            }
            return;
        }
        if self.preview_image.is_none() {
            let name = &self.data.active;
            let own = self.data.selection(name);
            let preview = if let Some(pending) = &self.pending_skin_upload {
                pending.slot.decode(self.preview_skin.slim)
            } else if self.preview_skin.id.is_empty() {
                self.data.official.get(name).cloned()
            } else {
                self.data
                    .wardrobe
                    .get(name)
                    .and_then(|s| s.iter().find(|s| s.id == self.preview_skin.id))
                    .and_then(|s| s.decode(self.preview_skin.slim))
            };
            self.preview_image = if self.preview_empty && self.pending_skin_upload.is_none() {
                Some(model::mannequin())
            } else {
                preview
                    .as_ref()
                    .and_then(|s| storage::rgba(&s.png, 1024))
                    .or_else(|| {
                        (own.id == self.preview_skin.id)
                            .then(|| self.skin_image.as_ref().map(|(i, _)| i.clone()))
                            .flatten()
                    })
                    .or_else(|| storage::rgba(include_bytes!("profile/steve.png"), 1024))
            };
        }
        if let Some(skin) = &self.preview_image {
            let mannequin = self.preview_empty && self.pending_skin_upload.is_none();
            let cape = (!mannequin)
                .then(|| {
                    self.capes_state
                        .active_cape_image(&self.capes, &self.data.active)
                        .cloned()
                })
                .flatten();
            let frame = model::render_with_scratch(
                skin,
                !mannequin && self.preview_skin.slim,
                self.rotation.pose(),
                256,
                mannequin,
                cape.as_ref(),
                model::ModelParts::default(),
                &mut self.model_scratch,
            );
            if let Some(model) = &mut self.model {
                model.update(frame);
            } else {
                self.model = Some(model::PreviewTexture::new(&self.ctx, frame));
            }
        }
    }

    pub(in crate::profile) fn refresh_group_instances(&mut self, force: bool) {
        if self.groups.instances_loading && !force {
            return;
        }
        self.groups.instances_loading = true;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let list = crate::minecraft::discover();
            let _ = tx.send(Update::GroupsInstances(list));
            let _ = wake.send_event(());
        });
    }

    fn open_groups_panel(&mut self) {
        self.groups.ensure_disk();
        self.groups.error = None;
        self.refresh_group_instances(false);
        if !self.groups.verified_requested {
            self.groups.verified_requested = true;
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Update::GroupsVerified(social::fetch_verified_names()));
                let _ = wake.send_event(());
            });
        }
        let me = self.data.active.clone();
        if crate::minecraft::valid_username(&me) {
            let (tx, wake) = (self.tx.clone(), self.wake.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Update::GroupsMine(groups::fetch_mine(&me)));
                let _ = wake.send_event(());
            });
            self.discover_groups(&self.groups.query.clone());
        }
    }

    fn discover_groups(&mut self, query: &str) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        self.groups.loading_discover = true;
        self.groups.error = None;
        let q = query.to_owned();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Update::GroupsDiscover(groups::discover(&me, &q)));
            let _ = wake.send_event(());
        });
    }

    fn enter_group_code(&mut self, code: &str) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        self.groups.error = None;
        let code_str = code.trim().to_ascii_uppercase();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let res = groups::enter_code(&me, &code_str).map(|g| (g, code_str));
            let _ = tx.send(Update::GroupsCoded(res));
            let _ = wake.send_event(());
        });
    }

    fn create_group(&mut self, name: &str, desc: &str, mode: &str) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        self.groups.creating = true;
        self.groups.error = None;
        let (name, desc, mode) = (name.to_owned(), desc.to_owned(), mode.to_owned());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Update::GroupsCreated(groups::create_group(&me, &name, &desc, &mode)));
            let _ = wake.send_event(());
        });
    }

    fn act_group(&mut self, gid: &str, action: &'static str, extra: serde_json::Value) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        self.groups.error = None;
        let gid = gid.to_owned();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = groups::act(&me, &gid, action, extra);
            let _ = tx.send(Update::GroupsActed { gid, action, result });
            let _ = wake.send_event(());
        });
    }

    fn publish_group_pack(
        &mut self,
        gid: &str,
        inst: crate::minecraft::Instance,
        existing: Option<groups::GroupPack>,
    ) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        let pid_key = existing.as_ref().map_or("new", |p| p.pid.as_str());
        let key = format!("{gid}:{pid_key}");
        if self.groups.tasks.contains_key(&key) {
            return;
        }
        self.groups.tasks.insert(key.clone(), "Empaquetando…".into());
        self.groups.error = None;
        let gid = gid.to_owned();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = groups::publish_instance(&me, &gid, &inst, existing.as_ref(), |msg| {
                let _ = tx.send(Update::GroupsProgress {
                    key: key.clone(),
                    label: Some(msg.to_owned()),
                });
                let _ = wake.send_event(());
            });
            let _ = tx.send(Update::GroupsPublished { key, gid, result });
            let _ = wake.send_event(());
        });
    }

    fn install_group_pack(
        &mut self,
        gid: &str,
        pack: groups::GroupPack,
        existing_path: Option<String>,
    ) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        let key = format!("{gid}:{}", pack.pid);
        if self.groups.tasks.contains_key(&key) {
            return;
        }
        self.groups.tasks.insert(key.clone(), "Descargando 0%".into());
        self.groups.error = None;
        let gid = gid.to_owned();
        let ver = pack.ver.clone();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = groups::install_pack(&me, &gid, &pack, existing_path.as_deref(), |msg| {
                let _ = tx.send(Update::GroupsProgress {
                    key: key.clone(),
                    label: Some(msg.to_owned()),
                });
                let _ = wake.send_event(());
            });
            let _ = tx.send(Update::GroupsInstalled { key, ver, result });
            let _ = wake.send_event(());
        });
    }

    fn upload_group_art(&mut self, gid: &str, pid: &str, kind: &str, path: std::path::PathBuf) {
        let me = self.data.active.clone();
        if !crate::minecraft::valid_username(&me) {
            return;
        }
        let key = format!("{gid}:{pid}");
        self.groups.tasks.insert(
            key.clone(),
            if kind == "icon" { "Subiendo icono…" } else { "Subiendo portada…" }.into(),
        );
        let (gid, pid, kind) = (gid.to_owned(), pid.to_owned(), kind.to_owned());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = groups::upload_pack_art(&me, &gid, &pid, &kind, &path);
            let _ = tx.send(Update::GroupsProgress { key, label: None });
            let _ = tx.send(Update::GroupsActed {
                gid,
                action: "art",
                result,
            });
            let _ = wake.send_event(());
        });
    }

    fn check_group_changes(&mut self, g: &groups::Group) {
        if g.owner != self.data.active.to_ascii_lowercase() {
            return;
        }
        let gid = g.id.clone();
        let items: Vec<(String, Option<std::path::PathBuf>)> = g
            .packs
            .iter()
            .map(|p| {
                let path = self
                    .groups
                    .disk
                    .published
                    .get(&format!("{gid}:{}", p.pid))
                    .map(std::path::PathBuf::from);
                (p.pid.clone(), path)
            })
            .collect();
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let pairs = items
                .into_iter()
                .map(|(pid, path)| {
                    let changed = path.and_then(|p| groups::check_pack_changed(&gid, &pid, &p));
                    (pid, changed)
                })
                .collect();
            let _ = tx.send(Update::GroupsChanges(gid, pairs));
            let _ = wake.send_event(());
        });
    }

    fn load_group_image(&mut self, key: String, owner: String, ref_str: String) {
        self.groups.pending_images.insert(key.clone());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let img = if let Some(path) = ref_str.strip_prefix("builtin:") {
                instance_ui::instance_art::builtin_rgba(path)
            } else if let Some(sha) = ref_str.strip_prefix("img:") {
                social::fetch_img(&owner, sha)
            } else {
                None
            };
            let _ = tx.send(Update::GroupsImage(key, img));
            let _ = wake.send_event(());
        });
    }
}

enum FileKind {
    Cover,
    Skin,
    Avatar,
    Cape,
    Icon,
}
fn file_dialog(window: &Window, cover: bool) -> Option<std::path::PathBuf> {
    file_dialog_for(
        window,
        if cover {
            FileKind::Cover
        } else {
            FileKind::Skin
        },
    )
}
fn file_dialog_for(window: &Window, kind: FileKind) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::{
        Win32::{Foundation::HWND, UI::Controls::Dialogs::*},
        core::{PWSTR, w},
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(raw) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(raw.hwnd.get() as *mut _),
        lpstrFilter: match kind {
            FileKind::Cover => w!(
                "Imágenes y vídeos\0*.png;*.jpg;*.jpeg;*.webp;*.gif;*.mp4;*.webm;*.mkv;*.mov;*.m4v;*.ogv\0\0"
            ),
            FileKind::Skin => w!("Textura Minecraft (*.png)\0*.png\0\0"),
            FileKind::Avatar => w!("Imágenes\0*.png;*.jpg;*.jpeg;*.webp\0\0"),
            FileKind::Cape => w!("Textura de capa Minecraft (*.png)\0*.png\0\0"),
            FileKind::Icon => w!("Imágenes\0*.png;*.jpg;*.jpeg;*.webp\0\0"),
        },
        lpstrTitle: match kind {
            FileKind::Cover => w!("Elegir portada"),
            FileKind::Skin => w!("Cargar textura de Minecraft"),
            FileKind::Avatar => w!("Elegir avatar"),
            FileKind::Cape => w!("Subir textura de capa"),
            FileKind::Icon => w!("Elegir icono"),
        },
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        return None;
    }
    let len = path.iter().position(|&c| c == 0)?;
    Some(std::ffi::OsString::from_wide(&path[..len]).into())
}

fn send_cover(folder: &Path, token: u64) -> std::io::Result<()> {
    let part = folder.join("profile-preview.tmp");
    std::fs::write(&part, format!("0 {token} 3 -\n"))?;
    // Windows rename cannot replace a file that another process currently has open.
    let dst = folder.join("profile-preview.txt");
    for _ in 0..3 {
        match std::fs::rename(&part, &dst) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::thread::yield_now(),
            Err(e) => return Err(e),
        }
    }
    std::fs::rename(part, dst)
}
const HOME_CLOCK_LAYER: &str = "home-clock";

const FULL_UV: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1., 1.),
};
pub(crate) fn load_image(
    ctx: &egui::Context,
    name: &str,
    image: &image::RgbaImage,
    options: egui::TextureOptions,
) -> TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        ),
        options,
    )
}
fn cover_uv(dst: Vec2, src: Vec2, crop: Crop) -> Rect {
    let scale = (dst.x / src.x).max(dst.y / src.y) * crop.zoom;
    let w = (dst.x / (src.x * scale)).min(1.);
    let h = (dst.y / (src.y * scale)).min(1.);
    let (x, y) = ((1. - w) * crop.pos_x / 100., (1. - h) * crop.pos_y / 100.);
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn pick_instance_folder(window: &Window) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::{
        Win32::UI::Shell::{
            BIF_RETURNONLYFSDIRS, BROWSEINFOW, ILFree, SHBrowseForFolderW, SHGetPathFromIDListW,
        },
        core::{PWSTR, w},
    };
    let hwnd = crate::titlebar::window_handle(window).ok()?;
    let mut display = [0u16; 260];
    let mut path = [0u16; 260];
    let info = BROWSEINFOW {
        hwndOwner: hwnd,
        pszDisplayName: PWSTR(display.as_mut_ptr()),
        lpszTitle: w!("Elige la carpeta de instancias de Minecraft"),
        ulFlags: BIF_RETURNONLYFSDIRS,
        ..Default::default()
    };
    unsafe {
        let id = SHBrowseForFolderW(&info);
        if id.is_null() {
            return None;
        }
        let ok = SHGetPathFromIDListW(id, &mut path).as_bool();
        ILFree(Some(id));
        let len = path.iter().position(|&c| c == 0)?;
        let result = std::path::PathBuf::from(std::ffi::OsString::from_wide(&path[..len]));
        (ok && result.is_dir()).then_some(result)
    }
}

fn paint_wallpaper_details(
    ctx: &egui::Context,
    details: &crate::wallpapers::DetailsView,
    panel_rect: Rect,
) -> Option<WallpaperDetailsAction> {
    let mut action = None;
    egui::Area::new(egui::Id::new("wallpaper-details-panel"))
        .order(egui::Order::Foreground)
        .fixed_pos(panel_rect.min)
        .default_size(panel_rect.size())
        .movable(false)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(Color32::from_rgb(0x0b, 0x0b, 0x18))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(0x2a, 0x1f, 0x4d)))
                .corner_radius(12.0)
                .inner_margin(egui::Margin::same(14));
            frame.show(ui, |ui| {
                ui.set_min_size(panel_rect.size() - vec2(28.0, 28.0));
                ui.set_max_size(panel_rect.size() - vec2(28.0, 28.0));
                ui.horizontal(|ui| {
                    let t = ui.ctx().input(|i| i.time);
                    ui.ctx().request_repaint();
                    let pulse = (t * 2.4).sin() as f32 * 0.5 + 0.5;
                    let border_blue = Color32::from_rgb(
                        (0x1d as f32 + (0x38 - 0x1d) as f32 * pulse) as u8,
                        (0x4e as f32 + (0xbd - 0x4e) as f32 * pulse) as u8,
                        (0xd8 as f32 + (0xf8 - 0xd8) as f32 * pulse) as u8,
                    );
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x13, 0x26, 0x42))
                        .stroke(egui::Stroke::new(1.5, border_blue))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("WALLPAPER ENGINE")
                                    .font(egui::FontId::new(10.5, egui::FontFamily::Name("ika-semibold".into())))
                                    .color(Color32::from_rgb(0xe0, 0xf2, 0xfe)),
                            );
                        });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Configuración del Fondo")
                            .font(egui::FontId::new(13.5, egui::FontFamily::Name("ika-semibold".into())))
                            .color(Color32::WHITE),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = ui.add(
                            egui::Button::new(
                                egui::RichText::new("×")
                                    .size(18.0)
                                    .color(Color32::from_rgb(0x94, 0xa3, 0xb8)),
                            )
                            .frame(false),
                        );
                        if close.clicked() {
                            action = Some(WallpaperDetailsAction::Close);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(&details.title)
                        .size(14.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(8.0);
                ui.scope(|ui| {
                    ui.visuals_mut().widgets.noninteractive.bg_stroke =
                        egui::Stroke::new(1.0, Color32::from_rgb(0x4c, 0x1c, 0xdc));
                    ui.separator();
                });
                ui.add_space(6.0);

                let accent = Color32::from_rgb(0x4c, 0x1c, 0xdc);
                ui.spacing_mut().scroll.bar_width = 6.0;
                ui.spacing_mut().scroll.bar_inner_margin = 8.0;
                ui.spacing_mut().scroll.bar_outer_margin = 0.0;
                let vis = ui.visuals_mut();
                vis.selection.bg_fill = accent;
                vis.widgets.inactive.bg_fill = accent;
                vis.widgets.inactive.fg_stroke.color = accent;
                vis.widgets.hovered.bg_fill = Color32::from_rgb(0x5e, 0x2f, 0xe8);
                vis.widgets.hovered.fg_stroke.color = Color32::from_rgb(0x5e, 0x2f, 0xe8);
                vis.widgets.active.bg_fill = accent;
                vis.widgets.active.fg_stroke.color = accent;

                let footer_h = 44.0;
                let scroll_h = (ui.available_height() - footer_h).max(60.0);
                egui::ScrollArea::vertical()
                    .max_height(scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let light_text = Color32::from_rgb(0xe2, 0xe8, 0xf0);
                        let inner_vis = ui.visuals_mut();
                        inner_vis.widgets.inactive.fg_stroke.color = light_text;
                        inner_vis.widgets.hovered.fg_stroke.color = Color32::WHITE;
                        inner_vis.widgets.active.fg_stroke.color = Color32::WHITE;
                        let extra_scroll = ui.input(|i| i.smooth_scroll_delta.y * 2.0);
                        if extra_scroll.abs() > 0.1 {
                            ui.scroll_with_delta(vec2(0.0, extra_scroll));
                        }
                        if details.loading {
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new("Cargando opciones…")
                                        .size(12.5)
                                        .color(Color32::WHITE),
                                );
                            });
                            return;
                        }
                        if details.rows.is_empty() {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new("Este fondo no contiene opciones configurables adicionales.")
                                    .size(12.5)
                                    .color(Color32::from_rgb(0x94, 0xa3, 0xb8)),
                            );
                            return;
                        }
                        for (idx, row) in details.rows.iter().enumerate() {
                            let kind = row["type"].as_str().unwrap_or_default();
                            let name = row["name"].as_str().unwrap_or_default();
                            let row_w = (ui.available_width() - 14.0).max(120.0);
                            match kind {
                                "group" => {
                                    ui.add_space(10.0);
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.set_width(row_w);
                                        ui.label(
                                            egui::RichText::new(name.to_uppercase())
                                                .font(egui::FontId::new(
                                                    12.5,
                                                    egui::FontFamily::Name("ika-semibold".into()),
                                                ))
                                                .color(Color32::from_rgb(0xc0, 0x84, 0xfc)),
                                        );
                                    });
                                    ui.add_space(4.0);
                                }
                                "text" => {
                                    ui.add_space(4.0);
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.set_width(row_w);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(name)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .wrap(),
                                        );
                                    });
                                    ui.add_space(4.0);
                                }
                                "bool" => {
                                    let mut checked = row["value"].as_bool().unwrap_or(false);
                                    ui.horizontal(|ui| {
                                        ui.set_width(row_w);
                                        ui.allocate_ui_with_layout(
                                            vec2((row_w - 34.0).max(80.0), 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(name)
                                                            .size(13.5)
                                                            .strong()
                                                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                                                    )
                                                    .wrap(),
                                                );
                                            },
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let changed = ui
                                                .scope(|ui| {
                                                    ui.spacing_mut().icon_width = 18.0;
                                                    let v = ui.visuals_mut();
                                                    if checked {
                                                        v.widgets.inactive.bg_fill = accent;
                                                        v.widgets.hovered.bg_fill = Color32::from_rgb(0x5e, 0x2f, 0xe8);
                                                        v.widgets.active.bg_fill = accent;
                                                        v.widgets.inactive.fg_stroke = egui::Stroke::new(2.0, Color32::WHITE);
                                                        v.widgets.hovered.fg_stroke = egui::Stroke::new(2.0, Color32::WHITE);
                                                        v.widgets.active.fg_stroke = egui::Stroke::new(2.0, Color32::WHITE);
                                                    } else {
                                                        v.widgets.inactive.bg_fill = Color32::from_rgb(0x1b, 0x19, 0x2b);
                                                        v.widgets.inactive.bg_stroke =
                                                            egui::Stroke::new(1.0, Color32::from_rgb(0x4a, 0x45, 0x68));
                                                    }
                                                    ui.checkbox(&mut checked, "").changed()
                                                })
                                                .inner;
                                            if changed {
                                                action = Some(WallpaperDetailsAction::Set(
                                                    idx,
                                                    serde_json::Value::Bool(checked),
                                                ));
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                                "slider" => {
                                    let min = row["min"].as_f64().unwrap_or(0.0);
                                    let max = row["max"].as_f64().unwrap_or(100.0);
                                    let step = row["step"].as_f64().unwrap_or(1.0);
                                    let orig_val = row["value"].as_f64().unwrap_or(min).clamp(min, max);
                                    let mut val = orig_val;
                                    ui.horizontal(|ui| {
                                        ui.set_width(row_w);
                                        ui.allocate_ui_with_layout(
                                            vec2(148.0, 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(name)
                                                            .size(13.5)
                                                            .strong()
                                                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                                                    )
                                                    .wrap(),
                                                );
                                            },
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let dv_resp = ui
                                                .scope(|ui| {
                                                    let v = ui.visuals_mut();
                                                    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                                                    v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
                                                    v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
                                                    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x1f, 0x1d, 0x30);
                                                    v.widgets.hovered.bg_stroke = egui::Stroke::NONE;
                                                    v.widgets.active.bg_stroke = egui::Stroke::NONE;
                                                    let decimals = if step >= 1.0 { 0 } else { 2 };
                                                    ui.add_sized(
                                                        [40.0, 20.0],
                                                        egui::DragValue::new(&mut val)
                                                            .speed(0.0)
                                                            .range(min..=max)
                                                            .max_decimals(decimals)
                                                            .min_decimals(if decimals > 0 { 1 } else { 0 }),
                                                    )
                                                })
                                                .inner;
                                            ui.spacing_mut().slider_width = (row_w - 194.0).max(80.0);
                                            let resp = ui
                                                .scope(|ui| {
                                                    let v = ui.visuals_mut();
                                                    v.widgets.inactive.fg_stroke = egui::Stroke::NONE;
                                                    v.widgets.hovered.fg_stroke = egui::Stroke::NONE;
                                                    v.widgets.active.fg_stroke = egui::Stroke::NONE;
                                                    v.widgets.inactive.bg_fill = Color32::from_rgb(0x28, 0x26, 0x3b);
                                                    v.widgets.hovered.bg_fill = accent;
                                                    v.widgets.active.bg_fill = accent;
                                                    ui.add(
                                                        egui::Slider::new(&mut val, min..=max)
                                                            .step_by(step)
                                                            .show_value(false)
                                                            .trailing_fill(true)
                                                            .handle_shape(egui::style::HandleShape::Circle),
                                                    )
                                                })
                                                .inner;
                                            let t = if max > min {
                                                ((val - min) / (max - min)).clamp(0.0, 1.0) as f32
                                            } else {
                                                0.0
                                            };
                                            let cx = egui::lerp(
                                                (resp.rect.left() + 7.5)..=(resp.rect.right() - 7.5),
                                                t,
                                            );
                                            ui.painter().circle_filled(
                                                egui::pos2(cx, resp.rect.center().y),
                                                7.5,
                                                accent,
                                            );
                                            let user_committed = resp.drag_stopped()
                                                || (resp.changed()
                                                    && !resp.dragged()
                                                    && (resp.has_focus() || resp.clicked()))
                                                || (dv_resp.changed() && !dv_resp.dragged());
                                            if user_committed
                                                && (val - orig_val).abs() > 1e-6
                                                && let Some(num) = serde_json::Number::from_f64(val)
                                            {
                                                action = Some(WallpaperDetailsAction::Set(
                                                    idx,
                                                    serde_json::Value::Number(num),
                                                ));
                                            } else if resp.dragged()
                                                && resp.changed()
                                                && let Some(num) = serde_json::Number::from_f64(val)
                                            {
                                                // Live while dragging, like Wallpaper Engine, at
                                                // most every 80 ms; the release saves it.
                                                let now = ui.input(|i| i.time);
                                                let id = egui::Id::new("wallpaper-slider-live");
                                                let last = ui.ctx().data(|d| d.get_temp::<f64>(id));
                                                if last.is_none_or(|t| now - t >= 0.08) {
                                                    ui.ctx().data_mut(|d| d.insert_temp(id, now));
                                                    action = Some(WallpaperDetailsAction::Preview(
                                                        idx,
                                                        serde_json::Value::Number(num),
                                                    ));
                                                }
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                                "combo" => {
                                    let cur = &row["value"];
                                    let options = row["options"].as_array();
                                    let cur_label = options
                                        .into_iter()
                                        .flatten()
                                        .find(|o| &o["value"] == cur)
                                        .and_then(|o| o["label"].as_str())
                                        .unwrap_or("—");
                                    ui.horizontal(|ui| {
                                        ui.set_width(row_w);
                                        ui.allocate_ui_with_layout(
                                            vec2(142.0, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(name)
                                                            .size(12.5)
                                                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                                                    )
                                                    .wrap(),
                                                );
                                            },
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            egui::ComboBox::from_id_salt(("wp-combo", idx))
                                                .selected_text(cur_label)
                                                .width((row_w - 154.0).max(100.0))
                                                .show_ui(ui, |ui| {
                                                    for opt in options.into_iter().flatten() {
                                                        let lbl = opt["label"].as_str().unwrap_or_default();
                                                        let selected = &opt["value"] == cur;
                                                        if ui.selectable_label(selected, lbl).clicked() {
                                                            action = Some(WallpaperDetailsAction::Set(
                                                                idx,
                                                                opt["value"].clone(),
                                                            ));
                                                        }
                                                    }
                                                });
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                                "color" => {
                                    let raw_str = row["value"].as_str().unwrap_or("1 1 1");
                                    let parse_rgb = |s: &str| -> [f32; 3] {
                                        let mut parts =
                                            s.split_whitespace().filter_map(|p| p.parse::<f32>().ok());
                                        [
                                            parts.next().unwrap_or(1.0).clamp(0.0, 1.0),
                                            parts.next().unwrap_or(1.0).clamp(0.0, 1.0),
                                            parts.next().unwrap_or(1.0).clamp(0.0, 1.0),
                                        ]
                                    };
                                    let orig_rgb = parse_rgb(raw_str);
                                    let temp_id = ui.make_persistent_id(("wp-color-edit", idx));
                                    let mut rgb = ui
                                        .data(|d| d.get_temp::<[f32; 3]>(temp_id))
                                        .unwrap_or(orig_rgb);
                                    ui.horizontal(|ui| {
                                        ui.set_width(row_w);
                                        ui.allocate_ui_with_layout(
                                            vec2((row_w - 64.0).max(80.0), 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(name)
                                                            .size(13.5)
                                                            .strong()
                                                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                                                    )
                                                    .wrap(),
                                                );
                                            },
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.color_edit_button_rgb(&mut rgb).changed() {
                                                ui.data_mut(|d| d.insert_temp(temp_id, rgb));
                                            }
                                        });
                                    });
                                    if !ui.input(|i| i.pointer.any_down())
                                        && let Some(pending) = ui.data_mut(|d| d.remove_temp::<[f32; 3]>(temp_id))
                                    {
                                        let formatted = format!(
                                            "{:.3} {:.3} {:.3}",
                                            pending[0], pending[1], pending[2]
                                        );
                                        if formatted != raw_str {
                                            action = Some(WallpaperDetailsAction::Set(
                                                idx,
                                                serde_json::Value::String(formatted),
                                            ));
                                        }
                                    }
                                    ui.add_space(6.0);
                                }
                                "textinput" => {
                                    let orig = row["value"].as_str().unwrap_or_default().to_owned();
                                    let temp_id = ui.make_persistent_id(("wp-textinput", idx));
                                    let mut text = ui
                                        .data(|d| d.get_temp::<String>(temp_id))
                                        .unwrap_or_else(|| orig.clone());
                                    ui.horizontal(|ui| {
                                        ui.set_width(row_w);
                                        ui.allocate_ui_with_layout(
                                            vec2(148.0, 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(name)
                                                            .size(13.5)
                                                            .strong()
                                                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                                                    )
                                                    .wrap(),
                                                );
                                            },
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let resp = ui.add_sized(
                                                [(row_w - 160.0).max(100.0), 22.0],
                                                egui::TextEdit::singleline(&mut text),
                                            );
                                            if resp.changed() {
                                                ui.data_mut(|d| d.insert_temp(temp_id, text.clone()));
                                            }
                                            if resp.lost_focus() && text != orig {
                                                ui.data_mut(|d| d.remove::<String>(temp_id));
                                                action = Some(WallpaperDetailsAction::Set(
                                                    idx,
                                                    serde_json::Value::String(text.clone()),
                                                ));
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                                _ => {}
                            }
                        }
                    });

                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reset = ui.add(
                        egui::Button::new(
                            egui::RichText::new("Restablecer Opciones")
                                .size(12.0)
                                .color(Color32::WHITE),
                        )
                        .frame(false),
                    );
                    if reset.clicked() {
                        action = Some(WallpaperDetailsAction::Reset);
                    }
                });
            });
        });
    action
}

#[cfg(test)]
mod wallpaper_menu_tests {
    use super::*;

    #[test]
    fn wallpaper_menu_layer_is_extracted_from_main_output() {
        let ctx = egui::Context::default();
        windows_ui::install_fonts(&ctx);
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(2560.0, 1392.0)));
        let info = crate::wallpapers::ContextInfo {
            index: 0,
            local_index: Some(0),
            name: "Test Wallpaper".into(),
            in_list: false,
            has_config: true,
            steam_url: Some("https://steamcommunity.com/sharedfiles/filedetails/?id=123".into()),
        };
        let menu = instance_menu::Menu::wallpaper(info, pos2(400.0, 400.0), Instant::now(), false);
        let mut extracted = Vec::new();
        let output = ctx.run_ui(input, |ui| {
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("wallpaper-context-menu"));
            menu.paint(&ui.painter().clone().with_layer_id(layer), Instant::now());
            extracted = take_layer(&ctx, layer);
        });
        assert!(!extracted.is_empty(), "extracted wallpaper_menu_shapes should not be empty");
        assert!(output.shapes.is_empty(), "output.shapes should be empty after take_layer, got {}", output.shapes.len());
    }
}
