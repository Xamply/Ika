//! Main 5-column layout, panels, center summary, sidebars, dropdowns, picker & mod detail modal.

use super::{
    AllSort, Comparador, CompareMode, Filter, PairEntry, Side, TopGlowMode, clean_version,
    copy_to_clipboard, detail::BodyBlock, format_loader, icons, icons_svg, initials, lerp_color,
    norm_path, open_url, outfit_bold, outfit_medium, outfit_regular, outfit_semibold,
    paint_glow_text, paint_h_gradient_corners, paint_textured_poly, paint_top_radial_glow,
    paint_v_gradient, paint_v_gradient_corners, parse_size, rounded_rect_pts, scanner::ModInfo,
};
use crate::{home::CollectionArt, theme::ActiveTheme};
use egui::{
    Align2, Color32, Id, Mesh, Order, Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
struct SmoothScrollState {
    target: f32,
    max_offset: f32,
    last_offset: f32,
    initialized: bool,
    max_known: bool,
    last_active: Option<f64>,
    sb_dragging: bool,
}

fn apply_wp_scrollbar(ui: &mut Ui, theme: ActiveTheme, vis: f32) {
    let style = ui.style_mut();
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.floating_width = 6.0;
    style.spacing.scroll.floating = true;
    style.spacing.scroll.foreground_color = true;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 4.0;
    style.spacing.scroll.handle_min_length = 28.0;
    style.spacing.scroll.dormant_handle_opacity = 1.0;
    style.spacing.scroll.active_handle_opacity = 1.0;
    style.spacing.scroll.interact_handle_opacity = 1.0;
    style.spacing.scroll.dormant_background_opacity = 0.0;
    style.spacing.scroll.active_background_opacity = 0.0;
    style.spacing.scroll.interact_background_opacity = 0.0;
    style.visuals.extreme_bg_color = Color32::TRANSPARENT;

    let idle_rgb = crate::theme::map_rgb([75, 21, 242], theme);
    let hot_rgb = crate::theme::map_rgb([88, 32, 255], theme);
    let alpha = (255.0 * vis.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    let idle_col = Color32::from_rgba_unmultiplied(idle_rgb[0], idle_rgb[1], idle_rgb[2], alpha);
    let hot_col = Color32::from_rgba_unmultiplied(hot_rgb[0], hot_rgb[1], hot_rgb[2], alpha);
    for (widget, col) in [
        (&mut style.visuals.widgets.inactive, idle_col),
        (&mut style.visuals.widgets.hovered, hot_col),
        (&mut style.visuals.widgets.active, hot_col),
    ] {
        widget.bg_fill = Color32::TRANSPARENT;
        widget.weak_bg_fill = Color32::TRANSPARENT;
        widget.bg_stroke = Stroke::NONE;
        widget.corner_radius = egui::CornerRadius::same(3);
        widget.fg_stroke.color = col;
    }
}

struct SmoothScrollOut<R> {
    out: egui::scroll_area::ScrollAreaOutput<R>,
    scrolling: bool,
    fast: bool,
}

fn cmp_smooth_scroll<R>(
    ui: &mut Ui,
    area: Rect,
    id_salt: impl std::hash::Hash + Copy,
    theme: ActiveTheme,
    reduced_motion: bool,
    run_sa: impl FnOnce(&mut Ui, ScrollArea) -> egui::scroll_area::ScrollAreaOutput<R>,
) -> SmoothScrollOut<R> {
    // `ScrollArea::id_salt` wraps the salt in `Id::new(id_salt)` before calling `ui.make_persistent_id`.
    let sa_id = ui.make_persistent_id(Id::new(id_salt));
    let state_id = sa_id.with("cmp-smooth-scroll");
    let ctx = ui.ctx().clone();
    let mut ss = ctx.data(|d| d.get_temp::<SmoothScrollState>(state_id)).unwrap_or_default();
    let mut egui_state = egui::scroll_area::State::load(&ctx, sa_id).unwrap_or_default();

    if !ss.initialized {
        ss.target = egui_state.offset.y;
        ss.last_offset = egui_state.offset.y;
        ss.initialized = true;
    } else if (egui_state.offset.y - ss.last_offset).abs() > 0.25 {
        // Scrollbar drag or kinetic fling changed offset directly.
        ss.target = egui_state.offset.y;
    }

    let (now, pointer, primary_down) = ui.input(|i| (i.time, i.pointer.hover_pos(), i.pointer.primary_down()));
    let scrollable = !ss.max_known || ss.max_offset > 0.5;
    let hovered = ui.rect_contains_pointer(area) && ctx.dragged_id().is_none();
    let mut wheel_delta = 0.0_f32;
    if hovered {
        ui.input_mut(|i| {
            if i.smooth_scroll_delta.y.abs() > 0.01 {
                wheel_delta = i.smooth_scroll_delta.y;
                i.smooth_scroll_delta.y = 0.0;
            }
        });
    }
    if wheel_delta != 0.0 {
        if scrollable {
            ss.last_active = Some(now);
        }
        let next = (ss.target - wheel_delta).max(0.0);
        ss.target = if ss.max_known {
            next.min(ss.max_offset.max(egui_state.offset.y))
        } else {
            next
        };
    }

    let mut scrolling = false;
    let mut fast = false;
    if reduced_motion {
        egui_state.offset.y = ss.target;
    } else {
        let diff = ss.target - egui_state.offset.y;
        if diff.abs() <= 0.25 {
            egui_state.offset.y = ss.target;
        } else {
            let dt = ui.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.05);
            let alpha = 1.0 - (-dt * 16.0).exp();
            egui_state.offset.y += diff * alpha;
            scrolling = true;
            fast = diff.abs() > 14.0;
            ctx.request_repaint();
        }
    }
    let pre_sa_offset = egui_state.offset.y;
    egui_state.store(&ctx, sa_id);

    let bar_strip = Rect::from_min_max(
        pos2((area.right() - 18.0).max(area.left()), area.top()),
        area.right_bottom(),
    );
    let bar_hovered = pointer.is_some_and(|p| bar_strip.contains(p));
    let recently_visible = ss.last_active.is_some_and(|t| (now - t) < 1.35);
    let sb_dragging = scrollable && primary_down && (ss.sb_dragging || (bar_hovered && recently_visible));
    if scrollable && (scrolling || sb_dragging || (bar_hovered && recently_visible)) {
        ss.last_active = Some(now);
    }
    ss.sb_dragging = sb_dragging;

    let elapsed = ss.last_active.map_or(99.0, |t| (now - t).max(0.0));
    let target_vis = scrollable && (sb_dragging || scrolling || elapsed < 1.05);
    let sb_alpha = if reduced_motion {
        if target_vis { 1.0 } else { 0.0 }
    } else {
        ctx.animate_bool_with_time(
            sa_id.with("cmp-sb-vis"),
            target_vis,
            if target_vis { 0.08 } else { 0.30 },
        )
    };
    let vis = if target_vis || sb_alpha > 0.01 { sb_alpha } else { 0.0 };
    if target_vis {
        ctx.request_repaint_after(Duration::from_millis(200));
    } else if vis > 0.0 {
        ctx.request_repaint();
    }
    apply_wp_scrollbar(ui, theme, vis);
    let sb_vis = if vis > 0.01 {
        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
    } else {
        egui::scroll_area::ScrollBarVisibility::AlwaysHidden
    };

    let sa = ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .scroll_bar_visibility(sb_vis);
    let out = run_sa(ui, sa);
    debug_assert_eq!(sa_id, out.id);

    let max_offset = (out.content_size.y - out.inner_rect.height()).max(0.0);
    ss.max_offset = max_offset;
    ss.max_known = true;
    ss.target = ss.target.clamp(0.0, max_offset);
    let expected_offset = pre_sa_offset.clamp(0.0, max_offset);
    if (out.state.offset.y - expected_offset).abs() > 0.05 {
        ss.target = out.state.offset.y;
        if max_offset > 0.5 {
            ss.last_active = Some(now);
        }
    }
    ss.last_offset = out.state.offset.y;
    if (ss.target - out.state.offset.y).abs() > 0.25 {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(state_id, ss));
    SmoothScrollOut { out, scrolling: scrolling || sb_dragging, fast }
}

#[allow(clippy::too_many_arguments)]
fn panel_bg(p: &Painter, r: Rect, tl: f32, tr: f32, br: f32, bl: f32, top_tint: Color32, glow_alpha: u8, mode: TopGlowMode) {
    paint_v_gradient_corners(
        p,
        r,
        tl,
        tr,
        br,
        bl,
        Color32::from_rgba_unmultiplied(10, 6, 24, 165),
        Color32::from_rgba_unmultiplied(6, 4, 18, 190),
    );
    paint_top_radial_glow(p, r, tl, tr, br, bl, top_tint, glow_alpha, mode);
}

fn sample_round_rect_normals(
    r: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
) -> Vec<(Pos2, Vec2)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let hw = r.width() * 0.5;
    let hh = r.height() * 0.5;
    let max_r = hw.min(hh);
    let (tl, tr, br, bl) = (tl.min(max_r), tr.min(max_r), br.min(max_r), bl.min(max_r));
    let mut out = Vec::with_capacity(192);
    let push_arc = |out: &mut Vec<(Pos2, Vec2)>, center: Pos2, rad: f32, a0: f32, a1: f32| {
        if rad <= 0.5 {
            let a = (a0 + a1) * 0.5;
            out.push((center, vec2(a.cos(), a.sin())));
            return;
        }
        let steps = (rad * 1.25).ceil().clamp(16.0, 48.0) as usize;
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            let n = vec2(a.cos(), a.sin());
            out.push((center + n * rad, n));
        }
    };
    let push_line = |out: &mut Vec<(Pos2, Vec2)>, a: Pos2, b: Pos2, n: Vec2| {
        let steps = ((a.distance(b) / 36.0).ceil() as usize).clamp(1, 24);
        for i in 1..steps {
            let t = i as f32 / steps as f32;
            out.push((a.lerp(b, t), n));
        }
    };
    push_arc(&mut out, pos2(r.left() + tl, r.top() + tl), tl, PI, PI + FRAC_PI_2);
    push_line(&mut out, pos2(r.left() + tl, r.top()), pos2(r.right() - tr, r.top()), vec2(0.0, -1.0));
    push_arc(&mut out, pos2(r.right() - tr, r.top() + tr), tr, -FRAC_PI_2, 0.0);
    push_line(&mut out, pos2(r.right(), r.top() + tr), pos2(r.right(), r.bottom() - br), vec2(1.0, 0.0));
    push_arc(&mut out, pos2(r.right() - br, r.bottom() - br), br, 0.0, FRAC_PI_2);
    push_line(&mut out, pos2(r.right() - br, r.bottom()), pos2(r.left() + bl, r.bottom()), vec2(0.0, 1.0));
    push_arc(&mut out, pos2(r.left() + bl, r.bottom() - bl), bl, FRAC_PI_2, PI);
    push_line(&mut out, pos2(r.left(), r.bottom() - bl), pos2(r.left(), r.top() + tl), vec2(-1.0, 0.0));
    out
}

#[allow(clippy::too_many_arguments)]
fn paint_smooth_round_border(
    p: &Painter,
    r: Rect,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
    width: f32,
    kind: StrokeKind,
    glow_alpha: u8,
    color_at: impl Fn(Pos2) -> Color32,
) {
    if !r.is_positive() || width <= 0.0 {
        return;
    }
    let inset = match kind {
        StrokeKind::Inside => width * 0.5,
        StrokeKind::Middle => 0.0,
        StrokeKind::Outside => -width * 0.5,
    };
    let cr = r.shrink(inset);
    if !cr.is_positive() {
        return;
    }
    let samples = sample_round_rect_normals(
        cr,
        (tl - inset).max(0.0),
        (tr - inset).max(0.0),
        (br - inset).max(0.0),
        (bl - inset).max(0.0),
    );
    let n = samples.len() as u32;
    if n < 3 {
        return;
    }
    let px = p.ctx().pixels_per_point().max(1.0);
    let half = width * 0.5;
    let feather = (0.65 / px).min(half * 0.85);

    let emit_ring = |offsets: &[f32], opacities: &[f32]| {
        let rings = offsets.len() as u32;
        let mut mesh = Mesh::default();
        for &(base, norm) in &samples {
            let c = color_at(base);
            for (&off, &op) in offsets.iter().zip(opacities) {
                let col = if op <= 0.0 {
                    Color32::TRANSPARENT
                } else {
                    Color32::from_rgba_unmultiplied(
                        c.r(),
                        c.g(),
                        c.b(),
                        (f32::from(c.a()) * op).round().clamp(0.0, 255.0) as u8,
                    )
                };
                mesh.colored_vertex(base + norm * off, col);
            }
        }
        for i in 0..n {
            let a = i * rings;
            let b = ((i + 1) % n) * rings;
            for band in 0..(rings - 1) {
                mesh.add_triangle(a + band, b + band, a + band + 1);
                mesh.add_triangle(a + band + 1, b + band, b + band + 1);
            }
        }
        p.add(Shape::mesh(mesh));
    };

    if glow_alpha > 0 {
        let ga = f32::from(glow_alpha) / 255.0;
        emit_ring(&[0.0, half, half + 4.5], &[0.0, ga, 0.0]);
    }
    emit_ring(
        &[-half - feather, -half + feather, half - feather, half + feather],
        &[0.0, 1.0, 1.0, 0.0],
    );
}

