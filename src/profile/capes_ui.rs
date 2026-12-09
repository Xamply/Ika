use super::*;
use crate::profile::capes::{CapeStore, OFFICIAL_CAPES, cape_face_preview};
use std::collections::HashMap;

const SHELL: Color32 = Color32::from_rgb(4, 4, 22);
const CARD: Color32 = Color32::from_rgb(13, 12, 34);
const GLOW: Color32 = Color32::from_rgb(0, 245, 212);
const SLATE: Color32 = Color32::from_rgb(148, 163, 184);

#[derive(Default)]
pub(in crate::profile) struct CapesState {
    pub search: String,
    pub filter: usize, // 0: Todas, 1: Oficiales, 2: Personalizadas
    pub thumbs: HashMap<String, TextureHandle>,
    pub active_rgba: Option<(String, image::RgbaImage)>,
}

impl CapesState {
    pub fn active_cape_image(&mut self, store: &CapeStore, username: &str) -> Option<&image::RgbaImage> {
        let Some(sel) = store.selected_id(username) else {
            self.active_rgba = None;
            return None;
        };
        let key = format!("{}:{}", username.to_ascii_lowercase(), sel);
        if self.active_rgba.as_ref().is_some_and(|(k, _)| k == &key) {
            return self.active_rgba.as_ref().map(|(_, img)| img);
        }
        let decoded = store.decode_active(username);
        self.active_rgba = decoded.map(|img| (key, img));
        self.active_rgba.as_ref().map(|(_, img)| img)
    }

    pub fn invalidate(&mut self) {
        self.active_rgba = None;
    }

    fn thumb(&mut self, ctx: &egui::Context, key: &str, png: &[u8]) -> Option<egui::TextureId> {
        if let Some(handle) = self.thumbs.get(key) {
            return Some(handle.id());
        }
        let img = cape_face_preview(png)?;
        let handle = crate::profile::load_image(
            ctx,
            &format!("cape-thumb-{key}"),
            &img,
            egui::TextureOptions::NEAREST,
        );
        let id = handle.id();
        self.thumbs.insert(key.to_owned(), handle);
        Some(id)
    }
}

#[derive(Default)]
pub(in crate::profile) struct CapesActions {
    pub close: bool,
    pub back_to_profile: bool,
    pub select: Option<Option<String>>,
    pub upload: bool,
    pub delete_custom: Option<String>,
}

enum CapeEntry<'a> {
    Official {
        sel_id: String,
        name: &'a str,
        tag: &'a str,
        png: &'a [u8],
    },
    Custom {
        id: &'a str,
        sel_id: String,
        name: &'a str,
        data_url: &'a str,
    },
}

pub(in crate::profile) fn capes_window_rect(bounds: Rect) -> Rect {
    Rect::from_center_size(
        bounds.center() - vec2(0., 22.),
        vec2(
            (bounds.width() - 28.).clamp(360., 920.),
            (bounds.height() - 140.).clamp(300., 560.),
        ),
    )
}

