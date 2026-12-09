use super::*;

const SHELL: Color32 = Color32::from_rgb(4, 4, 22);
const EDGE: Color32 = Color32::from_rgb(64, 41, 94);
const GLOW: Color32 = Color32::from_rgb(0, 245, 212);
const SLATE: Color32 = Color32::from_rgb(148, 163, 184);

fn paint_pill(p: &Painter, rect: Rect, radius: f32, fill: Color32, border: Color32) {
    p.rect_filled(rect, radius, fill);
    let inner_r = (radius - 0.5).max(0.0);
    let pts = circular_rounded(p, rect.shrink(0.5), inner_r, inner_r, inner_r, inner_r);
    p.add(egui::Shape::closed_line(pts, Stroke::new(1., border)));
}

pub(in crate::profile) fn mode_pill_span(slim: bool) -> [f32; 2] {
    if slim { [0.5, 0.5] } else { [0.0, 0.5] }
}

fn paint_icon_label(
    p: &Painter,
    rect: Rect,
    caption: &str,
    size: f32,
    color: Color32,
    icon_w: f32,
    gap: f32,
    draw_icon: impl FnOnce(&Painter, Pos2, Color32),
) {
    let galley = p.layout_no_wrap(caption.to_owned(), font(size, true), color);
    let cap_bounds = p.layout_no_wrap("H".into(), font(size, true), color).mesh_bounds;
    let text_w = galley.mesh_bounds.width().max(0.);
    let total_w = icon_w + gap + text_w;
    let start_x = rect.center().x - total_w * 0.5;
    let cy = rect.center().y;
    draw_icon(p, pos2((start_x + icon_w * 0.5).floor() + 0.5, cy.round()), color);
    let text_x = start_x + icon_w + gap - galley.mesh_bounds.left();
    let text_y = cy - cap_bounds.center().y;
    p.galley(pos2(text_x, text_y), galley, color);
}

fn paint_mc_cape_icon(p: &Painter, c: Pos2, col: Color32) {
    // Crisp pixel-locked 13x16 Minecraft cape rectangle with symmetric Creeper face inside.
    let cx = c.x.floor() + 0.5;
    let cy = c.y.round();
    let body = Rect::from_min_max(pos2(cx - 6.5, cy - 8.0), pos2(cx + 6.5, cy + 8.0));
    p.rect_filled(body, 1.5, col);
    let cut = Color32::from_rgb(8, 6, 26);
    // Creeper eyes (symmetric 3x3)
    p.rect_filled(Rect::from_min_max(pos2(cx - 4.5, cy - 5.0), pos2(cx - 1.5, cy - 2.0)), 0.0, cut);
    p.rect_filled(Rect::from_min_max(pos2(cx + 1.5, cy - 5.0), pos2(cx + 4.5, cy - 2.0)), 0.0, cut);
    // Creeper nose/mouth bridge + downward fangs
    p.rect_filled(Rect::from_min_max(pos2(cx - 1.5, cy - 2.0), pos2(cx + 1.5, cy + 1.0)), 0.0, cut);
    p.rect_filled(Rect::from_min_max(pos2(cx - 3.5, cy), pos2(cx + 3.5, cy + 2.0)), 0.0, cut);
    p.rect_filled(Rect::from_min_max(pos2(cx - 3.5, cy + 2.0), pos2(cx - 1.5, cy + 5.0)), 0.0, cut);
    p.rect_filled(Rect::from_min_max(pos2(cx + 1.5, cy + 2.0), pos2(cx + 3.5, cy + 5.0)), 0.0, cut);
}

