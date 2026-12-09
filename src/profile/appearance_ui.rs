//! Exact native port of Legacy WebView2 `Aspecto Visual` (Themes Carousel, Auto-Theme,
//! Per-Section Customization, Clock Picker & Formats, Instance Viewer Presets, Grid Settings,
//! Window Animation Picker, Console, Comparador, Gestor de instancias & Servidores).

use super::{
    Profile,
    home_grid::GridState,
    ui_settings::{
        ClockDateFormat, GridFlow, GridGroup, GridMode, GridSort, InstancePreset,
    },
    windows_ui::{
        Actions, AppAction, INK, MUTED, PLACEHOLDER, font, label, mix,
        rect, scroll_to, text, window_frame,
    },
};
use crate::{
    crt::WindowAnim,
    home_widgets::{FORMATS as CLOCK_FORMATS, Style as ClockStyle},
    i18n::{Lang, t},
    theme,
};
use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Id, Order, Painter, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::time::Instant;

const VIOLET: Color32 = Color32::from_rgb(168, 85, 247);
const VIOLET_LIGHT: Color32 = Color32::from_rgb(192, 132, 252);
const PILL_INK: Color32 = Color32::from_rgb(160, 152, 255);
const TEAL: Color32 = Color32::from_rgb(0, 245, 212);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceSec {
    Inicio = 0,
    Consola = 1,
    Comparador = 2,
    Gestor = 3,
    Servidores = 4,
}

