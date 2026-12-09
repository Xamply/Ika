//! The two idle games from the original floating console (`Dino` and `:v`).
use egui::{
    Align2, Color32 as C, CornerRadius, FontFamily, FontId, Frame, Margin, Painter, PointerButton,
    Popup, PopupCloseBehavior, Rect, Sense, SetOpenCommand, Shadow, Stroke, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Dino,
    V,
}

#[path = "dino.rs"]
mod dino;
#[path = "v_game.rs"]
mod v_game;

use dino::Dino;
pub(super) use dino::Button as DinoButton;
pub(super) use v_game::VButton;
use v_game::VGame;

pub struct Game {
    dino: Option<Dino>,
    v: VGame,
}

impl Game {
    pub fn new(kind: Kind) -> Self {
        Self {
            dino: (kind == Kind::Dino).then(|| Dino::new(None)),
            v: VGame::new(),
        }
    }

    pub fn running(&self) -> bool {
        self.dino.as_ref().map_or_else(|| self.v.running(), Dino::running)
    }

    pub fn paused(&self) -> bool {
        self.dino.as_ref().map_or_else(|| self.v.paused(), Dino::paused)
    }

    pub fn pause(&mut self) {
        if let Some(dino) = &mut self.dino {
            dino.pause();
        }
        self.v.pause();
    }

    pub fn interval(&self) -> Option<std::time::Duration> {
        if let Some(dino) = &self.dino {
            dino.interval()
        } else {
            self.v.running().then_some(crate::COMPOSITOR_FRAME_INTERVAL)
        }
    }

    pub fn dino_input(&mut self, button: DinoButton, pressed: bool, volume: u8) -> bool {
        self.dino.as_mut().is_some_and(|dino| dino.input(button, pressed, volume))
    }

    pub fn v_input(&mut self, button: VButton, volume: u8) -> bool {
        self.dino.is_none() && self.v.input(button, volume)
    }

    pub fn tick(&mut self, dt: f64, volume: u8) -> bool {
        if let Some(dino) = &mut self.dino {
            return dino.tick(dt, volume);
        }
        self.v.tick(dt, volume)
    }

    pub fn paint(&mut self, ui: &mut Ui, area: Rect, volume: u8) -> Option<Kind> {
        if !area.is_positive() {
            return None;
        }
        let response = ui.interact(area, ui.id().with("idle-console-game"), Sense::click());
        let p = ui.painter().with_clip_rect(area);
        if let Some(dino) = &mut self.dino {
            dino.paint(&p, area);
            if dino.paused() {
                pause_label(&p, area, "PAUSA", "Haz clic en el juego para continuar");
            }
        } else {
            self.v.paint(ui, area, &response, volume);
            if self.v.paused() {
                pause_label(&p, area, "PAUSA", "Haz clic en el juego para continuar");
            }
        }
        let secondary_hit = response.secondary_clicked()
            || ui.input(|i| {
                i.pointer.button_released(PointerButton::Secondary)
                    && i.pointer.press_origin().is_some_and(|pos| area.contains(pos))
                    && i.pointer.interact_pos().is_some_and(|pos| area.contains(pos))
            });
        let mut chosen = None;
        Popup::menu(&response)
            .id(response.id.with("context_menu"))
            .at_pointer_fixed()
            .open_memory(if secondary_hit {
                Some(SetOpenCommand::Bool(true))
            } else if response.clicked() {
                Some(SetOpenCommand::Bool(false))
            } else {
                None
            })
            .close_behavior(if secondary_hit {
                PopupCloseBehavior::IgnoreClicks
            } else {
                PopupCloseBehavior::CloseOnClick
            })
            .width(196.0)
            .frame(
                Frame::new()
                    .fill(C::from_rgb(0x04, 0x04, 0x16))
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(8))
                    .shadow(Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: C::from_black_alpha(150),
                    }),
            )
            .show(|ui| {
                self.pause();
                ui.set_min_width(180.0);
                ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                let font = FontId::new(14.5, FontFamily::Name("ika-semibold".into()));
                for (kind, text) in [(Kind::Dino, "Dino"), (Kind::V, ":v")] {
                    let active = self.dino.is_some() == (kind == Kind::Dino);
                    let (rect, row) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 38.0),
                        Sense::click(),
                    );
                    let bg = if row.hovered() {
                        C::from_rgba_unmultiplied(168, 85, 247, 64)
                    } else if active {
                        C::from_rgba_unmultiplied(168, 85, 247, 38)
                    } else {
                        C::TRANSPARENT
                    };
                    if bg != C::TRANSPARENT {
                        ui.painter().rect_filled(rect, 8.0, bg);
                    }
                    let fg = if active || row.hovered() {
                        C::WHITE
                    } else {
                        C::from_rgb(226, 232, 240)
                    };
                    ui.painter().text(
                        rect.left_center() + vec2(14.0, 0.0),
                        Align2::LEFT_CENTER,
                        text,
                        font.clone(),
                        fg,
                    );
                    if active {
                        ui.painter().circle_filled(
                            rect.right_center() - vec2(14.0, 0.0),
                            3.5,
                            C::from_rgb(0, 245, 212),
                        );
                    }
                    if row.clicked() {
                        if !active {
                            chosen = Some(kind);
                        }
                        ui.close();
                    }
                }
            });
        chosen
    }
}

fn pause_label(p: &Painter, area: Rect, title: &str, hint: &str) {
    let font = |size| FontId::new(size, FontFamily::Name("Silkscreen".into()));
    let title_text = if title == "EN PAUSA" || title == "PAUSA" {
        "PAUSA"
    } else {
        title
    };
    let center = area.center();
    let title_galley = p.layout_no_wrap(title_text.into(), font(15.), C::WHITE);
    let hint_galley = p.layout_no_wrap(hint.into(), font(12.), C::WHITE);
    let title_h = title_galley.size().y;
    let top = center.y - (title_h + 8. + hint_galley.size().y) / 2.;

    let title_pos = pos2(center.x - title_galley.size().x / 2., top);
    p.galley(title_pos, title_galley, C::WHITE);

    let hint_pos = pos2(center.x - hint_galley.size().x / 2., top + title_h + 8.);
    p.galley(hint_pos, hint_galley, C::WHITE);
}