fn paint_arch_gradient_border(p: &Painter, r: Rect, tl: f32, tr: f32, br: f32, bl: f32, width: f32) {
    let stops: [(f32, Color32); 5] = [
        (0.00, Color32::from_rgb(14, 165, 233)),
        (0.25, Color32::from_rgb(56, 189, 248)),
        (0.50, Color32::from_rgb(129, 140, 248)),
        (0.75, Color32::from_rgb(192, 132, 252)),
        (1.00, Color32::from_rgb(217, 70, 239)),
    ];
    let sample = |fx: f32| -> Color32 {
        let fx = fx.clamp(0.0, 1.0);
        for w in stops.windows(2) {
            if fx <= w[1].0 {
                let t = (fx - w[0].0) / (w[1].0 - w[0].0).max(1e-4);
                return lerp_color(w[0].1, w[1].1, t);
            }
        }
        stops[4].1
    };
    paint_smooth_round_border(p, r, tl, tr, br, bl, width, StrokeKind::Inside, 28, |pt| {
        let fx = (pt.x - r.left()) / r.width().max(1.0);
        let col = sample(fx);
        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 220)
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_v_gradient_border(
    p: &Painter,
    r: Rect,
    radius: f32,
    width: f32,
    glow_alpha: u8,
    top: Color32,
    mid: Color32,
    bot: Color32,
) {
    paint_smooth_round_border(p, r, radius, radius, radius, radius, width, StrokeKind::Inside, glow_alpha, |pt| {
        let fy = ((pt.y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0);
        if fy < 0.32 {
            lerp_color(top, mid, fy / 0.32)
        } else {
            lerp_color(mid, bot, (fy - 0.32) / 0.68)
        }
    });
}

pub(super) fn paint_main(
    cmp: &mut Comparador,
    ui: &mut Ui,
    main_rect: Rect,
    stage_rect: Rect,
    ks: f32,
    _collection_art: Option<CollectionArt>,
    now: Instant,
) {
    if !main_rect.is_positive() {
        return;
    }

    // Exact .cmp-main column proportions from style.css:
    // --cmp-side: calc(237px * var(--ks));
    // --cmp-right: max(var(--cmp-side), 230px);
    // grid-template-columns: var(--cmp-side) minmax(0, 1fr) var(--cmp-right); gap: 18px;
    let gap = 18.0_f32;
    let side_w = (237.0 * ks).max(170.0);
    let right_w = side_w.max(230.0);
    let side_top = stage_rect.bottom() - 80.5 * ks;
    let side_inset = 10.5 * ks;

    let side_rect = Rect::from_min_max(
        pos2(main_rect.left() + side_inset, side_top),
        pos2(main_rect.left() + side_w, main_rect.bottom()),
    );
    let right_rect = Rect::from_min_max(
        pos2(main_rect.right() - right_w, side_top),
        pos2(main_rect.right(), main_rect.bottom()),
    );
    // Center left-padded by (right_w - side_w) so the center summary aligns on the orb axis
    let center_left = main_rect.left() + side_w + gap + (right_w - side_w);
    let center_right = right_rect.left() - gap;
    let center_rect = Rect::from_min_max(
        pos2(center_left, main_rect.top()),
        pos2(center_right.max(center_left + 200.0), main_rect.bottom()),
    );

    paint_left_sidebar(cmp, ui, side_rect, ks);
    paint_center(cmp, ui, center_rect, ks, now);
    paint_right_vdiff(cmp, ui, right_rect, ks, now);
}

fn paint_left_sidebar(cmp: &mut Comparador, ui: &mut Ui, rect: Rect, ks: f32) {
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter().clone();
    let item_h = (53.0 * ks).max(44.0);
    let nav_h = item_h * 5.0;
    let nav_rect = Rect::from_min_size(rect.min, vec2(rect.width(), nav_h));

    // .cmp-nav background
    panel_bg(&p, nav_rect, 16.0, 16.0, 16.0, 16.0, Color32::from_rgb(139, 92, 246), 44, TopGlowMode::Default);

    let d = cmp.current_derived();
    let eq_n = d.map(|x| x.equal.len());
    let dis_n = cmp.result.as_ref().filter(|_| d.is_some()).map(|r| {
        r.mods1.iter().filter(|m| m.is_disabled).count()
            + r.mods2.iter().filter(|m| m.is_disabled).count()
    });
    let all_n = cmp
        .result
        .as_ref()
        .filter(|_| d.is_some())
        .map(|r| r.mods1.len() + r.mods2.len());
    let cur_cat = if cmp.selected_category.is_empty() {
        "Rendimiento".to_string()
    } else {
        cmp.selected_category.clone()
    };

    let sense = if cmp.detail_modal.is_some() {
        Sense::hover()
    } else {
        Sense::click()
    };

    let rows_spec: [(Filter, String, String, Option<usize>, bool, usize); 5] = [
        (
            Filter::Summary,
            cmp.mode.nav_title().to_string(),
            cmp.mode.nav_sub().to_string(),
            None,
            true,
            0,
        ),
        (
            Filter::Equal,
            cmp.mode.equal_label().to_string(),
            "Misma versión".to_string(),
            eq_n,
            false,
            1,
        ),
        (
            Filter::Disabled,
            cmp.mode.disabled_label().to_string(),
            "Inactivos (.disabled)".to_string(),
            dis_n,
            false,
            2,
        ),
        (
            Filter::Categories,
            format!("Categoría: {cur_cat}"),
            "Cambiar categoría".to_string(),
            None,
            true,
            3,
        ),
        (
            Filter::All,
            cmp.mode.all_label().to_string(),
            "Catálogo completo".to_string(),
            all_n,
            false,
            4,
        ),
    ];

    for (idx, (filt, title, sub, count, has_arrow, icon_kind)) in rows_spec.into_iter().enumerate() {
        let row_rect = Rect::from_min_size(
            pos2(nav_rect.left(), nav_rect.top() + idx as f32 * item_h),
            vec2(nav_rect.width(), item_h),
        );
        if idx == 0 {
            cmp.mode_btn_rect = row_rect;
        } else if idx == 3 {
            cmp.cat_btn_rect = row_rect;
        }

        let is_active = cmp.filter == filt;
        let (tl, tr, br, bl) = if idx == 0 {
            (16.0, 16.0, 0.0, 0.0)
        } else if idx == 4 {
            (0.0, 0.0, 16.0, 16.0)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

        let arrow_size = (24.0 * ks).max(20.0);
        let arrow_rect = Rect::from_center_size(
            pos2(row_rect.right() - 12.0 - arrow_size * 0.5, row_rect.center().y),
            vec2(arrow_size + 6.0, arrow_size + 6.0),
        );

        let main_resp = ui
            .interact(row_rect, Id::new(("cmp-nav", idx)), sense)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let arrow_resp = if has_arrow {
            Some(
                ui.interact(arrow_rect, Id::new(("cmp-nav-arrow", idx)), sense)
                    .on_hover_cursor(egui::CursorIcon::PointingHand),
            )
        } else {
            None
        };

        if is_active {
            paint_h_gradient_corners(
                &p,
                row_rect,
                tl,
                tr,
                br,
                bl,
                Color32::from_rgb(40, 7, 154),
                Color32::from_rgb(22, 6, 92),
            );
        } else if main_resp.hovered() || arrow_resp.as_ref().is_some_and(|r| r.hovered()) {
            let pts = rounded_rect_pts(row_rect, tl, tr, br, bl);
            p.add(Shape::convex_polygon(
                pts,
                Color32::from_rgba_unmultiplied(99, 102, 241, 26),
                Stroke::NONE,
            ));
        }

        // Icon box (30 * ks, min 26, radius 9)
        let ic_sz = (30.0 * ks).max(26.0);
        let ic_rect = Rect::from_min_size(
            pos2(
                row_rect.left() + (12.5 * ks).max(10.0),
                row_rect.center().y - ic_sz * 0.5,
            ),
            vec2(ic_sz, ic_sz),
        );
        if is_active {
            paint_v_gradient(
                &p,
                ic_rect,
                9.0,
                Color32::from_rgb(92, 28, 232),
                Color32::from_rgb(42, 6, 164),
            );
        } else {
            p.rect(
                ic_rect,
                9.0,
                Color32::from_rgb(4, 21, 82),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(60, 108, 216, 115)),
                StrokeKind::Inside,
            );
        }
        let glyph_col = if is_active {
            Color32::from_rgb(236, 226, 255)
        } else {
            Color32::from_rgb(166, 205, 240)
        };
        let gsz = ic_sz * 0.62;
        match icon_kind {
            0 => match cmp.mode {
                CompareMode::Mods => icons_svg::cube(&p, ic_rect.center(), gsz, glyph_col, 1.5),
                CompareMode::Textures => icons_svg::layers(&p, ic_rect.center(), gsz, glyph_col, 1.5),
                CompareMode::Shaders => icons_svg::sun(&p, ic_rect.center(), gsz, glyph_col, 1.5),
            },
            1 => icons_svg::hex_check(&p, ic_rect.center(), gsz, glyph_col, 1.5),
            2 => icons_svg::disabled(&p, ic_rect.center(), gsz, glyph_col, 1.5),
            3 => icons_svg::grid4(&p, ic_rect.center(), gsz, glyph_col, 1.5),
            _ => icons_svg::list_bullets(&p, ic_rect.center(), gsz, glyph_col, 1.5),
        }

        // Title & subtitle
        let text_left = ic_rect.right() + (12.0 * ks).max(9.0);
        let text_right = row_rect.right() - 12.0 - arrow_size - 4.0;
        let text_clip = Rect::from_min_max(
            pos2(text_left, row_rect.top() + 4.0),
            pos2(text_right.max(text_left + 10.0), row_rect.bottom() - 4.0),
        );
        let title_col = if is_active {
            Color32::from_rgb(239, 232, 255)
        } else {
            Color32::from_rgb(182, 203, 239)
        };
        let sub_col = if is_active {
            Color32::from_rgb(166, 142, 230)
        } else {
            Color32::from_rgb(93, 111, 166)
        };
        let title_sz = (11.4 * ks).clamp(11.0, 14.0);
        let sub_sz = (9.2 * ks).clamp(9.5, 11.5);
        let tp = p.with_clip_rect(text_clip);
        tp.text(
            pos2(text_left, row_rect.center().y - 1.5),
            Align2::LEFT_BOTTOM,
            &title,
            outfit_semibold(title_sz),
            title_col,
        );
        tp.text(
            pos2(text_left, row_rect.center().y + 1.5),
            Align2::LEFT_TOP,
            &sub,
            outfit_regular(sub_sz),
            sub_col,
        );

        // Right count or dropdown chevron
        if has_arrow {
            let is_open = (idx == 0 && cmp.mode_menu_open) || (idx == 3 && cmp.cat_menu_open);
            let hovered = arrow_resp.as_ref().is_some_and(|r| r.hovered());
            if hovered {
                p.rect_filled(arrow_rect, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
            }
            let chev_col = if hovered {
                Color32::WHITE
            } else {
                Color32::from_rgb(165, 180, 252)
            };
            icons_svg::chevron_down(&p, arrow_rect.center(), (15.0 * ks).max(12.0), chev_col, is_open);

            if arrow_resp.as_ref().is_some_and(|r| r.clicked()) {
                if idx == 0 {
                    cmp.mode_menu_open = !cmp.mode_menu_open;
                    cmp.cat_menu_open = false;
                } else {
                    cmp.cat_menu_open = !cmp.cat_menu_open;
                    cmp.mode_menu_open = false;
                }
            } else if main_resp.clicked() {
                cmp.goto(filt);
            }
        } else {
            let count_s = count.map_or_else(|| "–".to_string(), |n| n.to_string());
            let cnt_sz = (13.8 * ks).clamp(13.0, 16.0);
            p.text(
                pos2(row_rect.right() - 14.0, row_rect.center().y),
                Align2::RIGHT_CENTER,
                &count_s,
                outfit_bold(cnt_sz),
                Color32::from_rgb(165, 180, 252),
            );
            if main_resp.clicked() {
                cmp.goto(filt);
            }
        }
    }

    // .cmp-art bottom banner card
    let art_top = nav_rect.bottom() + 12.0;
    let art_rect = Rect::from_min_max(pos2(rect.left(), art_top), rect.max);
    if art_rect.height() > 54.0 {
        let poly = rounded_rect_pts(art_rect, 14.0, 14.0, 14.0, 14.0);
        if let Some(tex) = &cmp.art_tex {
            // Cover crop preserving aspect ratio
            let tex_sz = tex.size_vec2();
            let img_aspect = (tex_sz.x / tex_sz.y.max(1.0)).max(0.1);
            let box_aspect = (art_rect.width() / art_rect.height().max(1.0)).max(0.1);
            let uv = if img_aspect > box_aspect {
                let keep = box_aspect / img_aspect;
                let pad = (1.0 - keep) * 0.5;
                Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
            } else {
                let keep = img_aspect / box_aspect;
                let pad = (1.0 - keep) * 0.5;
                Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
            };
            paint_textured_poly(&p, tex.id(), art_rect, uv, &poly, Color32::from_rgb(218, 200, 245));
        } else {
            p.add(Shape::convex_polygon(poly.clone(), Color32::from_rgb(32, 12, 72), Stroke::NONE));
        }
        // Purple color veil + bottom dark gradient overlay matching .cmp-art::before & ::after
        paint_v_gradient(
            &p,
            art_rect,
            14.0,
            Color32::from_rgba_unmultiplied(109, 40, 217, 108),
            Color32::from_rgba_unmultiplied(17, 8, 40, 236),
        );
        let tp = p.with_clip_rect(art_rect.shrink(6.0));
        tp.text(
            pos2(art_rect.left() + 16.0, art_rect.bottom() - 32.0),
            Align2::LEFT_BOTTOM,
            "Dos mundos, un mismo objetivo",
            outfit_semibold(14.5),
            Color32::WHITE,
        );
        tp.text(
            pos2(art_rect.left() + 16.0, art_rect.bottom() - 14.0),
            Align2::LEFT_BOTTOM,
            "Compara, ajusta, juega.",
            outfit_regular(11.8),
            Color32::from_rgb(221, 214, 254),
        );
    }
}

fn matches_query(q: &str, m: &ModInfo) -> bool {
    if q.is_empty() {
        return true;
    }
    m.display_name.to_lowercase().contains(q)
        || m.filename.to_lowercase().contains(q)
        || m.category.to_lowercase().contains(q)
        || m.mod_id.to_lowercase().contains(q)
}

fn paint_center(cmp: &mut Comparador, ui: &mut Ui, rect: Rect, ks: f32, now: Instant) {
    if !rect.is_positive() {
        return;
    }
    let gap = 18.0_f32;
    let screen_w = ui.ctx().content_rect().width().max(rect.width());
    let mid_w = (screen_w * 0.21).clamp(240.0, 305.0).min(rect.width() * 0.36);
    let side_panel_w = ((rect.width() - mid_w - gap * 2.0) * 0.5).max(120.0);

    let left_rect = Rect::from_min_size(rect.min, vec2(side_panel_w, rect.height()));
    let mid_rect = Rect::from_min_size(
        pos2(left_rect.right() + gap, rect.top()),
        vec2(mid_w, rect.height()),
    );
    let right_rect = Rect::from_min_size(
        pos2(mid_rect.right() + gap, rect.top()),
        vec2((rect.right() - (mid_rect.right() + gap)).max(120.0), rect.height()),
    );

    let mode_name = cmp.mode.name();
    let mode_low = mode_name.to_lowercase();
    let q = cmp.search_query.trim().to_lowercase();
    let filter = cmp.filter;
    let cur_cat = if cmp.selected_category.is_empty() {
        "Rendimiento".to_string()
    } else {
        cmp.selected_category.clone()
    };

    let (left_title, right_title, list1, list2, empty1, empty2) = if let Some(res) = &cmp.result {
        if cmp.weighing || res.pair_key != cmp.pair_key() {
            (
                "Únicos en Instancia 1".to_string(),
                "Únicos en Instancia 2".to_string(),
                Vec::new(),
                Vec::new(),
                String::new(),
                String::new(),
            )
        } else {
            let d = &res.derived;
            match filter {
                Filter::Summary => (
                    "Únicos en Instancia 1".to_string(),
                    "Únicos en Instancia 2".to_string(),
                    d.only1.clone(),
                    d.only2.clone(),
                    if cmp.mode == CompareMode::Mods {
                        "La Instancia 2 ya tiene todo".to_string()
                    } else {
                        format!("No hay {mode_low} exclusivos")
                    },
                    if cmp.mode == CompareMode::Mods {
                        "La Instancia 1 ya tiene todo".to_string()
                    } else {
                        format!("No hay {mode_low} exclusivos")
                    },
                ),
                Filter::Equal => {
                    let eq: Vec<&PairEntry> = d
                        .equal
                        .iter()
                        .filter(|p| {
                            matches_query(&q, &p.a)
                                || p.b.as_ref().is_some_and(|b| matches_query(&q, b))
                        })
                        .collect();
                    (
                        format!("{mode_name} Iguales en Instancia 1"),
                        format!("{mode_name} Iguales en Instancia 2"),
                        eq.iter().map(|p| p.a.clone()).collect(),
                        eq.iter()
                            .map(|p| p.b.clone().unwrap_or_else(|| p.a.clone()))
                            .collect(),
                        "No hay elementos iguales".to_string(),
                        "No hay elementos iguales".to_string(),
                    )
                }
                Filter::Disabled => {
                    let l1: Vec<ModInfo> = res
                        .mods1
                        .iter()
                        .filter(|m| m.is_disabled && matches_query(&q, m))
                        .cloned()
                        .collect();
                    let l2: Vec<ModInfo> = res
                        .mods2
                        .iter()
                        .filter(|m| m.is_disabled && matches_query(&q, m))
                        .cloned()
                        .collect();
                    (
                        "Deshabilitados en Instancia 1".to_string(),
                        "Deshabilitados en Instancia 2".to_string(),
                        l1,
                        l2,
                        String::new(),
                        String::new(),
                    )
                }
                Filter::Categories => {
                    let l1: Vec<ModInfo> = res
                        .mods1
                        .iter()
                        .filter(|m| {
                            let c = if m.category.is_empty() { "Otros" } else { m.category.as_str() };
                            c == cur_cat && matches_query(&q, m)
                        })
                        .cloned()
                        .collect();
                    let l2: Vec<ModInfo> = res
                        .mods2
                        .iter()
                        .filter(|m| {
                            let c = if m.category.is_empty() { "Otros" } else { m.category.as_str() };
                            c == cur_cat && matches_query(&q, m)
                        })
                        .cloned()
                        .collect();
                    (
                        format!("{mode_name} {cur_cat} Instancia 1"),
                        format!("{mode_name} {cur_cat} Instancia 2"),
                        l1,
                        l2,
                        format!("Sin mods en {cur_cat}"),
                        format!("Sin mods en {cur_cat}"),
                    )
                }
                Filter::All => {
                    let mut l1: Vec<ModInfo> = res
                        .mods1
                        .iter()
                        .filter(|m| matches_query(&q, m))
                        .cloned()
                        .collect();
                    let mut l2: Vec<ModInfo> = res
                        .mods2
                        .iter()
                        .filter(|m| matches_query(&q, m))
                        .cloned()
                        .collect();
                    match cmp.all_sort {
                        AllSort::Size => {
                            let cmp_fn = |a: &ModInfo, b: &ModInfo| {
                                parse_size(&b.size_str)
                                    .partial_cmp(&parse_size(&a.size_str))
                                    .unwrap_or(std::cmp::Ordering::Equal)
                                    .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
                            };
                            l1.sort_by(cmp_fn);
                            l2.sort_by(cmp_fn);
                        }
                        AllSort::Name => {
                            let cmp_fn = |a: &ModInfo, b: &ModInfo| {
                                a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase())
                            };
                            l1.sort_by(cmp_fn);
                            l2.sort_by(cmp_fn);
                        }
                    }
                    (
                        format!("Todos los {mode_name} en Instancia 1"),
                        format!("Todos los {mode_name} en Instancia 2"),
                        l1,
                        l2,
                        "Sin elementos que mostrar".to_string(),
                        "Sin elementos que mostrar".to_string(),
                    )
                }
                Filter::Versions => {
                    let diff: Vec<&PairEntry> = d
                        .versions
                        .iter()
                        .filter(|p| {
                            matches_query(&q, &p.a)
                                || p.b.as_ref().is_some_and(|b| matches_query(&q, b))
                        })
                        .collect();
                    (
                        format!("{mode_name} Distinta Versión en Instancia 1"),
                        format!("{mode_name} Distinta Versión en Instancia 2"),
                        diff.iter().map(|p| p.a.clone()).collect(),
                        diff.iter()
                            .map(|p| p.b.clone().unwrap_or_else(|| p.a.clone()))
                            .collect(),
                        String::new(),
                        String::new(),
                    )
                }
            }
        }
    } else {
        (
            "Únicos en Instancia 1".to_string(),
            "Únicos en Instancia 2".to_string(),
            Vec::new(),
            Vec::new(),
            String::new(),
            String::new(),
        )
    };

    let n1 = list1.len();
    let n2 = list2.len();
    let mut clicked_mod: Option<ModInfo> = None;

    paint_mod_panel(cmp, ui, left_rect, ks, Side::A, &left_title, &list1, &empty1, &mode_low, now, &mut clicked_mod);
    paint_center_summary(cmp, ui, mid_rect, n1, n2, &cur_cat, now);
    paint_mod_panel(cmp, ui, right_rect, ks, Side::B, &right_title, &list2, &empty2, &mode_low, now, &mut clicked_mod);

    if let Some(m) = clicked_mod {
        cmp.open_detail(m);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_mod_panel(
    cmp: &mut Comparador,
    ui: &mut Ui,
    rect: Rect,
    ks: f32,
    side: Side,
    title: &str,
    list: &[ModInfo],
    empty_title: &str,
    mode_low: &str,
    now: Instant,
    clicked_mod: &mut Option<ModInfo>,
) {
    let p = ui.painter().clone();
    let (accent, border_top, border_mid, border_bot, icon_col, badge_col, sub_col) = match side {
        // sky blue, as saturated as side B's pink (the old top was nearly white)
        Side::A => (
            Color32::from_rgb(14, 165, 233),
            Color32::from_rgba_unmultiplied(56, 189, 248, 250),
            Color32::from_rgba_unmultiplied(14, 165, 233, 205),
            Color32::from_rgba_unmultiplied(8, 60, 120, 115),
            Color32::from_rgb(96, 200, 250),
            Color32::from_rgb(56, 189, 248),
            Color32::from_rgb(110, 165, 214),
        ),
        Side::B => (
            Color32::from_rgb(192, 38, 211),
            Color32::from_rgba_unmultiplied(232, 126, 248, 250),
            Color32::from_rgba_unmultiplied(201, 71, 218, 205),
            Color32::from_rgba_unmultiplied(68, 20, 96, 115),
            Color32::from_rgb(240, 171, 252),
            Color32::from_rgb(240, 171, 252),
            Color32::from_rgb(167, 139, 202),
        ),
    };

    let glow_mode = if side == Side::B { TopGlowMode::Mirrored } else { TopGlowMode::Default };
    panel_bg(&p, rect, 12.0, 12.0, 12.0, 12.0, accent, 46, glow_mode);
    paint_v_gradient_border(&p, rect, 12.0, 1.5, 38, border_top, border_mid, border_bot);

    if cmp.filter == Filter::All && cmp.detail_modal.is_none() {
        let right_clicked = ui.input(|i| {
            i.pointer.secondary_clicked()
                && i.pointer.interact_pos().is_some_and(|pos| rect.contains(pos))
        });
        if right_clicked && let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            cmp.sort_ctx_pos = Some(pos);
        }
    }

    let head_h = 52.0_f32;
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), head_h));
    let ic_center = pos2(head.left() + 28.0, head.center().y);
    draw_filter_icon(&p, cmp.filter, ic_center, 18.0, icon_col);

    let has_data = cmp.current_derived().is_some();
    let count_str = if has_data { list.len().to_string() } else { "–".to_string() };
    let title_sz = (19.0 * ks).clamp(16.0, 21.5);
    let badge_sz = (15.0 * ks).clamp(14.0, 17.0);
    let title_clip = Rect::from_min_max(
        pos2(head.left() + 46.0, head.top() + 4.0),
        pos2((head.right() - 48.0).max(head.left() + 60.0), head.bottom() - 4.0),
    );
    p.with_clip_rect(title_clip).text(
        pos2(head.left() + 46.0, head.center().y + 1.0),
        Align2::LEFT_CENTER,
        title,
        outfit_bold(title_sz),
        Color32::WHITE,
    );
    p.text(
        pos2(head.right() - 18.0, head.center().y),
        Align2::RIGHT_CENTER,
        &count_str,
        outfit_bold(badge_sz),
        badge_col,
    );

    let body = Rect::from_min_max(
        pos2(rect.left() + 2.0, head.bottom()),
        pos2(rect.right() - 2.0, rect.bottom() - 4.0),
    );
    if !body.is_positive() {
        return;
    }

    if !has_data {
        if cmp.weighing {
            paint_weighing(&p, body, cmp.anim_time(now));
        } else {
            paint_empty_msg(
                &p,
                body,
                if cmp.inst_a().is_none() || cmp.inst_b().is_none() {
                    "Elige las dos instancias"
                } else {
                    "Sin datos"
                },
                "Toca las tarjetas de arriba para elegir la instancia 1 y la instancia 2.",
            );
        }
        return;
    }

    if list.is_empty() {
        if !empty_title.is_empty() {
            if cmp.filter == Filter::Summary {
                paint_empty_msg(&p, body, empty_title, &format!("No hay {mode_low} exclusivos de este lado."));
            } else {
                p.with_clip_rect(body).text(
                    pos2(body.center().x, body.top() + 44.0),
                    Align2::CENTER_CENTER,
                    empty_title,
                    outfit_regular(12.5),
                    Color32::from_rgb(56, 189, 248),
                );
            }
        }
        return;
    }

    let row_h = 54.0_f32;
    let is_all = cmp.filter == Filter::All;
    let is_summary = cmp.filter == Filter::Summary;
    let sense = if cmp.detail_modal.is_some() { Sense::hover() } else { Sense::click() };

    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("cmp-panel-scroll", side == Side::B, cmp.filter as u8))
            .max_rect(body),
    );
    child.set_clip_rect(body);
    let sa_id = ("cmp-sa", side == Side::B, cmp.filter as u8);
    let ss_out = cmp_smooth_scroll(&mut child, body, sa_id, cmp.active_theme, cmp.reduced_motion, |ui, sa| {
        sa.show_rows(ui, row_h, list.len(), |ui, range| {
            let row_w = body.width();
            for i in range {
                let m = &list[i];
                let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, row_h), sense);
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let rp = ui.painter();

                if resp.hovered() {
                    rp.rect_filled(row_rect, 0.0, Color32::from_rgba_unmultiplied(99, 102, 241, 22));
                }
                if resp.clicked() {
                    *clicked_mod = Some(m.clone());
                }

                let ic_rect = Rect::from_min_size(
                    pos2(row_rect.left() + 18.0, row_rect.center().y - 19.0),
                    vec2(38.0, 38.0),
                );
                paint_mod_icon(cmp, rp, ic_rect, m, 9.0, 11.5);

                let ver = clean_version(&m.version);
                let mut right_cursor = row_rect.right() - 16.0;

                if is_summary {
                    if !ver.is_empty() {
                        let g = rp.layout_no_wrap(ver.clone(), outfit_regular(12.5), Color32::from_rgb(203, 213, 225));
                        let gw = g.size().x.min(130.0);
                        let vclip = Rect::from_min_max(pos2(right_cursor - gw, row_rect.top()), pos2(right_cursor, row_rect.bottom()));
                        rp.with_clip_rect(vclip).galley(
                            pos2(right_cursor - g.size().x, row_rect.center().y - g.size().y * 0.5),
                            g,
                            Color32::from_rgb(203, 213, 225),
                        );
                        right_cursor -= gw + 10.0;
                    }
                } else {
                    if is_all && !m.size_str.is_empty() {
                        let tag_col = if side == Side::A { Color32::from_rgb(125, 211, 252) } else { Color32::from_rgb(245, 208, 254) };
                        let g = rp.layout_no_wrap(m.size_str.clone(), outfit_medium(11.0), tag_col);
                        let bw = g.size().x + 12.0;
                        let br = Rect::from_min_size(pos2(right_cursor - bw, row_rect.center().y - 10.0), vec2(bw, 20.0));
                        rp.rect_filled(br, 5.0, Color32::from_rgba_unmultiplied(tag_col.r(), tag_col.g(), tag_col.b(), 26));
                        rp.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, tag_col);
                        right_cursor -= bw + 6.0;
                    }
                    if m.is_disabled {
                        let fg = Color32::from_rgb(252, 165, 165);
                        let g = rp.layout_no_wrap("Desactivado".to_string(), outfit_medium(11.0), fg);
                        let bw = g.size().x + 12.0;
                        let br = Rect::from_min_size(pos2(right_cursor - bw, row_rect.center().y - 10.0), vec2(bw, 20.0));
                        rp.rect_filled(br, 5.0, Color32::from_rgba_unmultiplied(239, 68, 68, 42));
                        rp.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, fg);
                        right_cursor -= bw + 6.0;
                    } else if !ver.is_empty() {
                        let fg = Color32::from_rgb(203, 213, 225);
                        let g = rp.layout_no_wrap(ver, outfit_regular(11.5), fg);
                        let bw = g.size().x + 12.0;
                        let br = Rect::from_min_size(pos2(right_cursor - bw, row_rect.center().y - 10.0), vec2(bw, 20.0));
                        rp.rect_filled(br, 5.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14));
                        rp.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, fg);
                        right_cursor -= bw + 6.0;
                    }
                }

                let text_left = ic_rect.right() + 14.0;
                let text_clip = Rect::from_min_max(
                    pos2(text_left, row_rect.top() + 4.0),
                    pos2(right_cursor.max(text_left + 12.0), row_rect.bottom() - 4.0),
                );
                let name = if m.display_name.is_empty() { m.filename.as_str() } else { m.display_name.as_str() };
                let cat = if m.category.is_empty() { "Otros" } else { m.category.as_str() };
                let name_col = if m.is_disabled { Color32::from_rgba_unmultiplied(248, 250, 252, 165) } else { Color32::from_rgb(248, 250, 252) };
                let tp = rp.with_clip_rect(text_clip);
                tp.text(pos2(text_left, row_rect.center().y - 1.5), Align2::LEFT_BOTTOM, name, outfit_medium(13.5), name_col);
                tp.text(pos2(text_left, row_rect.center().y + 2.0), Align2::LEFT_TOP, cat, outfit_regular(11.5), sub_col);

                rp.line_segment(
                    [pos2(row_rect.left() + 16.0, row_rect.bottom() - 0.5), pos2(row_rect.right() - 16.0, row_rect.bottom() - 0.5)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(148, 163, 184, 28)),
                );
            }
        })
    });
    cmp.scrolling |= ss_out.scrolling;
    cmp.scrolling_fast |= ss_out.fast;
}

