use super::{Area, FORMATS, Hit, Style, Widgets};
use crate::{i18n::Lang, profile::instance_menu as chrome, titlebar};
use egui::{Align2, Color32 as Color, FontFamily, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dropdown {
    Style,
    Format,
}

pub(super) struct Menu {
    anchor: Pos2,
    opened: Instant,
    closing: Option<Instant>,
    dropdown: Option<(Dropdown, Instant)>,
}

struct Row {
    hit: Hit,
    label: &'static str,
    value: &'static str,
    icon: Option<chrome::Icon>,
    nested: bool,
}

impl Menu {
    pub(super) fn new(anchor: Pos2, now: Instant) -> Self {
        Self {
            anchor,
            opened: now,
            closing: None,
            dropdown: None,
        }
    }

    pub(super) fn close(&mut self, now: Instant) {
        self.closing.get_or_insert(now);
    }

    pub(super) fn finished(&self, now: Instant, reduced: bool) -> bool {
        self.closing
            .is_some_and(|t| reduced || (now - t).as_secs_f32() >= chrome::CLOSE)
    }

    pub(super) fn open_dropdown(&mut self, dropdown: Dropdown, now: Instant) {
        if !self
            .dropdown
            .is_some_and(|(current, _)| current == dropdown)
        {
            self.dropdown = Some((dropdown, now));
        }
    }

    pub(super) fn hover(&mut self, area: Area, point: Pos2, now: Instant) {
        if self.closing.is_some() {
            return;
        }
        let parent = self.bounds(area);
        for (i, dropdown) in [(0, Dropdown::Style), (1, Dropdown::Format)] {
            if Self::row_rect(parent, i, 4).contains(point) {
                self.open_dropdown(dropdown, now);
                return;
            }
        }
        if parent.contains(point) && point.y >= Self::row_rect(parent, 2, 4).top() {
            self.dropdown = None;
        }
    }

    fn rows(&self, widgets: &Widgets, dropdown: Option<Dropdown>) -> Vec<Row> {
        use chrome::Icon;
        let en = widgets.lang == Lang::En;
        let tr = |es, english| if en { english } else { es };
        let style_label = |style, name| match style {
            Style::Pixel if en => "Neon Pixel",
            Style::Words if en => "Words",
            Style::Ring if en => "Ring",
            _ => name,
        };
        let selected = widgets.settings.style;
        let hours_24 = widgets.settings.clock_24h;
        let nested = dropdown.is_some();
        let row = |hit, label, value, icon| Row {
            hit,
            label,
            value,
            icon,
            nested,
        };
        match dropdown {
            Some(Dropdown::Style) => FORMATS
                .into_iter()
                .map(|(style, name)| {
                    row(
                        Hit::Style(style),
                        style_label(style, name),
                        if selected == style { "✓" } else { "" },
                        None,
                    )
                })
                .collect(),
            Some(Dropdown::Format) => [(false, "12 h"), (true, "24 h")]
                .into_iter()
                .map(|(value, name)| {
                    row(
                        Hit::HourFormat(value),
                        name,
                        if hours_24 == value { "✓" } else { "" },
                        None,
                    )
                })
                .collect(),
            None => vec![
                row(
                    Hit::Dropdown(Dropdown::Style),
                    tr("Reloj", "Clock"),
                    FORMATS
                        .iter()
                        .find(|(s, _)| *s == selected)
                        .map_or("", |&(s, name)| style_label(s, name)),
                    Some(Icon::Grid),
                ),
                row(
                    Hit::Dropdown(Dropdown::Format),
                    tr("Formato de hora", "Time format"),
                    if hours_24 { "24 h" } else { "12 h" },
                    Some(Icon::Sliders),
                ),
                row(
                    Hit::Overlay,
                    if widgets.clock_overlay {
                        tr("Desactivar modo superponer", "Disable overlay mode")
                    } else {
                        tr("Activar modo superponer", "Enable overlay mode")
                    },
                    "",
                    Some(Icon::Layers),
                ),
                row(
                    Hit::StowClock,
                    if widgets.stowed_clock.is_some() {
                        tr("Mostrar reloj", "Show clock")
                    } else {
                        tr("Ocultar reloj", "Hide clock")
                    },
                    "",
                    Some(Icon::EyeOff),
                ),
            ],
        }
    }

    fn bounds(&self, area: Area) -> Rect {
        let space = area.stage.shrink(10.);
        let size = vec2(284., 152.).min(space.size().max(vec2(1., 1.)));
        let mut x = if self.anchor.x + size.x > space.right() {
            self.anchor.x - size.x
        } else {
            self.anchor.x
        };
        // Keep room for the child without moving the parent when the child opens.
        if x - space.left() < 182. && x + size.x + 182. > space.right() {
            let right = (space.right() - size.x - 182.).max(space.left());
            let left = (space.left() + 182.).min((space.right() - size.x).max(space.left()));
            x = if (x - right).abs() <= (x - left).abs() {
                right
            } else {
                left
            };
        }
        Rect::from_min_size(
            pos2(x, self.anchor.y).clamp(space.min, (space.max - size).max(space.min)),
            size,
        )
    }

    fn child_bounds(area: Area, parent: Rect, dropdown: Dropdown) -> Rect {
        let space = area.stage.shrink(10.);
        let right = (space.right() - parent.right()).max(0.);
        let left = (parent.left() - space.left()).max(0.);
        let opens_right = right >= 182. || right >= left;
        let width = if opens_right { right } else { left }.min(182.);
        let count = if dropdown == Dropdown::Style {
            FORMATS.len()
        } else {
            2
        };
        let height = (16. + 34. * count as f32).min(space.height());
        let row = Self::row_rect(parent, usize::from(dropdown == Dropdown::Format), 4);
        Rect::from_min_size(
            pos2(
                if opens_right {
                    parent.right()
                } else {
                    parent.left() - width
                },
                (row.top() - 8.).clamp(space.top(), space.bottom() - height),
            ),
            vec2(width, height),
        )
    }

    fn row_rect(bounds: Rect, index: usize, count: usize) -> Rect {
        let step = ((bounds.height() - 16.) / count as f32).max(1.);
        Rect::from_min_size(
            bounds.min + vec2(6., 8. + step * index as f32),
            vec2((bounds.width() - 12.).max(1.), (step - 2.).max(1.)),
        )
    }

    pub(super) fn hit(&self, widgets: &Widgets, area: Area, point: Pos2) -> Option<Hit> {
        if self.closing.is_some() {
            return None;
        }
        let bounds = self.bounds(area);
        let row_hit = |bounds: Rect, dropdown| {
            bounds.contains(point).then(|| {
                let rows = self.rows(widgets, dropdown);
                rows.iter()
                    .enumerate()
                    .find(|(i, _)| Self::row_rect(bounds, *i, rows.len()).contains(point))
                    .map_or(Hit::Panel, |(_, row)| row.hit)
            })
        };
        if let Some((d, _)) = self.dropdown
            && let Some(hit) = row_hit(Self::child_bounds(area, bounds, d), Some(d))
        {
            return Some(hit);
        }
        row_hit(bounds, None)
    }

    pub(super) fn paint(&self, widgets: &Widgets, painter: &Painter, area: Area, now: Instant) {
        let bounds = self.bounds(area);
        let child = self
            .dropdown
            .map(|(d, opened)| (Self::child_bounds(area, bounds, d), d, opened));
        self.paint_surface(
            widgets,
            painter,
            bounds,
            None,
            self.opened,
            child.is_some_and(|(r, _, _)| r.left() < bounds.left()),
            now,
        );
        if let Some((rect, d, opened)) = child
            && rect.is_positive()
        {
            self.paint_surface(widgets, painter, rect, Some(d), opened, false, now);
        }
    }

    fn paint_surface(
        &self,
        widgets: &Widgets,
        painter: &Painter,
        bounds: Rect,
        dropdown: Option<Dropdown>,
        opened: Instant,
        arrow_left: bool,
        now: Instant,
    ) {
        let rows = self.rows(widgets, dropdown);
        let reduced = widgets.reduced_motion;
        let (shown, scale, dy, alpha) = chrome::reveal(opened, self.closing, reduced, now);
        if alpha <= 0. {
            return;
        }
        let at = |p: Pos2| bounds.min + (p - bounds.min) * scale + vec2(0., dy);
        let body = Rect::from_min_max(at(bounds.min), at(bounds.max));
        let elapsed = (now - opened).as_secs_f32();
        chrome::paint_shell(painter, body, alpha, if reduced { 0. } else { elapsed });
        let clip = Rect::from_min_max(
            body.min,
            pos2(body.right(), body.top() + body.height() * shown),
        );
        let painter = painter.with_clip_rect(clip);
        let violet = Color::from_rgb(168, 85, 247);
        let lavender = Color::from_rgb(192, 132, 252);
        let font = FontId::new(13. * scale, FontFamily::Name("ika-semibold".into()));
        for (i, row) in rows.iter().enumerate() {
            let base = Self::row_rect(bounds, i, rows.len());
            let reveal = if reduced {
                1.
            } else {
                titlebar::ease(
                    ((elapsed - 0.02 * (i + 1) as f32) / 0.22).clamp(0., 1.),
                    chrome::OUT,
                )
            };
            let active = matches!(row.hit, Hit::Dropdown(d) if self.dropdown.is_some_and(|(current, _)| current == d));
            let hot = self.closing.is_none()
                && (active || widgets.cursor.is_some_and(|p| base.contains(p)));
            let offset = vec2(
                -8. * (1. - reveal) + if hot && !reduced { 5. } else { 0. },
                0.,
            );
            let r = Rect::from_min_max(at(base.min + offset), at(base.max + offset));
            let fade = |c: Color| c.gamma_multiply(alpha * reveal);
            if hot {
                painter.rect_filled(r, 11. * scale, fade(violet.gamma_multiply(0.26)));
                let bar = Rect::from_center_size(
                    r.left_center() + vec2(1.5, 0.),
                    vec2(3., r.height() * 0.7),
                );
                painter.rect_filled(bar, 2., fade(lavender));
            }
            if let Some(icon) = row.icon {
                chrome::draw_icon(
                    &painter,
                    icon,
                    r.left_center() + vec2(22. * scale, 0.),
                    7. * scale,
                    fade(lavender),
                    if reduced { 0. } else { elapsed },
                    f32::from(hot && !reduced),
                );
            }
            let end = r.right_center() - vec2(15. * scale, 0.);
            let color = if hot {
                Color::WHITE
            } else {
                Color::from_rgb(226, 232, 240)
            };
            painter.text(
                r.left_center() + vec2((if row.nested { 16. } else { 40. }) * scale, 0.),
                Align2::LEFT_CENTER,
                row.label,
                font.clone(),
                fade(color),
            );
            if let Hit::Dropdown(_) = row.hit {
                let dx = if active && arrow_left { -1. } else { 1. };
                let stroke = Stroke::new(1.5 * scale, fade(lavender));
                painter.line_segment(
                    [
                        end + vec2(-2. * dx, -4.) * scale,
                        end + vec2(2. * dx, 0.) * scale,
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        end + vec2(2. * dx, 0.) * scale,
                        end + vec2(-2. * dx, 4.) * scale,
                    ],
                    stroke,
                );
            }
            let pad = if matches!(row.hit, Hit::Dropdown(_)) {
                13.
            } else {
                0.
            };
            painter.text(
                end - vec2(pad * scale, 0.),
                Align2::RIGHT_CENTER,
                row.value,
                font.clone(),
                fade(lavender),
            );
        }
    }
}