fn paint_mc_body_icon(p: &Painter, c: Pos2, col: Color32, slim: bool) {
    // Integer-snapped, 100% symmetric Minecraft silhouette (2px arms for Steve, 1px slim for Alex).
    // Align center cx to x.floor() + 0.5 so odd 7px torso/head and 1px gaps land on exact integer pixels.
    let cx = c.x.floor() + 0.5;
    let cy = c.y.round();
    // Head: 7x5 at top
    p.rect_filled(
        Rect::from_min_max(pos2(cx - 3.5, cy - 8.0), pos2(cx + 3.5, cy - 3.0)),
        0.0,
        col,
    );
    // Torso: 7x6 middle
    p.rect_filled(
        Rect::from_min_max(pos2(cx - 3.5, cy - 3.0), pos2(cx + 3.5, cy + 3.0)),
        0.0,
        col,
    );
    // Arms flanking torso cleanly with 1px gap: Steve 2px wide, Alex 1px slim.
    let arm_w = if slim { 1.0 } else { 2.0 };
    p.rect_filled(
        Rect::from_min_max(pos2(cx - 4.5 - arm_w, cy - 3.0), pos2(cx - 4.5, cy + 2.0)),
        0.0,
        col,
    );
    p.rect_filled(
        Rect::from_min_max(pos2(cx + 4.5, cy - 3.0), pos2(cx + 4.5 + arm_w, cy + 2.0)),
        0.0,
        col,
    );
    // Legs: symmetric 3px each with clean 1px center gap
    p.rect_filled(
        Rect::from_min_max(pos2(cx - 3.5, cy + 3.0), pos2(cx - 0.5, cy + 8.0)),
        0.0,
        col,
    );
    p.rect_filled(
        Rect::from_min_max(pos2(cx + 0.5, cy + 3.0), pos2(cx + 3.5, cy + 8.0)),
        0.0,
        col,
    );
}

fn paint_pencil_icon(p: &Painter, c: Pos2, col: Color32) {
    // Larger crisp 45° editor pencil
    let cx = c.x.round();
    let cy = c.y.round();
    let tip = pos2(cx - 6.0, cy + 6.0);
    let nib_base = pos2(cx - 3.2, cy + 3.2);
    let tail = pos2(cx + 5.6, cy - 5.6);
    p.line_segment([nib_base, tail], Stroke::new(3.6, col));
    p.line_segment([tip, nib_base], Stroke::new(1.8, col));
    p.line_segment(
        [pos2(cx + 2.6, cy - 5.2), pos2(cx + 5.2, cy - 2.6)],
        Stroke::new(1.5, Color32::from_rgba_unmultiplied(SHELL.r(), SHELL.g(), SHELL.b(), 200)),
    );
}

#[derive(Default)]
pub(in crate::profile) struct SkinMenuActions {
    pub close: bool,
    pub dragging: bool,
    pub slide: i32,
    pub slim: Option<bool>,
    pub capes: bool,
    pub edit: bool,
    pub upload: bool,
    pub save_upload: bool,
    pub select: Option<String>,
    pub add_account: bool,
    pub sign_out: bool,
    pub delete_skin: bool,
}

impl Profile {
    pub(in crate::profile) fn skin_menu_rect(&self, bounds: Rect, window: &Window) -> (Rect, f32) {
        let ([x, y, _, _], s) = crate::dock::profile_rect(window);
        let width = (275.5 * s).min(bounds.width() - 16.).max(1.);
        let rows = self.data.accounts.len();
        let list_height = if rows == 0 {
            26.
        } else {
            (rows as f32 * 46. - 2.).min(220.)
        };
        let desired = 382.
            + list_height
            + 59.
            + if self.has_account() { 42. } else { 0. }
            + if self.dialog.account_add { 42. } else { 0. }
            + if self.profile_error.is_some() {
                36.
            } else {
                0.
            };
        let bottom = (y - 8.).clamp(bounds.top() + 1., bounds.bottom());
        let height = desired.min((bottom - bounds.top() - 12.).max(1.));
        let area = Rect::from_min_size(
            pos2(
                x.max(16.)
                    .min((bounds.right() - width - 8.).max(bounds.left())),
                bottom - height,
            ),
            vec2(width, height),
        );
        (area, list_height)
    }