fn paint_mod_icon(cmp: &Comparador, p: &Painter, rect: Rect, m: &ModInfo, radius: f32, ph_size: f32) {
    let key = icons::mod_icon_key(m);
    if let Some((tex_id, uv_rect)) = cmp.mod_icons.get_readonly(&key) {
        let poly = rounded_rect_pts(rect, radius, radius, radius, radius);
        paint_textured_poly(p, tex_id, rect, uv_rect, &poly, Color32::WHITE);
        p.rect_stroke(rect, radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42)), StrokeKind::Inside);
    } else {
        cmp.request_visible_icon(m);
        p.rect(
            rect,
            radius,
            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
            StrokeKind::Inside,
        );
        let init = initials(if m.display_name.is_empty() { &m.filename } else { &m.display_name });
        p.text(rect.center(), Align2::CENTER_CENTER, &init, outfit_bold(ph_size), Color32::from_rgb(196, 181, 253));
    }
}

fn paint_center_summary(
    cmp: &mut Comparador,
    ui: &mut Ui,
    rect: Rect,
    n1: usize,
    n2: usize,
    cur_cat: &str,
    now: Instant,
) {
    let p = ui.painter().clone();
    panel_bg(&p, rect, 46.0, 46.0, 14.0, 14.0, Color32::from_rgb(56, 189, 248), 54, TopGlowMode::Default);
    paint_arch_gradient_border(&p, rect, 46.0, 46.0, 14.0, 14.0, 1.6);

    let circle_c = pos2(rect.center().x, rect.top() + 56.0);
    let h_a = pos2((circle_c.x - 76.0).max(rect.left() + 14.0), circle_c.y);
    let h_b = pos2((circle_c.x + 76.0).min(rect.right() - 14.0), circle_c.y);
    super::paint_h_fade_line(&p, h_a, h_b, 1.0, Color32::from_rgba_unmultiplied(120, 160, 252, 115));
    p.line_segment(
        [pos2(circle_c.x, circle_c.y + 34.0), pos2(circle_c.x, circle_c.y + 44.0)],
        Stroke::new(1.5, Color32::from_rgba_unmultiplied(96, 165, 250, 180)),
    );
    p.circle_filled(circle_c, 29.0, Color32::from_rgb(15, 16, 62));
    p.circle_stroke(circle_c, 29.0, Stroke::new(1.8, Color32::from_rgb(96, 165, 250)));

    let notch = |c: Pos2, col: Color32| {
        let r = 3.2;
        p.add(Shape::convex_polygon(
            vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)],
            col,
            Stroke::NONE,
        ));
    };
    notch(pos2(circle_c.x, circle_c.y - 30.0), Color32::from_rgb(147, 197, 253));
    notch(pos2(circle_c.x, circle_c.y + 30.0), Color32::from_rgb(96, 165, 250));
    notch(pos2(circle_c.x - 30.0, circle_c.y), Color32::from_rgb(147, 197, 253));
    notch(pos2(circle_c.x + 30.0, circle_c.y), Color32::from_rgb(192, 132, 252));

    let ic_col = Color32::from_rgb(237, 233, 254);
    if cmp.filter == Filter::Summary {
        icons_svg::balance_scales(&p, circle_c, 38.0, ic_col);
    } else {
        draw_filter_icon(&p, cmp.filter, circle_c, 28.0, ic_col);
    }

    let title_y = circle_c.y + 49.0;
    paint_glow_text(
        &p,
        pos2(rect.center().x, title_y),
        Align2::CENTER_TOP,
        "RESUMEN",
        outfit_bold(15.5),
        Color32::from_rgb(226, 232, 240),
        Color32::from_rgba_unmultiplied(96, 165, 250, 95),
    );

    let mut y = title_y + 28.0;
    let inner_l = rect.left() + 12.0;
    let inner_w = (rect.width() - 24.0).max(40.0);
    let sense = if cmp.detail_modal.is_some() { Sense::hover() } else { Sense::click() };

    if cmp.filter == Filter::Summary {
        let d = cmp.current_derived();
        let fmt_n = |opt: Option<usize>| opt.map_or_else(|| "–".to_string(), |v| v.to_string());
        let dis_n = cmp.result.as_ref().filter(|_| d.is_some()).map(|r| {
            r.mods1.iter().filter(|m| m.is_disabled).count()
                + r.mods2.iter().filter(|m| m.is_disabled).count()
        });
        let cards: [(String, String, usize, Filter, Color32, Color32, Color32, Color32); 4] = [
            (
                fmt_n(d.map(|x| x.equal.len())),
                cmp.mode.equal_label().to_uppercase(),
                0,
                Filter::Equal,
                Color32::from_rgba_unmultiplied(3, 40, 40, 224),
                Color32::from_rgba_unmultiplied(2, 22, 26, 240),
                Color32::from_rgb(0, 210, 148),
                Color32::from_rgb(0, 245, 167),
            ),
            (
                fmt_n(d.map(|x| x.only1.len())),
                "ÚNICOS EN INSTANCIA 1".to_string(),
                1,
                Filter::Summary,
                Color32::from_rgba_unmultiplied(3, 26, 62, 224),
                Color32::from_rgba_unmultiplied(2, 16, 42, 240),
                Color32::from_rgb(14, 165, 233),
                Color32::from_rgb(56, 189, 248),
            ),
            (
                fmt_n(d.map(|x| x.only2.len())),
                "ÚNICOS EN INSTANCIA 2".to_string(),
                2,
                Filter::Summary,
                Color32::from_rgba_unmultiplied(38, 8, 56, 224),
                Color32::from_rgba_unmultiplied(24, 4, 38, 240),
                Color32::from_rgb(217, 70, 239),
                Color32::from_rgb(240, 171, 252),
            ),
            (
                fmt_n(dis_n),
                cmp.mode.disabled_label().to_uppercase(),
                3,
                Filter::Disabled,
                Color32::from_rgba_unmultiplied(42, 8, 52, 224),
                Color32::from_rgba_unmultiplied(26, 4, 34, 240),
                Color32::from_rgb(244, 114, 182),
                Color32::from_rgb(251, 207, 232),
            ),
        ];

        let card_h = ((rect.bottom() - 34.0 - y - 30.0) / 4.0).clamp(52.0, 62.0);
        for (idx, (num, label, icon_kind, target, bg0, bg1, border, bright)) in cards.into_iter().enumerate() {
            let cr = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, card_h));
            if cr.bottom() > rect.bottom() - 18.0 {
                break;
            }
            let resp = ui
                .interact(cr, Id::new(("cmp-cs-card", idx)), sense)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let draw_r = if resp.hovered() { cr.translate(vec2(0.0, -1.5)) } else { cr };
            paint_summary_card(&p, draw_r, &num, &label, icon_kind, bg0, bg1, border, bright, true, resp.hovered());
            if resp.clicked() {
                cmp.goto(target);
            }
            y += card_h + 10.0;
        }
    } else {
        let sr = Rect::from_min_size(pos2(inner_l + 6.0, y), vec2((inner_w - 12.0).max(40.0), 32.0));
        let row_cy = sr.top() + 15.0;
        icons_svg::search(&p, pos2(sr.left() + 10.0, row_cy), 14.0, Color32::from_rgb(56, 189, 248));
        let input_r = Rect::from_center_size(
            pos2((sr.left() + 26.0 + sr.right() - 2.0) * 0.5, row_cy),
            vec2((sr.right() - sr.left() - 28.0).max(20.0), 24.0),
        );
        let te_resp = ui.put(
            input_r,
            egui::TextEdit::singleline(&mut cmp.search_query)
                .hint_text(egui::RichText::new("Buscar...").font(outfit_regular(13.0)).color(Color32::from_rgb(100, 116, 139)))
                .font(outfit_regular(13.0))
                .text_color(Color32::WHITE)
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::symmetric(0, 4))
                .frame(egui::Frame::NONE)
                .desired_width(input_r.width()),
        );
        let line_h = if te_resp.has_focus() { 2.2 } else { 1.5 };
        let line_r = Rect::from_min_size(pos2(sr.left(), sr.bottom() - line_h), vec2(sr.width(), line_h));
        paint_h_gradient_corners(&p, line_r, 1.0, 1.0, 1.0, 1.0, Color32::from_rgb(56, 189, 248), Color32::from_rgb(244, 114, 182));
        y += 42.0;

        if cmp.filter == Filter::Categories {
            let btn_r = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, 38.0));
            cmp.cs_cat_btn_rect = btn_r;
            let resp = ui
                .interact(btn_r, Id::new("cmp-cs-cat-btn"), sense)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let bg = if resp.hovered() { Color32::from_rgba_unmultiplied(139, 92, 246, 64) } else { Color32::from_rgba_unmultiplied(139, 92, 246, 30) };
            let bd = if resp.hovered() { Color32::from_rgba_unmultiplied(139, 92, 246, 155) } else { Color32::from_rgba_unmultiplied(139, 92, 246, 78) };
            p.rect(btn_r, 10.0, bg, Stroke::new(1.0, bd), StrokeKind::Inside);
            icons_svg::grid4(&p, pos2(btn_r.left() + 20.0, btn_r.center().y), 15.0, Color32::from_rgb(196, 181, 253), 1.5);
            p.with_clip_rect(btn_r.shrink2(vec2(34.0, 2.0))).text(
                pos2(btn_r.left() + 36.0, btn_r.center().y),
                Align2::LEFT_CENTER,
                cur_cat,
                outfit_semibold(12.5),
                Color32::from_rgb(226, 232, 240),
            );
            icons_svg::chevron_down(&p, pos2(btn_r.right() - 18.0, btn_r.center().y), 13.0, Color32::from_rgb(196, 181, 253), cmp.cs_cat_menu_open);
            if resp.clicked() {
                cmp.cs_cat_menu_open = !cmp.cs_cat_menu_open;
            }
            y += 48.0;
        } else if cmp.filter == Filter::All {
            let pw = (inner_w - 8.0) * 0.5;
            for (idx, (label, sort_val)) in [("Solo por nombre", AllSort::Name), ("Por tamaño", AllSort::Size)].into_iter().enumerate() {
                let pr = Rect::from_min_size(pos2(inner_l + idx as f32 * (pw + 8.0), y), vec2(pw, 34.0));
                let active = cmp.all_sort == sort_val;
                let resp = ui
                    .interact(pr, Id::new(("cmp-sort-pill", idx)), sense)
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bg, bd, fg) = if active {
                    (Color32::from_rgba_unmultiplied(56, 189, 248, 52), Color32::from_rgb(56, 189, 248), Color32::WHITE)
                } else if resp.hovered() {
                    (Color32::from_rgba_unmultiplied(255, 255, 255, 26), Color32::TRANSPARENT, Color32::WHITE)
                } else {
                    (Color32::from_rgba_unmultiplied(255, 255, 255, 15), Color32::TRANSPARENT, Color32::from_rgb(203, 213, 225))
                };
                p.rect(pr, 8.0, bg, Stroke::new(1.0, bd), StrokeKind::Inside);
                p.text(pr.center(), Align2::CENTER_CENTER, label, outfit_semibold(11.8), fg);
                if resp.clicked() {
                    cmp.all_sort = sort_val;
                }
            }
            y += 44.0;
        }

        let stat_h = 58.0;
        match cmp.filter {
            Filter::Equal => {
                let cr = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, stat_h));
                paint_summary_card(&p, cr, &n1.to_string(), "EN AMBAS INSTANCIAS", 4, Color32::from_rgba_unmultiplied(3, 40, 40, 224), Color32::from_rgba_unmultiplied(2, 22, 26, 240), Color32::from_rgb(0, 210, 148), Color32::from_rgb(0, 245, 167), false, false);
                y += stat_h + 10.0;
            }
            Filter::Versions => {
                let cr = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, stat_h));
                paint_summary_card(&p, cr, &n1.to_string(), "CAMBIAN DE VERSIÓN", 7, Color32::from_rgba_unmultiplied(42, 8, 52, 224), Color32::from_rgba_unmultiplied(26, 4, 34, 240), Color32::from_rgb(244, 114, 182), Color32::from_rgb(251, 207, 232), false, false);
                y += stat_h + 10.0;
            }
            _ => {
                let (ic_k, lbl1, lbl2) = match cmp.filter {
                    Filter::Disabled => (3, "DESHABILITADOS EN INSTANCIA 1".to_string(), "DESHABILITADOS EN INSTANCIA 2".to_string()),
                    Filter::Categories => (5, format!("{} EN INSTANCIA 1", cur_cat.to_uppercase()), format!("{} EN INSTANCIA 2", cur_cat.to_uppercase())),
                    _ => (6, "TODOS EN INSTANCIA 1".to_string(), "TODOS EN INSTANCIA 2".to_string()),
                };
                let c1 = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, stat_h));
                paint_summary_card(&p, c1, &n1.to_string(), &lbl1, ic_k, Color32::from_rgba_unmultiplied(3, 26, 62, 224), Color32::from_rgba_unmultiplied(2, 16, 42, 240), Color32::from_rgb(14, 165, 233), Color32::from_rgb(56, 189, 248), false, false);
                y += stat_h + 10.0;
                let c2 = Rect::from_min_size(pos2(inner_l, y), vec2(inner_w, stat_h));
                paint_summary_card(&p, c2, &n2.to_string(), &lbl2, ic_k, Color32::from_rgba_unmultiplied(38, 8, 56, 224), Color32::from_rgba_unmultiplied(24, 4, 38, 240), Color32::from_rgb(217, 70, 239), Color32::from_rgb(240, 171, 252), false, false);
                y += stat_h + 10.0;
            }
        }

        let bw = (inner_w - 8.0) * 0.5;
        let copy_r = Rect::from_min_size(pos2(inner_l, y + 4.0), vec2(bw, 34.0));
        let back_r = Rect::from_min_size(pos2(inner_l + bw + 8.0, y + 4.0), vec2(bw, 34.0));

        let copy_resp = ui.interact(copy_r, Id::new("cmp-btn-copy"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
        p.rect_filled(copy_r, 8.0, if copy_resp.hovered() { Color32::from_rgba_unmultiplied(59, 130, 246, 82) } else { Color32::from_rgba_unmultiplied(59, 130, 246, 46) });
        let c_fg = if copy_resp.hovered() { Color32::WHITE } else { Color32::from_rgb(147, 197, 253) };
        icons_svg::copy(&p, pos2(copy_r.center().x - 36.0, copy_r.center().y), 13.0, c_fg);
        p.text(pos2(copy_r.center().x + 8.0, copy_r.center().y), Align2::CENTER_CENTER, "Copiar lista", outfit_semibold(12.0), c_fg);
        if copy_resp.clicked() {
            copy_current_list(cmp, now);
        }

        let back_resp = ui.interact(back_r, Id::new("cmp-btn-back"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
        p.rect_filled(back_r, 8.0, if back_resp.hovered() { Color32::from_rgba_unmultiplied(255, 255, 255, 32) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 16) });
        let b_fg = if back_resp.hovered() { Color32::WHITE } else { Color32::from_rgb(203, 213, 225) };
        icons_svg::chevron_left(&p, pos2(back_r.center().x - 22.0, back_r.center().y), 13.0, b_fg);
        p.text(pos2(back_r.center().x + 6.0, back_r.center().y), Align2::CENTER_CENTER, "Volver", outfit_semibold(12.0), b_fg);
        if back_resp.clicked() {
            cmp.goto(Filter::Summary);
        }
    }

    let wave_r = Rect::from_min_max(pos2(rect.left() + 10.0, rect.bottom() - 26.0), pos2(rect.right() - 10.0, rect.bottom() - 6.0));
    if wave_r.is_positive() {
        let samples = 36;
        for (wave_idx, (c_left, c_right, amp, phase, alpha)) in [
            (Color32::from_rgb(14, 165, 233), Color32::from_rgb(129, 140, 248), 6.0_f32, 0.0_f32, 130u8),
            (Color32::from_rgb(99, 102, 241), Color32::from_rgb(217, 70, 239), 4.5_f32, 1.3_f32, 110u8),
        ]
        .into_iter()
        .enumerate()
        {
            let mut prev: Option<Pos2> = None;
            for i in 0..=samples {
                let u = i as f32 / samples as f32;
                let x = wave_r.left() + wave_r.width() * u;
                let env = (std::f32::consts::PI * u).sin();
                let y_off = (u * 14.0 + phase + wave_idx as f32 * 0.7).sin() * amp * env;
                let pt = pos2(x, wave_r.bottom() - 4.0 - y_off.abs());
                if let Some(a) = prev {
                    let c = lerp_color(c_left, c_right, u);
                    let col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha as f32 * (0.3 + 0.7 * env)) as u8);
                    p.line_segment([a, pt], Stroke::new(1.3, col));
                }
                prev = Some(pt);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_summary_card(
    p: &Painter,
    r: Rect,
    num: &str,
    label: &str,
    icon_kind: usize,
    bg0: Color32,
    bg1: Color32,
    border: Color32,
    bright: Color32,
    show_chev: bool,
    hovered: bool,
) {
    paint_v_gradient(p, r, 15.0, bg0, bg1);
    if hovered {
        p.rect_filled(r, 15.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));
    }
    paint_smooth_round_border(p, r, 15.0, 15.0, 15.0, 15.0, 1.5, StrokeKind::Inside, 0, |_| border);

    let disc_c = pos2(r.left() + 30.0, r.center().y);
    let disc_r = if hovered { 20.0 } else { 19.0 };
    p.circle_filled(disc_c, disc_r, Color32::from_rgba_unmultiplied(bg1.r(), bg1.g(), bg1.b(), 242));
    p.circle_stroke(disc_c, disc_r, Stroke::new(1.5, Color32::from_rgba_unmultiplied(border.r(), border.g(), border.b(), 180)));

    match icon_kind {
        0 => icons_svg::chain(p, disc_c, 19.0, bright, 1.9),
        1 | 2 => icons_svg::cube(p, disc_c, 18.0, bright, 1.7),
        3 => icons_svg::disabled(p, disc_c, 18.0, bright, 1.7),
        4 => icons_svg::hex_check(p, disc_c, 18.0, bright, 1.7),
        5 => icons_svg::grid4(p, disc_c, 17.0, bright, 1.7),
        6 => icons_svg::list_bullets(p, disc_c, 17.0, bright, 1.7),
        _ => icons_svg::version_diff(p, disc_c, 18.0, bright, 1.8),
    }

    let text_l = r.left() + 60.0;
    let text_r = r.right() - if show_chev { 28.0 } else { 12.0 };
    let clip = Rect::from_min_max(pos2(text_l, r.top() + 4.0), pos2(text_r.max(text_l + 10.0), r.bottom() - 4.0));
    let tp = p.with_clip_rect(clip);
    tp.text(pos2(text_l, r.center().y - 1.0), Align2::LEFT_BOTTOM, num, outfit_bold(22.0), bright);
    tp.text(pos2(text_l, r.center().y + 3.0), Align2::LEFT_TOP, label, outfit_bold(9.0), border);

    if show_chev {
        let chev_a = if hovered { 242 } else { 145 };
        let cx = r.right() - 16.0 + if hovered { 2.0 } else { 0.0 };
        icons_svg::chevron_right(p, pos2(cx, r.center().y), 14.0, Color32::from_rgba_unmultiplied(border.r(), border.g(), border.b(), chev_a));
    }
}

fn paint_right_vdiff(cmp: &mut Comparador, ui: &mut Ui, rect: Rect, ks: f32, now: Instant) {
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter().clone();
    panel_bg(&p, rect, 16.0, 16.0, 16.0, 16.0, Color32::from_rgb(168, 85, 247), 44, TopGlowMode::Smooth);

    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 50.0));
    let sense = if cmp.detail_modal.is_some() { Sense::hover() } else { Sense::click() };
    let head_resp = ui.interact(head, Id::new("cmp-vdiff-head"), sense).on_hover_cursor(egui::CursorIcon::PointingHand);
    if head_resp.hovered() {
        let pts = rounded_rect_pts(head, 16.0, 16.0, 0.0, 0.0);
        p.add(Shape::convex_polygon(pts, Color32::from_rgba_unmultiplied(168, 85, 247, 22), Stroke::NONE));
    }
    if head_resp.clicked() {
        cmp.goto(Filter::Versions);
    }

    icons_svg::version_diff(&p, pos2(head.left() + 26.0, head.center().y), 20.0, Color32::from_rgb(192, 132, 252), 2.0);
    let title_sz = (18.0 * ks).clamp(15.0, 19.5);
    let cnt_sz = (15.0 * ks).clamp(14.0, 17.0);
    let title_clip = Rect::from_min_max(pos2(head.left() + 44.0, head.top() + 4.0), pos2((head.right() - 40.0).max(head.left() + 50.0), head.bottom() - 4.0));
    p.with_clip_rect(title_clip).text(pos2(head.left() + 44.0, head.center().y), Align2::LEFT_CENTER, "Diferencias de versión", outfit_bold(title_sz), Color32::WHITE);

    let versions: Vec<PairEntry> = cmp.current_derived().map(|d| d.versions.clone()).unwrap_or_default();
    let has_data = cmp.current_derived().is_some();
    let cnt_str = if has_data { versions.len().to_string() } else { "–".to_string() };
    p.text(pos2(head.right() - 16.0, head.center().y), Align2::RIGHT_CENTER, &cnt_str, outfit_bold(cnt_sz), Color32::from_rgb(165, 180, 252));

    let body = Rect::from_min_max(pos2(rect.left() + 2.0, head.bottom()), pos2(rect.right() - 2.0, rect.bottom() - 6.0));
    if !body.is_positive() {
        return;
    }

    if !has_data {
        if cmp.weighing {
            paint_weighing(&p, body, cmp.anim_time(now));
        } else {
            paint_empty_msg(&p, body, "Sin comparación todavía", "");
        }
        return;
    }

    if versions.is_empty() {
        paint_empty_msg(&p, body, "Ningún mod cambia de versión", "");
        return;
    }

    let mut clicked_mod: Option<ModInfo> = None;
    let row_h = 46.0_f32;
    let mut child = ui.new_child(UiBuilder::new().id_salt("cmp-vdiff-scroll").max_rect(body));
    child.set_clip_rect(body);
    let ss_out = cmp_smooth_scroll(&mut child, body, "cmp-vdiff-sa", cmp.active_theme, cmp.reduced_motion, |ui, sa| {
        sa.show_rows(ui, row_h, versions.len(), |ui, range| {
            let row_w = body.width();
            for i in range {
                let pair = &versions[i];
                let (rr, resp) = ui.allocate_exact_size(vec2(row_w, row_h), sense);
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let rp = ui.painter();
                if resp.hovered() {
                    rp.rect_filled(rr, 6.0, Color32::from_rgba_unmultiplied(99, 102, 241, 22));
                }
                if resp.clicked() {
                    clicked_mod = Some(pair.a.clone());
                }

                let ic_r = Rect::from_min_size(pos2(rr.left() + 12.0, rr.center().y - 16.0), vec2(32.0, 32.0));
                paint_mod_icon(cmp, rp, ic_r, &pair.a, 7.0, 10.5);

                let va = clean_version(&pair.a.version);
                let vb = pair.b.as_ref().map(|b| clean_version(&b.version)).unwrap_or_default();
                let ver_text = format!("{} → {}", if va.is_empty() { "?" } else { &va }, if vb.is_empty() { "?" } else { &vb });
                let vg = rp.layout_no_wrap(ver_text, outfit_regular(11.5), Color32::from_rgb(226, 232, 240));
                let vw = vg.size().x.min(105.0);
                let vr = Rect::from_min_max(pos2(rr.right() - 10.0 - vw, rr.top()), pos2(rr.right() - 10.0, rr.bottom()));
                rp.with_clip_rect(vr).galley(pos2(vr.right() - vg.size().x, rr.center().y - vg.size().y * 0.5), vg, Color32::from_rgb(226, 232, 240));

                let tl = ic_r.right() + 10.0;
                let tr = (vr.left() - 8.0).max(tl + 12.0);
                let tp = rp.with_clip_rect(Rect::from_min_max(pos2(tl, rr.top() + 3.0), pos2(tr, rr.bottom() - 3.0)));
                tp.text(pos2(tl, rr.center().y - 1.0), Align2::LEFT_BOTTOM, &pair.a.display_name, outfit_medium(12.5), Color32::from_rgb(248, 250, 252));
                let eq_sub;
                let sub = if pair.match_info.match_type == "equivalent" {
                    let name_b = pair.b.as_ref().map_or(pair.match_info.candidate_name.as_str(), |b| b.display_name.as_str());
                    eq_sub = format!("{} ≈ {} (equivalente)", pair.a.display_name, name_b);
                    eq_sub.as_str()
                } else if pair.a.category.is_empty() {
                    "Otros"
                } else {
                    pair.a.category.as_str()
                };
                tp.text(pos2(tl, rr.center().y + 1.5), Align2::LEFT_TOP, sub, outfit_regular(10.8), Color32::from_rgb(124, 131, 195));
            }
        })
    });
    cmp.scrolling |= ss_out.scrolling;
    cmp.scrolling_fast |= ss_out.fast;

    if let Some(m) = clicked_mod {
        cmp.open_detail(m);
    }
}