impl AppearanceSec {
    pub const ALL: [(Self, &'static str, &'static str, &'static str); 5] = [
        (
            Self::Inicio,
            "Inicio",
            "Reloj pixel neón, animación de las ventanas",
            "Configuración visual para la pantalla principal del lanzador.",
        ),
        (
            Self::Consola,
            "Consola",
            "Desenfoque (Blur), auto-scroll en vivo, colores arcade",
            "Ajustes del registro de eventos y terminal de Minecraft.",
        ),
        (
            Self::Comparador,
            "Comparador",
            "Destacar diferencias con neón, vista compacta",
            "Opciones de visualización y contraste en el comparador de instancias.",
        ),
        (
            Self::Gestor,
            "Gestor de instancias",
            "Insignias de versión y loader, efecto 3D tilt",
            "Efectos visuales y distintivos en las tarjetas de versiones instaladas.",
        ),
        (
            Self::Servidores,
            "Servidores",
            "Indicador de latencia (Ping) con color, MOTD",
            "Configuración estética de la lista multijugador y estado del servidor.",
        ),
    ];

    pub fn title(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn detail_desc(self) -> &'static str {
        Self::ALL[self as usize].3
    }
}

/// Dedicated layer for the 5 theme preview swatches so `theme::apply_to_primitives`
/// leaves every theme card showing its own true palette (matching `FIXED_SELECTOR` in legacy).
pub(super) fn theme_swatches_layer() -> egui::LayerId {
    egui::LayerId::new(Order::Tooltip, Id::new("ika-theme-swatches"))
}

pub(super) fn cyber_checkbox(ui: &mut Ui, box_rect: Rect, id_salt: impl std::hash::Hash, value: &mut bool) -> bool {
    let resp = ui.interact(box_rect.expand(4.0), ui.id().with(id_salt), Sense::click());
    let hot = resp.hovered();
    if resp.clicked() {
        *value = !*value;
    }
    let p = ui.painter();
    if *value {
        let fill = if hot {
            Color32::from_rgb(185, 112, 255)
        } else {
            VIOLET
        };
        p.rect_filled(box_rect, 5.0, fill);
        let a = box_rect.min + vec2(box_rect.width() * 0.21, box_rect.height() * 0.53);
        let b = box_rect.min + vec2(box_rect.width() * 0.43, box_rect.height() * 0.75);
        let c = box_rect.min + vec2(box_rect.width() * 0.80, box_rect.height() * 0.27);
        p.add(egui::Shape::line(
            vec![a, b, c],
            Stroke::new(2.2, Color32::WHITE),
        ));
    } else {
        let border = if hot {
            VIOLET_LIGHT
        } else {
            Color32::from_rgba_unmultiplied(148, 163, 184, 130)
        };
        outline(
            p,
            box_rect,
            5.0,
            Color32::from_rgba_unmultiplied(18, 18, 30, 220),
            border,
        );
    }
    resp.clicked()
}

pub(super) fn paint_section_icon(p: &Painter, sec: AppearanceSec, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let at = |x: f32, y: f32| center + vec2((x - 12.0) * s, (y - 12.0) * s);
    let stroke = Stroke::new((1.9 * s).max(1.3), color);
    match sec {
        AppearanceSec::Inicio => {
            p.add(egui::Shape::line(
                vec![at(3.0, 9.5), at(12.0, 2.5), at(21.0, 9.5), at(21.0, 20.5), at(3.0, 20.5), at(3.0, 9.5)],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![at(9.2, 20.5), at(9.2, 12.5), at(14.8, 12.5), at(14.8, 20.5)],
                stroke,
            ));
        }
        AppearanceSec::Consola => {
            p.add(egui::Shape::line(vec![at(4.0, 6.0), at(10.5, 12.0), at(4.0, 18.0)], stroke));
            p.line_segment([at(12.5, 18.5), at(20.0, 18.5)], stroke);
        }
        AppearanceSec::Comparador => {
            p.circle_stroke(at(6.0, 6.0), 2.8 * s, stroke);
            p.circle_stroke(at(18.0, 18.0), 2.8 * s, stroke);
            p.line_segment([at(6.0, 9.0), at(6.0, 20.5)], stroke);
            p.add(egui::Shape::line(vec![at(13.0, 6.0), at(18.0, 6.0), at(18.0, 15.0)], stroke));
        }
        AppearanceSec::Gestor => {
            p.add(egui::Shape::closed_line(
                vec![
                    at(12.0, 2.5),
                    at(20.5, 7.3),
                    at(20.5, 16.7),
                    at(12.0, 21.5),
                    at(3.5, 16.7),
                    at(3.5, 7.3),
                ],
                stroke,
            ));
            p.add(egui::Shape::line(vec![at(3.8, 7.5), at(12.0, 12.2), at(20.2, 7.5)], stroke));
            p.line_segment([at(12.0, 12.2), at(12.0, 21.2)], stroke);
        }
        AppearanceSec::Servidores => {
            for top_y in [3.0_f32, 13.5] {
                let r = Rect::from_min_max(at(2.5, top_y), at(21.5, top_y + 7.5));
                p.rect_stroke(r, 2.0 * s, stroke, StrokeKind::Inside);
                p.circle_filled(at(6.5, top_y + 3.75), 1.3 * s, color);
            }
        }
    }
}

fn paint_header_pill(p: &Painter, origin: Pos2, kind: u8, title: &str, phase: f32) -> Rect {
    let title_tr = t(title);
    let upper = title_tr.to_uppercase();
    let f = FontId::new(11.5, FontFamily::Name("ika-semibold".into()));
    let galley = p.layout_no_wrap(upper.clone(), f.clone(), PILL_INK);
    let w = (12.0 + 15.0 + 7.5 + galley.size().x + 12.0).ceil();
    let pill = Rect::from_min_size(origin, vec2(w, 29.0));

    window_frame(
        p,
        pill,
        7.0,
        Color32::from_rgba_unmultiplied(36, 20, 86, 185),
        1.15,
        |pt| {
            let u = ((pt.x - pill.left() - phase * 0.14).rem_euclid(240.0)) / 240.0;
            if u < 0.35 {
                mix(Color32::from_rgb(53, 40, 130), Color32::from_rgb(168, 85, 247), u / 0.35)
            } else if u < 0.55 {
                mix(Color32::from_rgb(168, 85, 247), Color32::from_rgb(216, 180, 254), (u - 0.35) / 0.20)
            } else {
                mix(Color32::from_rgb(216, 180, 254), Color32::from_rgb(53, 40, 130), (u - 0.55) / 0.45)
            }
        },
    );

    let ic = pos2(pill.left() + 19.5, pill.center().y);
    let st = Stroke::new(1.6, PILL_INK);
    match kind {
        0 => {
            p.circle_stroke(ic, 6.2, st);
            p.add(egui::Shape::line(vec![ic + vec2(0.0, -3.6), ic, ic + vec2(2.6, 1.4)], st));
        }
        1 => {
            let r = Rect::from_center_size(ic - vec2(0.0, 1.2), vec2(13.0, 8.6));
            p.rect_stroke(r, 1.6, st, StrokeKind::Inside);
            p.line_segment([ic + vec2(-3.0, 5.6), ic + vec2(3.0, 5.6)], st);
            p.line_segment([ic + vec2(0.0, 3.1), ic + vec2(0.0, 5.6)], st);
        }
        _ => {
            let r = Rect::from_center_size(ic, vec2(12.4, 12.4));
            p.rect_stroke(r, 2.0, st, StrokeKind::Inside);
            p.line_segment([pos2(r.left(), r.top() + 4.2), pos2(r.right(), r.top() + 4.2)], st);
            p.line_segment([pos2(r.left() + 4.2, r.top() + 4.2), pos2(r.left() + 4.2, r.bottom())], st);
        }
    }
    p.text(
        pos2(pill.left() + 34.5, pill.center().y),
        Align2::LEFT_CENTER,
        &upper,
        f,
        PILL_INK,
    );
    pill
}

fn switch_card(
    ui: &mut Ui,
    focus: &mut Option<&'static str>,
    anchor_key: &str,
    title: &str,
    desc: &str,
    value: &mut bool,
    bordered: bool,
) -> bool {
    let w = ui.available_width();
    let text_w = (w - 64.0).max(80.0);
    let title_tr = t(title);
    let desc_tr = t(desc);
    let desc_galley = ui.painter().layout(
        desc_tr.into_owned(),
        font(11.5, false),
        MUTED,
        text_w,
    );
    let h = (24.0 + 20.0 + desc_galley.size().y).max(62.0);
    let (card, hover_resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    scroll_to(ui, focus, anchor_key, card);
    let hovered = hover_resp.contains_pointer();
    if bordered {
        outline(
            ui.painter(),
            card,
            10.0,
            if hovered {
                Color32::from_white_alpha(12)
            } else {
                Color32::from_white_alpha(8)
            },
            Color32::from_white_alpha(20),
        );
    } else if hovered {
        ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
    }
    let p = ui.painter().with_clip_rect(card.shrink2(vec2(4.0, 0.0)));
    label(
        &p,
        card.min + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        &title_tr,
        13.5,
        true,
        INK,
    );
    p.galley(card.min + vec2(14.0, 33.0), desc_galley, MUTED);

    let cb = Rect::from_center_size(pos2(card.right() - 24.0, card.center().y), Vec2::splat(20.0));
    let mut toggled = cyber_checkbox(ui, cb, ("sw-cb", anchor_key), value);
    let row_click = ui.interact(
        Rect::from_min_max(card.min, pos2(cb.left() - 6.0, card.bottom())),
        ui.id().with(("sw-row", anchor_key)),
        Sense::click(),
    );
    if row_click.clicked() {
        *value = !*value;
        toggled = true;
    }
    toggled
}

impl Profile {
    pub(super) fn appearance_ui(
        &mut self,
        ui: &mut Ui,
        border_phase: f32,
        cmd: &mut Actions,
    ) {
        if let Some(sec) = self.dialog.appearance_sec {
            self.appearance_section_detail(ui, sec, border_phase, cmd);
            return;
        }
        let w = ui.available_width();
        ui.spacing_mut().item_spacing.y = 6.0;

        // 1. Header: Temas de Color de la Interfaz
        let hdr = ui.label(text(&t("Temas de Color de la Interfaz"), 13.0, true, INK));
        scroll_to(ui, &mut self.dialog.result_focus, "themes", hdr.rect);

        // 2. 5-Card Coverflow Theme Carousel
        let stage_h = 126.0;
        let (stage, _) = ui.allocate_exact_size(vec2(w, stage_h), Sense::hover());
        let left_btn = Rect::from_center_size(pos2(stage.left() + 14.0, stage.center().y), Vec2::splat(28.0));
        let right_btn = Rect::from_center_size(pos2(stage.right() - 14.0, stage.center().y), Vec2::splat(28.0));

        let mut step_by: isize = 0;
        for (btn_rect, dir, salt) in [(left_btn, -1_isize, "th-prev"), (right_btn, 1_isize, "th-next")] {
            let r = ui.interact(btn_rect, ui.id().with(salt), Sense::click());
            ui.painter().circle_filled(
                btn_rect.center(),
                14.0,
                if r.hovered() {
                    Color32::from_white_alpha(30)
                } else {
                    Color32::from_white_alpha(13)
                },
            );
            let c = btn_rect.center();
            let d = dir as f32;
            ui.painter().add(egui::Shape::line(
                vec![c + vec2(-d * 2.5, -4.8), c + vec2(d * 2.5, 0.0), c + vec2(-d * 2.5, 4.8)],
                Stroke::new(1.9, if r.hovered() { Color32::WHITE } else { MUTED }),
            ));
            if r.clicked() {
                step_by = dir;
            }
        }

        let track_w = (stage.width() - 68.0).max(160.0);
        let fit = (track_w / 570.0).clamp(0.62, 1.0);
        let cur_idx = theme::theme_index(&self.ui_settings.theme);
        let n = theme::THEMES.len();

        let now = Instant::now();
        let glide = self.dialog.theme_glide.and_then(|(start, dir)| {
            let dt = now.saturating_duration_since(start).as_secs_f32() / 0.28;
            (dt < 1.0).then(|| {
                let ease = 1.0 - (1.0 - dt).powi(3);
                (1.0 - ease) * dir
            })
        });
        if glide.is_some() {
            self.dirty = true;
            ui.ctx().request_repaint();
        } else {
            self.dialog.theme_glide = None;
        }
        let glide_px = glide.unwrap_or(0.0) * 34.0 * fit;

        let offsets = [-2_isize, -1, 0, 1, 2];
        let widths = [84.0 * fit, 106.0 * fit, 150.0 * fit, 106.0 * fit, 84.0 * fit];
        let heights = [74.0, 86.0, 103.0, 86.0, 74.0];
        let gap = 10.0 * fit;
        let total_cards_w: f32 = widths.iter().sum::<f32>() + gap * 4.0;
        let mut x = stage.center().x - total_cards_w * 0.5 + glide_px;

        let secs_10 = if self.reduced_motion {
            0.0
        } else {
            (ui.input(|i| i.time) % 10.0) as f32
        };

        let swatch_painter = Painter::new(
            ui.ctx().clone(),
            theme_swatches_layer(),
            ui.painter().clip_rect(),
        );
        let active_shell_theme = self.ui_settings.active_theme();

        for (slot, &off) in offsets.iter().enumerate() {
            let idx = (cur_idx as isize + off).rem_euclid(n as isize) as usize;
            let def = &theme::THEMES[idx];
            let cw = widths[slot];
            let ch = heights[slot];
            let base_rect = Rect::from_min_size(pos2(x, stage.center().y - ch * 0.5), vec2(cw, ch));
            x += cw + gap;

            let resp = ui.interact(base_rect, ui.id().with(("tc-card", slot)), Sense::click());
            let hot = resp.hovered() && off != 0;
            let card = if hot {
                base_rect.translate(vec2(0.0, -2.0))
            } else {
                base_rect
            };
            let alpha = if off == 0 {
                1.0
            } else if hot {
                0.95
            } else if off.abs() == 1 {
                0.70
            } else {
                0.38
            };
            let a8 = |v: f32| (v * alpha).round().clamp(0.0, 255.0) as u8;

            if off == 0 {
                let card_theme = if self.ui_settings.theme_auto {
                    active_shell_theme
                } else {
                    theme::ActiveTheme::Preset(idx)
                };
                paint_active_theme_card(&swatch_painter, card, secs_10, card_theme);
            } else {
                let side_bg = theme::map_rgb(
                    if hot { [24, 34, 64] } else { [15, 23, 42] },
                    active_shell_theme,
                );
                swatch_painter.rect(
                    card,
                    12.0,
                    Color32::from_rgba_unmultiplied(
                        side_bg[0],
                        side_bg[1],
                        side_bg[2],
                        a8(if hot { 191.0 } else { 166.0 }),
                    ),
                    Stroke::new(1.5, Color32::from_white_alpha(a8(if hot { 51.0 } else { 20.0 }))),
                    StrokeKind::Inside,
                );
            }

            let (pw, ph, top_pad) = match off.abs() {
                0 => (84.0 * fit.max(0.78), 46.0, 17.0),
                1 => (54.0 * fit.max(0.75), 40.0, 12.0),
                _ => (48.0 * fit.max(0.72), 28.0, 12.0),
            };
            let prev = Rect::from_min_size(
                pos2(card.center().x - pw.min(card.width() - 12.0) * 0.5, card.top() + top_pad),
                vec2(pw.min(card.width() - 12.0), ph),
            );
            paint_diagonal_preview(&swatch_painter, prev, def.preview_bg, alpha);

            let dots = theme::preview_dots(idx);
            let dot_r = if off.abs() == 2 { 2.7 } else { 3.5 };
            let dot_step = if off.abs() == 2 { 9.5 } else { 13.0 };
            let prev_clip = swatch_painter.with_clip_rect(prev.shrink(0.5));
            for (di, dcol) in dots.iter().enumerate() {
                let dc = pos2(prev.center().x + (di as f32 - 1.0) * dot_step, prev.center().y);
                for g in (1..=6).rev() {
                    let gr = dot_r + g as f32 * 1.25;
                    let ga = a8(26.0 * (1.0 - (g - 1) as f32 / 6.5));
                    prev_clip.circle_filled(
                        dc,
                        gr,
                        Color32::from_rgba_unmultiplied(dcol[0], dcol[1], dcol[2], ga),
                    );
                }
                prev_clip.circle_filled(
                    dc,
                    dot_r,
                    Color32::from_rgba_unmultiplied(dcol[0], dcol[1], dcol[2], a8(255.0)),
                );
            }

            let name_clip = swatch_painter.with_clip_rect(card.shrink2(vec2(5.0, 0.0)));
            let name_tr = t(def.name);
            let name_y = if off == 0 {
                prev.bottom() + 8.0 + (card.bottom() - 13.0 - (prev.bottom() + 8.0)) * 0.5
            } else {
                prev.bottom() + (card.bottom() - prev.bottom()) * 0.5 - 1.0
            };
            name_clip.text(
                pos2(card.center().x, name_y),
                Align2::CENTER_CENTER,
                &name_tr,
                font(12.0, true),
                Color32::from_white_alpha(a8(255.0)),
            );

            if off != 0 && resp.clicked() {
                step_by = off;
            }
        }

        if step_by != 0 {
            let next = theme::next_theme_id(&self.ui_settings.theme, step_by);
            self.ui_settings.theme = next.to_owned();
            self.ui_settings.theme_auto = false;
            self.dialog.theme_glide = Some((now, if step_by > 0 { 1.0 } else { -1.0 }));
            self.save_ui_settings();
            cmd.app = Some(AppAction::ThemeChanged);
        }

        // 3. Tema según el fondo
        let mut auto_on = self.ui_settings.theme_auto;
        if switch_card(
            ui,
            &mut self.dialog.result_focus,
            "theme-auto",
            "Tema según el fondo",
            "Saca los colores de tu fondo y ajusta el tema solo cada vez que lo cambias.",
            &mut auto_on,
            true,
        ) {
            self.ui_settings.theme_auto = auto_on;
            self.save_ui_settings();
            cmd.app = Some(AppAction::ThemeChanged);
        }

        ui.add_space(12.0);

        // 4. Personalización por Sección + horizontal trailing rule
        let (sec_hdr, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let sec_title = t("Personalización por Sección");
        let _ = label(
            ui.painter(),
            sec_hdr.left_center(),
            Align2::LEFT_CENTER,
            &sec_title,
            13.0,
            true,
            INK,
        );

        ui.add_space(2.0);

        // 5. The 5 Section Rows (Inicio, Consola, Comparador, Gestor de instancias, Servidores)
        for &(sec, title, subtitle, _) in &AppearanceSec::ALL {
            let (row_base, resp) = ui.allocate_exact_size(vec2(w, 66.0), Sense::click());
            let hot = resp.hovered() || resp.has_focus();
            let shift = if hot { 3.0 } else { 0.0 };
            let row = row_base.translate(vec2(shift, 0.0));
            if hot {
                ui.painter()
                    .rect_filled(row_base, 12.0, Color32::from_white_alpha(11));
            }
            let badge = rect(row.min, 14.0, 12.0, 42.0, 42.0);
            if hot {
                for g in [5.0, 2.5] {
                    ui.painter().rect_filled(
                        badge.expand(g),
                        11.0 + g,
                        Color32::from_rgba_unmultiplied(168, 85, 247, 18),
                    );
                }
            }
            outline(
                ui.painter(),
                badge,
                11.0,
                if hot {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 62)
                } else {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 31)
                },
                if hot {
                    VIOLET_LIGHT
                } else {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 78)
                },
            );
            paint_section_icon(
                ui.painter(),
                sec,
                badge.center(),
                20.0,
                if hot {
                    Color32::from_rgb(233, 213, 255)
                } else {
                    VIOLET_LIGHT
                },
            );

            let clip = ui.painter().with_clip_rect(Rect::from_min_max(
                row.min + vec2(70.0, 0.0),
                row_base.max - vec2(32.0, 0.0),
            ));
            label(
                &clip,
                row.min + vec2(70.0, 23.0),
                Align2::LEFT_CENTER,
                &t(title),
                13.5,
                true,
                INK,
            );
            label(
                &clip,
                row.min + vec2(70.0, 42.0),
                Align2::LEFT_CENTER,
                &t(subtitle),
                11.5,
                false,
                MUTED,
            );

            let arrow_c = pos2(row_base.right() - 18.0 + shift, row_base.center().y);
            ui.painter().add(egui::Shape::line(
                vec![arrow_c + vec2(-2.6, -4.5), arrow_c + vec2(2.6, 0.0), arrow_c + vec2(-2.6, 4.5)],
                Stroke::new(1.7, if hot { TEAL } else { PLACEHOLDER }),
            ));

            if resp.clicked() {
                self.dialog.appearance_sec = Some(sec);
                self.dialog.result_focus = None;
                self.dirty = true;
            }
        }
    }
}

