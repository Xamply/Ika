//! Native UI recreation of the legacy WebView2 Groups modal (`#modal-groups` / `ikaGroups`).
//! Includes: Discover (search + invite code), Following, Mine (+ Create card),
//! Group Detail (hero cover, owner tools, pack cards, full/delta publish & install, preview),
//! Create Group view, Instance Picker modal (`#modal-pick-inst`), and Delete Confirmation modal.

use super::{
    groups::{
        Group, GroupImageRef, GroupPack, GroupsDiskState, load_disk_state, mb_label, pack_line,
        save_disk_state,
    },
    windows_ui::*,
};
use crate::{
    minecraft::Instance,
    titlebar::Glider,
};
use egui::{
    Align, Align2, Color32, Painter, Pos2, Rect, Stroke, Ui, pos2, vec2,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    time::Instant,
};
use winit::window::Window;

const SLATE: Color32 = Color32::from_rgb(148, 163, 184);

const CYAN_BTN_DARK: Color32 = Color32::from_rgb(7, 56, 67);
const CYAN_BTN_BRIGHT: Color32 = Color32::from_rgb(0, 235, 226);
const EMERALD_BG: Color32 = Color32::from_rgba_premultiplied(4, 48, 34, 210);
const EMERALD_INK: Color32 = Color32::from_rgb(110, 231, 183);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::profile) enum GroupsTab {
    #[default]
    Discover,
    Following,
    Mine,
}

const FLY_SECS: f32 = 0.560;
const FLY_FADE: f32 = 0.180;
const FLY_EASE: [f32; 4] = [0.22, 1.0, 0.36, 1.0];

impl GroupsTab {
    fn span(self) -> [f32; 2] {
        match self {
            Self::Discover => [4., 96.],
            Self::Following => [104., 112.],
            Self::Mine => [220., 122.],
        }
    }
}

#[derive(Clone)]
pub(in crate::profile) struct GroupFlyAnim {
    pub group_id: String,
    pub entering: bool,
    pub started: Instant,
    pub from_cover: Rect,
    pub from_head: Rect,
    pub to_cover: Option<Rect>,
    pub to_head: Option<Rect>,
}

impl GroupFlyAnim {
    fn elapsed(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.started).as_secs_f32()
    }
    fn finished(&self, now: Instant) -> bool {
        self.elapsed(now) >= FLY_SECS + FLY_FADE
    }
    fn landed(&self, now: Instant) -> bool {
        self.elapsed(now) >= FLY_SECS
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::profile) enum GroupsView {
    #[default]
    Discover,
    Following,
    Mine,
    Detail,
    Create,
}

#[derive(Clone)]
pub(in crate::profile) struct GroupCoverCropState {
    pub target_gid: Option<String>,
    pub tex: Option<egui::TextureHandle>,
    pub crop: Crop,
    pub drag_offset: egui::Vec2,
}

#[derive(Clone, Default)]
pub(in crate::profile) struct InstancePickerState {
    pub gid: String,
    pub group_name: String,
    pub query: String,
    pub selected_path: Option<String>,
    pub taken_paths: HashSet<String>,
}

pub(in crate::profile) struct GroupsState {
    pub view: GroupsView,
    pub last_tab: GroupsTab,
    pub tab_glider: Glider,
    pub detail_mode_glider: Glider,
    pub groups: BTreeMap<String, Group>,
    pub groups_loaded: bool,
    pub found: Vec<Group>,
    pub coded: Option<(Group, String)>,
    pub detail_id: Option<String>,
    pub preview_id: Option<String>,
    pub pending_mode: Option<String>,
    pub query: String,
    pub query_dirty_at: Option<Instant>,
    pub code_input: String,
    pub loading_discover: bool,
    pub error: Option<String>,
    pub notice: Option<(String, Instant)>,

    // Create group form
    pub create_name: String,
    pub create_desc: String,
    pub create_mode: String,
    pub create_focus: bool,
    pub creating: bool,
    pub create_cover_tex: Option<egui::TextureHandle>,
    pub create_cover_crop: Crop,
    pub create_icon_tex: Option<egui::TextureHandle>,
    pub group_custom_covers: HashMap<String, egui::TextureHandle>,
    pub group_custom_crops: HashMap<String, Crop>,
    pub group_custom_icons: HashMap<String, egui::TextureHandle>,
    pub pending_cover: Option<(String, egui::TextureHandle, Crop)>,
    pub pending_icon: Option<(String, egui::TextureHandle)>,
    pub cover_cropper: Option<GroupCoverCropState>,

    // Modals over Groups
    pub picker: Option<InstancePickerState>,
    pub confirm_delete: Option<Group>,
    pub context_menu: Option<(Group, Pos2)>,

    // Pack states, background task labels, and image cache
    pub disk: GroupsDiskState,
    pub disk_loaded: bool,
    pub tasks: HashMap<String, String>,
    pub pack_changed: HashMap<String, Option<bool>>,
    pub images: HashMap<String, Option<egui::TextureHandle>>,
    pub pending_images: HashSet<String>,
    pub verified: HashSet<String>,
    pub verified_requested: bool,
    pub instances: Vec<Instance>,
    pub instances_loading: bool,
    pub picker_icons: HashMap<String, egui::TextureHandle>,
    pub drag_offset: egui::Vec2,
    pub picker_drag_offset: egui::Vec2,
    pub fly: Option<GroupFlyAnim>,
    pub last_hero_rects: Option<(String, Rect, Rect)>,
    pub hero_flash_at: Option<Instant>,
}

impl Default for GroupsState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            view: GroupsView::Discover,
            last_tab: GroupsTab::Discover,
            tab_glider: Glider::new(GroupsTab::Discover.span(), now),
            detail_mode_glider: Glider::new([3., 72.], now),
            groups: BTreeMap::new(),
            groups_loaded: false,
            found: Vec::new(),
            coded: None,
            detail_id: None,
            preview_id: None,
            pending_mode: None,
            query: String::new(),
            query_dirty_at: None,
            code_input: String::new(),
            loading_discover: false,
            error: None,
            notice: None,
            create_name: String::new(),
            create_desc: String::new(),
            create_mode: "open".into(),
            create_focus: false,
            creating: false,
            create_cover_tex: None,
            create_cover_crop: Crop::default(),
            create_icon_tex: None,
            group_custom_covers: HashMap::new(),
            group_custom_crops: HashMap::new(),
            group_custom_icons: HashMap::new(),
            pending_cover: None,
            pending_icon: None,
            cover_cropper: None,
            picker: None,
            confirm_delete: None,
            context_menu: None,
            disk: GroupsDiskState::default(),
            disk_loaded: false,
            tasks: HashMap::new(),
            pack_changed: HashMap::new(),
            images: HashMap::new(),
            pending_images: HashSet::new(),
            verified: HashSet::new(),
            verified_requested: false,
            instances: Vec::new(),
            instances_loading: false,
            picker_icons: HashMap::new(),
            drag_offset: egui::Vec2::ZERO,
            picker_drag_offset: egui::Vec2::ZERO,
            fly: None,
            last_hero_rects: None,
            hero_flash_at: None,
        }
    }
}

impl GroupsState {
    pub fn ensure_disk(&mut self) {
        if !self.disk_loaded {
            self.disk = load_disk_state();
            for v in &self.disk.verified {
                self.verified.insert(v.to_ascii_lowercase());
            }
            self.disk_loaded = true;
        }
    }

    pub fn save_disk(&self) {
        let mut copy = self.disk.clone();
        copy.verified = self.verified.iter().cloned().collect();
        let _ = save_disk_state(&copy);
    }

    pub fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    pub fn group_by_id(&self, id: &str) -> Option<&Group> {
        self.groups
            .get(id)
            .or_else(|| self.found.iter().find(|g| g.id == id))
            .or_else(|| {
                self.coded
                    .as_ref()
                    .filter(|(g, _)| g.id == id)
                    .map(|(g, _)| g)
            })
    }

    pub fn role_of<'a>(&'a self, g: &'a Group, me_lower: &str) -> &'a str {
        if g.owner == me_lower {
            "owner"
        } else if let Some(stored) = self.groups.get(&g.id) {
            stored.role.as_deref().unwrap_or("none")
        } else if self.groups_loaded {
            "none"
        } else {
            g.role.as_deref().unwrap_or("none")
        }
    }

    pub fn can_follow(&self, g: &Group) -> bool {
        g.mode == "open"
            || self
                .coded
                .as_ref()
                .is_some_and(|(cg, _)| cg.id == g.id)
    }

    pub fn installed_copy(&self, gid: &str, pid: &str) -> Option<&super::groups::InstalledPack> {
        let copy = self.disk.installs.get(&format!("{gid}:{pid}"))?;
        let exists = self.instances.iter().any(|i| norm_path(&i.path) == norm_path(&copy.path));
        exists.then_some(copy)
    }

    pub fn published_source<'a>(&self, gid: &str, pid: &str, instances: &'a [Instance]) -> Option<&'a Instance> {
        let p = self.disk.published.get(&format!("{gid}:{pid}"))?;
        instances.iter().find(|i| norm_path(&i.path) == norm_path(p))
    }

    pub fn set_tab(&mut self, tab: GroupsTab, reduced_motion: bool) {
        self.last_tab = tab;
        self.view = match tab {
            GroupsTab::Discover => GroupsView::Discover,
            GroupsTab::Following => GroupsView::Following,
            GroupsTab::Mine => GroupsView::Mine,
        };
        self.detail_id = None;
        self.preview_id = None;
        self.pending_mode = None;
        self.pending_cover = None;
        self.pending_icon = None;
        self.cover_cropper = None;
        self.context_menu = None;
        self.error = None;
        self.tab_glider
            .select(tab.span(), Instant::now(), reduced_motion);
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.fly.as_ref().is_some_and(|f| !f.finished(now))
            || self.hero_flash_at.is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() < 0.42)
            || self.view == GroupsView::Mine
    }

    pub fn open_detail(&mut self, g: &Group, me_lower: &str, reduced_motion: bool) {
        self.open_detail_from(g, me_lower, reduced_motion, None);
    }

    pub fn open_detail_from(
        &mut self,
        g: &Group,
        me_lower: &str,
        reduced_motion: bool,
        from: Option<(Rect, Rect)>,
    ) {
        self.detail_id = Some(g.id.clone());
        self.view = GroupsView::Detail;
        self.preview_id = None;
        self.pending_mode = None;
        self.pending_cover = None;
        self.pending_icon = None;
        self.cover_cropper = None;
        self.context_menu = None;
        self.error = None;
        self.hero_flash_at = None;
        self.fly = (!reduced_motion).then_some(()).and(from).map(|(from_cover, from_head)| {
            GroupFlyAnim {
                group_id: g.id.clone(),
                entering: true,
                started: Instant::now(),
                from_cover,
                from_head,
                to_cover: None,
                to_head: None,
            }
        });
        let is_invite = g.mode == "invite";
        self.detail_mode_glider
            .select(mode_span(is_invite), Instant::now(), reduced_motion);
        let _ = me_lower;
    }

    pub fn leave_detail(&mut self, reduced_motion: bool) {
        let returning = (!reduced_motion)
            .then(|| {
                let id = self.detail_id.as_deref()?;
                let (hid, hcov, hhead) = self.last_hero_rects.as_ref()?;
                (hid == id).then_some((id.to_owned(), *hcov, *hhead))
            })
            .flatten();
        self.pending_mode = None;
        self.pending_cover = None;
        self.pending_icon = None;
        self.cover_cropper = None;
        self.preview_id = None;
        self.hero_flash_at = None;
        self.set_tab(self.last_tab, reduced_motion);
        self.fly = returning.map(|(group_id, from_cover, from_head)| GroupFlyAnim {
            group_id,
            entering: false,
            started: Instant::now(),
            from_cover,
            from_head,
            to_cover: None,
            to_head: None,
        });
    }
}

fn mode_span(invite: bool) -> [f32; 2] {
    if invite { [77., 72.] } else { [3., 72.] }
}