fn draw_filter_icon(p: &Painter, filter: Filter, c: Pos2, size: f32, col: Color32) {
    match filter {
        Filter::Summary => icons_svg::cube(p, c, size, col, 1.7),
        Filter::Equal => icons_svg::hex_check(p, c, size, col, 1.7),
        Filter::Disabled => icons_svg::disabled(p, c, size, col, 1.7),
        Filter::Categories => icons_svg::grid4(p, c, size, col, 1.7),
        Filter::All => icons_svg::list_bullets(p, c, size, col, 1.7),
        Filter::Versions => icons_svg::version_diff(p, c, size, col, 1.8),
    }
}

fn paint_empty_msg(p: &Painter, r: Rect, title: &str, sub: &str) {
    let cp = p.with_clip_rect(r);
    let cy = r.center().y;
    if sub.is_empty() {
        cp.text(pos2(r.center().x, cy), Align2::CENTER_CENTER, title, outfit_semibold(13.5), Color32::from_rgb(226, 232, 240));
    } else {
        cp.text(pos2(r.center().x, cy - 6.0), Align2::CENTER_BOTTOM, title, outfit_semibold(13.5), Color32::from_rgb(226, 232, 240));
        cp.text(pos2(r.center().x, cy + 4.0), Align2::CENTER_TOP, sub, outfit_regular(12.0), Color32::from_rgb(124, 134, 176));
    }
}