impl Profile {
    fn appearance_section_detail(
        &mut self,
        ui: &mut Ui,
        sec: AppearanceSec,
        border_phase: f32,
        cmd: &mut Actions,
    ) {
        let w = ui.available_width();
        ui.spacing_mut().item_spacing.y = 8.0;

        // Section Detail Header (`.appearance-sec-detail-header`)
        let (hdr, hdr_resp) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
        let hot = hdr_resp.contains_pointer();
        let badge = rect(hdr.min, 14.0, 11.0, 42.0, 42.0);
        outline(
            ui.painter(),
            badge,
            11.0,
            if hot {
                Color32::from_rgba_unmultiplied(168, 85, 247, 62)
            } else {
                Color32::from_rgba_unmultiplied(168, 85, 247, 31)
            },
            if hot {
                VIOLET_LIGHT
            } else {
                Color32::from_rgba_unmultiplied(168, 85, 247, 78)
            },
        );
        paint_section_icon(ui.painter(), sec, badge.center(), 20.0, VIOLET_LIGHT);
        let clip = ui.painter().with_clip_rect(hdr.with_min_x(hdr.left() + 68.0));
        label(
            &clip,
            hdr.min + vec2(70.0, 22.0),
            Align2::LEFT_CENTER,
            &t(sec.title()),
            14.0,
            true,
            INK,
        );
        label(
            &clip,
            hdr.min + vec2(70.0, 41.0),
            Align2::LEFT_CENTER,
            &t(sec.detail_desc()),
            11.5,
            false,
            MUTED,
        );

        match sec {
            AppearanceSec::Inicio => self.appearance_inicio_ui(ui, border_phase, cmd),
            AppearanceSec::Consola => {
                let mut blur = self.ui_settings.console_blur;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "console-blur",
                    "Efecto de desenfoque (Blur)",
                    "Efecto de cristal translúcido con desenfoque de fondo en la consola. Al desactivarlo, la ventana usará únicamente opacidad oscura limpia sin desenfoque.",
                    &mut blur,
                    false,
                ) {
                    self.ui_settings.console_blur = blur;
                    self.save_ui_settings();
                }
                let mut auto = self.ui_settings.console_autoscroll;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "console-autoscroll",
                    "Auto-scroll en vivo",
                    "Desplazar automáticamente hacia las últimas líneas generadas por Minecraft.",
                    &mut auto,
                    false,
                ) {
                    self.ui_settings.console_autoscroll = auto;
                    if let Some(c) = &mut self.console {
                        c.set_appearance(auto, self.ui_settings.console_colors);
                    }
                    self.save_ui_settings();
                }
                let mut colors = self.ui_settings.console_colors;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "console-colors",
                    "Coloreado de sintaxis arcade",
                    "Resaltar errores en rojo, advertencias en amarillo e info en cian.",
                    &mut colors,
                    false,
                ) {
                    self.ui_settings.console_colors = colors;
                    if let Some(c) = &mut self.console {
                        c.set_appearance(self.ui_settings.console_autoscroll, colors);
                    }
                    self.save_ui_settings();
                }
            }
            AppearanceSec::Comparador => {
                let mut glow = self.ui_settings.diff_glow;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "diff-glow",
                    "Destacar diferencias con neón",
                    "Efecto visual luminoso en los mods que varían entre las dos instancias.",
                    &mut glow,
                    false,
                ) {
                    self.ui_settings.diff_glow = glow;
                    self.save_ui_settings();
                }
                let mut compact = self.ui_settings.diff_compact;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "diff-compact",
                    "Vista compacta de mods",
                    "Filas más compactas para visualizar mayor cantidad de mods en pantalla.",
                    &mut compact,
                    false,
                ) {
                    self.ui_settings.diff_compact = compact;
                    self.save_ui_settings();
                }
            }
            AppearanceSec::Gestor => {
                let mut badges = self.ui_settings.inst_badges;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "inst-badges",
                    "Insignias de versión y loader",
                    "Mostrar etiquetas visuales de Fabric, Forge o NeoForge sobre la tarjeta.",
                    &mut badges,
                    false,
                ) {
                    self.ui_settings.inst_badges = badges;
                    self.save_ui_settings();
                }
                let mut tilt = self.ui_settings.inst_tilt;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "inst-tilt",
                    "Efecto 3D tilt en tarjetas",
                    "Inclinación tridimensional suave al pasar el cursor sobre las instancias.",
                    &mut tilt,
                    false,
                ) {
                    self.ui_settings.inst_tilt = tilt;
                    self.save_ui_settings();
                }
            }
            AppearanceSec::Servidores => {
                let mut ping = self.ui_settings.server_ping;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "server-ping",
                    "Indicador de latencia (Ping) con color",
                    "Verde para ping óptimo, ámbar para medio y rojo para latencia alta.",
                    &mut ping,
                    false,
                ) {
                    self.ui_settings.server_ping = ping;
                    self.save_ui_settings();
                }
                let mut motd = self.ui_settings.server_motd;
                if switch_card(
                    ui,
                    &mut self.dialog.result_focus,
                    "server-motd",
                    "Formato de colores Minecraft en MOTD",
                    "Renderizar texto enriquecido y códigos de formato de los servidores.",
                    &mut motd,
                    false,
                ) {
                    self.ui_settings.server_motd = motd;
                    self.save_ui_settings();
                }
            }
        }
    }

    fn appearance_inicio_ui(
        &mut self,
        ui: &mut Ui,
        border_phase: f32,
        cmd: &mut Actions,
    ) {
        let w = ui.available_width();

        // -----------------------------------------------------------------
        // PILL 1: RELOJ
        // -----------------------------------------------------------------
        {
            let desc_tr = t("Mostrar el reloj en la pantalla de inicio. Elige su estilo abajo.");
            let desc_galley = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, (w - 64.0).max(80.0));
            let card_h = 12.0 + 29.0 + 6.0 + desc_galley.size().y + 10.0;
            let (card, hr) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
            scroll_to(ui, &mut self.dialog.result_focus, "clock", card);
            if hr.contains_pointer() {
                ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
            }
            paint_header_pill(ui.painter(), card.min + vec2(14.0, 10.0), 0, "Reloj", border_phase);
            ui.painter().galley(card.min + vec2(14.0, 46.0), desc_galley, MUTED);
            let cb = Rect::from_center_size(pos2(card.right() - 24.0, card.center().y), Vec2::splat(20.0));
            let mut show_clock = self.ui_settings.show_clock;
            if cyber_checkbox(ui, cb, "cb-show-clock", &mut show_clock) {
                self.ui_settings.show_clock = show_clock;
                self.save_ui_settings();
            }
        }

        // 4x2 Clock Style Grid
        {
            let cols = 4_usize;
            let gap = 10.0_f32;
            let cell_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).max(60.0);
            let cell_h = 88.0_f32;
            let (grid, _) = ui.allocate_exact_size(vec2(w, cell_h * 2.0 + gap), Sense::hover());
            let cur_style = self.clock_snapshot.style;
            let en = self.ui_settings.language == Lang::En;

            for (i, &(style, name)) in CLOCK_FORMATS.iter().enumerate() {
                let col = i % cols;
                let row = i / cols;
                let base = Rect::from_min_size(
                    pos2(grid.left() + col as f32 * (cell_w + gap), grid.top() + row as f32 * (cell_h + gap)),
                    vec2(cell_w, cell_h),
                );
                let resp = ui.interact(base, ui.id().with(("clk-opt", i)), Sense::click());
                let hot = resp.hovered();
                let active = style == cur_style;
                let r = if hot && !active { base.translate(vec2(0.0, -2.0)) } else { base };
                let p = ui.painter();
                if active {
                    p.rect_filled(r.expand(2.5), 14.0, Color32::from_rgba_unmultiplied(168, 85, 247, 30));
                }
                outline(
                    p,
                    r,
                    12.0,
                    if active {
                        Color32::from_rgba_unmultiplied(168, 85, 247, 28)
                    } else if hot {
                        Color32::from_white_alpha(15)
                    } else {
                        Color32::from_white_alpha(8)
                    },
                    if active {
                        Color32::from_rgba_unmultiplied(168, 85, 247, 185)
                    } else {
                        Color32::from_white_alpha(16)
                    },
                );

                let sample_c = pos2(r.center().x, r.top() + 34.0);
                match style {
                    ClockStyle::Pixel => {
                        p.text(
                            sample_c + vec2(0.0, 1.0),
                            Align2::CENTER_CENTER,
                            "09:41",
                            FontId::new(19.0, FontFamily::Name("Silkscreen".into())),
                            Color32::from_rgba_unmultiplied(168, 85, 247, 130),
                        );
                        p.text(
                            sample_c,
                            Align2::CENTER_CENTER,
                            "09:41",
                            FontId::new(19.0, FontFamily::Name("Silkscreen".into())),
                            Color32::WHITE,
                        );
                    }
                    ClockStyle::Minecraft => {
                        p.text(
                            sample_c,
                            Align2::CENTER_CENTER,
                            "09:41",
                            FontId::new(20.0, FontFamily::Name("Minecraftia".into())),
                            Color32::WHITE,
                        );
                    }
                    ClockStyle::Ios => {
                        label(p, sample_c, Align2::CENTER_CENTER, "9:41", 26.0, true, Color32::WHITE);
                    }
                    ClockStyle::PixelG => {
                        label(p, sample_c - vec2(0.0, 9.0), Align2::CENTER_CENTER, "09", 18.0, true, Color32::from_rgb(196, 181, 253));
                        label(p, sample_c + vec2(0.0, 9.0), Align2::CENTER_CENTER, "41", 18.0, true, Color32::WHITE);
                    }
                    ClockStyle::OneUi => {
                        label(p, sample_c, Align2::CENTER_CENTER, "09:41", 25.0, false, Color32::WHITE);
                    }
                    ClockStyle::Mond => {
                        label(
                            p,
                            sample_c,
                            Align2::CENTER_CENTER,
                            if en { "T U E S D A Y" } else { "M A R T E S" },
                            10.5,
                            true,
                            Color32::WHITE,
                        );
                    }
                    ClockStyle::Words => {
                        label(
                            p,
                            sample_c - vec2(0.0, 8.5),
                            Align2::CENTER_CENTER,
                            if en { "it's" } else { "son las" },
                            11.5,
                            false,
                            Color32::WHITE,
                        );
                        label(
                            p,
                            sample_c + vec2(0.0, 8.0),
                            Align2::CENTER_CENTER,
                            if en { "nine" } else { "nueve" },
                            16.5,
                            true,
                            Color32::WHITE,
                        );
                    }
                    ClockStyle::Ring => {
                        p.circle_stroke(sample_c, 19.0, Stroke::new(2.0, Color32::from_white_alpha(36)));
                        let arc: Vec<Pos2> = (0..=16)
                            .map(|k| {
                                let a = -std::f32::consts::FRAC_PI_2 + (k as f32 / 16.0) * std::f32::consts::PI;
                                sample_c + vec2(a.cos(), a.sin()) * 19.0
                            })
                            .collect();
                        p.add(egui::Shape::line(arc, Stroke::new(2.2, VIOLET)));
                        label(p, sample_c, Align2::CENTER_CENTER, "9:41", 11.5, false, Color32::WHITE);
                    }
                }

                label(
                    p,
                    pos2(r.center().x, r.bottom() - 15.0),
                    Align2::CENTER_CENTER,
                    &t(name),
                    11.0,
                    true,
                    Color32::from_rgb(203, 213, 225),
                );
                if resp.clicked() {
                    self.clock_snapshot.style = style;
                    cmd.app = Some(AppAction::ClockStyle(style));
                    self.dirty = true;
                }
            }
        }

        // Escala del reloj card
        {
            let desc_tr = t("Redimensiona proporcionalmente todos los estilos de reloj (también con Ctrl + Rueda o arrastrando la esquina).");
            let text_w = (w - 236.0).max(110.0);
            let dg = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, text_w);
            let h = (38.0 + dg.size().y).max(66.0);
            let (card, hr) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            scroll_to(ui, &mut self.dialog.result_focus, "clock-scale", card);
            if hr.contains_pointer() {
                ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
            }
            label(ui.painter(), card.min + vec2(14.0, 11.0), Align2::LEFT_TOP, &t("Escala del reloj"), 13.5, true, INK);
            ui.painter().galley(card.min + vec2(14.0, 32.0), dg, MUTED);

            let reset_r = Rect::from_center_size(pos2(card.right() - 24.0, card.center().y), Vec2::splat(26.0));
            let val_pos = pos2(reset_r.left() - 10.0, card.center().y);
            let slider_r = Rect::from_min_size(pos2(reset_r.left() - 190.0, card.center().y - 10.0), vec2(130.0, 20.0));

            let mut pct = ((self.clock_snapshot.scale * 100.0).round() as i32).clamp(50, 250);
            if purple_slider_i32(ui, slider_r, "clk-scale-sl", &mut pct, 50..=250, 5) {
                let sc = pct as f32 / 100.0;
                self.clock_snapshot.scale = sc;
                cmd.app = Some(AppAction::ClockScale(sc));
                self.dirty = true;
            }
            label(
                ui.painter(),
                val_pos,
                Align2::RIGHT_CENTER,
                &format!("{pct}%"),
                13.0,
                true,
                Color32::from_rgb(196, 181, 253),
            );
            let rst = ui
                .interact(reset_r, ui.id().with("clk-scale-rst"), Sense::click())
                ;
            outline(
                ui.painter(),
                reset_r,
                6.0,
                if rst.hovered() {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 56)
                } else {
                    Color32::from_white_alpha(13)
                },
                if rst.hovered() {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 140)
                } else {
                    Color32::from_white_alpha(30)
                },
            );
            let rc = reset_r.center();
            let arc: Vec<Pos2> = (2..=22)
                .map(|k| {
                    let a = -std::f32::consts::PI * 0.75 + (k as f32 / 24.0) * std::f32::consts::TAU;
                    rc + vec2(a.cos(), a.sin()) * 5.2
                })
                .collect();
            let ic_col = if rst.hovered() { Color32::WHITE } else { Color32::from_white_alpha(175) };
            ui.painter().add(egui::Shape::line(arc, Stroke::new(1.5, ic_col)));
            ui.painter().add(egui::Shape::line(
                vec![rc + vec2(-5.5, -5.5), rc + vec2(-5.5, -1.8), rc + vec2(-1.8, -1.8)],
                Stroke::new(1.5, ic_col),
            ));
            if rst.clicked() {
                self.clock_snapshot.scale = 1.0;
                cmd.app = Some(AppAction::ClockScale(1.0));
                self.dirty = true;
            }
        }

        // Formato de hora card (12h / 24h segmented + AM/PM toggle pill)
        {
            let desc_tr = t("Elige formato de 12 o 24 horas y si mostrar el indicador AM/PM.");
            let text_w = (w - 220.0).max(110.0);
            let dg = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, text_w);
            let h = (38.0 + dg.size().y).max(64.0);
            let (card, hr) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            if hr.contains_pointer() {
                ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
            }
            label(ui.painter(), card.min + vec2(14.0, 11.0), Align2::LEFT_TOP, &t("Formato de hora"), 13.5, true, INK);
            ui.painter().galley(card.min + vec2(14.0, 32.0), dg, MUTED);

            let is_24 = self.clock_snapshot.clock_24h;
            let ampm_w = 74.0;
            let ampm_r = Rect::from_min_size(pos2(card.right() - 14.0 - ampm_w, card.center().y - 14.0), vec2(ampm_w, 28.0));
            let seg_w = 104.0;
            let seg_r = Rect::from_min_size(pos2(ampm_r.left() - 8.0 - seg_w, card.center().y - 15.0), vec2(seg_w, 30.0));
            outline(ui.painter(), seg_r, 9.0, Color32::from_white_alpha(10), Color32::from_white_alpha(22));

            let half_w = (seg_w - 9.0) * 0.5;
            for (idx, (cap, val24)) in [("12h", false), ("24h", true)].into_iter().enumerate() {
                let b = Rect::from_min_size(
                    pos2(seg_r.left() + 3.0 + idx as f32 * (half_w + 3.0), seg_r.top() + 3.0),
                    vec2(half_w, 24.0),
                );
                let active = is_24 == val24;
                let r = ui.interact(b, ui.id().with(("seg-h", idx)), Sense::click());
                if active {
                    outline(
                        ui.painter(),
                        b,
                        7.0,
                        Color32::from_rgba_unmultiplied(156, 68, 240, 185),
                        Color32::from_rgba_unmultiplied(216, 180, 254, 95),
                    );
                } else if r.hovered() {
                    ui.painter().rect_filled(b, 7.0, Color32::from_white_alpha(15));
                }
                label(
                    ui.painter(),
                    b.center(),
                    Align2::CENTER_CENTER,
                    cap,
                    12.0,
                    true,
                    if active || r.hovered() { Color32::WHITE } else { Color32::from_white_alpha(160) },
                );
                if r.clicked() && is_24 != val24 {
                    self.clock_snapshot.clock_24h = val24;
                    cmd.app = Some(AppAction::Clock24h(val24));
                    self.dirty = true;
                }
            }

            let am_disabled = self.clock_snapshot.clock_24h;
            let am_on = self.ui_settings.clock_show_ampm;
            let am_resp = ui.interact(
                ampm_r,
                ui.id().with("ampm-pill"),
                if am_disabled { Sense::hover() } else { Sense::click() },
            );
            let alpha_mul = if am_disabled { 0.38 } else { 1.0 };
            outline(
                ui.painter(),
                ampm_r,
                9.0,
                if am_on && !am_disabled {
                    Color32::from_rgba_unmultiplied(156, 68, 240, 96)
                } else {
                    Color32::from_white_alpha((14.0 * alpha_mul) as u8)
                },
                if am_on && !am_disabled {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 155)
                } else {
                    Color32::from_white_alpha((32.0 * alpha_mul) as u8)
                },
            );
            let dot_c = pos2(ampm_r.left() + 14.0, ampm_r.center().y);
            if am_on && !am_disabled {
                ui.painter().circle_filled(dot_c, 5.0, Color32::from_rgba_unmultiplied(168, 85, 247, 85));
                ui.painter().circle_filled(dot_c, 3.0, VIOLET);
            } else {
                ui.painter().circle_filled(dot_c, 3.0, Color32::from_white_alpha((80.0 * alpha_mul) as u8));
            }
            label(
                ui.painter(),
                pos2(ampm_r.left() + 24.0, ampm_r.center().y),
                Align2::LEFT_CENTER,
                "AM/PM",
                11.5,
                true,
                Color32::WHITE.gamma_multiply(if am_on && !am_disabled { 0.96 } else { 0.65 * alpha_mul }),
            );
            if !am_disabled && am_resp.clicked() {
                self.ui_settings.clock_show_ampm = !am_on;
                self.save_ui_settings();
            }
        }

        // Formato de fecha card
        {
            let desc_tr = t("Personaliza cómo se muestra la fecha debajo de la hora.");
            let text_w = (w - 238.0).max(110.0);
            let dg = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, text_w);
            let h = (38.0 + dg.size().y).max(64.0);
            let (card, hr) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            if hr.contains_pointer() {
                ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
            }
            label(ui.painter(), card.min + vec2(14.0, 11.0), Align2::LEFT_TOP, &t("Formato de fecha"), 13.5, true, INK);
            ui.painter().galley(card.min + vec2(14.0, 32.0), dg, MUTED);

            let mut selected_fmt = self
                .ui_settings
                .clock_date_override
                .unwrap_or(ClockDateFormat::MonthDayYear);
            let prev = selected_fmt;
            let cb_rect = Rect::from_min_size(pos2(card.right() - 220.0, card.center().y - 15.0), vec2(206.0, 30.0));
            ui.scope_builder(UiBuilder::new().max_rect(cb_rect), |ui| {
                egui::ComboBox::from_id_salt("clock-date-fmt")
                    .width(cb_rect.width())
                    .selected_text(t(selected_fmt.label()).into_owned())
                    .show_ui(ui, |ui| {
                        for &(fmt, lbl) in &ClockDateFormat::ALL {
                            ui.selectable_value(&mut selected_fmt, fmt, t(lbl).into_owned());
                        }
                    });
            });
            if selected_fmt != prev {
                self.ui_settings.clock_date_override = Some(selected_fmt);
                self.save_ui_settings();
            }
        }

        // -----------------------------------------------------------------
        // PILL 2: VISOR DE INSTANCIAS
        // -----------------------------------------------------------------
        ui.add_space(10.0);
        ui.add_space(6.0);
        {
            let desc_tr = t("Muestra el carrusel y la barra de filtros en la pantalla de inicio. Desactívalo para ocultarlo y dejar el fondo completamente despejado.");
            let dg = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, (w - 64.0).max(80.0));
            let card_h = 12.0 + 29.0 + 6.0 + dg.size().y + 10.0;
            let (card, hr) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
            scroll_to(ui, &mut self.dialog.result_focus, "home-instances", card);
            if hr.contains_pointer() {
                ui.painter().rect_filled(card, 10.0, Color32::from_white_alpha(8));
            }
            paint_header_pill(ui.painter(), card.min + vec2(14.0, 10.0), 1, "Visor de instancias", border_phase);
            ui.painter().galley(card.min + vec2(14.0, 46.0), dg, MUTED);
            let cb = Rect::from_center_size(pos2(card.right() - 24.0, card.center().y), Vec2::splat(20.0));
            let mut show_inst = self.ui_settings.show_home_instances;
            if cyber_checkbox(ui, cb, "cb-show-inst", &mut show_inst) {
                self.ui_settings.show_home_instances = show_inst;
                if !show_inst {
                    self.home_grid.clear_cache();
                    self.grid_trim_pending = true;
                }
                self.save_ui_settings();
            }
        }

        let mut autohide = self.ui_settings.autohide_home_instances;
        if switch_card(
            ui,
            &mut self.dialog.result_focus,
            "autohide-instances",
            "Ocultar visor automáticamente",
            "Oculta el carrusel y la barra superior tras 2 segundos sin interacción. Permanecen visibles mientras el ratón esté en su zona o uses sus controles con el teclado.",
            &mut autohide,
            false,
        ) {
            self.ui_settings.autohide_home_instances = autohide;
            self.save_ui_settings();
            cmd.app = Some(AppAction::HomeAutohideChanged);
        }

        self.appearance_presets_and_grid_ui(ui);

        // -----------------------------------------------------------------
        // PILL 3: ANIMACIÓN DE LAS VENTANAS
        // -----------------------------------------------------------------
        ui.add_space(10.0);
        ui.add_space(6.0);
        {
            let desc_tr = t("Cómo se abren y se cierran todas las ventanas del launcher. Pulsa una para verla.");
            let dg = ui.painter().layout(desc_tr.into_owned(), font(11.5, false), MUTED, (w - 30.0).max(80.0));
            let card_h = 12.0 + 29.0 + 6.0 + dg.size().y + 8.0;
            let (card, _) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
            scroll_to(ui, &mut self.dialog.result_focus, "window-anim", card);
            paint_header_pill(ui.painter(), card.min + vec2(14.0, 10.0), 2, "Animación de las ventanas", border_phase);
            ui.painter().galley(card.min + vec2(14.0, 46.0), dg, MUTED);
        }

        self.window_anim_grid_ui(ui, cmd);
    }
}