fn norm_path(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub(in crate::profile) fn groups_window_rect(bounds: Rect) -> Rect {
    Rect::from_center_size(
        bounds.center() - vec2(0., 12.),
        vec2(
            (bounds.width() - 20.).clamp(480., 1060.),
            (bounds.height() - 56.).clamp(460., 740.),
        ),
    )
}

#[derive(Default)]
pub(in crate::profile) struct GroupsActions {
    pub close: bool,
    pub discover: Option<String>,
    pub enter_code: Option<String>,
    pub create: Option<(String, String, String)>,
    pub join: Option<(String, String)>,
    pub leave: Option<String>,
    pub delete: Option<String>,
    pub update_mode: Option<(String, String)>,
    pub new_code: Option<String>,
    pub unpublish: Option<(String, String)>,
    pub publish: Option<(String, Instance, Option<GroupPack>)>,
    pub install: Option<(String, GroupPack, Option<String>)>,
    pub edit_pack_art: Option<(String, String, String, PathBuf)>,
    pub check_changes: Option<String>,
}

impl Profile {
    pub(in crate::profile) fn paint_groups_window(
        &mut self,
        ctx: &egui::Context,
        ui: &Ui,
        window: &Window,
        border_phase: f32,
        backdrop: f32,
    ) -> GroupsActions {
        let bounds = ui.max_rect();
        let base_area = groups_window_rect(bounds);
        let lower = bounds.min + vec2(6., 6.);
        let upper = (bounds.max - base_area.size() - vec2(6., 6.)).max(lower);
        let clamped_min = (base_area.min + self.groups.drag_offset).clamp(lower, upper);
        self.groups.drag_offset = clamped_min - base_area.min;
        let area = Rect::from_min_size(clamped_min, base_area.size());
        self.dialog.surface = Some(area);
        paint_modal_backdrop(ui, window, backdrop, 199.);

        let mut action = GroupsActions::default();
        let has_overlay = self.groups.picker.is_some()
            || self.groups.confirm_delete.is_some()
            || self.groups.cover_cropper.is_some();
        if !has_overlay
            && ui.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|p| !area.contains(p))
            })
        {
            action.close = true;
        }

        // Expire transient toast notice after 4 seconds
        if let Some((_, at)) = &self.groups.notice
            && at.elapsed().as_secs_f32() > 4.0
        {
            self.groups.notice = None;
        }

        // Handle debounced Discover search
        if let Some(at) = self.groups.query_dirty_at
            && at.elapsed().as_millis() >= 350
        {
            self.groups.query_dirty_at = None;
            action.discover = Some(self.groups.query.clone());
        }

        // Ensure necessary owners & group images are queued for async fetch
        let active_user = self.data.active.clone();
        let me_lower = active_user.to_ascii_lowercase();
        let has_account = crate::minecraft::valid_username(&active_user);
        let art = self.art.clone().unwrap();
        let reduced_motion = self.reduced_motion;

        {
            let mut heads_needed = Vec::new();
            let mut imgs_needed = Vec::new();
            let mut queue_img = |owner: &str, r: Option<&GroupImageRef>| {
                if let Some(ref_str) = r.and_then(|x| x.ref_id.as_deref())
                    && let Some(key) = group_image_key(owner, ref_str)
                    && !self.groups.images.contains_key(&key)
                    && !self.groups.pending_images.contains(&key)
                {
                    imgs_needed.push((key, owner.to_owned(), ref_str.to_owned()));
                }
            };
            for g in self
                .groups
                .groups
                .values()
                .chain(self.groups.found.iter())
                .chain(self.groups.coded.as_ref().map(|(g, _)| g))
            {
                heads_needed.push(g.owner.clone());
                if let Some(cov) = &g.cover {
                    queue_img(&g.owner, cov.small.as_ref());
                    queue_img(&g.owner, cov.large.as_ref());
                }
                for p in &g.packs {
                    if let Some(pa) = &p.art {
                        queue_img(&g.owner, pa.icon.as_ref());
                        queue_img(&g.owner, pa.cover.as_ref());
                    }
                }
            }
            if !heads_needed.is_empty() {
                self.load_friend_heads(heads_needed);
            }
            for (key, owner, sha) in imgs_needed {
                self.load_group_image(key, owner, sha);
            }
        }

        let own_cover = self.image.clone();
        let default_cover = art.cover(ctx);
        let now = Instant::now();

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
                dialog_frame(ui.painter(), area, 16., SURFACE, 1.8, border_phase);

                let origin = area.min;
                let w = area.width();
                let h = area.height();
                let p = &ui.painter().clone();

                // --- HEADER ---
                let header_drag = ui.interact(
                    Rect::from_min_size(origin, vec2(w, 58.)),
                    ui.id().with("groups-header-drag"),
                    egui::Sense::drag(),
                );
                if !has_overlay && header_drag.dragged() {
                    self.groups.drag_offset += header_drag.drag_delta();
                    self.dirty = true;
                }
                // Animated cyan GRUPOS pill with soft neon outer glow
                let pill_r = rect(origin, 20., 15., 94., 34.);
                p.rect_filled(pill_r.expand(4.), 12., rgba(0, 235, 226, 22));
                outline(p, pill_r, 8., rgba(0, 245, 212, 26), Color32::TRANSPARENT);
                ring(p, pill_r, 8., 1.4, |xy| {
                    let k = ((xy.x - pill_r.left() + border_phase * 0.15) / pill_r.width()).fract();
                    mix(CYAN_BTN_DARK, CYAN_BTN_BRIGHT, 1. - (2. * k - 1.).abs())
                });
                label(p, pill_r.center(), Align2::CENTER_CENTER, "GRUPOS", 13.5, true, CYAN_BTN_BRIGHT);

                // Tabs bar (Descubrir / Siguiendo / Mis grupos): no box fill on unselected tabs,
                // only the active tab gets the solid purple gradient pill (`#7c3aed -> #6322db`).
                let tabs_w = 346.;
                let tabs_r = rect(origin, w - 50. - 14. - tabs_w, 12., tabs_w, 40.);
                p.rect_filled(tabs_r, 12., Color32::from_rgb(7, 5, 24));
                let active_tab = match self.groups.view {
                    GroupsView::Discover => GroupsTab::Discover,
                    GroupsView::Following => GroupsTab::Following,
                    GroupsView::Mine | GroupsView::Create => GroupsTab::Mine,
                    GroupsView::Detail => {
                        let role = self
                            .groups
                            .detail_id
                            .as_deref()
                            .and_then(|id| self.groups.group_by_id(id))
                            .map(|g| self.groups.role_of(g, &me_lower));
                        match role {
                            Some("owner") => GroupsTab::Mine,
                            Some("member") => GroupsTab::Following,
                            _ => self.groups.last_tab,
                        }
                    }
                };
                self.groups
                    .tab_glider
                    .select(active_tab.span(), now, reduced_motion);
                let [gx, gw] = self.groups.tab_glider.sample(now);
                let glider_r = rect(tabs_r.min, gx, 4., gw, 32.);
                paint_hgrad_rect(
                    p,
                    glider_r,
                    9.,
                    Color32::from_rgb(124, 58, 237),
                    Color32::from_rgb(99, 34, 219),
                );

                let following_cnt = self
                    .groups
                    .groups
                    .values()
                    .filter(|g| g.owner != me_lower)
                    .count();
                let mine_cnt = self
                    .groups
                    .groups
                    .values()
                    .filter(|g| g.owner == me_lower)
                    .count();

                let mut tx = tabs_r.left() + 4.;
                for (tab, caption, count, bw) in [
                    (GroupsTab::Discover, "Descubrir", 0usize, 96.),
                    (GroupsTab::Following, "Siguiendo", following_cnt, 112.),
                    (GroupsTab::Mine, "Mis grupos", mine_cnt, 122.),
                ] {
                    let tr = Rect::from_min_size(pos2(tx, tabs_r.top() + 4.), vec2(bw, 32.));
                    let hit = click(ui, tr, ("groups-tab", caption));
                    let is_act = active_tab == tab;
                    let col = if is_act {
                        Color32::WHITE
                    } else if hit.hovered() {
                        Color32::from_rgb(226, 232, 240)
                    } else {
                        Color32::from_rgb(148, 163, 184)
                    };
                    if count > 0 {
                        let cnt_s = count.to_string();
                        let cap_w = p.layout_no_wrap(caption.to_owned(), font(13., true), col).size().x;
                        let cnt_w = p.layout_no_wrap(cnt_s.clone(), font(11., true), col).size().x;
                        let badge_w = (cnt_w + 10.).max(18.);
                        let total_w = cap_w + 6. + badge_w;
                        let start_x = tr.center().x - total_w * 0.5;
                        label(p, pos2(start_x, tr.center().y), Align2::LEFT_CENTER, caption, 13., true, col);
                        let br = Rect::from_center_size(
                            pos2(start_x + cap_w + 6. + badge_w * 0.5, tr.center().y),
                            vec2(badge_w, 18.),
                        );
                        p.rect_filled(br, 9., rgba(255, 255, 255, 30));
                        label(p, br.center(), Align2::CENTER_CENTER, &cnt_s, 11., true, col);
                    } else {
                        label(p, tr.center(), Align2::CENTER_CENTER, caption, 13., true, col);
                    }
                    if hit.clicked() {
                        self.groups.set_tab(tab, reduced_motion);
                        self.dirty = true;
                        if tab == GroupsTab::Discover {
                            action.discover = Some(self.groups.query.clone());
                        }
                    }
                    tx += bw + 4.;
                }

                // Preview banner when owner previews their group as a member
                if self.groups.view == GroupsView::Detail
                    && self.groups.preview_id.as_deref() == self.groups.detail_id.as_deref()
                    && self.groups.preview_id.is_some()
                {
                    let note_w = (tabs_r.left() - 12. - (pill_r.right() + 14.)).clamp(180., 326.);
                    let note_r = rect(origin, pill_r.right() - origin.x + 14., 16., note_w, 30.);
                    let hit = click(ui, note_r, "groups-preview-exit")
                        ;
                    outline(
                        p,
                        note_r,
                        9.,
                        if hit.hovered() { rgba(0, 245, 212, 42) } else { rgba(0, 245, 212, 24) },
                        rgba(0, 245, 212, 120),
                    );
                    label(
                        p,
                        pos2(note_r.left() + 12., note_r.center().y),
                        Align2::LEFT_CENTER,
                        "Vista previa: así ven tu grupo tus seguidores",
                        11.,
                        false,
                        Color32::from_rgb(207, 250, 254),
                    );
                    label(
                        p,
                        pos2(note_r.right() - 10., note_r.center().y),
                        Align2::RIGHT_CENTER,
                        "Salir",
                        11.,
                        true,
                        CYAN_BTN_BRIGHT,
                    );
                    if hit.clicked() {
                        self.groups.preview_id = None;
                        self.dirty = true;
                    }
                }

                if settings_close_btn(ui, rect(origin, w - 50., 13., 32., 32.)) {
                    action.close = true;
                }

                let mut body_top = origin.y + 62. + 10.;

                if !has_account {
                    label(
                        p,
                        pos2(area.center().x, area.center().y),
                        Align2::CENTER_CENTER,
                        "Inicia sesión con una cuenta para usar Grupos.",
                        15.,
                        true,
                        MUTED,
                    );
                    return;
                }

                if let Some(err) = &self.groups.error {
                    let err_r = Rect::from_min_size(
                        pos2(origin.x + 22., body_top),
                        vec2(w - 44., 28.),
                    );
                    outline(p, err_r, 8., rgba(239, 68, 68, 28), rgba(239, 68, 68, 120));
                    label(
                        p,
                        pos2(err_r.left() + 12., err_r.center().y),
                        Align2::LEFT_CENTER,
                        err,
                        12.,
                        true,
                        Color32::from_rgb(254, 202, 202),
                    );
                    body_top += 34.;
                } else if let Some((notice, _)) = &self.groups.notice {
                    let ok_r = Rect::from_min_size(
                        pos2(origin.x + 22., body_top),
                        vec2(w - 44., 26.),
                    );
                    outline(p, ok_r, 8., EMERALD_BG, rgba(16, 185, 129, 130));
                    label(
                        p,
                        pos2(ok_r.left() + 12., ok_r.center().y),
                        Align2::LEFT_CENTER,
                        notice,
                        11.5,
                        true,
                        EMERALD_INK,
                    );
                    body_top += 32.;
                }

                let footer_reserved = if matches!(self.groups.view, GroupsView::Detail | GroupsView::Create) {
                    78.
                } else {
                    18.
                };
                let body = Rect::from_min_max(
                    pos2(origin.x + 22., body_top),
                    pos2(origin.x + w - 22., origin.y + h - footer_reserved),
                );

                // --- MAIN VIEW SWITCH ---
                match self.groups.view {
                    GroupsView::Discover => {
                        self.paint_groups_discover(
                            ui,
                            p,
                            body,
                            &me_lower,
                            &own_cover,
                            &default_cover,
                            &mut action,
                        );
                    }
                    GroupsView::Following => {
                        self.paint_groups_following(
                            ui,
                            p,
                            body,
                            &me_lower,
                            &own_cover,
                            &default_cover,
                            &mut action,
                        );
                    }
                    GroupsView::Mine => {
                        self.paint_groups_mine(
                            ui,
                            p,
                            body,
                            &me_lower,
                            &own_cover,
                            &default_cover,
                            &mut action,
                        );
                    }
                    GroupsView::Create => {
                        self.paint_groups_create(
                            ui,
                            window,
                            p,
                            body,
                            &me_lower,
                            &own_cover,
                            &default_cover,
                            &mut action,
                        );
                    }
                    GroupsView::Detail => {
                        self.paint_groups_detail(
                            ui,
                            window,
                            p,
                            body,
                            &me_lower,
                            &own_cover,
                            &default_cover,
                            &mut action,
                        );
                    }
                }

                // Bottom footer on Detail & Create views (Volver / Cancelar / Guardar — 44px height)
                if matches!(self.groups.view, GroupsView::Detail | GroupsView::Create) {
                    let btn_h = 44.;
                    let foot_y = origin.y + h - btn_h - 24.;
                    let is_editing_owner = self.groups.view == GroupsView::Detail
                        && self.groups.preview_id.as_deref() != self.groups.detail_id.as_deref()
                        && self
                            .groups
                            .detail_id
                            .as_deref()
                            .and_then(|id| self.groups.group_by_id(id))
                            .is_some_and(|g| self.groups.role_of(g, &me_lower) == "owner");
                    if is_editing_owner {
                        let save_w = 96.;
                        let save_r = Rect::from_min_size(pos2(origin.x + w - 22. - save_w, foot_y), vec2(save_w, btn_h));
                        let cancel_r = Rect::from_min_size(pos2(save_r.left() - 18. - 84., foot_y), vec2(84., btn_h));
                        let cancel_hit = click(ui, cancel_r, "groups-detail-cancel");
                        label(
                            p,
                            cancel_r.center(),
                            Align2::CENTER_CENTER,
                            "Cancelar",
                            14.5,
                            true,
                            if cancel_hit.hovered() { Color32::WHITE } else { Color32::from_rgb(158, 177, 207) },
                        );
                        if cancel_hit.clicked() {
                            self.groups.leave_detail(reduced_motion);
                            self.dirty = true;
                        }
                        if solid_purple_btn(ui, p, save_r, "groups-detail-save", "Guardar", 12., 14.5) {
                            if let Some(gid) = self.groups.detail_id.clone() {
                                if let Some((pgid, tex, crop)) = self.groups.pending_cover.take()
                                    && pgid == gid
                                {
                                    self.groups.group_custom_covers.insert(gid.clone(), tex);
                                    self.groups.group_custom_crops.insert(gid.clone(), crop);
                                }
                                if let Some((pgid, tex)) = self.groups.pending_icon.take()
                                    && pgid == gid
                                {
                                    self.groups.group_custom_icons.insert(gid.clone(), tex);
                                }
                                if let Some(mode) = self.groups.pending_mode.take() {
                                    action.update_mode = Some((gid, mode));
                                } else {
                                    self.groups.leave_detail(reduced_motion);
                                    self.dirty = true;
                                }
                            }
                        }
                    } else {
                        let back_rect = Rect::from_min_size(pos2(origin.x + w - 22. - 86., foot_y), vec2(86., btn_h));
                        let hit = click(ui, back_rect, "groups-back-footer");
                        let bcol = if hit.hovered() { Color32::WHITE } else { Color32::from_rgb(158, 177, 207) };
                        let shift = if hit.hovered() { -3. } else { 0. };
                        let ac = pos2(back_rect.left() + 18. + shift, back_rect.center().y);
                        p.line_segment([ac + vec2(3., -5.), ac + vec2(-2., 0.)], Stroke::new(1.8, bcol));
                        p.line_segment([ac + vec2(-2., 0.), ac + vec2(3., 5.)], Stroke::new(1.8, bcol));
                        label(
                            p,
                            pos2(back_rect.right(), back_rect.center().y),
                            Align2::RIGHT_CENTER,
                            "Volver",
                            14.5,
                            true,
                            bcol,
                        );
                        if hit.clicked() {
                            if self.groups.view == GroupsView::Detail {
                                self.groups.leave_detail(reduced_motion);
                            } else {
                                self.groups.set_tab(self.groups.last_tab, reduced_motion);
                            }
                            self.dirty = true;
                        }
                    }
                }

                // Flying cover + head FLIP overlay (into a group and back)
                self.paint_group_fly(p, area, now, &me_lower, &own_cover, &default_cover);

                // Right-click context menu for owner card
                if let Some((ctx_group, pos)) = self.groups.context_menu.clone() {
                    let menu_r = Rect::from_min_size(
                        pos2(
                            pos.x.min(area.right() - 178.).max(area.left() + 8.),
                            pos.y.min(area.bottom() - 48.).max(area.top() + 8.),
                        ),
                        vec2(170., 38.),
                    );
                    p.rect_filled(menu_r, 10., Color32::from_rgb(0x04, 0x04, 0x16));
                    let del_hit = click(ui, menu_r, "groups-ctx-delete");
                    if del_hit.hovered() {
                        p.rect_filled(menu_r.shrink(2.), 8., rgba(232, 17, 35, 60));
                    }
                    icon(p, &art, 10, pos2(menu_r.left() + 18., menu_r.center().y), 13., Color32::LIGHT_RED);
                    label(
                        p,
                        pos2(menu_r.left() + 34., menu_r.center().y),
                        Align2::LEFT_CENTER,
                        "Eliminar grupo",
                        12.5,
                        true,
                        Color32::from_rgb(254, 202, 202),
                    );
                    if del_hit.clicked() {
                        self.groups.confirm_delete = Some(ctx_group);
                        self.groups.context_menu = None;
                        self.dirty = true;
                    } else if ui.input(|i| i.pointer.primary_clicked()) && !menu_r.contains(pos) {
                        self.groups.context_menu = None;
                        self.dirty = true;
                    }
                }

                // Instance Picker Modal (`#modal-pick-inst`)
                if self.groups.picker.is_some() {
                    self.paint_instance_picker(ui, bounds, border_phase, &mut action);
                }

                // Group Cover Cropper Modal (`PORTADA DEL GRUPO`)
                if self.groups.cover_cropper.is_some() {
                    self.paint_cover_cropper(ui, window, bounds, border_phase, &me_lower, &own_cover, &default_cover);
                }

                // Delete Group Confirmation Modal
                if let Some(target) = self.groups.confirm_delete.clone() {
                    p.rect_filled(area, 16., Color32::from_black_alpha(180));
                    let modal_r = Rect::from_center_size(area.center(), vec2(430., 210.));
                    shadow(p, modal_r, 14., 16);
                    outline(p, modal_r, 14., Color32::from_rgb(10, 8, 28), rgba(232, 17, 35, 160));
                    label(
                        p,
                        pos2(modal_r.left() + 22., modal_r.top() + 24.),
                        Align2::LEFT_CENTER,
                        "ELIMINAR GRUPO",
                        14.,
                        true,
                        Color32::from_rgb(252, 165, 165),
                    );
                    label(
                        p,
                        pos2(modal_r.left() + 22., modal_r.top() + 60.),
                        Align2::LEFT_CENTER,
                        &format!("¿Seguro que quieres eliminar el grupo «{}»?", target.name),
                        13.5,
                        true,
                        INK,
                    );
                    label(
                        p,
                        pos2(modal_r.left() + 22., modal_r.top() + 92.),
                        Align2::LEFT_CENTER,
                        "Sus seguidores dejarán de verlo. Las instancias ya instaladas",
                        11.5,
                        false,
                        MUTED,
                    );
                    label(
                        p,
                        pos2(modal_r.left() + 22., modal_r.top() + 110.),
                        Align2::LEFT_CENTER,
                        "se quedan en su launcher, pero se borran del servicio.",
                        11.5,
                        false,
                        MUTED,
                    );
                    if button(
                        ui,
                        Rect::from_min_size(pos2(modal_r.right() - 256., modal_r.bottom() - 50.), vec2(106., 34.)),
                        "Cancelar",
                        false,
                    ) {
                        self.groups.confirm_delete = None;
                        self.dirty = true;
                    }
                    let del_r = Rect::from_min_size(pos2(modal_r.right() - 140., modal_r.bottom() - 50.), vec2(118., 34.));
                    let del_hit = click(ui, del_r, "groups-confirm-delete-btn");
                    outline(
                        p,
                        del_r,
                        10.,
                        if del_hit.hovered() { Color32::from_rgb(220, 38, 38) } else { Color32::from_rgb(185, 28, 28) },
                        Color32::TRANSPARENT,
                    );
                    label(p, del_r.center(), Align2::CENTER_CENTER, "Eliminar grupo", 12.5, true, Color32::WHITE);
                    if del_hit.clicked() {
                        action.delete = Some(target.id);
                        self.groups.confirm_delete = None;
                        self.dirty = true;
                    }
                }
            });

        action
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_groups_discover(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        body: Rect,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        let code_w = 256.;
        let search_w = (body.width() - code_w - 12.).max(180.);
        let search_r = Rect::from_min_size(body.min, vec2(search_w, 46.));
        let se_id = ui.id().with("groups-search-find");
        let se_focused = ui.memory(|m| m.has_focus(se_id));
        outline(
            p,
            search_r,
            14.,
            if se_focused { rgba(124, 58, 237, 20) } else { rgba(255, 255, 255, 10) },
            if se_focused { rgba(168, 85, 247, 155) } else { rgba(168, 85, 247, 56) },
        );
        crate::search_icon::draw(p, pos2(search_r.left() + 22., search_r.center().y), 17., Color32::from_rgb(139, 127, 192));
        let se = edit(
            ui,
            rect(search_r.min, 44., 11., search_w - 58., 24.),
            "groups-search-find",
            &mut self.groups.query,
            "Busca un grupo abierto o un creador",
            40,
            Align::Min,
        );
        if se.changed() {
            self.groups.query_dirty_at = Some(Instant::now());
            self.dirty = true;
        }
        if (se.lost_focus() || se.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.groups.query_dirty_at = None;
            action.discover = Some(self.groups.query.clone());
        }

        // Selecto invite code input (amber border + gold padlock + solid #4b15f2 Entrar button)
        let code_r = Rect::from_min_size(pos2(search_r.right() + 12., body.top()), vec2(code_w, 46.));
        let ce_id = ui.id().with("groups-code-input");
        let ce_focused = ui.memory(|m| m.has_focus(ce_id));
        outline(
            p,
            code_r,
            14.,
            rgba(245, 158, 11, 15),
            if ce_focused { rgba(245, 158, 11, 165) } else { rgba(245, 158, 11, 72) },
        );
        paint_lock_glyph(p, pos2(code_r.left() + 22., code_r.center().y), Color32::from_rgb(251, 191, 36));
        let ce = edit(
            ui,
            rect(code_r.min, 38., 11., code_w - 126., 24.),
            "groups-code-input",
            &mut self.groups.code_input,
            "CÓDIGO",
            8,
            Align::Min,
        );
        if ce.changed() {
            self.groups.code_input = self
                .groups
                .code_input
                .to_ascii_uppercase()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
        }
        let entrar_r = Rect::from_min_size(pos2(code_r.right() - 84., code_r.top() + 6.), vec2(78., 34.));
        let enter_code_hit = solid_purple_btn(ui, p, entrar_r, "groups-code-enter", "Entrar", 10., 14.)
            || ((ce.lost_focus() || ce.has_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if enter_code_hit {
            action.enter_code = Some(self.groups.code_input.clone());
        }

        let lead = if self.groups.query.trim().is_empty() {
            "Los grupos más seguidos".to_owned()
        } else {
            format!("Resultados para «{}»", self.groups.query.trim())
        };
        label(
            p,
            pos2(body.left(), search_r.bottom() + 24.),
            Align2::LEFT_CENTER,
            &lead,
            20.,
            true,
            Color32::from_rgb(238, 244, 255),
        );

        let car_area = Rect::from_min_max(pos2(body.left(), search_r.bottom() + 44.), body.max);
        let list = self.groups.found.clone();
        if list.is_empty() {
            let msg = if self.groups.loading_discover {
                "Buscando grupos…".to_owned()
            } else if !self.groups.query.trim().is_empty() {
                format!(
                    "No hay grupos abiertos que coincidan con «{}». Si es selecto, entra con su código.",
                    self.groups.query.trim()
                )
            } else {
                "Aún no hay grupos abiertos. ¡Crea el primero en Mis grupos!".to_owned()
            };
            label(p, car_area.center(), Align2::CENTER_CENTER, &msg, 13.5, false, SLATE);
            return;
        }
        self.paint_group_carousel(ui, car_area, &list, false, me_lower, own_cover, default_cover, action);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_groups_following(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        body: Rect,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        label(
            p,
            pos2(body.left(), body.top() + 8.),
            Align2::LEFT_CENTER,
            "Los grupos que sigues: sus instancias se instalan y se actualizan desde aquí.",
            13.,
            false,
            SLATE,
        );
        let joined: Vec<Group> = self
            .groups
            .groups
            .values()
            .filter(|g| g.owner != me_lower)
            .cloned()
            .collect();
        let car_area = Rect::from_min_max(pos2(body.left(), body.top() + 30.), body.max);
        if joined.is_empty() {
            label(
                p,
                car_area.center() - vec2(0., 16.),
                Align2::CENTER_CENTER,
                "Aún no sigues ningún grupo.",
                14.,
                false,
                SLATE,
            );
            if button(
                ui,
                Rect::from_center_size(car_area.center() + vec2(0., 22.), vec2(154., 32.)),
                "Descubrir grupos",
                true,
            ) {
                self.groups.set_tab(GroupsTab::Discover, self.reduced_motion);
                action.discover = Some(self.groups.query.clone());
                self.dirty = true;
            }
            return;
        }
        self.paint_group_carousel(ui, car_area, &joined, false, me_lower, own_cover, default_cover, action);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_groups_mine(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        body: Rect,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        label(
            p,
            pos2(body.left(), body.top() + 8.),
            Align2::LEFT_CENTER,
            "Comparte tus instancias con quien te sigue. Se instalan aunque no estés conectado y se actualizan cuando publicas una versión nueva.",
            12.5,
            false,
            SLATE,
        );
        let owned: Vec<Group> = self
            .groups
            .groups
            .values()
            .filter(|g| g.owner == me_lower)
            .cloned()
            .collect();
        let show_create = owned.len() < 3;
        let car_area = Rect::from_min_max(pos2(body.left(), body.top() + 30.), body.max);
        self.paint_group_carousel(ui, car_area, &owned, show_create, me_lower, own_cover, default_cover, action);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_group_carousel(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cards: &[Group],
        include_create: bool,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        let card_w = 236.;
        let top_pad = 6.;
        let card_h = (area.height() - top_pad - 2.).min(324.);
        let gap = 16.;
        let mut clicked_group: Option<(Group, Rect, Rect)> = None;
        let now = Instant::now();
        let fly_back_id = self
            .groups
            .fly
            .as_ref()
            .filter(|f| !f.entering && !f.landed(now))
            .map(|f| f.group_id.clone());
        let mut ctx_group: Option<(Group, Pos2)> = None;
        let mut follow_group: Option<(String, String)> = None;
        let mut open_create = false;
        let reduced = self.reduced_motion;

        inside(ui, area, ("groups-car", self.groups.view as u8), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("groups-car-scroll", self.groups.view as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let count = cards.len() + usize::from(include_create);
                    let total_w = (count as f32 * (card_w + gap) - gap).max(area.width());
                    let row = ui.allocate_space(vec2(total_w, card_h + top_pad + 2.)).1;
                    let cp = ui.painter();

                    for (i, g) in cards.iter().enumerate() {
                        let cr = Rect::from_min_size(
                            pos2(row.left() + i as f32 * (card_w + gap), row.top() + top_pad),
                            vec2(card_w, card_h),
                        );
                        let hit = click(ui, cr, ("gcard", &g.id));
                        let is_landing_here = fly_back_id.as_deref() == Some(g.id.as_str());
                        let hot = hit.hovered() && !is_landing_here;
                        let pressed = hit.is_pointer_button_down_on() && !is_landing_here;
                        let hover_t = if reduced {
                            f32::from(hot)
                        } else {
                            ui.ctx()
                                .animate_bool_with_time(ui.id().with(("gcard-hover", &g.id)), hot, 0.20)
                        };
                        let press_t = if reduced {
                            f32::from(pressed)
                        } else {
                            ui.ctx().animate_bool_with_time(
                                ui.id().with(("gcard-press", &g.id)),
                                pressed,
                                0.09,
                            )
                        };
                        let ease = 1.0 - (1.0 - hover_t).powi(3);
                        let lift_y = -5.0 * ease + 2.0 * press_t;
                        let card_rect = cr.translate(vec2(0., lift_y));

                        let cov_r = Rect::from_min_size(card_rect.min, vec2(card_rect.width(), 112.));
                        let head_r = rect(cov_r.left_bottom(), 14., -24., 48., 48.);

                        if is_landing_here
                            && let Some(fly) = &mut self.groups.fly
                        {
                            let rest_cov = Rect::from_min_size(cr.min, vec2(cr.width(), 112.));
                            let rest_head = rect(rest_cov.left_bottom(), 14., -24., 48., 48.);
                            fly.to_cover = Some(rest_cov);
                            fly.to_head = Some(rest_head);
                        }

                        if ease > 0.01 {
                            let glow_alpha = (28.0 * ease * (1.0 - 0.3 * press_t)).round() as u8;
                            cp.rect_filled(card_rect.expand(3.0 * ease), 19., rgba(124, 58, 237, glow_alpha));
                        }
                        let card_fill = if ease > 0.01 {
                            Color32::from_rgba_unmultiplied(
                                (255.0 + (124.0 - 255.0) * ease).round() as u8,
                                (255.0 + (58.0 - 255.0) * ease).round() as u8,
                                (255.0 + (237.0 - 255.0) * ease).round() as u8,
                                (9.0 + 12.0 * ease).round() as u8,
                            )
                        } else {
                            rgba(255, 255, 255, 9)
                        };
                        let edge_color = rgba(255, 255, 255, (16.0 * (1.0 - ease)).round() as u8);
                        outline(cp, card_rect, 16., card_fill, edge_color);

                        if !is_landing_here {
                            let cov_tex = self.resolve_group_cover(g, me_lower, true, own_cover, default_cover);
                            let base_uv = cover_uv(cov_r.size(), cov_tex.size_vec2(), Default::default());
                            let zoom = 1.0 + 0.05 * ease;
                            let uv_c = base_uv.center();
                            let uv_half = base_uv.size() * (0.5 / zoom);
                            let zoomed_uv = Rect::from_center_size(uv_c, uv_half * 2.0);
                            photo(
                                cp,
                                cov_tex.id(),
                                cov_r,
                                zoomed_uv,
                                &circular_rounded(cp, cov_r, 16., 16., 0., 0.),
                                Color32::WHITE,
                            );
                            paint_vfade_rect(
                                cp,
                                Rect::from_min_max(pos2(cov_r.left(), cov_r.top() + cov_r.height() * 0.35), cov_r.max),
                                rgba(4, 4, 22, 0),
                                rgba(4, 4, 22, 218),
                            );
                        }

                        let is_open = g.mode == "open";
                        let badge_r = rect(cov_r.right_top(), -76., 10., 66., 21.);
                        outline(
                            cp,
                            badge_r,
                            10.5,
                            if is_open { rgba(16, 185, 129, 72) } else { rgba(245, 158, 11, 68) },
                            Color32::TRANSPARENT,
                        );
                        label(
                            cp,
                            badge_r.center(),
                            Align2::CENTER_CENTER,
                            if is_open { "ABIERTO" } else { "SELECTO" },
                            10.,
                            true,
                            if is_open { Color32::from_rgb(167, 243, 208) } else { Color32::from_rgb(253, 230, 138) },
                        );

                        if !is_landing_here {
                            cp.rect_filled(head_r.expand(3.), 13., SURFACE);
                            if let Some(Some(htex)) = self.friend_heads.get(&g.owner.to_ascii_lowercase()) {
                                head(cp, htex, head_r, 11.);
                            } else {
                                outline(cp, head_r, 11., FIELD, FIELD_EDGE);
                            }
                        }
                        let owner_pos = pos2(head_r.right() + 10., head_r.center().y);
                        let owner_lbl = label(
                            cp,
                            owner_pos,
                            Align2::LEFT_CENTER,
                            &g.owner,
                            14.,
                            true,
                            Color32::from_rgb(221, 214, 254),
                        );
                        if self.groups.verified.contains(&g.owner.to_ascii_lowercase()) {
                            paint_verified_badge(cp, pos2(owner_lbl.right() + 10., owner_pos.y), 7.5);
                        }

                        let title_p = cp.with_clip_rect(card_rect.shrink2(vec2(14., 0.)));
                        label(
                            &title_p,
                            pos2(card_rect.left() + 14., head_r.bottom() + 18.),
                            Align2::LEFT_CENTER,
                            &g.name,
                            17.,
                            true,
                            Color32::from_rgb(248, 250, 252),
                        );

                        let f_txt = if g.member_count == 1 {
                            "1 seguidor".to_owned()
                        } else {
                            format!("{} seguidores", g.member_count)
                        };
                        let p_txt = if g.packs.len() == 1 {
                            "1 instancia".to_owned()
                        } else {
                            format!("{} instancias", g.packs.len())
                        };
                        let mut sx = card_rect.left() + 14.;
                        let sy = head_r.bottom() + 33.;
                        for txt in [&f_txt, &p_txt] {
                            let tw = cp.layout_no_wrap(txt.clone(), font(11., true), Color32::WHITE).size().x;
                            let sr = Rect::from_min_size(pos2(sx, sy), vec2(tw + 16., 20.));
                            cp.rect_filled(sr, 10., rgba(255, 255, 255, 16));
                            label(cp, sr.center(), Align2::CENTER_CENTER, txt, 11., true, Color32::from_rgb(203, 213, 225));
                            sx = sr.right() + 6.;
                        }

                        if !g.desc.is_empty() {
                            let desc_p = cp.with_clip_rect(Rect::from_min_size(
                                pos2(card_rect.left() + 14., sy + 26.),
                                vec2(card_w - 28., 32.),
                            ));
                            label(
                                &desc_p,
                                pos2(card_rect.left() + 14., sy + 35.),
                                Align2::LEFT_CENTER,
                                &g.desc,
                                12.,
                                false,
                                SLATE,
                            );
                        }

                        let mut ix = card_rect.left() + 14.;
                        let iy = if g.desc.is_empty() { sy + 28. } else { card_rect.bottom() - 82. };
                        for pack in g.packs.iter().take(5) {
                            let ir = Rect::from_min_size(pos2(ix, iy), vec2(26., 26.));
                            if let Some(tex) = self.pack_img_tex(g, pack.art.as_ref().and_then(|a| a.icon.as_ref())) {
                                photo(
                                    cp,
                                    tex.id(),
                                    ir,
                                    cover_uv(ir.size(), tex.size_vec2(), Default::default()),
                                    &circular_rounded(cp, ir, 7., 7., 7., 7.),
                                    Color32::WHITE,
                                );
                            } else {
                                cp.rect_filled(ir, 7., rgba(124, 58, 237, 50));
                                paint_cube_glyph(cp, ir.center(), 7.5, Color32::from_rgb(196, 181, 253));
                            }
                            ix += 31.;
                        }

                        let foot_r = Rect::from_min_size(pos2(card_rect.left() + 14., card_rect.bottom() - 46.), vec2(card_w - 28., 32.));
                        let role = self.groups.role_of(g, me_lower);
                        if role == "owner" {
                            cp.rect_filled(foot_r, 8., rgba(124, 58, 237, 42));
                            label(cp, foot_r.center(), Align2::CENTER_CENTER, "Tu grupo", 12., true, Color32::from_rgb(216, 180, 254));
                        } else if role == "member" {
                            cp.rect_filled(foot_r, 8., rgba(16, 185, 129, 36));
                            label(cp, foot_r.center(), Align2::CENTER_CENTER, "Siguiendo", 12., true, EMERALD_INK);
                        } else if self.groups.can_follow(g) {
                            if solid_purple_btn(ui, cp, foot_r, ("gcard-follow", &g.id), "Seguir", 8., 12.5) {
                                let code = self
                                    .groups
                                    .coded
                                    .as_ref()
                                    .filter(|(cg, _)| cg.id == g.id)
                                    .map(|(_, c)| c.clone())
                                    .unwrap_or_default();
                                follow_group = Some((g.id.clone(), code));
                            }
                        } else {
                            cp.rect_filled(foot_r, 8., rgba(255, 255, 255, 13));
                            label(cp, foot_r.center(), Align2::CENTER_CENTER, "Necesitas su código", 11.5, true, SLATE);
                        }

                        if hit.secondary_clicked() && role == "owner" {
                            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                                ctx_group = Some((g.clone(), pos));
                            }
                        } else if hit.clicked() {
                            clicked_group = Some((g.clone(), cov_r, head_r));
                        }
                    }

                    if include_create {
                        let cx = row.left() + cards.len() as f32 * (card_w + gap);
                        let nr = Rect::from_min_size(pos2(cx, row.top() + top_pad), vec2(card_w, card_h));
                        let hit = click(ui, nr, "gcard-new");
                        let hot = hit.hovered();
                        let hover_t = if reduced {
                            f32::from(hot)
                        } else {
                            ui.ctx().animate_bool_with_time(ui.id().with("gcard-new-h"), hot, 0.24)
                        };
                        let card_rect = nr.translate(vec2(0., -5.0 * hover_t));
                        outline(
                            cp,
                            card_rect,
                            16.,
                            rgba(124, 58, 237, (4.0 + 18.0 * hover_t).round() as u8),
                            rgba(168, 85, 247, (88.0 + 70.0 * hover_t).round() as u8),
                        );
                        let float_y = if reduced {
                            0.0
                        } else {
                            let t_sec = ui.input(|i| i.time as f32);
                            ((t_sec * std::f32::consts::TAU / 3.6).sin() - 1.0) * 2.5
                        };
                        let plus_center = card_rect.center() - vec2(0., 36. - float_y);
                        let plus_rad = 29.0 * (1.0 + 0.08 * hover_t);
                        cp.circle_filled(
                            plus_center,
                            plus_rad,
                            rgba(124, 58, 237, (52.0 + 63.0 * hover_t).round() as u8),
                        );
                        let ang = (90.0 * hover_t).to_radians();
                        let (sa, ca) = ang.sin_cos();
                        let arm = 12.0 * (1.0 + 0.06 * hover_t);
                        let v1 = vec2(ca * arm, sa * arm);
                        let v2 = vec2(-sa * arm, ca * arm);
                        cp.line_segment([plus_center - v1, plus_center + v1], Stroke::new(2.2, Color32::from_rgb(233, 213, 255)));
                        cp.line_segment([plus_center - v2, plus_center + v2], Stroke::new(2.2, Color32::from_rgb(233, 213, 255)));
                        label(
                            cp,
                            card_rect.center() + vec2(0., 16.),
                            Align2::CENTER_CENTER,
                            "Crear un grupo",
                            15.,
                            true,
                            Color32::WHITE,
                        );
                        label(
                            cp,
                            card_rect.center() + vec2(0., 38.),
                            Align2::CENTER_CENTER,
                            "Publica tus instancias",
                            11.5,
                            false,
                            SLATE,
                        );
                        if hit.clicked() {
                            open_create = true;
                        }
                    }
                });
        });

        if let Some(fg) = follow_group {
            action.join = Some(fg);
        } else if let Some(cg) = ctx_group {
            self.groups.context_menu = Some(cg);
            self.dirty = true;
        } else if let Some((g, cov_r, head_r)) = clicked_group {
            let gid = g.id.clone();
            self.groups.open_detail_from(&g, me_lower, reduced, Some((cov_r, head_r)));
            action.check_changes = Some(gid);
            self.dirty = true;
        } else if open_create {
            self.groups.view = GroupsView::Create;
            self.groups.create_focus = true;
            self.groups.error = None;
            self.dirty = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_groups_create(
        &mut self,
        ui: &mut Ui,
        window: &Window,
        p: &Painter,
        body: Rect,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        let form = Rect::from_center_size(body.center(), vec2(body.width().min(560.), body.height().min(440.)));
        let x = form.left();
        let w = form.width();
        let mut y = form.top() + 4.;
        let art = self.art.as_ref().unwrap().clone();

        label(p, pos2(x, y), Align2::LEFT_TOP, "Crea tu grupo", 20., true, Color32::WHITE);
        y += 32.;

        // Cover banner + icon preview with hover blur + pencil (matching Edit Instance)
        let cov_r = Rect::from_min_size(pos2(x, y), vec2(w, 96.));
        let cov_tex = self
            .groups
            .create_cover_tex
            .as_ref()
            .or(own_cover.as_ref())
            .unwrap_or(default_cover);
        photo(
            p,
            cov_tex.id(),
            cov_r,
            cover_uv(cov_r.size(), cov_tex.size_vec2(), self.groups.create_cover_crop),
            &circular_rounded(p, cov_r, 12., 12., 12., 12.),
            Color32::WHITE,
        );
        paint_vfade_rounded(p, cov_r, 12., rgba(4, 4, 22, 20), rgba(4, 4, 22, 175));

        let ico_r = rect(cov_r.left_bottom(), 14., -36., 56., 56.);
        let cov_hit = paint_edit_art_overlay(
            ui,
            p,
            &art,
            cov_r,
            12.,
            "groups-create-cov-edit",
            "Cambiar portada",
            22.,
            self.reduced_motion,
        );
        if cov_hit.clicked() {
            let initial_tex = if let Some(path) = file_dialog_for(window, FileKind::Cover)
                && let Ok(img) = image::open(&path)
            {
                let rgba_img = img.to_rgba8();
                let size = [rgba_img.width() as usize, rgba_img.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
                Some(ui.ctx().load_texture(
                    "groups-create-cov-crop",
                    color_img,
                    egui::TextureOptions::LINEAR,
                ))
            } else {
                self.groups.create_cover_tex.clone()
            };
            if let Some(tex) = initial_tex {
                self.groups.cover_cropper = Some(GroupCoverCropState {
                    target_gid: None,
                    tex: Some(tex),
                    crop: self.groups.create_cover_crop,
                    drag_offset: egui::Vec2::ZERO,
                });
                self.dirty = true;
            }
        }

        p.rect_filled(ico_r.expand(3.), 14., SURFACE);
        if let Some(tex) = &self.groups.create_icon_tex {
            photo(
                p,
                tex.id(),
                ico_r,
                cover_uv(ico_r.size(), tex.size_vec2(), Default::default()),
                &circular_rounded(p, ico_r, 12., 12., 12., 12.),
                Color32::WHITE,
            );
        } else if let Some(Some(htex)) = self.friend_heads.get(me_lower) {
            pixel_head(p, htex, ico_r, 12.);
        } else {
            outline(p, ico_r, 12., FIELD, FIELD_EDGE);
        }
        let ico_hit = paint_edit_art_overlay(
            ui,
            p,
            &art,
            ico_r,
            12.,
            "groups-create-ico-edit",
            "Cambiar icono",
            18.,
            self.reduced_motion,
        );
        if ico_hit.clicked()
            && let Some(path) = file_dialog_for(window, FileKind::Icon)
            && let Ok(img) = image::open(&path)
        {
            let rgba_img = img.to_rgba8();
            let size = [rgba_img.width() as usize, rgba_img.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
            self.groups.create_icon_tex = Some(ui.ctx().load_texture(
                "groups-create-ico-custom",
                color_img,
                egui::TextureOptions::LINEAR,
            ));
            self.dirty = true;
        }

        y += 122.;

        label(p, pos2(x, y), Align2::LEFT_TOP, "Nombre", 12.5, true, Color32::from_rgb(203, 213, 225));
        y += 20.;
        let nr = Rect::from_min_size(pos2(x, y), vec2(w, 36.));
        outline(p, nr, 10., FIELD, FIELD_EDGE);
        let ne = edit(
            ui,
            rect(nr.min, 12., 6., w - 24., 24.),
            "groups-create-name",
            &mut self.groups.create_name,
            "Ej. Los modpacks de Faally",
            40,
            Align::Min,
        );
        if self.groups.create_focus {
            ne.request_focus();
            self.groups.create_focus = false;
            self.dirty = true;
        }
        y += 46.;

        label(p, pos2(x, y), Align2::LEFT_TOP, "Descripción (opcional)", 12.5, true, Color32::from_rgb(203, 213, 225));
        y += 20.;
        let dr = Rect::from_min_size(pos2(x, y), vec2(w, 36.));
        outline(p, dr, 10., FIELD, FIELD_EDGE);
        let _ = edit(
            ui,
            rect(dr.min, 12., 6., w - 24., 24.),
            "groups-create-desc",
            &mut self.groups.create_desc,
            "Qué vas a compartir en él",
            200,
            Align::Min,
        );
        y += 46.;

        label(p, pos2(x, y), Align2::LEFT_TOP, "Visibilidad", 12.5, true, Color32::from_rgb(203, 213, 225));
        y += 22.;
        let opt_w = (w - 12.) * 0.5;
        for (i, (val, title, sub)) in [
            ("open", "Abierto", "Aparece en Descubrir y cualquiera puede seguirlo"),
            ("invite", "Selecto", "No se lista: solo se entra con código de invitación"),
        ]
        .into_iter()
        .enumerate()
        {
            let or = Rect::from_min_size(pos2(x + i as f32 * (opt_w + 12.), y), vec2(opt_w, 66.));
            let act_opt = self.groups.create_mode == val;
            let hit = click(ui, or, ("groups-create-mode", val));
            outline(
                p,
                or,
                12.,
                if act_opt { rgba(124, 58, 237, 38) } else { rgba(255, 255, 255, 8) },
                if act_opt { rgba(168, 85, 247, 200) } else if hit.hovered() { rgba(168, 85, 247, 90) } else { rgba(255, 255, 255, 20) },
            );
            label(p, pos2(or.left() + 14., or.top() + 18.), Align2::LEFT_CENTER, title, 14., true, Color32::WHITE);
            label(p, pos2(or.left() + 14., or.top() + 40.), Align2::LEFT_CENTER, sub, 10.5, false, SLATE);
            if hit.clicked() {
                self.groups.create_mode = val.to_owned();
                self.dirty = true;
            }
        }
        y += 76.;

        if !self.groups.creating {
            if solid_purple_btn(ui, p, Rect::from_min_size(pos2(x + w - 156., y), vec2(156., 40.)), "groups-create-submit", "Crear grupo", 12., 14.5) {
                action.create = Some((
                    self.groups.create_name.clone(),
                    self.groups.create_desc.clone(),
                    self.groups.create_mode.clone(),
                ));
            }
        } else {
            label(p, pos2(x + w, y + 18.), Align2::RIGHT_CENTER, "Creando grupo…", 13., true, MUTED);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_groups_detail(
        &mut self,
        ui: &mut Ui,
        window: &Window,
        _p: &Painter,
        body: Rect,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
        action: &mut GroupsActions,
    ) {
        let Some(gid) = self.groups.detail_id.clone() else {
            return;
        };
        let Some(group) = self.groups.group_by_id(&gid).cloned() else {
            self.groups.leave_detail(self.reduced_motion);
            return;
        };
        let role = self.groups.role_of(&group, me_lower).to_owned();
        let preview = role == "owner" && self.groups.preview_id.as_deref() == Some(gid.as_str());
        let shown = if preview { "member" } else { role.as_str() };
        let art = self.art.as_ref().unwrap().clone();

        inside(ui, body, ("groups-detail-scroll", &gid), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("groups-detail-area", &gid))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail = ui.available_width();

                    let now = Instant::now();
                    let hero = ui.allocate_space(vec2(avail, 236.)).1;
                    let head_r = rect(hero.left_bottom(), 22., -88., 72., 72.);
                    self.groups.last_hero_rects = Some((gid.clone(), hero, head_r));

                    let landing = self
                        .groups
                        .fly
                        .as_ref()
                        .is_some_and(|f| f.entering && f.group_id == gid && !f.landed(now));
                    if let Some(fly) = &mut self.groups.fly
                        && fly.entering
                        && fly.group_id == gid
                    {
                        fly.to_cover = Some(hero);
                        fly.to_head = Some(head_r);
                        if fly.landed(now) && self.groups.hero_flash_at.is_none() {
                            self.groups.hero_flash_at = Some(now);
                        }
                    }

                    let text_enter = self
                        .groups
                        .fly
                        .as_ref()
                        .filter(|f| f.entering && f.group_id == gid)
                        .map_or(1.0, |f| {
                            let dt = f.elapsed(now) - FLY_SECS * 0.55;
                            if dt <= 0.0 {
                                0.0
                            } else {
                                crate::titlebar::ease((dt / 0.48).clamp(0.0, 1.0), FLY_EASE)
                            }
                        });

                    let dp = ui.painter();
                    if !landing {
                        let (cov_tex, cov_crop) = if let Some((pgid, tex, crop)) = &self.groups.pending_cover
                            && pgid == &gid
                        {
                            (tex.clone(), *crop)
                        } else if let Some(tex) = self.groups.group_custom_covers.get(&gid) {
                            (
                                tex.clone(),
                                self.groups.group_custom_crops.get(&gid).copied().unwrap_or_default(),
                            )
                        } else {
                            (
                                self.resolve_group_cover(&group, me_lower, false, own_cover, default_cover)
                                    .clone(),
                                Crop::default(),
                            )
                        };
                        photo(
                            dp,
                            cov_tex.id(),
                            hero,
                            cover_uv(hero.size(), cov_tex.size_vec2(), cov_crop),
                            &circular_rounded(dp, hero, 16., 16., 16., 16.),
                            Color32::WHITE,
                        );
                        paint_vfade_rounded(
                            dp,
                            Rect::from_min_max(pos2(hero.left(), hero.bottom() - 108.), hero.max),
                            16.,
                            Color32::TRANSPARENT,
                            rgba(8, 8, 28, 225),
                        );
                        if let Some(flash_at) = self.groups.hero_flash_at {
                            let ft = now.saturating_duration_since(flash_at).as_secs_f32() / 0.42;
                            if ft < 1.0 {
                                let a = ((1.0 - ft) * (1.0 - ft) * 46.0).round() as u8;
                                dp.rect_filled(hero, 16., rgba(255, 255, 255, a));
                            }
                        }

                        if shown == "owner" {
                            let hcov_hit = paint_edit_art_overlay(
                                ui,
                                dp,
                                &art,
                                hero,
                                16.,
                                ("gdetail-cov-edit", &gid),
                                "Cambiar portada",
                                24.,
                                self.reduced_motion,
                            );
                            if hcov_hit.clicked() {
                                let (picked_tex, picked_crop) = if let Some(path) = file_dialog_for(window, FileKind::Cover)
                                    && let Ok(img) = image::open(&path)
                                {
                                    let rgba_img = img.to_rgba8();
                                    let size = [rgba_img.width() as usize, rgba_img.height() as usize];
                                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
                                    let tex = ui.ctx().load_texture(
                                        format!("gdetail-cov-crop:{gid}"),
                                        color_img,
                                        egui::TextureOptions::LINEAR,
                                    );
                                    (Some(tex), Crop::default())
                                } else {
                                    (Some(cov_tex.clone()), cov_crop)
                                };
                                self.groups.cover_cropper = Some(GroupCoverCropState {
                                    target_gid: Some(gid.clone()),
                                    tex: picked_tex,
                                    crop: picked_crop,
                                    drag_offset: egui::Vec2::ZERO,
                                });
                                self.dirty = true;
                            }
                        }

                        dp.rect_filled(head_r.expand(3.), 16., SURFACE);
                        let custom_ico = self
                            .groups
                            .pending_icon
                            .as_ref()
                            .filter(|(pgid, _)| pgid == &gid)
                            .map(|(_, tex)| tex)
                            .or_else(|| self.groups.group_custom_icons.get(&gid));
                        if let Some(tex) = custom_ico {
                            photo(
                                dp,
                                tex.id(),
                                head_r,
                                cover_uv(head_r.size(), tex.size_vec2(), Default::default()),
                                &circular_rounded(dp, head_r, 14., 14., 14., 14.),
                                Color32::WHITE,
                            );
                        } else if let Some(Some(htex)) = self.friend_heads.get(&group.owner.to_ascii_lowercase()) {
                            pixel_head(dp, htex, head_r, 14.);
                        } else {
                            outline(dp, head_r, 14., FIELD, FIELD_EDGE);
                        }

                        if shown == "owner" {
                            let hico_hit = paint_edit_art_overlay(
                                ui,
                                dp,
                                &art,
                                head_r,
                                14.,
                                ("gdetail-ico-edit", &gid),
                                "Cambiar icono",
                                20.,
                                self.reduced_motion,
                            );
                            if hico_hit.clicked()
                                && let Some(path) = file_dialog_for(window, FileKind::Icon)
                                && let Ok(img) = image::open(&path)
                            {
                                let rgba_img = img.to_rgba8();
                                let size = [rgba_img.width() as usize, rgba_img.height() as usize];
                                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
                                let tex = ui.ctx().load_texture(
                                    format!("gdetail-ico:{gid}"),
                                    color_img,
                                    egui::TextureOptions::LINEAR,
                                );
                                self.groups.pending_icon = Some((gid.clone(), tex));
                                self.dirty = true;
                            }
                        }
                    }

                    if text_enter > 0.01 {
                        let ty_off = 14.0 * (1.0 - text_enter);
                        let ta = (255.0 * text_enter).round() as u8;
                        let text_x = head_r.right() + 18.;
                        let title_y = head_r.center().y - 14. + ty_off;
                        let meta_y = head_r.center().y + 18. + ty_off;
                        let title_clip = dp.with_clip_rect(Rect::from_min_max(
                            pos2(text_x, hero.top()),
                            pos2(hero.right() - 168., hero.bottom()),
                        ));
                        label(
                            &title_clip,
                            pos2(text_x, title_y),
                            Align2::LEFT_CENTER,
                            &group.name,
                            30.,
                            true,
                            Color32::from_rgba_unmultiplied(255, 255, 255, ta),
                        );
                        let f_txt = if group.member_count == 1 {
                            "1 seguidor".to_owned()
                        } else {
                            format!("{} seguidores", group.member_count)
                        };
                        let mode_txt = if group.mode == "open" { "Abierto" } else { "Selecto" };
                        let meta_col = Color32::from_rgba_unmultiplied(226, 232, 240, ta);
                        let pre = label(&title_clip, pos2(text_x, meta_y), Align2::LEFT_CENTER, "de ", 14.5, false, meta_col);
                        let own_r = label(
                            &title_clip,
                            pos2(pre.right(), meta_y),
                            Align2::LEFT_CENTER,
                            &group.owner,
                            14.5,
                            true,
                            Color32::from_rgba_unmultiplied(255, 255, 255, ta),
                        );
                        let mut mx = own_r.right();
                        if self.groups.verified.contains(&group.owner.to_ascii_lowercase()) {
                            paint_verified_badge(&title_clip, pos2(mx + 10., meta_y), 8.);
                            mx += 20.;
                        }
                        label(
                            &title_clip,
                            pos2(mx, meta_y),
                            Align2::LEFT_CENTER,
                            &format!("  ·  {mode_txt}  ·  {f_txt}"),
                            14.5,
                            false,
                            meta_col,
                        );
                    }

                    let hbtn = Rect::from_min_size(pos2(hero.right() - 156., hero.bottom() - 52.), vec2(138., 34.));
                    if preview {
                        outline(dp, hbtn, 10., FIELD, FIELD_EDGE);
                        label(dp, hbtn.center(), Align2::CENTER_CENTER, "Dejar de seguir", 12.5, true, SLATE);
                    } else if role == "member" {
                        if button(ui, hbtn, "Dejar de seguir", false) {
                            action.leave = Some(gid.clone());
                        }
                    } else if role == "none" && self.groups.can_follow(&group) && solid_purple_btn(ui, dp, hbtn, "gdetail-follow", "Seguir grupo", 10., 13.) {
                        let code = self
                            .groups
                            .coded
                            .as_ref()
                            .filter(|(cg, _)| cg.id == gid)
                            .map(|(_, c)| c.clone())
                            .unwrap_or_default();
                        action.join = Some((gid.clone(), code));
                    } else if role == "owner" {
                        let del_hit = click(ui, hbtn, "gdetail-delete-btn");
                        outline(
                            dp,
                            hbtn,
                            10.,
                            if del_hit.hovered() { rgba(232, 17, 35, 70) } else { rgba(232, 17, 35, 32) },
                            if del_hit.hovered() { Color32::from_rgb(232, 17, 35) } else { rgba(232, 17, 35, 120) },
                        );
                        label(dp, hbtn.center(), Align2::CENTER_CENTER, "Eliminar grupo", 12.5, true, Color32::from_rgb(254, 202, 202));
                        if del_hit.clicked() {
                            self.groups.confirm_delete = Some(group.clone());
                            self.dirty = true;
                        }
                    }

                    if !group.desc.is_empty() {
                        ui.add_space(8.);
                        ui.label(text(&group.desc, 14., false, Color32::from_rgb(203, 213, 225)));
                    }

                    if shown == "owner" {
                        ui.add_space(8.);
                        let tools = ui.allocate_space(vec2(avail, 36.)).1;
                        let dp = ui.painter();
                        let cur_mode = self
                            .groups
                            .pending_mode
                            .clone()
                            .unwrap_or_else(|| group.mode.clone());
                        let is_invite = cur_mode == "invite";
                        self.groups
                            .detail_mode_glider
                            .select(mode_span(is_invite), now, self.reduced_motion);
                        let [gx, gw] = self.groups.detail_mode_glider.sample(now);

                        let seg_r = Rect::from_min_size(tools.min, vec2(152., 34.));
                        dp.rect_filled(seg_r, 10., rgba(255, 255, 255, 13));
                        paint_hgrad_rect(
                            dp,
                            rect(seg_r.min, gx, 3., gw, 28.),
                            8.,
                            Color32::from_rgb(124, 58, 237),
                            Color32::from_rgb(99, 34, 219),
                        );
                        for (val, caption, dx) in [("open", "Abierto", 3.), ("invite", "Selecto", 77.)] {
                            let br = rect(seg_r.min, dx, 3., 72., 28.);
                            let hit = click(ui, br, ("gdetail-mode", val));
                            let act_m = cur_mode == val;
                            label(dp, br.center(), Align2::CENTER_CENTER, caption, 12., true, if act_m { Color32::WHITE } else { SLATE });
                            if hit.clicked() {
                                self.groups.pending_mode = (val != group.mode).then(|| val.to_owned());
                                self.dirty = true;
                            }
                        }

                        if group.mode == "invite" {
                            let code_str = group.code.as_deref().unwrap_or("--------");
                            let code_box = Rect::from_min_size(pos2(seg_r.right() + 12., tools.top() + 3.), vec2(96., 28.));
                            dp.rect_filled(code_box, 6., rgba(124, 58, 237, 46));
                            label(dp, code_box.center(), Align2::CENTER_CENTER, code_str, 12.5, true, Color32::from_rgb(233, 213, 255));
                            let copy_r = Rect::from_min_size(pos2(code_box.right() + 6., tools.top() + 3.), vec2(28., 28.));
                            let copy_hit = click(ui, copy_r, "gdetail-copy-code");
                            super::console::copy_icon(
                                dp,
                                copy_r.center(),
                                if copy_hit.hovered() { Color32::WHITE } else { Color32::from_rgb(203, 213, 225) },
                                0.9,
                            );
                            if copy_hit.clicked() {
                                ui.ctx().copy_text(code_str.to_owned());
                                self.groups.set_notice("Código copiado.");
                            }
                            let reload_r = Rect::from_min_size(pos2(copy_r.right() + 4., tools.top() + 3.), vec2(28., 28.));
                            let reload_hit = click(ui, reload_r, "gdetail-new-code");
                            reload_icon(
                                dp,
                                reload_r.center(),
                                if reload_hit.hovered() { Color32::WHITE } else { Color32::from_rgb(203, 213, 225) },
                            );
                            if reload_hit.clicked() {
                                action.new_code = Some(gid.clone());
                            }
                        }

                        let add_r = Rect::from_min_size(pos2(tools.right() - 166., tools.top()), vec2(166., 34.));
                        let prev_r = Rect::from_min_size(pos2(add_r.left() - 126., tools.top()), vec2(116., 34.));
                        let prev_hit = click(ui, prev_r, "gdetail-preview-btn");
                        outline(
                            dp,
                            prev_r,
                            17.,
                            if prev_hit.hovered() { rgba(255, 255, 255, 22) } else { rgba(255, 255, 255, 11) },
                            if prev_hit.hovered() { rgba(168, 85, 247, 130) } else { rgba(255, 255, 255, 24) },
                        );
                        label(dp, prev_r.center(), Align2::CENTER_CENTER, "Previsualizar", 12.5, true, Color32::from_rgb(226, 232, 240));
                        if prev_hit.clicked() {
                            self.groups.preview_id = Some(gid.clone());
                            self.dirty = true;
                        }
                        if solid_purple_btn(ui, dp, add_r, "gdetail-add-btn", "+  Añadir instancia", 17., 13.5) {
                            self.open_instance_picker(&group);
                        }
                    }

                    ui.add_space(8.);
                    let hdr_r = ui.allocate_space(vec2(avail, 26.)).1;
                    let dp = ui.painter();
                    let sec_label = if shown == "owner" { "Instancias publicadas" } else { "Instancias" };
                    let sl_rect = label(
                        dp,
                        pos2(hdr_r.left(), hdr_r.center().y),
                        Align2::LEFT_CENTER,
                        sec_label,
                        20.,
                        true,
                        Color32::from_rgb(238, 244, 255),
                    );
                    let cnt_txt = group.packs.len().to_string();
                    let cw = dp.layout_no_wrap(cnt_txt.clone(), font(13., true), EMERALD_INK).size().x;
                    let badge_r = Rect::from_center_size(
                        pos2(sl_rect.right() + 10. + (cw + 16.).max(26.) * 0.5, hdr_r.center().y),
                        vec2((cw + 16.).max(26.), 22.),
                    );
                    outline(dp, badge_r, 11., rgba(16, 185, 129, 42), rgba(52, 211, 153, 90));
                    label(dp, badge_r.center(), Align2::CENTER_CENTER, &cnt_txt, 13., true, EMERALD_INK);
                    ui.add_space(6.);

                    let packs = group.packs.clone();
                    if packs.is_empty() && (shown != "owner" || group.retired.is_empty()) {
                        let emp = ui.allocate_space(vec2(avail, 64.)).1;
                        let dp = ui.painter();
                        let msg = if shown == "owner" {
                            "Aún no has publicado ninguna instancia. Pulsa «+ Añadir instancia» para compartir una."
                        } else {
                            "Todavía no ha publicado ninguna instancia."
                        };
                        label(dp, emp.center(), Align2::CENTER_CENTER, msg, 12.5, false, SLATE);
                        return;
                    }

                    let cols = if avail > 760. { 2 } else { 1 };
                    let gap = 10.;
                    let card_w = (avail - gap * (cols - 1) as f32) / cols as f32;
                    let card_h = 176.;

                    for row_packs in packs.chunks(cols) {
                        let row = ui.allocate_space(vec2(avail, card_h)).1;
                        for (ci, pack) in row_packs.iter().enumerate() {
                            let pr = Rect::from_min_size(pos2(row.left() + ci as f32 * (card_w + gap), row.top()), vec2(card_w, card_h));
                            let card_hover = ui.rect_contains_pointer(pr);
                            let dp = ui.painter();
                            outline(
                                dp,
                                pr,
                                14.,
                                if card_hover { rgba(124, 58, 237, 26) } else { rgba(255, 255, 255, 9) },
                                if card_hover { rgba(168, 85, 247, 90) } else { rgba(255, 255, 255, 16) },
                            );

                            let pcov = Rect::from_min_size(pr.min, vec2(card_w, 78.));
                            if let Some(tex) = self.pack_img_tex(&group, pack.art.as_ref().and_then(|a| a.cover.as_ref())) {
                                photo(
                                    dp,
                                    tex.id(),
                                    pcov,
                                    cover_uv(pcov.size(), tex.size_vec2(), Default::default()),
                                    &circular_rounded(dp, pcov, 14., 14., 0., 0.),
                                    Color32::WHITE,
                                );
                            } else {
                                paint_hgrad_top_rounded(dp, pcov, 14., rgba(124, 58, 237, 90), rgba(14, 165, 233, 46));
                            }
                            paint_vfade_rect(
                                dp,
                                Rect::from_min_max(pos2(pcov.left(), pcov.top() + pcov.height() * 0.40), pcov.max),
                                rgba(4, 4, 22, 0),
                                rgba(4, 4, 22, 192),
                            );

                            let picon = rect(pcov.left_bottom(), 14., -20., 48., 48.);
                            dp.rect_filled(picon.expand(3.), 14., SURFACE);
                            if let Some(tex) = self.pack_img_tex(&group, pack.art.as_ref().and_then(|a| a.icon.as_ref())) {
                                photo(
                                    dp,
                                    tex.id(),
                                    picon,
                                    cover_uv(picon.size(), tex.size_vec2(), Default::default()),
                                    &circular_rounded(dp, picon, 12., 12., 12., 12.),
                                    Color32::WHITE,
                                );
                            } else {
                                dp.rect_filled(picon, 12., Color32::from_rgb(26, 18, 64));
                                paint_cube_glyph(dp, picon.center(), 13., Color32::from_rgb(196, 181, 253));
                            }

                            if shown == "owner" {
                                let edit_cov_r = rect(pcov.right_top(), -34., 8., 26., 26.);
                                let ec_hit = click(ui, edit_cov_r, ("gpack-edit-cov", &pack.pid));
                                let edit_ico_r = rect(picon.right_bottom(), -16., -16., 22., 22.);
                                let ei_hit = click(ui, edit_ico_r, ("gpack-edit-ico", &pack.pid));
                                if card_hover || ec_hit.hovered() || ei_hit.hovered() {
                                    outline(
                                        dp,
                                        edit_cov_r,
                                        8.,
                                        if ec_hit.hovered() { rgba(124, 58, 237, 230) } else { rgba(4, 4, 22, 200) },
                                        Color32::TRANSPARENT,
                                    );
                                    icon(dp, &art, 7, edit_cov_r.center(), 12., Color32::from_rgb(233, 213, 255));

                                    outline(
                                        dp,
                                        edit_ico_r,
                                        7.,
                                        if ei_hit.hovered() { rgba(124, 58, 237, 230) } else { rgba(4, 4, 22, 220) },
                                        Color32::TRANSPARENT,
                                    );
                                    icon(dp, &art, 7, edit_ico_r.center(), 10.5, Color32::from_rgb(233, 213, 255));
                                }
                                if ec_hit.clicked()
                                    && let Some(path) = file_dialog_for(window, FileKind::Cover)
                                {
                                    action.edit_pack_art = Some((gid.clone(), pack.pid.clone(), "cover".into(), path));
                                }
                                if ei_hit.clicked()
                                    && let Some(path) = file_dialog_for(window, FileKind::Icon)
                                {
                                    action.edit_pack_art = Some((gid.clone(), pack.pid.clone(), "icon".into(), path));
                                }
                            }

                            let task_key = format!("{gid}:{}", pack.pid);
                            let task_lbl = self.groups.tasks.get(&task_key).cloned();
                            let tx_x = picon.right() + 12.;
                            let txt_clip = dp.with_clip_rect(Rect::from_min_max(pos2(tx_x, pcov.bottom() - 4.), pos2(pr.right() - 12., pr.bottom() - 50.)));
                            label(&txt_clip, pos2(tx_x, picon.center().y + 5.), Align2::LEFT_CENTER, &pack.name, 14.5, true, Color32::from_rgb(241, 245, 249));

                            let sub = if let Some(ref tl) = task_lbl {
                                tl.clone()
                            } else if shown == "owner" {
                                match self.groups.pack_changed.get(&task_key).copied().flatten() {
                                    Some(true) => "Tiene cambios sin publicar".to_owned(),
                                    Some(false) => format!("Publicada · {}", pack_line(pack)),
                                    None => pack_line(pack),
                                }
                            } else if shown == "member" {
                                let copy = self.groups.installed_copy(&gid, &pack.pid);
                                if let Some(c) = copy
                                    && c.ver != pack.ver
                                {
                                    let only_changes = pack.delta.as_ref().is_some_and(|d| d.from == c.ver);
                                    if only_changes {
                                        format!("Versión nueva · solo {} de cambios", mb_label(pack.delta.as_ref().unwrap().zip_size))
                                    } else {
                                        format!("Versión nueva · {}", pack_line(pack))
                                    }
                                } else {
                                    pack_line(pack)
                                }
                            } else {
                                pack_line(pack)
                            };
                            label(&txt_clip, pos2(tx_x, picon.center().y + 24.), Align2::LEFT_CENTER, &sub, 12., false, SLATE);

                            let btn_y = pr.bottom() - 42.;
                            if let Some(_tl) = task_lbl {
                            } else if shown == "owner" {
                                let unpub_r = Rect::from_min_size(pos2(pr.right() - 94., btn_y), vec2(80., 34.));
                                if button(ui, unpub_r, "Retirar", false) {
                                    action.unpublish = Some((gid.clone(), pack.pid.clone()));
                                }
                                let src = self.groups.published_source(&gid, &pack.pid, &self.groups.instances).cloned()
                                    .or_else(|| self.groups.instances.first().cloned());
                                let changed = self.groups.pack_changed.get(&task_key).copied().flatten();
                                if changed == Some(false) {
                                    let pill_r = Rect::from_min_size(pos2(unpub_r.left() - 92., btn_y), vec2(84., 34.));
                                    dp.rect_filled(pill_r, 17., rgba(16, 185, 129, 32));
                                    dp.circle_filled(pos2(pill_r.left() + 16., pill_r.center().y), 3.5, Color32::from_rgb(52, 211, 153));
                                    label(dp, pos2(pill_r.left() + 26., pill_r.center().y), Align2::LEFT_CENTER, "Al día", 13., true, EMERALD_INK);
                                } else if let Some(inst_src) = src {
                                    let has_changes = changed == Some(true);
                                    let cap = if has_changes { "Publicar cambios" } else { "Publicar versión nueva" };
                                    let pw = if has_changes { 148. } else { 174. };
                                    let pb_r = Rect::from_min_size(pos2(unpub_r.left() - pw - 8., btn_y), vec2(pw, 34.));
                                    let clicked = if has_changes {
                                        gradient_pill_btn(ui, dp, pb_r, ("gpack-pub", &pack.pid), cap)
                                    } else {
                                        solid_purple_btn(ui, dp, pb_r, ("gpack-pub", &pack.pid), cap, 10., 12.5)
                                    };
                                    if clicked {
                                        action.publish = Some((gid.clone(), inst_src, Some(pack.clone())));
                                    }
                                }
                            } else if shown == "member" {
                                let copy_path = self.groups.installed_copy(&gid, &pack.pid).map(|c| (c.ver.clone(), c.path.clone()));
                                if let Some((c_ver, _)) = &copy_path
                                    && *c_ver == pack.ver
                                {
                                    let pill_r = Rect::from_min_size(pos2(pr.right() - 106., btn_y), vec2(92., 34.));
                                    dp.rect_filled(pill_r, 17., rgba(16, 185, 129, 32));
                                    dp.circle_filled(pos2(pill_r.left() + 15., pill_r.center().y), 3.5, Color32::from_rgb(52, 211, 153));
                                    label(dp, pos2(pill_r.left() + 25., pill_r.center().y), Align2::LEFT_CENTER, "Instalada", 12.5, true, EMERALD_INK);
                                } else {
                                    let cap = if copy_path.is_some() { "Actualizar" } else { "Instalar" };
                                    let inst_r = Rect::from_min_size(pos2(pr.right() - 126., btn_y), vec2(112., 34.));
                                    if gradient_pill_btn(ui, dp, inst_r, ("gpack-inst", &pack.pid), cap) {
                                        action.install = Some((
                                            gid.clone(),
                                            pack.clone(),
                                            copy_path.map(|(_, p)| p),
                                        ));
                                    }
                                }
                            } else {
                                label(dp, pos2(pr.right() - 14., btn_y + 17.), Align2::RIGHT_CENTER, "Síguelo para instalarla", 11.5, false, Color32::from_rgb(139, 127, 192));
                            }
                        }
                        ui.add_space(10.);
                    }
                });
        });
    }

    fn open_instance_picker(&mut self, g: &Group) {
        if self.groups.instances.is_empty() {
            self.refresh_group_instances(false);
        }
        let mut taken = HashSet::new();
        for p in &g.packs {
            if let Some(path) = self.groups.disk.published.get(&format!("{}:{}", g.id, p.pid)) {
                taken.insert(norm_path(path));
            }
        }
        self.groups.picker_drag_offset = egui::Vec2::ZERO;
        self.groups.picker = Some(InstancePickerState {
            gid: g.id.clone(),
            group_name: g.name.clone(),
            query: String::new(),
            selected_path: None,
            taken_paths: taken,
        });
        self.dirty = true;
    }

    fn paint_instance_picker(
        &mut self,
        ui: &mut Ui,
        bounds: Rect,
        border_phase: f32,
        action: &mut GroupsActions,
    ) {
        let Some(mut picker) = self.groups.picker.take() else {
            return;
        };
        if !self.groups.instances.is_empty()
            && self
                .groups
                .instances
                .iter()
                .any(|i| !self.groups.picker_icons.contains_key(&i.path))
        {
            let resolved = crate::home::resolve_instance_icon_images(&self.groups.instances);
            for (inst, img) in self.groups.instances.iter().zip(resolved) {
                if !self.groups.picker_icons.contains_key(&inst.path)
                    && let Some(rgba_img) = img
                {
                    let size = [rgba_img.width() as usize, rgba_img.height() as usize];
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
                    let tex = ui.ctx().load_texture(
                        format!("pick-inst-ico:{}", inst.path),
                        color_img,
                        egui::TextureOptions::NEAREST,
                    );
                    self.groups.picker_icons.insert(inst.path.clone(), tex);
                }
            }
        }

        let base_modal = Rect::from_center_size(
            bounds.center(),
            vec2(
                (bounds.width() - 40.).clamp(660., 1040.),
                (bounds.height() - 72.).clamp(480., 660.),
            ),
        );
        let lower = bounds.min + vec2(6., 6.);
        let upper = (bounds.max - base_modal.size() - vec2(6., 6.)).max(lower);
        let clamped_min = (base_modal.min + self.groups.picker_drag_offset).clamp(lower, upper);
        self.groups.picker_drag_offset = clamped_min - base_modal.min;
        let modal = Rect::from_min_size(clamped_min, base_modal.size());

        let mut close_picker = false;
        let mut publish_inst: Option<Instance> = None;
        let reduced = self.reduced_motion;

        egui::Area::new(egui::Id::new("groups-picker-window"))
            .order(egui::Order::Tooltip)
            .fixed_pos(bounds.min)
            .default_size(bounds.size())
            .movable(false)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(bounds.size());
                let p = &ui.painter().clone();
                p.rect_filled(bounds, 0., Color32::from_black_alpha(165));
                shadow(p, modal, 16., 19);
                dialog_frame(p, modal, 16., SURFACE, 1.8, border_phase);

                let drag = ui.interact(
                    Rect::from_min_size(modal.min, vec2(modal.width(), 58.)),
                    ui.id().with("pick-inst-drag"),
                    egui::Sense::drag(),
                );
                if drag.dragged() {
                    self.groups.picker_drag_offset += drag.drag_delta();
                }

                // Header: cyan-bordered PUBLICAR EN «...» pill + search bar + X close button
                let title = format!("PUBLICAR EN «{}»", picker.group_name.to_uppercase());
                let title_w = p
                    .layout_no_wrap(title.clone(), font(13., true), CYAN_BTN_BRIGHT)
                    .size()
                    .x;
                let pill_w = (title_w + 26.).min(modal.width() * 0.48);
                let pill_r = Rect::from_min_size(pos2(modal.left() + 20., modal.top() + 14.), vec2(pill_w, 32.));
                outline(p, pill_r, 8., rgba(0, 245, 212, 24), Color32::TRANSPARENT);
                ring(p, pill_r, 8., 1.3, |xy| {
                    let k = ((xy.x - pill_r.left() + border_phase * 0.15) / pill_r.width()).fract();
                    mix(CYAN_BTN_DARK, CYAN_BTN_BRIGHT, 1. - (2. * k - 1.).abs())
                });
                let pill_clip = p.with_clip_rect(pill_r.shrink2(vec2(8., 0.)));
                label(&pill_clip, pill_r.center(), Align2::CENTER_CENTER, &title, 13., true, CYAN_BTN_BRIGHT);

                if settings_close_btn(ui, Rect::from_min_size(pos2(modal.right() - 48., modal.top() + 14.), vec2(32., 32.))) {
                    close_picker = true;
                }

                let search_w = (modal.right() - 64. - (pill_r.right() + 16.)).clamp(180., 360.);
                let search_r = Rect::from_min_size(
                    pos2(modal.right() - 64. - search_w, modal.top() + 12.),
                    vec2(search_w, 36.),
                );
                outline(p, search_r, 11., Color32::from_rgb(10, 8, 28), rgba(124, 58, 237, 130));
                crate::search_icon::draw(p, pos2(search_r.left() + 20., search_r.center().y), 16., SLATE);
                let _ = edit(
                    ui,
                    rect(search_r.min, 32., 6., search_r.width() - 42., 24.),
                    "pick-inst-search",
                    &mut picker.query,
                    "Buscar instancia…",
                    60,
                    Align::Min,
                );

                let grid_r = Rect::from_min_max(
                    pos2(modal.left() + 20., modal.top() + 62.),
                    pos2(modal.right() - 16., modal.bottom() - 62.),
                );
                let q = picker.query.trim().to_ascii_lowercase();
                let filtered: Vec<Instance> = self
                    .groups
                    .instances
                    .iter()
                    .filter(|i| {
                        q.is_empty()
                            || i.name.to_ascii_lowercase().contains(&q)
                            || i.mc_version.to_ascii_lowercase().contains(&q)
                            || i.loader.to_ascii_lowercase().contains(&q)
                    })
                    .cloned()
                    .collect();

                inside(ui, grid_r, "pick-inst-grid", |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("pick-inst-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let avail = ui.available_width() - 8.;
                            if filtered.is_empty() {
                                let empty_msg = if self.groups.instances_loading && self.groups.instances.is_empty() {
                                    "Cargando instancias…"
                                } else {
                                    "No hay instancias que coincidan."
                                };
                                label(ui.painter(), grid_r.center(), Align2::CENTER_CENTER, empty_msg, 13., false, SLATE);
                                return;
                            }
                            let gap = 12.;
                            let cols = ((avail + gap) / 112.).floor().clamp(4., 8.) as usize;
                            let tile_w = (avail - gap * (cols - 1) as f32) / cols as f32;
                            let icon_sz = tile_w;
                            let row_h = icon_sz + 40.;
                            for row_items in filtered.chunks(cols) {
                                let rr = ui.allocate_space(vec2(avail, row_h)).1;
                                for (ci, inst) in row_items.iter().enumerate() {
                                    let cr = Rect::from_min_size(
                                        pos2(rr.left() + ci as f32 * (tile_w + gap), rr.top() + 4.),
                                        vec2(tile_w, row_h - 4.),
                                    );
                                    let taken = picker.taken_paths.contains(&norm_path(&inst.path));
                                    let selected = picker.selected_path.as_deref() == Some(inst.path.as_str());
                                    let hit = click(ui, cr, ("pick-inst", &inst.path));
                                    let hot = !taken && hit.hovered();
                                    let hover_t = if reduced {
                                        f32::from(hot)
                                    } else {
                                        ui.ctx().animate_bool_with_time(
                                            ui.id().with(("pick-inst-h", &inst.path)),
                                            hot,
                                            0.15,
                                        )
                                    };
                                    let cp = ui.painter();
                                    let icon_r = Rect::from_min_size(
                                        pos2(cr.left(), cr.top() - 2.0 * hover_t),
                                        vec2(icon_sz, icon_sz),
                                    );
                                    if selected {
                                        cp.rect_filled(icon_r.expand(4.), 9., rgba(168, 85, 247, 65));
                                    } else if hover_t > 0.01 {
                                        cp.rect_filled(
                                            icon_r.expand(2.5 * hover_t),
                                            8.,
                                            rgba(124, 58, 237, (34.0 * hover_t).round() as u8),
                                        );
                                    }
                                    if let Some(tex) = self.groups.picker_icons.get(&inst.path) {
                                        photo(
                                            cp,
                                            tex.id(),
                                            icon_r,
                                            FULL_UV,
                                            &circular_rounded(cp, icon_r, 6., 6., 6., 6.),
                                            if taken { Color32::from_white_alpha(95) } else { Color32::WHITE },
                                        );
                                    } else {
                                        cp.rect_filled(icon_r, 6., FIELD);
                                        paint_cube_glyph(cp, icon_r.center(), 16., SLATE);
                                    }
                                    if selected {
                                        cp.rect_stroke(
                                            icon_r,
                                            6.,
                                            Stroke::new(2., Color32::from_rgb(192, 132, 252)),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if hover_t > 0.01 {
                                        cp.rect_stroke(
                                            icon_r,
                                            6.,
                                            Stroke::new(1.5, rgba(168, 85, 247, (170.0 * hover_t).round() as u8)),
                                            egui::StrokeKind::Inside,
                                        );
                                    }

                                    let mut name_fit = inst.name.clone();
                                    if cp.layout_no_wrap(name_fit.clone(), font(12., true), Color32::WHITE).size().x > tile_w {
                                        while !name_fit.is_empty()
                                            && cp.layout_no_wrap(format!("{name_fit}…"), font(12., true), Color32::WHITE).size().x > tile_w
                                        {
                                            name_fit.pop();
                                        }
                                        name_fit.push('…');
                                    }
                                    label(
                                        cp,
                                        pos2(cr.center().x, icon_r.bottom() + 13.),
                                        Align2::CENTER_CENTER,
                                        &name_fit,
                                        12.,
                                        true,
                                        if taken { SLATE } else { Color32::WHITE },
                                    );

                                    let sub = if taken {
                                        "Ya publicada".to_owned()
                                    } else if inst.loader.is_empty() {
                                        inst.mc_version.clone()
                                    } else {
                                        format!("{} · {}", inst.mc_version, inst.loader)
                                    };
                                    let sub_clip = cp.with_clip_rect(Rect::from_min_max(
                                        pos2(cr.left(), icon_r.bottom() + 20.),
                                        pos2(cr.right(), icon_r.bottom() + 38.),
                                    ));
                                    label(
                                        &sub_clip,
                                        pos2(cr.center().x, icon_r.bottom() + 28.),
                                        Align2::CENTER_CENTER,
                                        &sub,
                                        10.5,
                                        false,
                                        SLATE,
                                    );

                                    if !taken && hit.clicked() {
                                        picker.selected_path = Some(inst.path.clone());
                                    }
                                }
                                ui.add_space(10.);
                            }
                        });
                });

                let chosen = picker
                    .selected_path
                    .as_deref()
                    .and_then(|sp| self.groups.instances.iter().find(|i| i.path == sp))
                    .cloned();
                let foot_y = modal.bottom() - 28.;
                if let Some(ref inst) = chosen {
                    let pre = label(p, pos2(modal.left() + 20., foot_y), Align2::LEFT_CENTER, "Elegida: ", 12.5, false, SLATE);
                    label(p, pos2(pre.right(), foot_y), Align2::LEFT_CENTER, &inst.name, 12.5, true, Color32::WHITE);
                } else {
                    label(p, pos2(modal.left() + 20., foot_y), Align2::LEFT_CENTER, "Elige una instancia", 12.5, false, SLATE);
                }

                if button(ui, Rect::from_min_size(pos2(modal.right() - 208., modal.bottom() - 45.), vec2(88., 34.)), "Cancelar", false) {
                    close_picker = true;
                }
                let pub_r = Rect::from_min_size(pos2(modal.right() - 110., modal.bottom() - 45.), vec2(90., 34.));
                if let Some(inst) = chosen {
                    if solid_purple_btn(ui, p, pub_r, "pick-inst-pub", "Publicar", 10., 13.) {
                        publish_inst = Some(inst);
                        close_picker = true;
                    }
                } else {
                    outline(p, pub_r, 10., Color32::from_rgb(16, 12, 38), rgba(124, 58, 237, 80));
                    label(p, pub_r.center(), Align2::CENTER_CENTER, "Publicar", 13., true, SLATE);
                }
            });

        if let Some(inst) = publish_inst {
            action.publish = Some((picker.gid.clone(), inst, None));
        }
        if !close_picker {
            self.groups.picker = Some(picker);
        }
        self.dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_cover_cropper(
        &mut self,
        ui: &mut Ui,
        window: &Window,
        bounds: Rect,
        border_phase: f32,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
    ) {
        let Some(mut state) = self.groups.cover_cropper.take() else {
            return;
        };
        let groups_w = (bounds.width() - 20.).clamp(480., 1060.);
        let hero_w = (groups_w - 44.).min(bounds.width() - 60.);
        let hero_h = 236.;
        let modal_w = hero_w + 44.;
        let modal_h = 60. + hero_h + 158.;
        let base_modal = Rect::from_center_size(bounds.center(), vec2(modal_w, modal_h));
        let lower = bounds.min + vec2(6., 6.);
        let upper = (bounds.max - base_modal.size() - vec2(6., 6.)).max(lower);
        let clamped_min = (base_modal.min + state.drag_offset).clamp(lower, upper);
        state.drag_offset = clamped_min - base_modal.min;
        let modal = Rect::from_min_size(clamped_min, base_modal.size());

        let mut close_cropper = false;
        let mut apply_cropper = false;

        egui::Area::new(egui::Id::new("groups-cover-cropper-window"))
            .order(egui::Order::Tooltip)
            .fixed_pos(bounds.min)
            .default_size(bounds.size())
            .movable(false)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(bounds.size());
                let p = &ui.painter().clone();
                p.rect_filled(bounds, 0., Color32::from_black_alpha(175));
                shadow(p, modal, 16., 19);
                dialog_frame(p, modal, 16., SURFACE, 1.8, border_phase);

                let hdr_drag = ui.interact(
                    Rect::from_min_size(modal.min, vec2(modal.width(), 54.)),
                    ui.id().with("gcrop-hdr-drag"),
                    egui::Sense::drag(),
                );
                if hdr_drag.dragged() {
                    state.drag_offset += hdr_drag.drag_delta();
                }

                // Header pill + X
                let pill_r = Rect::from_min_size(pos2(modal.left() + 20., modal.top() + 14.), vec2(174., 30.));
                outline(p, pill_r, 8., rgba(0, 245, 212, 24), Color32::TRANSPARENT);
                ring(p, pill_r, 8., 1.3, |xy| {
                    let k = ((xy.x - pill_r.left() + border_phase * 0.15) / pill_r.width()).fract();
                    mix(CYAN_BTN_DARK, CYAN_BTN_BRIGHT, 1. - (2. * k - 1.).abs())
                });
                label(p, pill_r.center(), Align2::CENTER_CENTER, "PORTADA DEL GRUPO", 12.5, true, CYAN_BTN_BRIGHT);

                if settings_close_btn(ui, Rect::from_min_size(pos2(modal.right() - 48., modal.top() + 12.), vec2(32., 32.))) {
                    close_cropper = true;
                }

                // Cover preview box (exact same dimensions as the final group hero banner)
                let preview = Rect::from_min_size(
                    pos2(modal.left() + 22., modal.top() + 60.),
                    vec2(hero_w, hero_h),
                );
                let active_tex = state
                    .tex
                    .as_ref()
                    .or(own_cover.as_ref())
                    .unwrap_or(default_cover);
                let uv = cover_uv(preview.size(), active_tex.size_vec2(), state.crop);
                photo(
                    p,
                    active_tex.id(),
                    preview,
                    uv,
                    &circular_rounded(p, preview, 16., 16., 16., 16.),
                    Color32::WHITE,
                );
                paint_vfade_rounded(p, preview, 16., rgba(4, 4, 22, 26), rgba(4, 4, 22, 200));

                // Group icon in its actual bottom-left position
                let ico_r = rect(preview.left_bottom(), 22., -88., 72., 72.);
                p.rect_filled(ico_r.expand(3.), 16., SURFACE);
                if let Some(Some(htex)) = self.friend_heads.get(me_lower) {
                    pixel_head(p, htex, ico_r, 14.);
                } else {
                    outline(p, ico_r, 14., FIELD, FIELD_EDGE);
                }

                // Drag to pan + wheel to zoom
                let drag = ui
                    .interact(preview, ui.id().with("gcrop-pan"), egui::Sense::drag())
                    .on_hover_cursor(egui::CursorIcon::Move);
                let d = drag.drag_delta();
                let overflow = preview.size() * ((Vec2::splat(1.) / uv.size()) - Vec2::splat(1.));
                if overflow.x > 0. && d.x != 0. {
                    state.crop.pos_x = (state.crop.pos_x - d.x * 100. / overflow.x).clamp(0., 100.);
                }
                if overflow.y > 0. && d.y != 0. {
                    state.crop.pos_y = (state.crop.pos_y - d.y * 100. / overflow.y).clamp(0., 100.);
                }
                if ui.rect_contains_pointer(preview) {
                    let sy = ui.input(|i| i.smooth_scroll_delta.y);
                    if sy != 0. {
                        state.crop.zoom = (state.crop.zoom * (sy * 0.0016).exp()).clamp(1., 12.);
                    }
                }

                // Hint text
                label(
                    p,
                    pos2(modal.center().x, preview.bottom() + 18.),
                    Align2::CENTER_CENTER,
                    "Haz clic y arrastra para mover la imagen dentro del encuadre",
                    11.5,
                    false,
                    SLATE,
                );

                // Controls bar
                let bar = Rect::from_min_size(pos2(modal.left() + 22., preview.bottom() + 34.), vec2(modal.width() - 44., 46.));
                outline(p, bar, 12., Color32::from_rgb(10, 8, 28), rgba(255, 255, 255, 22));
                label(p, pos2(bar.left() + 18., bar.center().y), Align2::LEFT_CENTER, "Zoom", 12.5, true, Color32::from_rgb(203, 213, 225));

                let rem_r = Rect::from_min_size(pos2(bar.right() - 128., bar.center().y - 15.), vec2(116., 30.));
                if button(ui, rem_r, "Quitar portada", false) {
                    state.tex = None;
                    state.crop = Crop::default();
                }
                let chg_r = Rect::from_min_size(pos2(rem_r.left() - 134., bar.center().y - 15.), vec2(126., 30.));
                if button(ui, chg_r, "Cambiar archivo", false)
                    && let Some(path) = file_dialog_for(window, FileKind::Cover)
                    && let Ok(img) = image::open(&path)
                {
                    let rgba_img = img.to_rgba8();
                    let size = [rgba_img.width() as usize, rgba_img.height() as usize];
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba_img.as_raw());
                    state.tex = Some(ui.ctx().load_texture("gcrop-file", color_img, egui::TextureOptions::LINEAR));
                    state.crop = Crop::default();
                }
                let ctr_r = Rect::from_min_size(pos2(chg_r.left() - 88., bar.center().y - 15.), vec2(80., 30.));
                if button(ui, ctr_r, "Centrar", false) {
                    state.crop = Crop::default();
                }

                let minus_r = Rect::from_min_size(pos2(bar.left() + 68., bar.center().y - 14.), vec2(28., 28.));
                if button(ui, minus_r, "-", false) {
                    state.crop.zoom = (state.crop.zoom - 0.15).clamp(1., 12.);
                }

                let track_w = (ctr_r.left() - 104. - (minus_r.right() + 10.)).max(80.);
                let track_r = Rect::from_min_size(pos2(minus_r.right() + 10., bar.center().y - 2.), vec2(track_w, 4.));
                p.rect_filled(track_r, 2., rgba(255, 255, 255, 36));
                let zt = ((state.crop.zoom - 1.0) / 11.0).clamp(0., 1.);
                let kx = track_r.left() + track_r.width() * zt;
                p.rect_filled(Rect::from_min_max(track_r.min, pos2(kx, track_r.bottom())), 2., Color32::from_rgb(124, 58, 237));
                p.circle_filled(pos2(kx, track_r.center().y), 7., Color32::from_rgb(139, 92, 246));
                let slider_hit = ui.interact(track_r.expand2(vec2(6., 12.)), ui.id().with("gcrop-zoom-slider"), egui::Sense::click_and_drag());
                if (slider_hit.dragged() || slider_hit.clicked())
                    && let Some(ptr) = ui.input(|i| i.pointer.interact_pos())
                {
                    let nt = ((ptr.x - track_r.left()) / track_r.width()).clamp(0., 1.);
                    state.crop.zoom = 1.0 + nt * 11.0;
                }

                let plus_r = Rect::from_min_size(pos2(track_r.right() + 10., bar.center().y - 14.), vec2(28., 28.));
                if button(ui, plus_r, "+", false) {
                    state.crop.zoom = (state.crop.zoom + 0.15).clamp(1., 12.);
                }

                let pct_txt = format!("{}%", (state.crop.zoom * 100.0).round() as i32);
                label(p, pos2(plus_r.right() + 14., bar.center().y), Align2::LEFT_CENTER, &pct_txt, 12.5, true, CYAN_BTN_BRIGHT);

                // Footer
                let foot_y = modal.bottom() - 56.;
                let apply_r = Rect::from_min_size(pos2(modal.right() - 222., foot_y), vec2(200., 40.));
                if solid_purple_btn(ui, p, apply_r, "gcrop-apply", "Guardar y Aplicar Portada", 10., 13.) {
                    apply_cropper = true;
                }
                let cancel_r = Rect::from_min_size(pos2(apply_r.left() - 96., foot_y), vec2(86., 40.));
                let cancel_hit = click(ui, cancel_r, "gcrop-cancel");
                label(
                    p,
                    cancel_r.center(),
                    Align2::CENTER_CENTER,
                    "Cancelar",
                    13.5,
                    true,
                    if cancel_hit.hovered() { Color32::WHITE } else { Color32::from_rgb(158, 177, 207) },
                );
                if cancel_hit.clicked() {
                    close_cropper = true;
                }
            });

        if apply_cropper {
            if let Some(gid) = state.target_gid.clone() {
                if let Some(tex) = state.tex.take() {
                    self.groups.pending_cover = Some((gid, tex, state.crop));
                } else {
                    self.groups.pending_cover = None;
                    self.groups.group_custom_covers.remove(&gid);
                    self.groups.group_custom_crops.remove(&gid);
                }
            } else {
                self.groups.create_cover_tex = state.tex.take();
                self.groups.create_cover_crop = state.crop;
            }
            close_cropper = true;
        }
        if !close_cropper {
            self.groups.cover_cropper = Some(state);
        }
        self.dirty = true;
    }

    fn resolve_group_cover<'a>(
        &'a self,
        g: &Group,
        me_lower: &str,
        small: bool,
        own_cover: &'a Option<egui::TextureHandle>,
        default_cover: &'a egui::TextureHandle,
    ) -> &'a egui::TextureHandle {
        if g.owner == me_lower
            && let Some(cov) = own_cover
        {
            return cov;
        }
        let img_ref = g.cover.as_ref().and_then(|c| {
            if small {
                c.small.as_ref().or(c.large.as_ref())
            } else {
                c.large.as_ref().or(c.small.as_ref())
            }
        });
        if let Some(tex) = self.pack_img_tex(g, img_ref) {
            return tex;
        }
        default_cover
    }

    fn pack_img_tex<'a>(
        &'a self,
        g: &Group,
        r: Option<&GroupImageRef>,
    ) -> Option<&'a egui::TextureHandle> {
        let key = group_image_key(&g.owner, r?.ref_id.as_deref()?)?;
        self.groups.images.get(&key)?.as_ref()
    }

    fn paint_group_fly(
        &mut self,
        p: &Painter,
        area: Rect,
        now: Instant,
        me_lower: &str,
        own_cover: &Option<egui::TextureHandle>,
        default_cover: &egui::TextureHandle,
    ) {
        let Some(fly) = self.groups.fly.clone() else {
            return;
        };
        if fly.finished(now) {
            self.groups.fly = None;
            return;
        }
        let (Some(to_cover), Some(to_head)) = (fly.to_cover, fly.to_head) else {
            return;
        };
        let Some(g) = self.groups.group_by_id(&fly.group_id).cloned() else {
            self.groups.fly = None;
            return;
        };
        let elapsed = fly.elapsed(now);
        let k = crate::titlebar::ease((elapsed / FLY_SECS).clamp(0.0, 1.0), FLY_EASE);
        let fade = if elapsed <= FLY_SECS {
            1.0
        } else {
            1.0 - ((elapsed - FLY_SECS) / FLY_FADE).clamp(0.0, 1.0)
        };
        let lerp_rect = |a: Rect, b: Rect, t: f32| {
            Rect::from_min_max(
                pos2(a.min.x + (b.min.x - a.min.x) * t, a.min.y + (b.min.y - a.min.y) * t),
                pos2(a.max.x + (b.max.x - a.max.x) * t, a.max.y + (b.max.y - a.max.y) * t),
            )
        };
        let cov = lerp_rect(fly.from_cover, to_cover, k);
        let head = lerp_rect(fly.from_head, to_head, k);
        let head_rad = if fly.entering { 11.0 + 3.0 * k } else { 14.0 - 3.0 * k };
        let fp = p.with_clip_rect(area);
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * fade).round() as u8);
        let cov_tex = self.resolve_group_cover(&g, me_lower, !fly.entering, own_cover, default_cover);
        let bot_rad = if fly.entering { 16.0 * k } else { 16.0 * (1.0 - k) };
        if fade > 0.02 {
            shadow(&fp, cov, 16., (14.0 * fade).round() as u8);
            photo(
                &fp,
                cov_tex.id(),
                cov,
                cover_uv(cov.size(), cov_tex.size_vec2(), Default::default()),
                &circular_rounded(&fp, cov, 16., 16., bot_rad, bot_rad),
                tint,
            );
            paint_vfade_rounded(
                &fp,
                cov,
                16.,
                rgba(4, 4, 22, (20.0 * fade).round() as u8),
                rgba(4, 4, 22, (215.0 * fade).round() as u8),
            );
            fp.rect_filled(
                head.expand(3.),
                head_rad + 2.,
                Color32::from_rgba_unmultiplied(4, 4, 22, (255.0 * fade).round() as u8),
            );
            if let Some(Some(htex)) = self.friend_heads.get(&g.owner.to_ascii_lowercase()) {
                super::windows_ui::head(&fp, htex, head, head_rad);
            } else {
                outline(&fp, head, head_rad, FIELD, FIELD_EDGE);
            }
        }
    }
}