fn paint_weighing(p: &Painter, r: Rect, t: f32) {
    let cp = p.with_clip_rect(r);
    let cy = r.center().y;
    let cols = [Color32::from_rgb(96, 165, 250), Color32::from_rgb(167, 139, 250), Color32::from_rgb(232, 121, 249)];
    for (i, col) in cols.into_iter().enumerate() {
        let phase = (t * 6.5 - i as f32 * 0.85).sin().max(0.0);
        let x = r.center().x + (i as f32 - 1.0) * 14.0;
        let y = cy - 26.0 - phase * 8.0;
        cp.rect_filled(Rect::from_center_size(pos2(x, y), vec2(8.0, 8.0)), 2.0, col);
    }
    cp.text(pos2(r.center().x, cy - 6.0), Align2::CENTER_BOTTOM, "Pesando mods...", outfit_semibold(13.5), Color32::from_rgb(226, 232, 240));
    cp.text(pos2(r.center().x, cy + 4.0), Align2::CENTER_TOP, "Leyendo los archivos de las dos instancias", outfit_regular(12.0), Color32::from_rgb(124, 134, 176));
}

fn copy_current_list(cmp: &mut Comparador, now: Instant) {
    let (Some(res), Some(a), Some(b)) = (&cmp.result, cmp.inst_a(), cmp.inst_b()) else {
        return;
    };
    let d = &res.derived;
    let solo = |m: &ModInfo| {
        let v = clean_version(&m.version);
        format!("{} ({})", m.display_name, if v.is_empty() { &m.filename } else { &v })
    };
    let pair = |p: &PairEntry| {
        let va = clean_version(&p.a.version);
        let vb = p.b.as_ref().map(|x| clean_version(&x.version)).unwrap_or_default();
        let va = if va.is_empty() { "?" } else { &va };
        let vb = if vb.is_empty() { "?" } else { &vb };
        if va == vb { format!("{}: {va}", p.a.display_name) } else { format!("{}: {va} → {vb}", p.a.display_name) }
    };
    let mut lines: Vec<String> = Vec::new();
    match cmp.filter {
        Filter::Equal => lines.extend(d.equal.iter().map(pair)),
        Filter::Versions => lines.extend(d.versions.iter().map(pair)),
        Filter::Disabled => {
            lines.push(format!("Deshabilitados en {}:", a.instance.name));
            lines.extend(res.mods1.iter().filter(|m| m.is_disabled).map(|m| format!("  {}", solo(m))));
            lines.push(String::new());
            lines.push(format!("Deshabilitados en {}:", b.instance.name));
            lines.extend(res.mods2.iter().filter(|m| m.is_disabled).map(|m| format!("  {}", solo(m))));
        }
        Filter::Categories => {
            let cur = &cmp.selected_category;
            lines.push(format!("Categoría [{cur}] en {}:", a.instance.name));
            lines.extend(res.mods1.iter().filter(|m| (if m.category.is_empty() { "Otros" } else { m.category.as_str() }) == cur).map(|m| format!("  {}", solo(m))));
            lines.push(String::new());
            lines.push(format!("Categoría [{cur}] en {}:", b.instance.name));
            lines.extend(res.mods2.iter().filter(|m| (if m.category.is_empty() { "Otros" } else { m.category.as_str() }) == cur).map(|m| format!("  {}", solo(m))));
        }
        Filter::All | Filter::Summary => {
            lines.push(format!("Todos los {} de {}:", cmp.mode.name().to_lowercase(), a.instance.name));
            lines.extend(res.mods1.iter().map(|m| format!("  {}", solo(m))));
            lines.push(String::new());
            lines.push(format!("Todos los {} de {}:", cmp.mode.name().to_lowercase(), b.instance.name));
            lines.extend(res.mods2.iter().map(|m| format!("  {}", solo(m))));
        }
    }
    let head = format!("Comparador · {} vs {}", a.instance.name, b.instance.name);
    let full = format!("{head}\n\n{}", lines.join("\n"));
    if copy_to_clipboard(&full) {
        cmp.show_toast("Lista copiada al portapapeles", now);
    } else {
        cmp.show_toast("No se pudo copiar", now);
    }
}