fn purple_slider_i32(
    ui: &mut Ui,
    rect: Rect,
    id_salt: impl std::hash::Hash,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    step: i32,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let resp = ui.interact(rect.expand(4.0), ui.id().with(id_salt), Sense::click_and_drag());
    let mut changed = false;
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let frac = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let raw = min as f32 + frac * (max - min) as f32;
        let stepped = if step > 1 {
            (((raw - min as f32) / step as f32).round() as i32 * step + min).clamp(min, max)
        } else {
            (raw.round() as i32).clamp(min, max)
        };
        if stepped != *value {
            *value = stepped;
            changed = true;
        }
    }
    let frac = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - 2.5), vec2(rect.width(), 5.0));
    let p = ui.painter();
    p.rect_filled(track, 3.0, Color32::from_white_alpha(28));
    let fill_w = (track.width() * frac).max(3.0);
    p.rect_filled(
        Rect::from_min_size(track.min, vec2(fill_w, track.height())),
        3.0,
        VIOLET,
    );
    let knob = pos2(track.left() + track.width() * frac, track.center().y);
    if resp.hovered() || resp.dragged() {
        p.circle_filled(knob, 9.5, Color32::from_rgba_unmultiplied(168, 85, 247, 65));
    }
    p.circle_filled(knob, 6.5, Color32::WHITE);
    p.circle_stroke(knob, 6.5, Stroke::new(1.8, VIOLET));
    changed
}