fn group_image_key(owner: &str, ref_str: &str) -> Option<String> {
    if let Some(sha) = ref_str.strip_prefix("img:") {
        Some(format!("{}:{sha}", owner.to_ascii_lowercase()))
    } else if ref_str.starts_with("builtin:") {
        Some(ref_str.to_owned())
    } else {
        None
    }
}

fn solid_purple_btn(
    ui: &Ui,
    p: &Painter,
    r: Rect,
    id: impl std::hash::Hash,
    caption: &str,
    radius: f32,
    size: f32,
) -> bool {
    let hit = click(ui, r, id);
    let hot = hit.hovered();
    let rr = if hot { r.translate(vec2(0., -1.)) } else { r };
    p.rect_filled(
        rr.translate(vec2(0., 2.)).expand(1.5),
        radius + 1.5,
        rgba(75, 21, 242, if hot { 105 } else { 72 }),
    );
    p.rect_filled(
        rr,
        radius,
        if hot { Color32::from_rgb(88, 32, 255) } else { Color32::from_rgb(75, 21, 242) },
    );
    label(p, rr.center(), Align2::CENTER_CENTER, caption, size, true, Color32::WHITE);
    hit.clicked()
}

fn gradient_pill_btn(
    ui: &Ui,
    p: &Painter,
    r: Rect,
    id: impl std::hash::Hash,
    caption: &str,
) -> bool {
    let hit = click(ui, r, id);
    let hot = hit.hovered();
    let rr = if hot { r.translate(vec2(0., -1.)) } else { r };
    let rad = rr.height() * 0.5;
    p.rect_filled(
        rr.translate(vec2(0., 2.)).expand(2.),
        rad + 2.,
        rgba(192, 38, 211, if hot { 112 } else { 80 }),
    );
    paint_hgrad_rect(
        p,
        rr,
        rad,
        if hot { Color32::from_rgb(147, 51, 234) } else { Color32::from_rgb(124, 58, 237) },
        Color32::from_rgb(236, 72, 153),
    );
    label(p, rr.center(), Align2::CENTER_CENTER, caption, 13., true, Color32::WHITE);
    hit.clicked()
}