pub(super) fn paint_overlays(
    cmp: &mut Comparador,
    ctx: &egui::Context,
    screen: Rect,
    collection_art: Option<CollectionArt>,
    now: Instant,
) {
    let clicked_anywhere = ctx.input(|i| i.pointer.primary_clicked());
    let click_pos = ctx.input(|i| i.pointer.interact_pos());

    // 1. Mode dropdown (Mods / Texturas / Shaders)
    if cmp.mode_menu_open && cmp.mode_btn_rect.is_positive() {
        let menu_w = (cmp.mode_btn_rect.width() - 8.0).max(160.0);
        let menu_h = 3.0 * 36.0 + 18.0;
        let mr = Rect::from_min_size(pos2(cmp.mode_btn_rect.left() + 4.0, cmp.mode_btn_rect.bottom() - 2.0), vec2(menu_w, menu_h));
        if clicked_anywhere && click_pos.is_some_and(|p| !mr.contains(p) && !cmp.mode_btn_rect.contains(p)) {
            cmp.mode_menu_open = false;
        } else {
            egui::Area::new(Id::new("cmp-mode-menu"))
                .order(Order::Foreground)
                .fixed_pos(mr.min)
                .default_size(mr.size())
                .fade_in(false)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(mr.size());
                    let p = ui.painter().clone();
                    p.rect(mr, 12.0, Color32::from_rgba_unmultiplied(14, 10, 36, 250), Stroke::new(1.0, Color32::from_rgba_unmultiplied(139, 92, 246, 68)), StrokeKind::Inside);
                    for (idx, (mode, label)) in [
                        (CompareMode::Mods, "Mods"),
                        (CompareMode::Textures, "Texturas"),
                        (CompareMode::Shaders, "Shaders"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let r = Rect::from_min_size(pos2(mr.left() + 6.0, mr.top() + 6.0 + idx as f32 * 37.0), vec2(mr.width() - 12.0, 34.0));
                        let resp = ui.interact(r, Id::new(("cmp-mode-opt", idx)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let sel = cmp.mode == mode;
                        if sel {
                            paint_h_gradient_corners(&p, r, 8.0, 8.0, 8.0, 8.0, Color32::from_rgba_unmultiplied(109, 40, 217, 155), Color32::from_rgba_unmultiplied(76, 29, 149, 166));
                        } else if resp.hovered() {
                            p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(139, 92, 246, 56));
                        }
                        let ic_col = if sel { Color32::from_rgb(192, 132, 252) } else { Color32::from_rgb(167, 139, 250) };
                        let fg = if sel || resp.hovered() { Color32::WHITE } else { Color32::from_rgb(196, 181, 253) };
                        let ic_c = pos2(r.left() + 20.0, r.center().y);
                        match mode {
                            CompareMode::Mods => icons_svg::cube(&p, ic_c, 16.0, ic_col, 1.6),
                            CompareMode::Textures => icons_svg::layers(&p, ic_c, 16.0, ic_col, 1.6),
                            CompareMode::Shaders => icons_svg::sun(&p, ic_c, 16.0, ic_col, 1.6),
                        }
                        p.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, if sel { outfit_semibold(13.0) } else { outfit_medium(13.0) }, fg);
                        if resp.clicked() {
                            cmp.set_mode(mode);
                        }
                    }
                });
        }
    }

    // 2. Category dropdown (sidebar OR center picker)
    let cat_anchor = if cmp.cat_menu_open && cmp.cat_btn_rect.is_positive() {
        Some((cmp.cat_btn_rect, false))
    } else if cmp.cs_cat_menu_open && cmp.cs_cat_btn_rect.is_positive() {
        Some((cmp.cs_cat_btn_rect, true))
    } else {
        None
    };
    if let Some((anchor, from_center)) = cat_anchor {
        let cats = cmp.available_categories();
        let row_h = 34.0_f32;
        let max_h = (screen.height() - anchor.bottom() - 24.0).clamp(120.0, 420.0);
        let content_h = (cats.len().max(1) as f32 * row_h + 14.0).min(max_h);
        let mr = Rect::from_min_size(pos2(anchor.left() + 4.0, anchor.bottom() + 2.0), vec2((anchor.width() - 8.0).max(165.0), content_h));
        if clicked_anywhere && click_pos.is_some_and(|p| !mr.contains(p) && !anchor.contains(p)) {
            cmp.cat_menu_open = false;
            cmp.cs_cat_menu_open = false;
        } else {
            let mut chosen: Option<String> = None;
            egui::Area::new(Id::new(("cmp-cat-menu", from_center)))
                .order(Order::Foreground)
                .fixed_pos(mr.min)
                .default_size(mr.size())
                .fade_in(false)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(mr.size());
                    let p = ui.painter().clone();
                    p.rect(mr, 12.0, Color32::from_rgba_unmultiplied(14, 10, 36, 250), Stroke::new(1.0, Color32::from_rgba_unmultiplied(139, 92, 246, 68)), StrokeKind::Inside);
                    let inner = mr.shrink(6.0);
                    let mut child = ui.new_child(UiBuilder::new().id_salt("cmp-cat-scroll").max_rect(inner));
                    child.set_clip_rect(inner);
                    cmp_smooth_scroll(&mut child, inner, ("cmp-cat-sa", from_center), cmp.active_theme, cmp.reduced_motion, |ui, sa| {
                        sa.show(ui, |ui| {
                            if cats.is_empty() {
                                ui.allocate_exact_size(vec2(inner.width(), 30.0), Sense::hover());
                                ui.painter().text(inner.center(), Align2::CENTER_CENTER, "Sin categorías", outfit_regular(12.5), Color32::from_rgb(148, 163, 184));
                            } else {
                                for (cat, count) in &cats {
                                    let (r, resp) = ui.allocate_exact_size(vec2(inner.width(), row_h), Sense::click());
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let sel = cmp.selected_category == *cat;
                                    let rp = ui.painter();
                                    if sel {
                                        paint_h_gradient_corners(rp, r, 8.0, 8.0, 8.0, 8.0, Color32::from_rgba_unmultiplied(109, 40, 217, 155), Color32::from_rgba_unmultiplied(76, 29, 149, 166));
                                    } else if resp.hovered() {
                                        rp.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(139, 92, 246, 56));
                                    }
                                    let fg = if sel || resp.hovered() { Color32::WHITE } else { Color32::from_rgb(196, 181, 253) };
                                    rp.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, cat, if sel { outfit_semibold(12.8) } else { outfit_medium(12.8) }, fg);
                                    let cnt_col = if sel { Color32::WHITE } else { Color32::from_rgba_unmultiplied(255, 255, 255, 115) };
                                    rp.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, count.to_string(), outfit_semibold(11.0), cnt_col);
                                    if resp.clicked() {
                                        chosen = Some(cat.clone());
                                    }
                                }
                            }
                        })
                    });
                });
            if let Some(cat) = chosen {
                cmp.selected_category = cat;
                cmp.cat_menu_open = false;
                cmp.cs_cat_menu_open = false;
                cmp.filter = Filter::Categories;
            }
        }
    }

    // 3. Right-click Sort Context Menu (Todos los mods)
    if let Some(pos) = cmp.sort_ctx_pos {
        let mw = 224.0_f32;
        let mh = 114.0_f32;
        let x = pos.x.min(screen.right() - mw - 10.0).max(10.0);
        let y = pos.y.min(screen.bottom() - mh - 10.0).max(10.0);
        let mr = Rect::from_min_size(pos2(x, y), vec2(mw, mh));
        if clicked_anywhere && click_pos.is_some_and(|p| !mr.contains(p)) {
            cmp.sort_ctx_pos = None;
        } else {
            egui::Area::new(Id::new("cmp-sort-ctx"))
                .order(Order::Foreground)
                .fixed_pos(mr.min)
                .default_size(mr.size())
                .fade_in(false)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(mr.size());
                    let p = ui.painter().clone();
                    p.rect(mr, 12.0, Color32::from_rgba_unmultiplied(12, 9, 32, 252), Stroke::new(1.0, Color32::from_rgba_unmultiplied(139, 92, 246, 95)), StrokeKind::Inside);
                    p.text(pos2(mr.left() + 14.0, mr.top() + 14.0), Align2::LEFT_TOP, "ORDENAR MODS", outfit_bold(10.0), Color32::from_rgb(192, 132, 252));
                    p.text(pos2(mr.right() - 14.0, mr.top() + 14.0), Align2::RIGHT_TOP, "Todos los mods", outfit_regular(10.0), Color32::from_rgb(148, 163, 184));
                    p.line_segment([pos2(mr.left() + 10.0, mr.top() + 34.0), pos2(mr.right() - 10.0, mr.top() + 34.0)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)));
                    for (idx, (label, sort_v)) in [("Solo por nombre (A-Z)", AllSort::Name), ("Por tamaño y nombre", AllSort::Size)].into_iter().enumerate() {
                        let rr = Rect::from_min_size(pos2(mr.left() + 6.0, mr.top() + 40.0 + idx as f32 * 34.0), vec2(mr.width() - 12.0, 32.0));
                        let resp = ui.interact(rr, Id::new(("cmp-ctx-s", idx)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let active = cmp.all_sort == sort_v;
                        if active {
                            p.rect_filled(rr, 7.0, Color32::from_rgba_unmultiplied(168, 85, 247, 56));
                        } else if resp.hovered() {
                            p.rect_filled(rr, 7.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18));
                        }
                        let fg = if active || resp.hovered() { Color32::WHITE } else { Color32::from_rgb(203, 213, 225) };
                        p.text(pos2(rr.left() + 12.0, rr.center().y), Align2::LEFT_CENTER, label, outfit_medium(12.5), fg);
                        if resp.clicked() {
                            cmp.all_sort = sort_v;
                            cmp.sort_ctx_pos = None;
                        }
                    }
                });
        }
    }

    // 4. Instance Picker (.cmp-picker)
    if let Some(side) = cmp.picker_side {
        let card = if side == Side::A { cmp.card1_rect } else { cmp.card2_rect };
        let pw = card.width().min(screen.width() - 32.0).max(260.0);
        let px = card.left().clamp(16.0, (screen.width() - pw - 16.0).max(16.0));
        let py = card.bottom() + 8.0;
        let max_h = (screen.bottom() - py - 80.0).clamp(180.0, 340.0);
        let pr = Rect::from_min_size(pos2(px, py), vec2(pw, max_h));

        if clicked_anywhere && click_pos.is_some_and(|p| !pr.contains(p) && !cmp.card1_rect.contains(p) && !cmp.card2_rect.contains(p)) {
            cmp.picker_side = None;
        } else {
            paint_instance_picker(cmp, ctx, pr, side, collection_art, now);
        }
    }

    // 5. Mod Detail Modal (#modal-cmp-mod-detail)
    if cmp.detail_modal.is_some() {
        paint_detail_modal(cmp, ctx, screen, now);
    }

    // 6. Floating Toast
    if let Some((msg, _)) = &cmp.toast {
        let msg = msg.clone();
        egui::Area::new(Id::new("cmp-toast"))
            .order(Order::Tooltip)
            .fixed_pos(pos2(screen.center().x - 150.0, screen.bottom() - 220.0))
            .default_size(vec2(300.0, 38.0))
            .fade_in(false)
            .movable(false)
            .show(ctx, |ui| {
                let p = ui.painter();
                let g = p.layout_no_wrap(msg, outfit_medium(13.0), Color32::WHITE);
                let bw = g.size().x + 32.0;
                let tr = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 200.0), vec2(bw, 36.0));
                p.rect(tr, 10.0, Color32::from_rgba_unmultiplied(15, 10, 42, 244), Stroke::new(1.2, Color32::from_rgba_unmultiplied(139, 92, 246, 175)), StrokeKind::Inside);
                p.galley(pos2(tr.center().x - g.size().x * 0.5, tr.center().y - g.size().y * 0.5), g, Color32::WHITE);
            });
    }
}