impl Profile {
    fn appearance_presets_and_grid_ui(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let enabled = self.ui_settings.show_home_instances;
        let dim_mul = if enabled { 1.0 } else { 0.38 };

        {
            let desc_tr = t("Personaliza el diseño del carrusel horizontal y la barra de filtros superior. Pulsa un preset para aplicarlo en tiempo real.");
            let dg = ui.painter().layout(
                desc_tr.into_owned(),
                font(11.5, false),
                MUTED.gamma_multiply(dim_mul),
                (w - 28.0).max(80.0),
            );
            let h = 34.0 + dg.size().y + 8.0;
            let (card, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            label(
                ui.painter(),
                card.min + vec2(14.0, 10.0),
                Align2::LEFT_TOP,
                &t("Diseño del visor de instancias"),
                13.5,
                true,
                INK.gamma_multiply(dim_mul),
            );
            ui.painter().galley(card.min + vec2(14.0, 31.0), dg, MUTED.gamma_multiply(dim_mul));
        }

        let gap = 12.0;
        let cell_w = ((w - gap) * 0.5).max(120.0);
        let cell_h = 104.0;
        let (pgrid, _) = ui.allocate_exact_size(vec2(w, cell_h), Sense::hover());
        for (i, (preset, name, tag)) in [
            (InstancePreset::Coverflow, "Carrusel 3D Coverflow", "Predeterminado"),
            (InstancePreset::Grid, "Cuadrícula Grid", "Escritorio / Bloques"),
        ]
        .into_iter()
        .enumerate()
        {
            let base = Rect::from_min_size(pos2(pgrid.left() + i as f32 * (cell_w + gap), pgrid.top()), vec2(cell_w, cell_h));
            let resp = ui.interact(
                base,
                ui.id().with(("inst-preset", i)),
                if enabled { Sense::click() } else { Sense::hover() },
            );
            let hot = enabled && resp.hovered();
            let active = self.ui_settings.instance_preset == preset;
            let r = if hot && !active { base.translate(vec2(0.0, -2.0)) } else { base };
            let p = ui.painter();
            outline(
                p,
                r,
                12.0,
                if active {
                    Color32::from_rgba_unmultiplied(168, 85, 247, (32.0 * dim_mul) as u8)
                } else if hot {
                    Color32::from_white_alpha(15)
                } else {
                    Color32::from_white_alpha((8.0 * dim_mul) as u8)
                },
                if active {
                    Color32::from_rgba_unmultiplied(168, 85, 247, (195.0 * dim_mul) as u8)
                } else if hot {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 115)
                } else {
                    Color32::from_white_alpha((20.0 * dim_mul) as u8)
                },
            );
            let pc = pos2(r.center().x, r.top() + 31.0);
            if preset == InstancePreset::Coverflow {
                for (dx, cw, ch, alpha) in [
                    (-34.0, 14.0, 16.0, 75),
                    (-18.0, 17.0, 21.0, 130),
                    (0.0, 24.0, 28.0, 240),
                    (18.0, 17.0, 21.0, 130),
                    (34.0, 14.0, 16.0, 75),
                ] {
                    let cr = Rect::from_center_size(pc + vec2(dx, 0.0), vec2(cw, ch));
                    outline(
                        p,
                        cr,
                        3.5,
                        Color32::from_rgba_unmultiplied(124, 58, 237, ((alpha as f32 * 0.45) * dim_mul) as u8),
                        Color32::from_rgba_unmultiplied(192, 132, 252, (alpha as f32 * dim_mul) as u8),
                    );
                }
            } else {
                for gy in [-8.0_f32, 8.0] {
                    for gx in [-18.0_f32, -6.0, 6.0, 18.0] {
                        let br = Rect::from_center_size(pc + vec2(gx, gy), Vec2::splat(9.5));
                        outline(
                            p,
                            br,
                            2.5,
                            Color32::from_rgba_unmultiplied(168, 85, 247, (78.0 * dim_mul) as u8),
                            Color32::from_rgba_unmultiplied(216, 180, 254, (195.0 * dim_mul) as u8),
                        );
                    }
                }
            }
            label(
                p,
                pos2(r.center().x, r.top() + 65.0),
                Align2::CENTER_CENTER,
                &t(name),
                11.5,
                true,
                Color32::from_rgb(203, 213, 225).gamma_multiply(dim_mul),
            );
            let tag_up = t(tag).to_uppercase();
            let tg = p.layout_no_wrap(tag_up.clone(), font(9.0, true), VIOLET_LIGHT);
            let tag_r = Rect::from_center_size(pos2(r.center().x, r.top() + 85.0), vec2(tg.size().x + 12.0, 16.0));
            p.rect_filled(tag_r, 4.0, Color32::from_rgba_unmultiplied(168, 85, 247, (38.0 * dim_mul) as u8));
            label(p, tag_r.center(), Align2::CENTER_CENTER, &tag_up, 9.0, true, VIOLET_LIGHT.gamma_multiply(dim_mul));

            if enabled && resp.clicked() && self.ui_settings.instance_preset != preset {
                self.set_instance_preset(preset == InstancePreset::Grid);
            }
        }

        if self.ui_settings.instance_preset == InstancePreset::Grid {
            self.grid_settings_card_ui(ui, w);
        }
    }
}

impl Profile {
    fn grid_settings_card_ui(&mut self, ui: &mut Ui, w: f32) {
        ui.add_space(6.0);
        let mut changed = false;
        let frame = egui::Frame::NONE
            .fill(Color32::from_rgba_unmultiplied(22, 16, 38, 155))
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(168, 85, 247, 68)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(16, 14));
        frame.show(ui, |ui| {
            ui.set_width((w - 34.0).max(120.0));
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                for dy in [-3.8_f32, 3.8] {
                    for dx in [-3.8_f32, 3.8] {
                        ui.painter().rect_stroke(
                            Rect::from_center_size(ic_r.center() + vec2(dx, dy), Vec2::splat(5.5)),
                            1.2,
                            Stroke::new(1.4, VIOLET),
                            StrokeKind::Inside,
                        );
                    }
                }
                ui.label(text(&t("Configuraciones de Cuadrícula Grid"), 13.0, true, INK));
                let btxt = t("Personalización").to_uppercase();
                let bg = ui.painter().layout_no_wrap(btxt.clone(), font(9.5, true), VIOLET_LIGHT);
                let (br, _) = ui.allocate_exact_size(vec2(bg.size().x + 14.0, 18.0), Sense::hover());
                outline(
                    ui.painter(),
                    br,
                    9.0,
                    Color32::from_rgba_unmultiplied(168, 85, 247, 45),
                    Color32::from_rgba_unmultiplied(168, 85, 247, 78),
                );
                label(ui.painter(), br.center(), Align2::CENTER_CENTER, &btxt, 9.5, true, VIOLET_LIGHT);
            });
            ui.label(text(
                &t("Ajusta columnas, filas, espaciado, esquinas de bloques, modo escritorio libre con arrastre y grupos."),
                11.0,
                false,
                MUTED,
            ));
            ui.add_space(4.0);

            grid_row_combo(
                ui,
                "Modo de colocación",
                "Grilla fija organizada o escritorio libre estilo Windows",
                "hgs-mode",
                &mut self.ui_settings.grid.mode,
                &[
                    (GridMode::Grid, "Cuadrícula alineada (Grilla)"),
                    (GridMode::Free, "Escritorio libre (Arrastra los iconos donde quieras)"),
                ],
                &mut changed,
            );

            if self.ui_settings.grid.mode == GridMode::Free {
                changed |= grid_row_toggle(
                    ui,
                    "hgs-snap",
                    "Alinear iconos a la cuadrícula",
                    "Ajusta los iconos a una rejilla invisible al soltarlos (como en el escritorio de Windows)",
                    &mut self.ui_settings.grid.snap,
                );
                changed |= grid_row_toggle(
                    ui,
                    "hgs-auto-arr",
                    "Organizar iconos automáticamente",
                    "Mantiene los iconos en orden consecutivo. Desactívalo para moverlos libremente por la cuadrícula.",
                    &mut self.ui_settings.grid.auto_arrange,
                );
            }