fn lerp_c32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

fn paint_hgrad_rect(p: &Painter, r: Rect, radius: f32, left: Color32, right: Color32) {
    let pts = rounded(r, radius, radius, radius, radius);
    if pts.len() < 3 { return; }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.center(), lerp_c32(left, right, 0.5));
    let w = r.width().max(1.0);
    for &pt in &pts {
        mesh.colored_vertex(pt, lerp_c32(left, right, (pt.x - r.left()) / w));
    }
    let n = pts.len() as u32;
    for i in 0..n { mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n); }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_hgrad_top_rounded(p: &Painter, r: Rect, radius: f32, left: Color32, right: Color32) {
    let pts = rounded(r, radius, radius, 0., 0.);
    if pts.len() < 3 { return; }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.center(), lerp_c32(left, right, 0.5));
    let w = r.width().max(1.0);
    for &pt in &pts {
        mesh.colored_vertex(pt, lerp_c32(left, right, (pt.x - r.left()) / w));
    }
    let n = pts.len() as u32;
    for i in 0..n { mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n); }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_vfade_rect(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// The Groups window draws its panels, fields and cards without borders: only the fill.
fn outline(p: &Painter, rect: Rect, radius: f32, fill: Color32, _border: Color32) {
    p.rect_filled(rect, radius, fill);
}

/// A vertical gradient in a rounded rectangle, with a one-pixel feathered edge (a plain mesh
/// fan left saw-toothed corners).
fn paint_vfade_rounded(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let pts = circular_rounded(p, r, radius, radius, radius, radius);
    if pts.len() < 3 { return; }
    let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
    let feather = 1.0 / (p.ctx().pixels_per_point() * scale).max(0.5);
    let h = r.height().max(1.0);
    let c = r.center();
    let col = |pt: Pos2| lerp_c32(top, bottom, ((pt.y - r.top()) / h).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, lerp_c32(top, bottom, 0.5));
    for &pt in &pts {
        let d = pt - c;
        let n = if d.length_sq() > 1e-6 { d.normalized() } else { vec2(0., 0.) };
        let inner = pt - n * feather * 0.5;
        mesh.colored_vertex(inner, col(inner));
        mesh.colored_vertex(pt + n * feather * 0.5, Color32::TRANSPARENT);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (1 + i * 2, 1 + j * 2);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_lock_glyph(p: &Painter, c: Pos2, col: Color32) {
    let body = Rect::from_center_size(c + vec2(0., 3.), vec2(11., 8.));
    p.rect_stroke(body, 2., Stroke::new(1.5, col), egui::StrokeKind::Middle);
    let mut arch = Vec::with_capacity(9);
    for i in 0..=8 {
        let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 8.0);
        arch.push(pos2(c.x + a.cos() * 3.5, c.y - 1. + a.sin() * 3.8));
    }
    p.add(egui::Shape::line(arch, Stroke::new(1.5, col)));
}

fn paint_verified_badge(p: &Painter, center: Pos2, radius: f32) {
    p.circle_filled(center, radius, Color32::from_rgb(139, 92, 246));
    p.circle_stroke(center, radius, Stroke::new(1., Color32::from_rgb(34, 211, 238)));
    p.line_segment(
        [center + vec2(-radius * 0.42, 0.0), center + vec2(-radius * 0.08, radius * 0.36)],
        Stroke::new(1.4, Color32::WHITE),
    );
    p.line_segment(
        [center + vec2(-radius * 0.08, radius * 0.36), center + vec2(radius * 0.46, -radius * 0.36)],
        Stroke::new(1.4, Color32::WHITE),
    );
}

fn paint_cube_glyph(p: &Painter, center: Pos2, r: f32, col: Color32) {
    let pts = [
        center + vec2(0., -r),
        center + vec2(r * 0.86, -r * 0.5),
        center + vec2(r * 0.86, r * 0.5),
        center + vec2(0., r),
        center + vec2(-r * 0.86, r * 0.5),
        center + vec2(-r * 0.86, -r * 0.5),
        center + vec2(0., -r),
    ];
    p.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.3, col)));
    p.line_segment([center, center + vec2(0., r)], Stroke::new(1.3, col));
    p.line_segment([center, center + vec2(-r * 0.86, -r * 0.5)], Stroke::new(1.3, col));
    p.line_segment([center, center + vec2(r * 0.86, -r * 0.5)], Stroke::new(1.3, col));
}