    pub(in crate::profile) fn paint_skin_menu(
        &mut self,
        ctx: &egui::Context,
        ui: &Ui,
        window: &Window,
        border_phase: f32,
        elapsed: Duration,
    ) -> SkinMenuActions {
        let rows = self.data.accounts.len();
        let (area, list_height) = self.skin_menu_rect(ui.max_rect(), window);
        let mut action = SkinMenuActions::default();
        if ui.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer.interact_pos().is_some_and(|p| !area.contains(p))
        }) {
            action.close = true;
            return action;
        }
        egui::Area::new(egui::Id::new("ika-skin-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(area.min)
            .default_size(area.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(area.size());
                shadow(ui.painter(), area, 14., 19);
                dialog_frame(ui.painter(), area, 14., SHELL, 1.8, border_phase);
                let body = area.shrink(9.);
                let generation = self.dialog.generation;
                inside(ui, body, "skin-menu-body", |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("skin-menu-scroll", generation))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(4., 5.);
                            let card = ui.allocate_space(vec2(ui.available_width(), 339.)).1;
                            self.skin_card(ui, card, &mut action, window, elapsed);
                            let header = ui.allocate_space(vec2(ui.available_width(), 24.)).1;
                            label(
                                ui.painter(),
                                header.left_center() + vec2(10., 0.),
                                Align2::LEFT_CENTER,
                                "CUENTAS DE USUARIO",
                                10.5,
                                true,
                                GLOW,
                            );
                            let list = ui.allocate_space(vec2(ui.available_width(), list_height)).1;
                            if rows == 0 {
                                label(
                                    ui.painter(),
                                    list.left_center() + vec2(10., 0.),
                                    Align2::LEFT_CENTER,
                                    if !self.loaded {
                                        "Cargando cuentas…"
                                    } else if self.data.origin_found {
                                        "No hay cuentas guardadas"
                                    } else {
                                        "No se encontraron cuentas guardadas"
                                    },
                                    11.5,
                                    false,
                                    SLATE,
                                );
                            } else {
                                // The allocated list already reserves its full height in the menu.
                                let mut list_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .id_salt("skin-menu-accounts")
                                        .max_rect(list)
                                        .layout(egui::Layout::top_down(Align::Min)),
                                );
                                list_ui.set_clip_rect(ui.clip_rect().intersect(list));
                                egui::ScrollArea::vertical()
                                    .max_height(list.height())
                                    .auto_shrink([false, false])
                                    .show(&mut list_ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.;
                                        for account in &self.data.accounts {
                                            let active = account.username == self.data.active;
                                            let row = ui
                                                .allocate_space(vec2(ui.available_width(), 44.))
                                                .1;
                                            let hit = click(
                                                ui,
                                                row,
                                                ("skin-menu-account", &account.username),
                                            );
                                            if active {
                                                outline(
                                                    ui.painter(),
                                                    row,
                                                    8.,
                                                    rgba(0, 245, 212, 30),
                                                    rgba(0, 245, 212, 89),
                                                );
                                            } else if hit.hovered() {
                                                outline(
                                                    ui.painter(),
                                                    row,
                                                    8.,
                                                    rgba(168, 85, 247, 38),
                                                    rgba(168, 85, 247, 76),
                                                );
                                            }
                                            let icon_area = rect(row.min, 11., 9., 26., 26.);
                                            if let Some(t) =
                                                active.then_some(self.avatar.as_ref()).flatten()
                                            {
                                                let draw = if self.avatar_is_skin { pixel_head } else { head };
                                                draw(ui.painter(), t, icon_area, 4.);
                                            } else {
                                                ui.painter().rect_filled(icon_area, 4., FIELD);
                                                icon(
                                                    ui.painter(),
                                                    self.art.as_ref().unwrap(),
                                                    8,
                                                    icon_area.center(),
                                                    17.,
                                                    SLATE,
                                                );
                                            }
                                            let p = ui.painter_at(row.shrink2(vec2(8., 0.)));
                                            label(
                                                &p,
                                                row.min + vec2(47., 15.),
                                                Align2::LEFT_CENTER,
                                                account.label(),
                                                12.5,
                                                true,
                                                INK,
                                            );
                                            label(
                                                &p,
                                                row.min + vec2(47., 29.),
                                                Align2::LEFT_CENTER,
                                                &format!(
                                                    "@{}",
                                                    account.username.to_ascii_lowercase()
                                                ),
                                                10.5,
                                                false,
                                                SLATE,
                                            );
                                            if hit.clicked() {
                                                action.select = Some(account.username.clone());
                                                action.close = true;
                                            }
                                        }
                                    });
                            }
                            ui.add_space(4.);
                            let divider = ui.allocate_space(vec2(ui.available_width(), 1.)).1;
                            ui.painter().hline(
                                divider.x_range(),
                                divider.center().y,
                                Stroke::new(1., rgba(255, 255, 255, 20)),
                            );
                            ui.add_space(4.);
                            let add = ui.allocate_space(vec2(ui.available_width(), 34.)).1;
                            if menu_link(ui, add, "Agregar otra cuenta", false) {
                                self.dialog.account_add = !self.dialog.account_add;
                                if self.dialog.account_add {
                                    self.dialog.focus_new_account = true;
                                }
                                self.dirty = true;
                            }
                            if self.dialog.account_add {
                                let field = ui.allocate_space(vec2(ui.available_width(), 33.)).1;
                                let input = rect(field.min, 0., 0., field.width() - 76., 32.);
                                skin_input_frame(ui, input, FIELD_EDGE);
                                let edit = edit_field_in(
                                    ui,
                                    input,
                                    "skin-menu-new-account",
                                    &mut self.new_account,
                                    "Nombre de Minecraft",
                                    16,
                                );
                                if self.dialog.focus_new_account {
                                    edit.request_focus();
                                    edit.scroll_to_me(None);
                                    self.dialog.focus_new_account = false;
                                    self.dirty = true;
                                }
                                action.add_account |= button(
                                    ui,
                                    rect(field.right_top(), -72., 0., 72., 32.),
                                    "Agregar",
                                    true,
                                ) || (edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            }
                            if self.has_account() {
                                let sign_out = ui.allocate_space(vec2(ui.available_width(), 34.)).1;
                                action.sign_out = menu_link(ui, sign_out, "Cerrar sesión", true);
                                action.close |= action.sign_out;
                            }
                            if let Some(e) =
                                self.profile_error.as_ref().or(self.data.error.as_ref())
                            {
                                ui.label(text(e, 12., false, Color32::LIGHT_RED));
                            }
                        });
                });
            });
        action
    }

    fn skin_card(
        &mut self,
        ui: &mut Ui,
        card: Rect,
        action: &mut SkinMenuActions,
        window: &Window,
        elapsed: Duration,
    ) {
        let w = card.width() - 2.;
        let inside = card.min + vec2(1., 1.);
        let view = rect(inside, 0., 27., w, 195.);
        let stage = Rect::from_min_max(inside, view.max);
        self.profile_stage_rect = Some(stage);
        let pivot = pos2(view.center().x, view.top() + view.height() * 0.28);
        self.rotation.set_head_pivot(pivot);
        if let Some(position) = ui.input(|i| i.pointer.latest_pos()) {
            let over_stage = stage.contains(position);
            if over_stage {
                self.profile_head_armed = true;
            }
            if self.profile_head_armed {
                self.rotation
                    .aim_head(position, Self::model_frame_interval(window), Instant::now());
            }
            if over_stage {
                let wheel = ui.input(|i| {
                    i.events
                        .iter()
                        .map(|event| match event {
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
        let drag = ui.interact(view, ui.id().with("skin-model-drag"), Sense::drag());
        action.dragging = drag.dragged();
        if action.dragging {
            if !self.rotation.dragging()
                && let Some(position) = ui.input(|i| i.pointer.latest_pos())
            {
                self.start_model_drag(window, position, drag.drag_delta());
            }
        } else {
            self.rotation.end();
        }
        let art = self.art.as_ref().unwrap();
        let p = &ui.painter().clone();
        p.rect_filled(card, 10., SHELL);
        let header = rect(inside, 0., 0., w, 27.);
        let name = &self.data.active;
        let list = self
            .data
            .wardrobe
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let custom = list.iter().position(|skin| skin.id == self.preview_skin.id);
        let empty = self.preview_empty;
        let index = if empty {
            list.len() + 2
        } else {
            custom.map_or(1, |i| i + 2)
        };
        preview_gradient(p, stage);
        if let Some(tex) = &self.model {
            let side = view.width().min(189.) * model::PREVIEW_BOX_SCALE;
            let box_ = Rect::from_center_size(view.center(), Vec2::splat(side));
            p.with_clip_rect(stage).image(tex.id(), box_, FULL_UV, Color32::WHITE);
        }
        let pos = Rect::from_center_size(header.center(), vec2(37., 16.));
        outline(p, pos, 4., SHELL, Color32::from_rgb(84, 48, 124));
        label(
            p,
            pos.center(),
            Align2::CENTER_CENTER,
            &format!("{index} / {}", list.len() + 2),
            9.5,
            true,
            Color32::WHITE,
        );
        for (dir, cx, label) in [
            (-1., view.left() + 22., "Skin anterior"),
            (1., view.right() - 22., "Siguiente skin"),
        ] {
            let r = Rect::from_center_size(pos2(cx, view.center().y), Vec2::splat(28.));
            let res = click(ui, r, ("skin-menu-arrow", label));
            let fill = if res.hovered() {
                Color32::from_rgb(72, 41, 114)
            } else {
                SHELL
            };
            outline(
                p,
                r,
                14.,
                fill,
                if res.hovered() {
                    GLOW
                } else {
                    Color32::from_rgb(84, 48, 124)
                },
            );
            chevron(
                p,
                r.center(),
                dir,
                6.5,
                if res.hovered() { GLOW } else { INK },
            );
            if res.clicked() {
                action.slide = dir as i32;
            }
        }
        if empty && self.pending_skin_upload.is_none() {
            let r = Rect::from_center_size(view.center() + vec2(0., -4.), Vec2::splat(44.));
            let res = click(ui, r, "skin-upload-plus")
                ;
            outline(
                p,
                r,
                22.,
                rgba(28, 18, 50, 226),
                if res.hovered() { GLOW } else { INK },
            );
            plus(p, r.center(), 17., 2., INK);
            let c =
                Rect::from_center_size(pos2(view.center().x, r.bottom() + 18.), vec2(128., 19.));
            outline(p, c, 6., rgba(4, 4, 22, 234), rgba(255, 255, 255, 95));
            label(
                p,
                c.center(),
                Align2::CENTER_CENTER,
                "CARGAR TEXTURA (.PNG)",
                9.,
                true,
                INK,
            );
            if res.clicked() || click(ui, c, "skin-upload-label").clicked() {
                if name.is_empty() {
                    self.dialog.account_add = true;
                    self.dialog.focus_new_account = true;
                    self.dirty = true;
                } else {
                    action.upload = true;
                }
            }
        }
        let meta = rect(inside, 0., 222., w, 31.);
        p.rect_filled(meta, 0., SHELL);
        let title = if empty {
            "Nueva Skin"
        } else if let Some(i) = custom {
            &list[i].name
        } else if name.is_empty() {
            "Steve"
        } else {
            name
        };
        let side_pad = if custom.is_some() { 28. } else { 10. };
        let title_clip = meta.shrink2(vec2(side_pad, 0.));
        // Always leave room on both sides so the flanking glowing lines adapt smoothly for
        // short, medium, and very long skin names without vanishing or colliding with text.
        let min_line_side = if custom.is_some() { 18. } else { 22. };
        let max_title_w = (title_clip.width() - min_line_side * 2. - 16.).max(40.);
        let mut display_title = title.to_owned();
        let mut galley = p.layout_no_wrap(display_title.clone(), font(15.0, true), INK);
        if galley.mesh_bounds.width().max(galley.size().x) > max_title_w {
            while !display_title.is_empty() {
                display_title.pop();
                let candidate = format!("{display_title}…");
                let g = p.layout_no_wrap(candidate.clone(), font(15.0, true), INK);
                galley = g;
                if galley.mesh_bounds.width().max(galley.size().x) <= max_title_w
                    || display_title.len() <= 2
                {
                    display_title = candidate;
                    break;
                }
            }
        }
        let half_w = (galley.mesh_bounds.width().max(galley.size().x) * 0.5)
            .min(max_title_w * 0.5);
        let gap = 10.;
        let line_y = meta.center().y;
        paint_flare_line(p, meta.left() + 8., meta.center().x - half_w - gap, line_y, true);
        let right_end = if custom.is_some() {
            meta.right() - 28.
        } else {
            meta.right() - 8.
        };
        paint_flare_line(p, meta.center().x + half_w + gap, right_end, line_y, false);
        let title_p = p.with_clip_rect(title_clip);
        label(
            &title_p,
            meta.center(),
            Align2::CENTER_CENTER,
            &display_title,
            15.0,
            true,
            INK,
        );
        if custom.is_some() {
            let r = rect(meta.right_top(), -23., 3., 19., 21.);
            let t = click(ui, r, "delete-custom-skin")
                ;
            icon(
                p,
                art,
                10,
                r.center(),
                12.,
                if t.hovered() {
                    Color32::LIGHT_RED
                } else {
                    Color32::from_rgb(239, 68, 68)
                },
            );
            if t.clicked() {
                self.dialog.confirm_skin_delete = !self.dialog.confirm_skin_delete;
                self.dirty = true;
            }
        }
        let footer = rect(inside, 0., 253., w, 84.);
        p.rect_filled(
            footer,
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 9,
                se: 9,
            },
            SHELL,
        );
        let pad_x = 8.;
        let col_gap = 7.;
        let row_h = 34.;
        let row1_y = 4.;
        let row2_y = row1_y + row_h + 6.;
        let full_w = (footer.width() - pad_x * 2.).max(120.);
        let half_w = ((full_w - col_gap) * 0.5).max(56.);

        let mode = rect(footer.min, pad_x, row1_y, full_w, row_h);
        let capas_r = rect(footer.min, pad_x, row2_y, half_w, row_h);
        let edit_r = rect(footer.min, pad_x + half_w + col_gap, row2_y, half_w, row_h);

        paint_pill(p, mode, 17., rgba(4, 4, 22, 219), rgba(168, 85, 247, 76));
        let now = Instant::now();
        let [gx, gw] = self.skin_mode_glider.sample(now);
        let inner_pad = 3.5;
        let inner_w = (mode.width() - inner_pad * 2.).max(2.);
        let inner_h = row_h - inner_pad * 2.;
        let glider = rect(mode.min, inner_pad + gx * inner_w, inner_pad, gw * inner_w, inner_h);
        let seg_w = inner_w * 0.5;
        for (caption, slim, dx) in [("Steve", false, inner_pad), ("Alex", true, inner_pad + seg_w)] {
            let format = rect(mode.min, dx, inner_pad, seg_w, inner_h);
            let res = click(ui, format, caption);
            let active_mode = self.preview_skin.slim == slim;
            if !active_mode && res.hovered() {
                p.rect_filled(format, inner_h * 0.5, rgba(168, 85, 247, 50));
            }
            if res.clicked() {
                action.slim = Some(slim);
            }
        }
        p.rect_filled(glider, inner_h * 0.5, GLOW);
        for (caption, slim, dx) in [("Steve", false, inner_pad), ("Alex", true, inner_pad + seg_w)] {
            let format = rect(mode.min, dx, inner_pad, seg_w, inner_h);
            let overlap = ((glider.right().min(format.right()) - glider.left().max(format.left()))
                / format.width())
                .clamp(0., 1.);
            let text_color = mix(SLATE, SHELL, overlap);
            paint_icon_label(
                p,
                format,
                caption,
                13.0,
                text_color,
                if slim { 11.0 } else { 13.0 },
                6.5,
                |p, at, col| paint_mc_body_icon(p, at, col, slim),
            );
        }

        let has_cape = self.capes.selected_id(&self.data.active).is_some();
        for (btn_rect, id, caption, is_capes) in [
            (capas_r, "skin-open-capes", "Capas", true),
            (edit_r, "skin-open-editor", "Editor", false),
        ] {
            let res = click(ui, btn_rect, id);
            let hot = res.hovered();
            paint_pill(
                p,
                btn_rect,
                row_h * 0.5,
                if hot {
                    rgba(168, 85, 247, 50)
                } else if is_capes && has_cape {
                    rgba(0, 245, 212, 22)
                } else {
                    rgba(4, 4, 22, 219)
                },
                if hot || (is_capes && has_cape) {
                    GLOW
                } else {
                    rgba(168, 85, 247, 76)
                },
            );
            let fg = if hot || (is_capes && has_cape) {
                INK
            } else {
                Color32::from_rgb(203, 213, 225)
            };
            paint_icon_label(
                p,
                btn_rect,
                &t(caption),
                13.0,
                fg,
                13.0,
                6.5,
                |p, at, col| {
                    if is_capes {
                        paint_mc_cape_icon(p, at, col);
                    } else {
                        paint_pencil_icon(p, at, col);
                    }
                },
            );
            if res.clicked() {
                if is_capes {
                    action.capes = true;
                } else {
                    action.edit = true;
                }
            }
        }
        let mut clear_pending = false;
        if let Some(pending) = &mut self.pending_skin_upload {
            p.rect_filled(view, 0., rgba(4, 4, 22, 165));
            let pw = (view.width() - 20.).min(220.);
            let prompt = Rect::from_center_size(view.center(), vec2(pw, 118.));
            p.rect_filled(prompt, 10., SHELL);
            appearance_ui::paint_card_god_border(
                p,
                prompt,
                10.0,
                2.0,
                (elapsed.as_secs_f64() % 10.0) as f32,
                crate::theme::ActiveTheme::Preset(0),
            );
            label(
                p,
                prompt.center_top() + vec2(0., 21.),
                Align2::CENTER_CENTER,
                "Nombre de la skin",
                13.,
                true,
                INK,
            );
            let input = rect(prompt.min, 12., 39., pw - 24., 31.);
            p.rect_filled(input, 8., FIELD);
            let edit = edit_field_in(
                ui,
                input,
                "skin-upload-name",
                &mut pending.name,
                "Escribe un nombre",
                32,
            );
            if pending.focus {
                edit.request_focus();
                pending.focus = false;
                self.dirty = true;
            }
            let btn_w = (pw - 32.) * 0.5;
            let cancel_r = rect(prompt.min, 12., 80., btn_w, 28.);
            let cancel_hit = click(ui, cancel_r, "Cancelar");
            label(
                p,
                cancel_r.center(),
                Align2::CENTER_CENTER,
                &t("Cancelar"),
                14.,
                true,
                if cancel_hit.hovered() {
                    INK
                } else {
                    Color32::from_rgb(203, 213, 225)
                },
            );
            if cancel_hit.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                clear_pending = true;
            }
            let save_clicked = button(
                ui,
                rect(prompt.right_top(), -12. - btn_w, 80., btn_w, 28.),
                "Guardar",
                true,
            );
            let enter = (edit.lost_focus() || edit.has_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if save_clicked || enter {
                if pending.name.trim().is_empty() {
                    pending.focus = true;
                    self.dirty = true;
                } else {
                    action.save_upload = true;
                }
            }
        }
        if clear_pending {
            self.pending_skin_upload = None;
            self.preview_image = None;
            self.model = None;
            self.dirty = true;
        }
        if self.dialog.confirm_skin_delete {
            let confirm =
                Rect::from_center_size(view.center(), vec2((view.width() - 20.).min(190.), 88.));
            outline(p, confirm, 10., SHELL, EDGE);
            label(
                p,
                confirm.center_top() + vec2(0., 24.),
                Align2::CENTER_CENTER,
                "¿Quitar esta skin?",
                14.,
                true,
                INK,
            );
            if button(ui, rect(confirm.min, 9., 46., 83., 31.), "Cancelar", false) {
                self.dialog.confirm_skin_delete = false;
                self.dirty = true;
            }
            if button(
                ui,
                rect(confirm.right_top(), -92., 46., 83., 31.),
                "Quitar",
                true,
            ) {
                self.dialog.confirm_skin_delete = false;
                action.delete_skin = true;
                self.dirty = true;
            }
        }
    }
}

fn preview_gradient(p: &Painter, area: Rect) {
    // The viewport is static; it has no backdrop sampling over the wallpaper.
    let mut mesh = Mesh::default();
    let base = SHELL;
    let accent = Color32::from_rgb(44, 27, 72);
    let n = 12u32;
    for y in 0..=n {
        for x in 0..=n {
            let uv = vec2(x as f32 / n as f32, y as f32 / n as f32);
            let r = ((uv.x - 0.5) * 1.2).hypot((uv.y - 0.31) * 0.9);
            let mut pos = area.min + area.size() * uv;
            if y == 0 && (x == 0 || x == n) {
                pos.x += if x == 0 { 3. } else { -3. };
                pos.y += 3.;
            }
            mesh.colored_vertex(
                pos,
                mix(base, accent, (1. - r * 1.65).clamp(0., 1.)),
            );
            if x != 0 && y != 0 {
                let i = y * (n + 1) + x;
                mesh.add_triangle(i - n - 2, i - n - 1, i - 1);
                mesh.add_triangle(i - 1, i - n - 1, i);
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_flare_line(p: &Painter, x0: f32, x1: f32, y: f32, outer_left: bool) {
    if x1 - x0 < 12. {
        return;
    }
    let paint_ribbon = |half_h: f32, stops: &[(f32, Color32)]| {
        let mut mesh = Mesh::default();
        for (i, &(t, col)) in stops.iter().enumerate() {
            let k = if outer_left { t } else { 1. - t };
            let x = x0 + (x1 - x0) * k;
            let edge = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 0);
            mesh.colored_vertex(pos2(x, y - half_h), edge);
            mesh.colored_vertex(pos2(x, y), col);
            mesh.colored_vertex(pos2(x, y + half_h), edge);
            if i > 0 {
                let c = i as u32 * 3;
                let prev = c - 3;
                mesh.add_triangle(prev, c, prev + 1);
                mesh.add_triangle(prev + 1, c, c + 1);
                mesh.add_triangle(prev + 1, c + 1, prev + 2);
                mesh.add_triangle(prev + 2, c + 1, c + 2);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    };

    // Soft outer violet bloom tapering smoothly from outer edge to bright inner tip.
    paint_ribbon(
        3.6,
        &[
            (0.00, rgba(139, 92, 246, 0)),
            (0.45, rgba(147, 51, 234, 48)),
            (0.85, rgba(168, 85, 247, 135)),
            (0.96, rgba(216, 180, 254, 150)),
            (1.00, rgba(216, 180, 254, 0)),
        ],
    );
    // Crisp luminous core line.
    paint_ribbon(
        0.95,
        &[
            (0.00, rgba(139, 92, 246, 0)),
            (0.40, rgba(147, 51, 234, 120)),
            (0.75, rgba(192, 132, 252, 235)),
            (0.95, Color32::from_rgb(243, 232, 255)),
            (1.00, rgba(243, 232, 255, 190)),
        ],
    );
}

fn menu_link(ui: &Ui, area: Rect, label_: &str, danger: bool) -> bool {
    let res = click(ui, area, label_);
    let p = ui.painter();
    let color = if res.hovered() && danger {
        Color32::from_rgb(252, 165, 165)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    if res.hovered() {
        p.rect_filled(
            area,
            8.,
            if danger {
                rgba(239, 68, 68, 46)
            } else {
                rgba(255, 255, 255, 15)
            },
        );
    }
    let at = area.left_center() + vec2(18., 0.);
    if danger {
        p.add(egui::Shape::line(
            vec![
                at + vec2(-1., -6.),
                at + vec2(-5., -6.),
                at + vec2(-5., 6.),
                at + vec2(-1., 6.),
            ],
            Stroke::new(1.2, color),
        ));
        p.line_segment(
            [at + vec2(-2., 0.), at + vec2(6., 0.)],
            Stroke::new(1.2, color),
        );
        chevron(p, at + vec2(4., 0.), 1., 6., color);
    } else {
        plus(p, at, 8., 1.25, color);
    }
    label(
        p,
        area.left_center() + vec2(35., 0.),
        Align2::LEFT_CENTER,
        label_,
        12.,
        true,
        color,
    );
    res.clicked()
}

fn plus(p: &Painter, center: Pos2, size: f32, width: f32, color: Color32) {
    for v in [vec2(size * 0.5, 0.), vec2(0., size * 0.5)] {
        p.line_segment([center - v, center + v], Stroke::new(width, color));
    }
}