impl Profile {
    pub(in crate::profile) fn paint_capes_window(
        &mut self,
        ctx: &egui::Context,
        ui: &Ui,
        window: &Window,
        border_phase: f32,
        backdrop: f32,
    ) -> CapesActions {
        let bounds = ui.max_rect();
        let area = capes_window_rect(bounds);
        self.dialog.surface = Some(area);
        paint_modal_backdrop(ui, window, backdrop, 199.);

        let mut action = CapesActions::default();
        if ui.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer.interact_pos().is_some_and(|p| !area.contains(p))
        }) {
            action.close = true;
        }

        let art = self.art.clone().unwrap();
        let active_user = self.data.active.clone();
        let user_key = active_user.to_ascii_lowercase();
        let selected_id = self.capes.selected_id(&active_user).map(str::to_owned);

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

                // Header
                pill(p, rect(origin, 18., 15., 112., 34.), "CAPAS", false);
                if settings_close_btn(ui, rect(origin, w - 50., 13., 32., 32.)) {
                    action.close = true;
                }

                let divider_y = origin.y + 60.;

                // Left column: 3D Skin + Cape Preview
                let footer_line_y = origin.y + h - 58.;
                let body_bot = footer_line_y - 8.;
                let left_w = (w * 0.28).clamp(210., 265.);
                let left_r = Rect::from_min_max(
                    pos2(origin.x + 18., divider_y + 12.),
                    pos2(origin.x + 18. + left_w, body_bot),
                );
                borderless(p, left_r, 12., CARD, rgba(168, 85, 247, 55));

                let preview_r = Rect::from_min_max(left_r.min + vec2(4., 4.), pos2(left_r.right() - 4., left_r.bottom() - 56.));
                let pivot = pos2(preview_r.center().x, preview_r.top() + preview_r.height() * 0.30);
                self.rotation.set_head_pivot(pivot);
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    self.rotation.aim_head(pos, Self::model_frame_interval(window), Instant::now());
                    if preview_r.contains(pos) {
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
                            self.rotation.zoom_by(
                                wheel,
                                Self::model_frame_interval(window),
                                self.reduced_motion,
                                Instant::now(),
                            );
                        }
                    }
                }
                let drag = ui.interact(preview_r, ui.id().with("capes-model-drag"), Sense::drag());
                if drag.dragged() {
                    if !self.rotation.dragging()
                        && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                    {
                        self.start_model_drag(window, pos, drag.drag_delta());
                    }
                } else {
                    self.rotation.end();
                }

                if let Some(tex) = &self.model {
                    let side = preview_r.width().min(preview_r.height()) * 1.15;
                    let box_ = Rect::from_center_size(preview_r.center(), Vec2::splat(side));
                    p.with_clip_rect(preview_r).image(tex.id(), box_, FULL_UV, Color32::WHITE);
                }

                let active_title = selected_id.as_deref().map_or_else(
                    || t("Sin capa equipada").into_owned(),
                    |sel| {
                        if let Some(id) = sel.strip_prefix("official:") {
                            OFFICIAL_CAPES
                                .iter()
                                .find(|c| c.id == id)
                                .map_or("Capa", |c| c.name)
                                .to_owned()
                        } else if let Some(id) = sel.strip_prefix("custom:") {
                            self.capes
                                .custom
                                .get(&user_key)
                                .and_then(|l| l.iter().find(|c| c.id == id))
                                .map_or("Personalizada", |c| c.name.as_str())
                                .to_owned()
                        } else {
                            "Capa".to_owned()
                        }
                    },
                );
                label(
                    p,
                    pos2(left_r.center().x, left_r.bottom() - 34.),
                    Align2::CENTER_CENTER,
                    &active_title,
                    13.,
                    true,
                    if selected_id.is_some() { GLOW } else { SLATE },
                );
                label(
                    p,
                    pos2(left_r.center().x, left_r.bottom() - 16.),
                    Align2::CENTER_CENTER,
                    &t("Arrastra para rotar 360°"),
                    10.5,
                    false,
                    SLATE,
                );

                // Right column: Search + Filters + Cape Grid
                let right_r = Rect::from_min_max(
                    pos2(left_r.right() + 14., left_r.top()),
                    pos2(origin.x + w - 18., body_bot),
                );

                let search_w = (right_r.width() - 252.).max(140.);
                let search_r = Rect::from_min_size(right_r.min, vec2(search_w, 32.));
                borderless(p, search_r, 8., FIELD, FIELD_EDGE);
                crate::search_icon::draw(p, pos2(search_r.left() + 16., search_r.center().y), 14., GLOW);
                let search_edit = edit(
                    ui,
                    rect(search_r.min, 32., 4., search_w - 40., 24.),
                    "capes-search-query",
                    &mut self.capes_state.search,
                    &t("Buscar capa..."),
                    48,
                    Align::Min,
                );
                if search_edit.changed() {
                    self.dirty = true;
                }

                let mut fx = search_r.right() + 10.;
                for (idx, title) in [(0, "Todas"), (1, "Oficiales"), (2, "Mías")] {
                    let bw = if idx == 1 { 78. } else { 64. };
                    let br = Rect::from_min_size(pos2(fx, right_r.top() + 2.), vec2(bw, 28.));
                    let active = self.capes_state.filter == idx;
                    let r = click(ui, br, ("capes-filter", idx));
                    borderless(
                        p,
                        br,
                        14.,
                        if active { GLOW } else if r.hovered() { rgba(168, 85, 247, 50) } else { FIELD },
                        if active { GLOW } else { FIELD_EDGE },
                    );
                    label(
                        p,
                        br.center(),
                        Align2::CENTER_CENTER,
                        &t(title),
                        11.,
                        true,
                        if active { SHELL } else { INK },
                    );
                    if r.clicked() {
                        self.capes_state.filter = idx;
                        self.dirty = true;
                    }
                    fx += bw + 6.;
                }

                let grid_area = Rect::from_min_max(
                    pos2(right_r.left(), right_r.top() + 42.),
                    right_r.max,
                );

                let q = self.capes_state.search.trim().to_ascii_lowercase();
                let mut entries: Vec<CapeEntry<'_>> = Vec::new();
                if self.capes_state.filter != 1
                    && let Some(list) = self.capes.custom.get(&user_key)
                {
                    for c in list {
                        if q.is_empty() || c.name.to_ascii_lowercase().contains(&q) {
                            entries.push(CapeEntry::Custom {
                                id: &c.id,
                                sel_id: format!("custom:{}", c.id),
                                name: &c.name,
                                data_url: &c.data_url,
                            });
                        }
                    }
                }
                if self.capes_state.filter != 2 {
                    for c in OFFICIAL_CAPES {
                        if q.is_empty()
                            || c.name.to_ascii_lowercase().contains(&q)
                            || c.category.to_ascii_lowercase().contains(&q)
                        {
                            entries.push(CapeEntry::Official {
                                sel_id: format!("official:{}", c.id),
                                name: c.name,
                                tag: c.category,
                                png: c.png,
                            });
                        }
                    }
                }

                inside(ui, grid_area, "capes-grid-scroll", |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("capes-scroll-area")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let avail = ui.available_width().max(120.);
                            let cols = ((avail + 8.) / 114.).floor().max(2.) as usize;
                            let gap = 8.;
                            let card_w = (avail - gap * (cols as f32 - 1.)) / cols as f32;
                            let card_h = 136.;

                            if entries.is_empty() {
                                let empty_r = ui.allocate_space(vec2(avail, 80.)).1;
                                label(
                                    ui.painter(),
                                    empty_r.center(),
                                    Align2::CENTER_CENTER,
                                    &t("No se encontraron capas"),
                                    13.,
                                    false,
                                    SLATE,
                                );
                                return;
                            }

                            for row in entries.chunks(cols) {
                                let row_r = ui.allocate_space(vec2(avail, card_h)).1;
                                for (col_i, entry) in row.iter().enumerate() {
                                    let card_r = Rect::from_min_size(
                                        pos2(row_r.left() + col_i as f32 * (card_w + gap), row_r.top()),
                                        vec2(card_w, card_h),
                                    );
                                    let (sel_id, name, tag, custom_id, thumb_id) = match entry {
                                        CapeEntry::Official { sel_id, name, tag, png } => {
                                            let tid = self.capes_state.thumb(ctx, sel_id, png);
                                            (sel_id.as_str(), *name, *tag, None, tid)
                                        }
                                        CapeEntry::Custom { id, sel_id, name, data_url } => {
                                            let bytes = storage::data_url(data_url, 512 * 1024);
                                            let tid = bytes.as_deref().and_then(|b| self.capes_state.thumb(ctx, sel_id, b));
                                            (sel_id.as_str(), *name, "Custom", Some(*id), tid)
                                        }
                                    };
                                    let equipped = selected_id.as_deref() == Some(sel_id);
                                    let hit = click(ui, card_r, ("cape-card", sel_id));
                                    let cp = ui.painter();
                                    borderless(
                                        cp,
                                        card_r,
                                        10.,
                                        if equipped {
                                            rgba(0, 245, 212, 24)
                                        } else if hit.hovered() {
                                            rgba(168, 85, 247, 36)
                                        } else {
                                            CARD
                                        },
                                        if equipped {
                                            GLOW
                                        } else if hit.hovered() {
                                            Color32::from_rgb(168, 85, 247)
                                        } else {
                                            rgba(168, 85, 247, 45)
                                        },
                                    );
                                    if let Some(tid) = thumb_id {
                                        let preview = Rect::from_center_size(
                                            pos2(card_r.center().x, card_r.top() + 50.),
                                            vec2(48., 76.8),
                                        );
                                        cp.image(tid, preview, FULL_UV, Color32::WHITE);
                                    }
                                    if let Some(cid) = custom_id {
                                        let del_r = rect(card_r.right_top(), -24., 5., 19., 19.);
                                        let del_hit = click(ui, del_r, ("delete-cape", cid))
                                            ;
                                        icon(
                                            cp,
                                            &art,
                                            10,
                                            del_r.center(),
                                            11.,
                                            if del_hit.hovered() {
                                                Color32::LIGHT_RED
                                            } else {
                                                Color32::from_rgb(239, 68, 68)
                                            },
                                        );
                                        if del_hit.clicked() {
                                            action.delete_custom = Some(cid.to_owned());
                                        }
                                    }
                                    let name_p = cp.with_clip_rect(card_r.shrink2(vec2(6., 0.)));
                                    label(
                                        &name_p,
                                        pos2(card_r.center().x, card_r.bottom() - 28.),
                                        Align2::CENTER_CENTER,
                                        name,
                                        11.5,
                                        true,
                                        if equipped { GLOW } else { INK },
                                    );
                                    label(
                                        cp,
                                        pos2(card_r.center().x, card_r.bottom() - 13.),
                                        Align2::CENTER_CENTER,
                                        tag,
                                        9.5,
                                        false,
                                        SLATE,
                                    );
                                    if hit.clicked() {
                                        action.select = Some(Some(sel_id.to_owned()));
                                    }
                                }
                                ui.add_space(4.);
                            }
                        });
                });

                // Footer bar
                let footer_btn_y = h - 48.;
                label(
                    p,
                    pos2(origin.x + 18., origin.y + footer_btn_y + 17.),
                    Align2::LEFT_CENTER,
                    &t("Formato compatible: PNG 64×32"),
                    10.5,
                    false,
                    SLATE,
                );
                if selected_id.is_some()
                    && button(ui, rect(origin, w - 300., footer_btn_y, 116., 34.), "Quitar capa", false)
                {
                    action.select = Some(None);
                }
                if button(ui, rect(origin, w - 174., footer_btn_y, 156., 34.), "Subir capa (.png)", true) {
                    action.upload = true;
                }
            });

        action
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