#[allow(clippy::too_many_arguments)]
fn paint_edit_art_overlay(
    ui: &Ui,
    p: &Painter,
    _art: &Art,
    r: Rect,
    radius: f32,
    id: impl std::hash::Hash,
    _hover_text: &str,
    icon_size: f32,
    reduced: bool,
) -> egui::Response {
    let hit = click(ui, r, id);
    let t = if reduced {
        f32::from(hit.hovered())
    } else {
        ui.ctx()
            .animate_bool_with_time(hit.id.with("blur-pen"), hit.hovered(), 0.16)
    };
    if t > 0.01 {
        p.rect_filled(r, radius, Color32::from_black_alpha((105.0 * t).round() as u8));
        pencil_icon(
            p,
            r.center(),
            icon_size,
            Color32::WHITE.gamma_multiply(t),
        );
    }
    hit
}

fn pencil_icon(p: &Painter, c: Pos2, size: f32, col: Color32) {
    let s = size / 24.0;
    let st = Stroke::new((1.9 * s).max(1.4), col);
    let pt = |x: f32, y: f32| pos2(c.x + (x - 12.0) * s, c.y + (y - 12.0) * s);
    // Diagonal pencil body + tip (matches Lucide pencil SVG)
    let body = vec![
        pt(17.0, 3.0),
        pt(21.0, 7.0),
        pt(7.5, 20.5),
        pt(3.0, 21.0),
        pt(3.5, 16.5),
        pt(17.0, 3.0),
    ];
    p.add(egui::Shape::line(body, st));
    p.line_segment([pt(14.5, 5.5), pt(18.5, 9.5)], st);
}

fn reload_icon(p: &Painter, c: Pos2, col: Color32) {
    let r = 5.6_f32;
    let st = Stroke::new(2.3, col);
    for offset in [0.0_f32, std::f32::consts::PI] {
        let start = offset - 2.72;
        let end = offset - 0.18;
        let mut pts = Vec::with_capacity(17);
        for i in 0..=16 {
            let a = start + (end - start) * (i as f32 / 16.0);
            pts.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
        }
        p.add(egui::Shape::line(pts, st));
        let a_base = end - 0.06;
        let a_tip = offset + 0.24;
        let tip = pos2(c.x + a_tip.cos() * r, c.y + a_tip.sin() * r);
        let base_dir = vec2(a_base.cos(), a_base.sin());
        let inner = c + base_dir * (r - 2.9);
        let outer = c + base_dir * (r + 2.9);
        p.add(egui::Shape::convex_polygon(vec![outer, tip, inner], col, Stroke::NONE));
    }
}
