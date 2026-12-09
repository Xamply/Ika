//! The one magnifier of the launcher, used by every search field: a round lens up and to the
//! left with a long thin handle towards the bottom right (24x24 viewBox, round strokes).

use egui::{Color32, Painter, Pos2};

pub const PATH: &str = "M9 2a7 7 0 1 0 0 14a7 7 0 1 0 0-14zM14.2 14.2L22 22";

/// Strokes the magnifier "size" points wide, centred on "c".
pub fn draw(p: &Painter, c: Pos2, size: f32, color: Color32) {
    crate::gestor::icons::draw(p, PATH, c, size, color, 1.9);
}