            if self.ui_settings.grid.mode == GridMode::Grid || self.ui_settings.grid.auto_arrange {
                grid_row_combo(
                    ui,
                    "Orientación del flujo",
                    "Distribución de iconos en columnas en el lateral izquierdo o filas",
                    "hgs-flow",
                    &mut self.ui_settings.grid.flow,
                    &[
                        (GridFlow::Horizontal, "Horizontal (De izquierda a derecha, 8 columnas)"),
                        (GridFlow::Vertical, "Vertical (En columnas hacia abajo)"),
                    ],
                    &mut changed,
                );

                ui.columns(2, |cols| {
                    cols[0].label(text(&t("Columnas"), 11.5, true, INK));
                    let cur_c = self.ui_settings.grid.cols;
                    let c_lbl = match cur_c {
                        0 => "Automático",
                        1 => "1 Columna (Lista vertical)",
                        2 => "2 Columnas",
                        3 => "3 Columnas",
                        4 => "4 Columnas",
                        5 => "5 Columnas",
                        6 => "6 Columnas",
                        _ => "8 Columnas",
                    };
                    egui::ComboBox::from_id_salt("hgs-cols")
                        .width(cols[0].available_width())
                        .selected_text(t(c_lbl).into_owned())
                        .show_ui(&mut cols[0], |ui| {
                            for (v, l) in [
                                (0, "Automático"),
                                (1, "1 Columna (Lista vertical)"),
                                (2, "2 Columnas"),
                                (3, "3 Columnas"),
                                (4, "4 Columnas"),
                                (5, "5 Columnas"),
                                (6, "6 Columnas"),
                                (8, "8 Columnas"),
                            ] {
                                if ui.selectable_value(&mut self.ui_settings.grid.cols, v, t(l).into_owned()).changed() {
                                    changed = true;
                                }
                            }
                        });

                    cols[1].label(text(&t("Filas"), 11.5, true, INK));
                    let cur_r = self.ui_settings.grid.rows;
                    let r_lbl = match cur_r {
                        0 => "Automático",
                        1 => "1 Fila (Tira horizontal)",
                        2 => "2 Filas",
                        3 => "3 Filas",
                        4 => "4 Filas",
                        _ => "5 Filas",
                    };
                    egui::ComboBox::from_id_salt("hgs-rows")
                        .width(cols[1].available_width())
                        .selected_text(t(r_lbl).into_owned())
                        .show_ui(&mut cols[1], |ui| {
                            for (v, l) in [
                                (0, "Automático"),
                                (1, "1 Fila (Tira horizontal)"),
                                (2, "2 Filas"),
                                (3, "3 Filas"),
                                (4, "4 Filas"),
                                (5, "5 Filas"),
                            ] {
                                if ui.selectable_value(&mut self.ui_settings.grid.rows, v, t(l).into_owned()).changed() {
                                    changed = true;
                                }
                            }
                        });
                });
            }

            let mut gap_v = i32::from(self.ui_settings.grid.gap);
            if grid_row_slider(
                ui,
                "hgs-gap",
                "Separación entre iconos",
                "Distancia y margen entre bloques",
                &format!("{gap_v}px"),
                &mut gap_v,
                8..=48,
                2,
            ) {
                self.ui_settings.grid.gap = gap_v as u8;
                changed = true;
            }

            let mut rad_v = i32::from(self.ui_settings.grid.radius);
            if grid_row_slider(
                ui,
                "hgs-rad",
                "Redondeo del bloque",
                "0px para bloque Minecraft pixel puro hasta 24px redondeado",
                &format!("{rad_v}px"),
                &mut rad_v,
                0..=24,
                1,
            ) {
                self.ui_settings.grid.radius = rad_v as u8;
                changed = true;
            }

            {
                let rw = ui.available_width();
                let (row, _) = ui.allocate_exact_size(vec2(rw, 64.0), Sense::hover());
                outline(ui.painter(), row, 10.0, Color32::from_white_alpha(5), Color32::from_white_alpha(11));
                let t_rect = label(ui.painter(), row.min + vec2(10.0, 12.0), Align2::LEFT_TOP, &t("Tamaño del icono"), 11.5, true, INK);
                val_pill(ui.painter(), pos2(t_rect.right() + 8.0, row.top() + 11.0), &format!("{}px", self.ui_settings.grid.size));
                label(
                    &ui.painter().with_clip_rect(row.with_max_x(row.right() - 220.0)),
                    row.min + vec2(10.0, 34.0),
                    Align2::LEFT_TOP,
                    &t("Ajusta libremente el tamaño de los bloques (36px a 140px)"),
                    10.0,
                    false,
                    PLACEHOLDER,
                );
                let pills = [(44_u8, "Pequeño"), (64, "Mediano"), (88, "Grande"), (120, "Enorme")];
                let mut px = row.right() - 10.0;
                for &(sz, pname) in pills.iter().rev() {
                    let ptr = t(pname);
                    let pg = ui.painter().layout_no_wrap(ptr.clone().into_owned(), font(10.0, true), INK);
                    let pw = pg.size().x + 14.0;
                    px -= pw;
                    let pr = Rect::from_min_size(pos2(px, row.top() + 8.0), vec2(pw, 20.0));
                    px -= 4.0;
                    let active = self.ui_settings.grid.size == sz;
                    let resp = ui.interact(pr, ui.id().with(("sz-pill", sz)), Sense::click());
                    outline(
                        ui.painter(),
                        pr,
                        6.0,
                        if active {
                            Color32::from_rgba_unmultiplied(168, 85, 247, 90)
                        } else if resp.hovered() {
                            Color32::from_rgba_unmultiplied(168, 85, 247, 50)
                        } else {
                            Color32::from_white_alpha(10)
                        },
                        if active { VIOLET } else { Color32::from_white_alpha(20) },
                    );
                    label(ui.painter(), pr.center(), Align2::CENTER_CENTER, &ptr, 10.0, true, if active { Color32::WHITE } else { MUTED });
                    if resp.clicked() {
                        self.ui_settings.grid.size = sz;
                        changed = true;
                    }
                }
                let sl = Rect::from_min_size(pos2(row.right() - 170.0, row.bottom() - 24.0), vec2(160.0, 18.0));
                let mut sz_v = i32::from(self.ui_settings.grid.size);
                if purple_slider_i32(ui, sl, "hgs-sz-sl", &mut sz_v, 36..=140, 4) {
                    self.ui_settings.grid.size = sz_v as u8;
                    changed = true;
                }
            }

            grid_row_combo(
                ui,
                "Criterio de ordenación",
                "Orden en el que se presentan las instancias",
                "hgs-sort",
                &mut self.ui_settings.grid.sort,
                &GridSort::ALL,
                &mut changed,
            );

            if self.ui_settings.grid.mode == GridMode::Grid || self.ui_settings.grid.auto_arrange {
                grid_row_combo(
                    ui,
                    "Agrupar instancias",
                    "Separar con encabezados visuales por versión, loader o favoritas",
                    "hgs-group",
                    &mut self.ui_settings.grid.group_by,
                    &GridGroup::ALL,
                    &mut changed,
                );
            } else {
                let rw = ui.available_width();
                let (row, _) = ui.allocate_exact_size(vec2(rw, 50.0), Sense::hover());
                outline(ui.painter(), row, 10.0, Color32::from_white_alpha(5), Color32::from_white_alpha(11));
                label(ui.painter(), row.min + vec2(10.0, 10.0), Align2::LEFT_TOP, &t("Reorganizar iconos libres"), 11.5, true, INK);
                label(
                    &ui.painter().with_clip_rect(row.with_max_x(row.right() - 165.0)),
                    row.min + vec2(10.0, 29.0),
                    Align2::LEFT_TOP,
                    &t("Restaura y alinea todos los iconos automáticamente a una cuadrícula limpia"),
                    10.0,
                    false,
                    PLACEHOLDER,
                );
                let btn = Rect::from_min_size(pos2(row.right() - 154.0, row.center().y - 14.0), vec2(144.0, 28.0));
                let br = ui.interact(btn, ui.id().with("hgs-reset-pos"), Sense::click());
                outline(
                    ui.painter(),
                    btn,
                    8.0,
                    if br.hovered() {
                        Color32::from_rgba_unmultiplied(168, 85, 247, 65)
                    } else {
                        Color32::from_rgba_unmultiplied(168, 85, 247, 32)
                    },
                    Color32::from_rgba_unmultiplied(168, 85, 247, if br.hovered() { 180 } else { 105 }),
                );
                label(ui.painter(), btn.center(), Align2::CENTER_CENTER, &t("Alinear a cuadrícula"), 11.0, true, Color32::WHITE);
                if br.clicked() {
                    GridState::reset_free_positions(&mut self.ui_settings.grid);
                    changed = true;
                }
            }
        });
        if changed {
            self.save_ui_settings();
            self.dirty = true;
        }
    }
}