fn paint_instance_picker(
    cmp: &mut Comparador,
    ctx: &egui::Context,
    rect: Rect,
    side: Side,
    collection_art: Option<CollectionArt>,
    now: Instant,
) {
    let accent = if side == Side::A {
        Color32::from_rgb(56, 189, 248)
    } else {
        Color32::from_rgb(211, 65, 255)
    };
    let mut chosen_path: Option<String> = None;

    egui::Area::new(Id::new("cmp-picker"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .fade_in(false)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            let p = ui.painter().clone();
            p.rect_filled(rect, 14.0, Color32::from_rgb(4, 4, 22));
            let (b_top, b_mid, b_bot) = if side == Side::A {
                (
                    Color32::from_rgba_unmultiplied(165, 243, 255, 238),
                    Color32::from_rgba_unmultiplied(56, 189, 248, 175),
                    Color32::from_rgba_unmultiplied(14, 72, 118, 95),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(235, 130, 255, 235),
                    Color32::from_rgba_unmultiplied(211, 65, 255, 165),
                    Color32::from_rgba_unmultiplied(72, 20, 104, 95),
                )
            };
            paint_v_gradient_border(&p, rect, 14.0, 1.5, 44, b_top, b_mid, b_bot);

            let head_h = 46.0;
            let title = if side == Side::A { "Elige la instancia 1" } else { "Elige la instancia 2" };
            p.text(pos2(rect.left() + 14.0, rect.top() + 23.0), Align2::LEFT_CENTER, title, outfit_semibold(14.0), Color32::from_rgb(224, 231, 255));

            let search_w = (rect.width() * 0.36).clamp(110.0, 172.0);
            let search_r = Rect::from_min_size(pos2(rect.right() - 20.0 - search_w, rect.top() + 11.0), vec2(search_w, 26.0));
            let reload_r = Rect::from_min_size(pos2(search_r.left() - 38.0, rect.top() + 9.0), vec2(28.0, 28.0));

            let rel_resp = ui.interact(reload_r, Id::new("cmp-picker-reload"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if rel_resp.hovered() {
                p.rect_filled(reload_r, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
            }
            let spinning = cmp.picker_reloading_until.is_some_and(|u| now < u);
            let spin_angle = if spinning { cmp.anim_time(now) * 8.0 } else { 0.0 };
            let rel_col = if rel_resp.hovered() || spinning { accent } else { Color32::from_rgb(148, 163, 184) };
            icons_svg::reload(&p, reload_r.center(), 16.0, rel_col, spin_angle);
            if rel_resp.clicked() {
                cmp.reload_requested = true;
                cmp.picker_reloading_until = Some(now + Duration::from_millis(800));
            }

            icons_svg::search(&p, pos2(search_r.left() + 8.0, search_r.center().y), 13.0, Color32::from_rgb(100, 116, 139));
            let te = ui.put(
                Rect::from_min_max(pos2(search_r.left() + 20.0, search_r.top()), search_r.max),
                egui::TextEdit::singleline(&mut cmp.picker_search)
                    .hint_text(egui::RichText::new("Buscar instancia...").font(outfit_regular(12.5)).color(Color32::from_rgb(100, 116, 139)))
                    .font(outfit_regular(12.5))
                    .text_color(Color32::WHITE)
                    .frame(egui::Frame::NONE)
                    .desired_width(search_w - 20.0),
            );
            if cmp.picker_opened_at.is_some_and(|t0| now.duration_since(t0) < Duration::from_millis(80)) {
                te.request_focus();
            }
            let ul_col = if te.has_focus() { accent } else { Color32::from_rgba_unmultiplied(255, 255, 255, 46) };
            p.line_segment([pos2(search_r.left(), search_r.bottom()), pos2(search_r.right(), search_r.bottom())], Stroke::new(if te.has_focus() { 2.0 } else { 1.4 }, ul_col));

            let q = cmp.picker_search.trim().to_lowercase();
            let cur_path = match side { Side::A => cmp.side_a.as_deref(), Side::B => cmp.side_b.as_deref() }.map(norm_path);
            let other_path = match side { Side::A => cmp.side_b.as_deref(), Side::B => cmp.side_a.as_deref() }.map(norm_path);

            let filtered: Vec<_> = cmp
                .instances
                .iter()
                .filter(|e| {
                    q.is_empty()
                        || e.instance.name.to_lowercase().contains(&q)
                        || e.instance.mc_version.to_lowercase().contains(&q)
                        || e.instance.loader.to_lowercase().contains(&q)
                })
                .cloned()
                .collect();

            if te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && let Some(first) = filtered.first() {
                chosen_path = Some(first.instance.path.clone());
            }

            let grid_r = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top() + head_h), pos2(rect.right() - 12.0, rect.bottom() - 12.0));
            if filtered.is_empty() {
                paint_empty_msg(&p, grid_r, if cmp.instances.is_empty() { "Todavía no hay instancias" } else { "Ninguna instancia coincide" }, "");
            } else {
                let cols = if grid_r.width() >= 520.0 { 2 } else { 1 };
                let col_gap = 6.0;
                let cell_w = (grid_r.width() - col_gap * (cols - 1) as f32) / cols as f32;
                let cell_h = 52.0;
                let rows_n = filtered.len().div_ceil(cols);

                let mut child = ui.new_child(UiBuilder::new().id_salt("cmp-picker-grid").max_rect(grid_r));
                child.set_clip_rect(grid_r);
                cmp_smooth_scroll(&mut child, grid_r, "cmp-picker-sa", cmp.active_theme, cmp.reduced_motion, |ui, sa| {
                    sa.show_rows(ui, cell_h + 6.0, rows_n, |ui, range| {
                    for row in range {
                        let (row_rect, _) = ui.allocate_exact_size(vec2(grid_r.width(), cell_h + 6.0), Sense::hover());
                        for c in 0..cols {
                            let idx = row * cols + c;
                            let Some(entry) = filtered.get(idx) else { continue };
                            let cr = Rect::from_min_size(pos2(row_rect.left() + c as f32 * (cell_w + col_gap), row_rect.top()), vec2(cell_w, cell_h));
                            let resp = ui.interact(cr, Id::new(("cmp-pick", idx)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let np = norm_path(&entry.instance.path);
                            let is_cur = cur_path.as_deref() == Some(np.as_str());
                            let is_other = other_path.as_deref() == Some(np.as_str());

                            let bg = if is_cur {
                                Color32::from_rgba_unmultiplied(99, 102, 241, 72)
                            } else if resp.hovered() {
                                Color32::from_rgba_unmultiplied(99, 102, 241, 42)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                            };
                            let rp = ui.painter();
                            rp.rect_filled(cr, 10.0, bg);

                            let ic_r = Rect::from_min_size(pos2(cr.left() + 10.0, cr.center().y - 18.0), vec2(36.0, 36.0));
                            if let Some(art) = collection_art {
                                let poly = rounded_rect_pts(ic_r, 8.0, 8.0, 8.0, 8.0);
                                let tint = if is_other { Color32::from_white_alpha(180) } else { Color32::WHITE };
                                paint_textured_poly(rp, art.id, ic_r, art.uv(entry.icon), &poly, tint);
                            } else {
                                rp.rect_filled(ic_r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14));
                            }

                            let mut text_right = cr.right() - 10.0;
                            if is_cur || is_other {
                                let tag = if is_cur { "Aquí" } else { "Intercambiar" };
                                let tg = rp.layout_no_wrap(tag.to_string(), outfit_medium(9.5), Color32::from_rgb(224, 231, 255));
                                let tw = tg.size().x + 14.0;
                                let tr = Rect::from_min_size(pos2(text_right - tw, cr.center().y - 9.0), vec2(tw, 18.0));
                                rp.rect_filled(tr, 9.0, Color32::from_rgba_unmultiplied(99, 102, 241, 78));
                                rp.galley(pos2(tr.center().x - tg.size().x * 0.5, tr.center().y - tg.size().y * 0.5), tg, Color32::from_rgb(224, 231, 255));
                                text_right = tr.left() - 6.0;
                            }

                            let tl = ic_r.right() + 10.0;
                            let tclip = Rect::from_min_max(pos2(tl, cr.top() + 4.0), pos2(text_right.max(tl + 12.0), cr.bottom() - 4.0));
                            let tp = rp.with_clip_rect(tclip);
                            let alpha = if is_other { 180 } else { 255 };
                            tp.text(pos2(tl, cr.center().y - 1.5), Align2::LEFT_BOTTOM, &entry.instance.name, outfit_bold(13.0), Color32::from_rgba_unmultiplied(241, 245, 249, alpha));
                            let meta = format!("Minecraft {} · {} · {} mods", entry.instance.mc_version, format_loader(&entry.instance), entry.instance.mod_count);
                            tp.text(pos2(tl, cr.center().y + 1.5), Align2::LEFT_TOP, &meta, outfit_regular(11.0), Color32::from_rgba_unmultiplied(148, 163, 184, alpha));

                            if resp.clicked() {
                                chosen_path = Some(entry.instance.path.clone());
                            }
                        }
                    }
                    })
                });
            }
        });

    if let Some(path) = chosen_path {
        cmp.choose_side(side, path, now);
    }
}

fn fmt_downloads(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{} K", (n as f64 / 1_000.0).round() as u64)
    } else {
        n.to_string()
    }
}

fn paint_detail_modal(cmp: &mut Comparador, ctx: &egui::Context, screen: Rect, now: Instant) {
    let Some(modal_state) = &cmp.detail_modal else {
        return;
    };
    let m = modal_state.mod_info.clone();
    let key = modal_state.key.clone();
    let active_tab_opt = modal_state.active_tab;
    let info_opt = cmp.detail_cache.get(&key).cloned();

    let mut close = false;
    let mut new_tab: Option<&'static str> = None;

    egui::Area::new(Id::new("cmp-detail-modal"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .default_size(screen.size())
        .fade_in(false)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(3, 4, 18, 196));
            let bw = (screen.width() * 0.92).min(840.0);
            let bh = (screen.height() * 0.86).min(760.0);
            let box_r = Rect::from_center_size(screen.center(), vec2(bw, bh));

            let bg_resp = ui.interact(screen, Id::new("cmp-modal-bg"), Sense::click());
            if bg_resp.clicked() && ui.input(|i| i.pointer.interact_pos().is_some_and(|pos| !box_r.contains(pos))) {
                close = true;
            }

            p.rect_filled(box_r, 20.0, Color32::from_rgb(4, 4, 22));
            paint_arch_gradient_border(&p, box_r, 20.0, 20.0, 20.0, 20.0, 1.8);

            let sources: Vec<&super::detail::DetailSource> = info_opt
                .as_ref()
                .map(|d| [&d.modrinth, &d.curseforge].into_iter().flatten().collect())
                .unwrap_or_default();
            let chosen_tab = active_tab_opt
                .filter(|t| sources.iter().any(|s| s.provider == *t))
                .or_else(|| sources.first().map(|s| s.provider));
            let src = chosen_tab.and_then(|t| sources.iter().copied().find(|s| s.provider == t));

            let head_r = Rect::from_min_size(box_r.min, vec2(box_r.width(), 76.0));
            let head_pts = rounded_rect_pts(head_r, 20.0, 20.0, 0.0, 0.0);
            p.add(Shape::convex_polygon(head_pts, Color32::from_rgba_unmultiplied(10, 8, 30, 210), Stroke::NONE));
            p.line_segment([head_r.left_bottom(), head_r.right_bottom()], Stroke::new(1.0, Color32::from_rgba_unmultiplied(124, 92, 255, 52)));

            let ic_r = Rect::from_min_size(pos2(head_r.left() + 22.0, head_r.center().y - 22.0), vec2(44.0, 44.0));
            let det_tex = src.and_then(|s| cmp.detail_icons.get(&format!("{key}:{}", s.provider)));
            if let Some(tex) = det_tex {
                let poly = rounded_rect_pts(ic_r, 10.0, 10.0, 10.0, 10.0);
                paint_textured_poly(&p, tex.id(), ic_r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), &poly, Color32::WHITE);
            } else {
                paint_mod_icon(cmp, &p, ic_r, &m, 10.0, 14.0);
            }

            let title = src.map_or(m.display_name.as_str(), |s| s.title.as_str());
            let ver = clean_version(&m.version);
            let ver_s = if !ver.is_empty() { ver } else if !m.size_str.is_empty() { m.size_str.clone() } else { "?".to_string() };
            let dl_s = src.filter(|s| s.downloads > 0).map(|s| format!(" · {} descargas", fmt_downloads(s.downloads))).unwrap_or_default();
            let sub = format!("{ver_s} · {}{dl_s}", m.filename);

            let close_r = Rect::from_min_size(pos2(head_r.right() - 52.0, head_r.center().y - 16.0), vec2(32.0, 32.0));
            let close_resp = ui.interact(close_r, Id::new("cmp-modal-close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect(
                close_r,
                8.0,
                if close_resp.hovered() { Color32::from_rgba_unmultiplied(239, 68, 68, 160) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 14) },
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
                StrokeKind::Inside,
            );
            icons_svg::close_x(&p, close_r.center(), 14.0, if close_resp.hovered() { Color32::WHITE } else { Color32::from_rgb(203, 213, 225) });
            if close_resp.clicked() {
                close = true;
            }

            let tclip = Rect::from_min_max(pos2(ic_r.right() + 14.0, head_r.top() + 8.0), pos2(close_r.left() - 12.0, head_r.bottom() - 8.0));
            let tp = p.with_clip_rect(tclip);
            tp.text(pos2(ic_r.right() + 14.0, head_r.center().y - 2.0), Align2::LEFT_BOTTOM, title, outfit_bold(18.0), Color32::WHITE);
            tp.text(pos2(ic_r.right() + 14.0, head_r.center().y + 3.0), Align2::LEFT_TOP, &sub, outfit_regular(12.0), Color32::from_rgb(148, 163, 184));

            let mut body_top = head_r.bottom();
            if !sources.is_empty() {
                let bar_r = Rect::from_min_size(pos2(box_r.left(), body_top), vec2(box_r.width(), 44.0));
                p.line_segment([bar_r.left_bottom(), bar_r.right_bottom()], Stroke::new(1.0, Color32::from_rgba_unmultiplied(124, 92, 255, 38)));
                let mut tx = bar_r.left() + 20.0;
                for (i, s) in sources.iter().enumerate() {
                    let lbl = if s.by_name { format!("{} (por nombre)", s.provider) } else { s.provider.to_string() };
                    let on = chosen_tab == Some(s.provider);
                    let g = p.layout_no_wrap(lbl, outfit_semibold(12.5), if on { Color32::WHITE } else { Color32::from_rgb(165, 180, 252) });
                    let br = Rect::from_min_size(pos2(tx, bar_r.center().y - 14.0), vec2(g.size().x + 22.0, 28.0));
                    let resp = ui.interact(br, Id::new(("cmp-det-tab", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let bg = if on {
                        Color32::from_rgba_unmultiplied(109, 40, 217, 170)
                    } else if resp.hovered() {
                        Color32::from_rgba_unmultiplied(139, 92, 246, 55)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 12)
                    };
                    p.rect_filled(br, 8.0, bg);
                    p.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, Color32::WHITE);
                    if resp.clicked() {
                        new_tab = Some(s.provider);
                    }
                    tx = br.right() + 8.0;
                }
                if let Some(s) = src {
                    let mut rx = bar_r.right() - 20.0;
                    if let Some(url) = &s.url {
                        let lbl = format!("Abrir en {}", s.provider);
                        let g = p.layout_no_wrap(lbl, outfit_semibold(12.0), Color32::from_rgb(196, 181, 253));
                        let br = Rect::from_min_size(pos2(rx - g.size().x - 20.0, bar_r.center().y - 14.0), vec2(g.size().x + 20.0, 28.0));
                        let resp = ui.interact(br, Id::new("cmp-det-open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        p.rect(br, 8.0, if resp.hovered() { Color32::from_rgba_unmultiplied(139, 92, 246, 75) } else { Color32::from_rgba_unmultiplied(139, 92, 246, 35) }, Stroke::new(1.0, Color32::from_rgba_unmultiplied(139, 92, 246, 110)), StrokeKind::Inside);
                        p.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, Color32::WHITE);
                        if resp.clicked() {
                            open_url(url);
                        }
                        rx = br.left() - 10.0;
                    }
                    for (i, (label, url)) in s.links.iter().enumerate() {
                        let g = p.layout_no_wrap((*label).to_string(), outfit_medium(12.0), Color32::from_rgb(125, 211, 252));
                        let br = Rect::from_min_size(pos2(rx - g.size().x - 10.0, bar_r.center().y - 12.0), vec2(g.size().x + 10.0, 24.0));
                        let resp = ui.interact(br, Id::new(("cmp-det-lnk", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        p.galley(pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5), g, if resp.hovered() { Color32::WHITE } else { Color32::from_rgb(125, 211, 252) });
                        if resp.clicked() {
                            open_url(url);
                        }
                        rx = br.left() - 8.0;
                    }
                }
                body_top = bar_r.bottom();
            }

            let body_r = Rect::from_min_max(pos2(box_r.left() + 24.0, body_top + 14.0), pos2(box_r.right() - 24.0, box_r.bottom() - 18.0));
            if info_opt.is_none() {
                paint_weighing(&p, body_r, cmp.anim_time(now));
                p.text(pos2(body_r.center().x, body_r.center().y + 24.0), Align2::CENTER_TOP, "Buscando en Modrinth y CurseForge...", outfit_regular(12.5), Color32::from_rgb(148, 163, 184));
            } else {
                let mut child = ui.new_child(UiBuilder::new().id_salt("cmp-det-body").max_rect(body_r));
                child.set_clip_rect(body_r);
                cmp_smooth_scroll(&mut child, body_r, ("cmp-det-sa", &key, chosen_tab), cmp.active_theme, cmp.reduced_motion, |ui, sa| {
                    sa.show(ui, |ui| {
                        ui.set_max_width(body_r.width() - 8.0);
                        if let Some(s) = src {
                            if !s.summary.is_empty() {
                                ui.label(egui::RichText::new(&s.summary).font(outfit_medium(14.5)).color(Color32::from_rgb(224, 231, 255)));
                                ui.add_space(12.0);
                            }
                            if s.body_blocks.is_empty() {
                                ui.label(egui::RichText::new("Sin descripción adicional.").font(outfit_regular(13.0)).color(Color32::from_rgb(148, 163, 184)));
                            } else {
                                for block in &s.body_blocks {
                                    match block {
                                        BodyBlock::Heading(h) => {
                                            ui.add_space(8.0);
                                            ui.label(egui::RichText::new(h).font(outfit_bold(15.5)).color(Color32::from_rgb(196, 181, 253)));
                                            ui.add_space(4.0);
                                        }
                                        BodyBlock::Paragraph(txt) => {
                                            ui.label(egui::RichText::new(txt).font(outfit_regular(13.2)).color(Color32::from_rgb(203, 213, 225)));
                                            ui.add_space(6.0);
                                        }
                                        BodyBlock::Bullet(txt) => {
                                            ui.label(egui::RichText::new(format!("•  {txt}")).font(outfit_regular(13.0)).color(Color32::from_rgb(203, 213, 225)));
                                            ui.add_space(3.0);
                                        }
                                    }
                                }
                            }
                        } else {
                            let fallback = if m.description.is_empty() { "Sin descripción." } else { m.description.as_str() };
                            ui.label(egui::RichText::new(fallback).font(outfit_regular(14.0)).color(Color32::from_rgb(226, 232, 240)));
                            ui.add_space(10.0);
                            ui.label(egui::RichText::new("No aparece en Modrinth ni en CurseForge: se muestra la descripción incluida en el propio archivo.").font(outfit_regular(12.5)).color(Color32::from_rgb(148, 163, 184)));
                        }
                    })
                });
            }
        });

    if close {
        cmp.detail_modal = None;
        cmp.detail_icons.clear();
    } else if let (Some(tab), Some(st)) = (new_tab, &mut cmp.detail_modal) {
        st.active_tab = Some(tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_wheel_smoothly_scrolls_comparador_scroll_area() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(240.0, 200.0));
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
            time: Some(0.0),
            predicted_dt: 1.0 / 60.0,
            events: vec![egui::Event::PointerMoved(pos2(100.0, 100.0))],
            ..Default::default()
        };
        let render_frame = |input: egui::RawInput| -> f32 {
            let mut offset_y = 0.0;
            let _ = ctx.run_ui(input, |ui| {
                egui::Area::new(Id::new("cmp-scroll-test"))
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        let out = cmp_smooth_scroll(
                            ui,
                            rect,
                            ("cmp-sa", false, 0_u8),
                            ActiveTheme::Preset(0),
                            false,
                            |ui, sa| {
                                sa.show_rows(ui, 40.0, 30, |ui, range| {
                                    for _ in range {
                                        ui.allocate_exact_size(vec2(220.0, 40.0), Sense::hover());
                                    }
                                })
                            },
                        );
                        offset_y = out.out.state.offset.y;
                    });
            });
            offset_y
        };
        assert_eq!(render_frame(raw.clone()), 0.0);

        raw.time = Some(0.016);
        raw.events = vec![
            egui::Event::PointerMoved(pos2(100.0, 100.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -60.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let first_offset = render_frame(raw.clone());
        assert!(first_offset > 0.0, "expected positive scroll offset on wheel frame, got {first_offset}");

        let mut latest_offset = first_offset;
        for step in 2..=12 {
            raw.time = Some(0.016 * step as f64);
            raw.events = vec![egui::Event::PointerMoved(pos2(100.0, 100.0))];
            latest_offset = render_frame(raw.clone());
        }
        assert!(
            latest_offset > first_offset + 5.0 && (latest_offset - 60.0).abs() < 8.0,
            "expected smooth easing toward 60px, got first={first_offset}, latest={latest_offset}"
        );
    }

    #[test]
    fn scrollbar_fades_out_when_idle_and_reappears_on_scroll() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(240.0, 200.0));
        let handle_alpha = |time: f64, wheel: f32| -> u8 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
                time: Some(time),
                predicted_dt: 1.0 / 60.0,
                events: if wheel != 0.0 {
                    vec![
                        egui::Event::PointerMoved(pos2(100.0, 100.0)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: vec2(0.0, wheel),
                            phase: egui::TouchPhase::Move,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]
                } else {
                    vec![egui::Event::PointerMoved(pos2(100.0, 100.0))]
                },
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                egui::Area::new(Id::new("cmp-sb-fade-test"))
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        cmp_smooth_scroll(
                            ui,
                            rect,
                            ("cmp-sa-fade", false, 0_u8),
                            ActiveTheme::Preset(0),
                            false,
                            |ui, sa| {
                                sa.show_rows(ui, 40.0, 30, |ui, range| {
                                    for _ in range {
                                        ui.allocate_exact_size(vec2(220.0, 40.0), Sense::hover());
                                    }
                                })
                            },
                        );
                    });
            });
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Rect(r) if r.rect.width() <= 8.0 && r.rect.height() >= 20.0 => Some(r.fill.a()),
                    _ => None,
                })
                .max()
                .unwrap_or(0)
        };

        assert_eq!(handle_alpha(0.0, 0.0), 0);
        let _ = handle_alpha(0.016, -60.0);
        // Step frames so smooth scroll settles at target before measuring idle fade-out.
        let mut t = 0.016;
        let mut visible_a = 0;
        for _ in 0..25 {
            t += 0.016;
            visible_a = handle_alpha(t, 0.0);
        }
        assert!(visible_a > 200, "expected visible scrollbar after wheel scroll, got alpha={visible_a}");

        // Step frames in realistic 50ms increments past inactivity threshold (1.05s) so fade-out runs smoothly.
        for _ in 0..24 {
            t += 0.05;
            let _ = handle_alpha(t, 0.0);
        }
        // 1.20s elapsed since settle -> ~0.15s into the 0.30s fade-out.
        let mid_fade_a = handle_alpha(t + 0.016, 0.0);
        assert!(mid_fade_a > 0 && mid_fade_a < visible_a, "expected partial fade alpha, got {mid_fade_a}");
        for _ in 0..25 {
            t += 0.016;
            let _ = handle_alpha(t, 0.0);
        }
        let hidden_a = handle_alpha(t + 0.016, 0.0);
        assert_eq!(hidden_a, 0, "expected scrollbar to disappear after inactivity");
    }
}