fn wa_sample_color(anim: WindowAnim, u: f32, v: f32, alpha: f32) -> Color32 {
    let lerp_rgb = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let rgb = match anim {
        WindowAnim::Crt | WindowAnim::Flip => {
            // linear-gradient(135deg, #7c3aed, #38bdf8)
            lerp_rgb([124., 58., 237.], [56., 189., 248.], (u + v) * 0.5)
        }
        WindowAnim::Iris => {
            // linear-gradient(135deg, #e9c98c, #989fe3)
            lerp_rgb([233., 201., 140.], [152., 159., 227.], (u + v) * 0.5)
        }
        WindowAnim::Hexaflux => {
            // conic-gradient(#a8b2f2, #9adcd6, #a8b2f2)
            let ang = (v - 0.5).atan2(u - 0.5) / std::f32::consts::TAU + 0.5;
            let k = 1.0 - (2.0 * ang - 1.0).abs();
            lerp_rgb([168., 178., 242.], [154., 220., 214.], k)
        }
        WindowAnim::Gate => {
            // linear-gradient(90deg, #8f9bd8 0 49%, #dfe6ff 49% 51%, #8f9bd8 51%)
            let seam = (1.0 - ((u - 0.5).abs() / 0.035)).clamp(0.0, 1.0);
            lerp_rgb([143., 155., 216.], [223., 230., 255.], seam)
        }
        WindowAnim::Warp => {
            // radial-gradient(ellipse at 50% 50%, #e4ecff, #7c74d6 70%)
            let dx = (u - 0.5) * 2.0;
            let dy = (v - 0.5) * 2.0;
            let r = (dx * dx + dy * dy).sqrt() / 0.70;
            lerp_rgb([228., 236., 255.], [124., 116., 214.], r)
        }
    };
    Color32::from_rgba_unmultiplied(
        rgb[0].round() as u8,
        rgb[1].round() as u8,
        rgb[2].round() as u8,
        (255.0 * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

fn paint_wa_polygon(p: &Painter, base: Rect, pts: &[Pos2], anim: WindowAnim, alpha: f32) {
    if pts.len() < 3 || alpha <= 0.01 {
        return;
    }
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    for pt in pts {
        cx += pt.x;
        cy += pt.y;
    }
    let center = pos2(cx / pts.len() as f32, cy / pts.len() as f32);
    let mut mesh = egui::Mesh::default();
    let uv = |pt: Pos2| {
        (
            ((pt.x - base.left()) / base.width().max(1.0)).clamp(0.0, 1.0),
            ((pt.y - base.top()) / base.height().max(1.0)).clamp(0.0, 1.0),
        )
    };
    let (cu, cv) = uv(center);
    mesh.colored_vertex(center, wa_sample_color(anim, cu, cv, alpha));
    for &pt in pts {
        let (u, v) = uv(pt);
        mesh.colored_vertex(pt, wa_sample_color(anim, u, v, alpha));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_wa_rounded(p: &Painter, r: Rect, radius: f32, anim: WindowAnim, alpha: f32) {
    if !r.is_positive() || alpha <= 0.01 {
        return;
    }
    let rad = radius.min(r.width() * 0.5).min(r.height() * 0.5);
    let steps = 5_usize;
    let corners = [
        (pos2(r.right() - rad, r.top() + rad), -90.0_f32),
        (pos2(r.right() - rad, r.bottom() - rad), 0.0_f32),
        (pos2(r.left() + rad, r.bottom() - rad), 90.0_f32),
        (pos2(r.left() + rad, r.top() + rad), 180.0_f32),
    ];
    let mut pts = Vec::with_capacity(corners.len() * (steps + 1));
    for (c, start_deg) in corners {
        for s in 0..=steps {
            let a = (start_deg + 90.0 * s as f32 / steps as f32).to_radians();
            pts.push(c + vec2(a.cos() * rad, a.sin() * rad));
        }
    }
    // Use a 6-column x 4-row grid for smooth radial/conic/seam shading inside rounded rect when at rest,
    // or clean fan when small. For Gate & Warp, paint a fine grid clipped to the rounded silhouette.
    if matches!(anim, WindowAnim::Gate | WindowAnim::Warp | WindowAnim::Hexaflux) && r.width() >= 8.0 && r.height() >= 8.0 {
        // Fine grid blended inside the rounded boundary
        let nx = 14_usize;
        let ny = 8_usize;
        let mut mesh = egui::Mesh::default();
        let q_clamp = |pt: Pos2| -> Pos2 {
            let dx = (pt.x - r.center().x).abs() - (r.width() * 0.5 - rad);
            let dy = (pt.y - r.center().y).abs() - (r.height() * 0.5 - rad);
            if dx > 0.0 && dy > 0.0 {
                let len = (dx * dx + dy * dy).sqrt();
                if len > rad && len > 0.001 {
                    let s = rad / len;
                    let sx = if pt.x >= r.center().x { 1.0 } else { -1.0 };
                    let sy = if pt.y >= r.center().y { 1.0 } else { -1.0 };
                    return pos2(
                        r.center().x + sx * (r.width() * 0.5 - rad + dx * s),
                        r.center().y + sy * (r.height() * 0.5 - rad + dy * s),
                    );
                }
            }
            pt
        };
        for iy in 0..=ny {
            let v = iy as f32 / ny as f32;
            for ix in 0..=nx {
                let u = ix as f32 / nx as f32;
                let pt = q_clamp(pos2(r.left() + u * r.width(), r.top() + v * r.height()));
                let u2 = ((pt.x - r.left()) / r.width()).clamp(0.0, 1.0);
                let v2 = ((pt.y - r.top()) / r.height()).clamp(0.0, 1.0);
                mesh.colored_vertex(pt, wa_sample_color(anim, u2, v2, alpha));
            }
        }
        let stride = (nx + 1) as u32;
        for iy in 0..ny as u32 {
            for ix in 0..nx as u32 {
                let i0 = iy * stride + ix;
                mesh.add_triangle(i0, i0 + 1, i0 + stride + 1);
                mesh.add_triangle(i0, i0 + stride + 1, i0 + stride);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    } else {
        paint_wa_polygon(p, r, &pts, anim, alpha);
    }
}

fn paint_wa_sample(p: &Painter, outer: Rect, anim: WindowAnim, hot: bool, reduced_motion: bool, phase: f32) {
    p.rect_filled(outer, 6.0, Color32::from_white_alpha(10));
    let base = outer.shrink(4.0);
    // Soft violet glow behind the mini window (matches `box-shadow: 0 0 10px rgba(124, 58, 237, 0.5)`)
    p.rect_filled(
        base.expand(2.5),
        6.0,
        Color32::from_rgba_unmultiplied(124, 58, 237, 46),
    );
    if !hot || reduced_motion {
        paint_wa_rounded(p, base, 4.0, anim, 1.0);
        return;
    }
    let clipped = p.with_clip_rect(outer);
    match anim {
        WindowAnim::Crt => {
            let (sx, sy, alpha) = if phase < 0.25 {
                let k = phase / 0.25;
                (0.02 + 0.98 * k, 0.04, k)
            } else if phase < 0.65 {
                let k = (phase - 0.25) / 0.40;
                (1.0, 0.04 + 0.96 * k, 1.0)
            } else {
                (1.0, 1.0, 1.0)
            };
            let r = Rect::from_center_size(
                base.center(),
                vec2((base.width() * sx).max(1.0), (base.height() * sy).max(1.0)),
            );
            paint_wa_rounded(&clipped, r, 4.0, anim, alpha);
        }
        WindowAnim::Flip => {
            let k = (phase / 0.65).clamp(0.0, 1.0);
            let e = crate::titlebar::ease(k, [0.16, 1.0, 0.3, 1.0]);
            let deg = -50.0 * (1.0 - e);
            let rad = deg.to_radians();
            let (s, c) = rad.sin_cos();
            let pivot = pos2(base.center().x, base.top());
            let map = |pt: Pos2| {
                let dx = pt.x - pivot.x;
                let dy = pt.y - pivot.y;
                let w = (1.0 - (dy * s) / 120.0).max(0.35);
                pos2(pivot.x + dx / w, pivot.y + (dy * c) / w)
            };
            let quad = [
                map(base.left_top()),
                map(base.right_top()),
                map(base.right_bottom()),
                map(base.left_bottom()),
            ];
            paint_wa_polygon(&clipped, base, &quad, anim, e);
        }
        WindowAnim::Iris => {
            let k = (phase / 0.70).clamp(0.0, 1.0);
            let e = crate::titlebar::ease(k, [0.16, 1.0, 0.3, 1.0]);
            let radius = 0.75 * e * (base.width().hypot(base.height()) * 0.70710678);
            if radius >= base.width().hypot(base.height()) * 0.5 {
                paint_wa_rounded(&clipped, base, 4.0, anim, e);
            } else if radius > 0.5 {
                let steps = 28_usize;
                let mut pts = Vec::with_capacity(steps);
                for i in 0..steps {
                    let a = std::f32::consts::TAU * i as f32 / steps as f32;
                    let pt = base.center() + vec2(a.cos() * radius, a.sin() * radius);
                    pts.push(pos2(
                        pt.x.clamp(base.left(), base.right()),
                        pt.y.clamp(base.top(), base.bottom()),
                    ));
                }
                paint_wa_polygon(&clipped, base, &pts, anim, e);
            }
        }
        WindowAnim::Hexaflux => {
            let p0 = [(0.50, 0.48), (0.52, 0.49), (0.52, 0.51), (0.50, 0.52), (0.48, 0.51), (0.48, 0.49)];
            let p1 = [(0.50, 0.10), (0.85, 0.30), (0.85, 0.70), (0.50, 0.90), (0.15, 0.70), (0.15, 0.30)];
            let p2 = [(0.00, 0.00), (1.00, 0.00), (1.00, 0.50), (1.00, 1.00), (0.00, 1.00), (0.00, 0.50)];
            let (poly, deg, alpha) = if phase < 0.30 {
                let k = crate::titlebar::ease(phase / 0.30, [0.16, 1.0, 0.3, 1.0]);
                let mut out = [(0.0, 0.0); 6];
                for i in 0..6 {
                    out[i] = (p0[i].0 + (p1[i].0 - p0[i].0) * k, p0[i].1 + (p1[i].1 - p0[i].1) * k);
                }
                (out, -30.0 + 18.0 * k, k)
            } else if phase < 0.70 {
                let k = crate::titlebar::ease((phase - 0.30) / 0.40, [0.16, 1.0, 0.3, 1.0]);
                let mut out = [(0.0, 0.0); 6];
                for i in 0..6 {
                    out[i] = (p1[i].0 + (p2[i].0 - p1[i].0) * k, p1[i].1 + (p2[i].1 - p1[i].1) * k);
                }
                (out, -12.0 * (1.0 - k), 1.0)
            } else {
                paint_wa_rounded(&clipped, base, 4.0, anim, 1.0);
                return;
            };
            let (s, c) = deg.to_radians().sin_cos();
            let pts: Vec<Pos2> = poly
                .iter()
                .map(|&(u, v)| {
                    let dx = (u - 0.5) * base.width();
                    let dy = (v - 0.5) * base.height();
                    base.center() + vec2(dx * c - dy * s, dx * s + dy * c)
                })
                .collect();
            paint_wa_polygon(&clipped, base, &pts, anim, alpha);
        }
        WindowAnim::Gate => {
            let (w_pct, k_pct, alpha) = if phase < 0.15 {
                let k = phase / 0.15;
                (0.01 * k, 0.02 * k, k)
            } else if phase < 0.35 {
                (0.01, 0.02, 1.0)
            } else if phase < 0.70 {
                let k = crate::titlebar::ease((phase - 0.35) / 0.35, [0.16, 1.0, 0.3, 1.0]);
                (0.01 + 0.61 * k, 0.02 + 0.08 * k, 1.0)
            } else {
                paint_wa_rounded(&clipped, base, 4.0, anim, 1.0);
                return;
            };
            let raw = [
                (0.5 - w_pct, 0.0),
                (0.5 + w_pct, 0.0),
                (0.5 + w_pct + k_pct, 0.5),
                (0.5 + w_pct, 1.0),
                (0.5 - w_pct, 1.0),
                (0.5 - w_pct - k_pct, 0.5),
            ];
            let pts: Vec<Pos2> = raw
                .iter()
                .map(|&(u, v)| {
                    pos2(
                        (base.left() + u * base.width()).clamp(base.left(), base.right()),
                        base.top() + v * base.height(),
                    )
                })
                .collect();
            paint_wa_polygon(&clipped, base, &pts, anim, alpha);
        }
        WindowAnim::Warp => {
            let (sx, sy, alpha) = if phase < 0.35 {
                let k = crate::titlebar::ease(phase / 0.35, [0.16, 1.0, 0.3, 1.0]);
                (0.15 + 1.45 * k, 0.04 + 0.46 * k, k)
            } else if phase < 0.60 {
                let k = crate::titlebar::ease((phase - 0.35) / 0.25, [0.16, 1.0, 0.3, 1.0]);
                (1.60 - 0.64 * k, 0.50 + 0.55 * k, 1.0)
            } else if phase < 0.80 {
                let k = crate::titlebar::ease((phase - 0.60) / 0.20, [0.16, 1.0, 0.3, 1.0]);
                (0.96 + 0.04 * k, 1.05 - 0.05 * k, 1.0)
            } else {
                (1.0, 1.0, 1.0)
            };
            let r = Rect::from_center_size(
                base.center(),
                vec2((base.width() * sx).max(1.0), (base.height() * sy).max(1.0)),
            );
            paint_wa_rounded(&clipped, r, 4.0, anim, alpha);
        }
    }
}

impl Profile {
    fn window_anim_grid_ui(&mut self, ui: &mut Ui, cmd: &mut Actions) {
        let w = ui.available_width();
        let cols = 4_usize;
        let gap = 10.0_f32;
        let cell_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).max(60.0);
        let cell_h = 74.0_f32;
        let rows = WindowAnim::ALL.len().div_ceil(cols);
        let (grid, _) = ui.allocate_exact_size(vec2(w, rows as f32 * cell_h + (rows - 1) as f32 * gap), Sense::hover());
        let cur = self.ui_settings.window_anim;
        let t_sec = ui.input(|i| i.time as f32);
        let reduced = self.reduced_motion;

        for (idx, &(anim, name)) in WindowAnim::ALL.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let base = Rect::from_min_size(
                pos2(grid.left() + col as f32 * (cell_w + gap), grid.top() + row as f32 * (cell_h + gap)),
                vec2(cell_w, cell_h),
            );
            let resp = ui
                .interact(base, ui.id().with(("wa-opt", idx)), Sense::click())
                ;
            let hot = resp.hovered();
            if hot && !reduced {
                ui.ctx().request_repaint();
            }
            let active = cur == anim;
            let r = if hot && !active && !reduced {
                base.translate(vec2(0.0, -2.0))
            } else {
                base
            };
            let p = ui.painter();
            if active {
                p.rect_filled(r.expand(2.0), 14.0, Color32::from_rgba_unmultiplied(168, 85, 247, 28));
            }
            outline(
                p,
                r,
                12.0,
                if active {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 28)
                } else if hot {
                    Color32::from_white_alpha(15)
                } else {
                    Color32::from_white_alpha(8)
                },
                if active {
                    Color32::from_rgba_unmultiplied(168, 85, 247, 185)
                } else {
                    Color32::from_white_alpha(16)
                },
            );

            let outer = Rect::from_center_size(pos2(r.center().x, r.top() + 27.0), vec2(46.0, 30.0));
            let phase = (t_sec / 0.95).fract();
            paint_wa_sample(p, outer, anim, hot, reduced, phase);

            label(
                &p.with_clip_rect(r.shrink2(vec2(3.0, 0.0))),
                pos2(r.center().x, r.bottom() - 14.0),
                Align2::CENTER_CENTER,
                &t(name),
                11.0,
                true,
                Color32::from_rgb(203, 213, 225),
            );

            if resp.clicked() {
                self.ui_settings.window_anim = anim;
                self.save_ui_settings();
                cmd.preview_window_anim = true;
                self.dirty = true;
            }
        }
    }
}

fn val_pill(p: &Painter, pos: Pos2, txt: &str) {
    let g = p.layout_no_wrap(txt.to_owned(), font(10.0, true), VIOLET);
    let r = Rect::from_min_size(pos, vec2(g.size().x + 12.0, 17.0));
    outline(
        p,
        r,
        6.0,
        Color32::from_rgba_unmultiplied(168, 85, 247, 36),
        Color32::from_rgba_unmultiplied(168, 85, 247, 72),
    );
    label(p, r.center(), Align2::CENTER_CENTER, txt, 10.0, true, VIOLET_LIGHT);
}

fn grid_row_toggle(ui: &mut Ui, key: &str, title: &str, hint: &str, value: &mut bool) -> bool {
    let rw = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(rw, 48.0), Sense::hover());
    outline(ui.painter(), row, 10.0, Color32::from_white_alpha(5), Color32::from_white_alpha(11));
    label(ui.painter(), row.min + vec2(10.0, 9.0), Align2::LEFT_TOP, &t(title), 11.5, true, INK);
    label(
        &ui.painter().with_clip_rect(row.with_max_x(row.right() - 42.0)),
        row.min + vec2(10.0, 28.0),
        Align2::LEFT_TOP,
        &t(hint),
        10.0,
        false,
        PLACEHOLDER,
    );
    let cb = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), Vec2::splat(20.0));
    cyber_checkbox(ui, cb, key, value)
}

fn grid_row_slider(
    ui: &mut Ui,
    key: &str,
    title: &str,
    hint: &str,
    badge: &str,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    step: i32,
) -> bool {
    let rw = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(rw, 48.0), Sense::hover());
    outline(ui.painter(), row, 10.0, Color32::from_white_alpha(5), Color32::from_white_alpha(11));
    let t_rect = label(ui.painter(), row.min + vec2(10.0, 9.0), Align2::LEFT_TOP, &t(title), 11.5, true, INK);
    val_pill(ui.painter(), pos2(t_rect.right() + 8.0, row.top() + 8.0), badge);
    label(
        &ui.painter().with_clip_rect(row.with_max_x(row.right() - 180.0)),
        row.min + vec2(10.0, 28.0),
        Align2::LEFT_TOP,
        &t(hint),
        10.0,
        false,
        PLACEHOLDER,
    );
    let sl = Rect::from_min_size(pos2(row.right() - 170.0, row.center().y - 9.0), vec2(160.0, 18.0));
    purple_slider_i32(ui, sl, key, value, range, step)
}

fn grid_row_combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    hint: &str,
    id_salt: &'static str,
    current: &mut T,
    options: &[(T, &'static str)],
    changed: &mut bool,
) {
    let rw = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(rw, 50.0), Sense::hover());
    outline(ui.painter(), row, 10.0, Color32::from_white_alpha(5), Color32::from_white_alpha(11));
    label(ui.painter(), row.min + vec2(10.0, 9.0), Align2::LEFT_TOP, &t(title), 11.5, true, INK);
    label(
        &ui.painter().with_clip_rect(row.with_max_x(row.right() - 205.0)),
        row.min + vec2(10.0, 29.0),
        Align2::LEFT_TOP,
        &t(hint),
        10.0,
        false,
        PLACEHOLDER,
    );
    let selected_lbl = options
        .iter()
        .find(|(v, _)| v == current)
        .map_or("", |(_, l)| *l);
    let cb_rect = Rect::from_min_size(pos2(row.right() - 196.0, row.center().y - 14.0), vec2(186.0, 28.0));
    let prev = *current;
    ui.scope_builder(UiBuilder::new().max_rect(cb_rect), |ui| {
        egui::ComboBox::from_id_salt(id_salt)
            .width(cb_rect.width())
            .selected_text(t(selected_lbl).into_owned())
            .show_ui(ui, |ui| {
                for &(val, lbl) in options {
                    ui.selectable_value(current, val, t(lbl).into_owned());
                }
            });
    });
    if *current != prev {
        *changed = true;
    }
}

/// Paints the rotating `#cardGodStrokeGrad` border (293 stops, `-139 -> 221 deg` over `10s`),
/// identical to Inicio's selected instance card on Cyber Índigo and remapped per theme.
pub(super) fn paint_card_god_border(
    p: &Painter,
    rect: Rect,
    radius: f32,
    width: f32,
    secs_10: f32,
    active_theme: theme::ActiveTheme,
) {
    let angle = (-139.0 + 36.0 * secs_10).to_radians();
    let (sin_a, cos_a) = angle.sin_cos();
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    window_frame(p, rect, radius, Color32::TRANSPARENT, width, |pt| {
        let qx = (pt.x - rect.left()) / w * 320.0 - 160.0;
        let qy = (pt.y - rect.top()) / h * 192.0 - 96.0;
        let rotated_x = cos_a * qx - sin_a * qy + 160.0;
        let gradient_t = (rotated_x / 320.0).clamp(0.0, 1.0);
        let [r, g, b] = theme::card_god_stroke_rgb(gradient_t, active_theme);
        Color32::from_rgb(r, g, b)
    });
}

fn paint_active_theme_card(
    p: &Painter,
    card: Rect,
    secs_10: f32,
    card_theme: theme::ActiveTheme,
) {
    let halo_rgb = theme::map_rgb([0, 48, 228], card_theme);
    let fill_rgb = theme::map_rgb([30, 41, 79], card_theme);
    let inset_rgb = theme::map_rgb([3, 74, 213], card_theme);

    // 1. Outer ambient halo (`0 0 18px 2px rgba(0, 48, 228, 0.6)` + `::before` blur)
    for i in (1..=10).rev() {
        let expand = i as f32 * 1.5;
        let falloff = 1.0 - (i - 1) as f32 / 10.0;
        let a = (22.0 * falloff * falloff).round() as u8;
        p.rect_filled(
            card.expand(expand),
            12.0 + expand,
            Color32::from_rgba_unmultiplied(halo_rgb[0], halo_rgb[1], halo_rgb[2], a),
        );
    }

    // 2. Card dark-indigo/themed fill (`rgba(30, 41, 79, 0.85)`)
    p.rect_filled(
        card,
        12.0,
        Color32::from_rgba_unmultiplied(fill_rgb[0], fill_rgb[1], fill_rgb[2], 218),
    );

    // 3. Inner inset glow (`inset 0 0 7px 4px rgba(3, 74, 213, 0.55)`)
    for i in 0..8 {
        let inset = 1.2 + i as f32 * 1.1;
        let r_in = card.shrink(inset);
        if !r_in.is_positive() {
            break;
        }
        let falloff = 1.0 - i as f32 / 8.0;
        let a = (74.0 * falloff * falloff).round() as u8;
        p.rect_stroke(
            r_in,
            (12.0 - inset).max(2.0),
            Stroke::new(1.3, Color32::from_rgba_unmultiplied(inset_rgb[0], inset_rgb[1], inset_rgb[2], a)),
            StrokeKind::Inside,
        );
    }

    // 4. Animated rotating `#cardGodStrokeGrad` border (`2px`)
    paint_card_god_border(p, card, 12.0, 2.0, secs_10, card_theme);
}

/// Paints a smooth `135deg` diagonal linear-gradient (`0%` top-left -> `50%` mid -> `100%` bottom-right)
/// inside an `8px` rounded preview swatch with `1px solid rgba(255,255,255,0.12)` border.
fn paint_diagonal_preview(p: &Painter, rect: Rect, stops: [[u8; 3]; 3], alpha: f32) {
    let radius = 8.0_f32.min(0.5 * rect.width().min(rect.height()));
    let sample = |pos: Pos2| -> Color32 {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let t = (0.5 * (u + v)).clamp(0.0, 1.0);
        let (c0, c1, k) = if t <= 0.5 {
            (stops[0], stops[1], t * 2.0)
        } else {
            (stops[1], stops[2], (t - 0.5) * 2.0)
        };
        let ch = |i: usize| (c0[i] as f32 + (c1[i] as f32 - c0[i] as f32) * k).round() as u8;
        let a = (255.0 * alpha).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(ch(0), ch(1), ch(2), a)
    };

    let fill_rect = rect.shrink(0.5);
    let fill_r = (radius - 0.5).max(0.0);
    let poly = super::windows_ui::circular_rounded(p, fill_rect, fill_r, fill_r, fill_r, fill_r);
    if poly.len() >= 3 {
        let mut mesh = egui::Mesh::default();
        let center = rect.center();
        mesh.colored_vertex(center, sample(center));
        for &pt in &poly {
            mesh.colored_vertex(pt, sample(pt));
        }
        let n = poly.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        p.add(egui::Shape::mesh(mesh));
    }
}

/// Preferences draws its cards, rows and pills without borders: only the fill.
fn outline(p: &egui::Painter, rect: Rect, radius: f32, fill: Color32, _border: Color32) {
    p.rect_filled(rect, radius, fill);
}
