//! Wallpaper sectors meet at the split control on the right edge.

use std::time::Instant;

use super::spring::Spring;

const VISIBLE_PER_SIDE: usize = 4;
const MAX_TRAVEL: isize = 3;
const SIDE: usize = VISIBLE_PER_SIDE + MAX_TRAVEL as usize + 1;
pub(in crate::wallpapers) const SLOTS: usize = SIDE * 2 + 1;
pub(in crate::wallpapers) const FOCUS_SLOT: usize = SIDE;
const CENTER: f32 = 0.075;
const FOCUSED_WIDTH: f32 = 0.73;

pub(in crate::wallpapers) const HUB_RADIUS: f32 = 86.0;
const ANGLE_LIMIT: f32 = std::f32::consts::FRAC_PI_2 + 0.001;

#[derive(Debug, PartialEq)]
pub(in crate::wallpapers) enum Hub {
    Views,
    Back,
}

pub(in crate::wallpapers) fn hub_at([w, h]: [f32; 2], [x, y]: [f32; 2]) -> Option<Hub> {
    let dy = y - h * 0.5;
    ((w - x).hypot(dy) < HUB_RADIUS).then_some(if dy < 0.0 { Hub::Views } else { Hub::Back })
}

pub(in crate::wallpapers) fn menu_rect([w, h]: [f32; 2], modes: usize) -> [f32; 4] {
    let row = 36.0;
    let width = 166.0;
    [
        w - HUB_RADIUS - width - 12.0,
        (h - modes as f32 * row) * 0.5,
        width,
        row,
    ]
}

pub(in crate::wallpapers) fn menu_at(
    size: [f32; 2],
    [x, y]: [f32; 2],
    modes: usize,
) -> Option<usize> {
    let [left, top, width, row] = menu_rect(size, modes);
    let index = (y - top) / row;
    ((left..left + width).contains(&x) && (0.0..modes as f32).contains(&index))
        .then_some(index as usize)
}

pub(in crate::wallpapers) fn offset(slot: usize) -> isize {
    slot as isize - SIDE as isize
}

pub(in crate::wallpapers) fn ordinal(selected: usize, step: isize, total: usize) -> Option<usize> {
    (total != 0).then(|| (selected as isize + step).rem_euclid(total as isize) as usize)
}

pub(in crate::wallpapers) struct Fan {
    camera: Spring,
    last: Instant,
}

impl Fan {
    pub fn new(now: Instant) -> Self {
        Self {
            camera: Spring::for_duration_ms(0.0, 360.0),
            last: now,
        }
    }

    pub fn reset(&mut self, now: Instant) {
        self.camera.snap(0.0);
        self.last = now;
    }

    pub fn travel(&mut self, step: isize, now: Instant) {
        if !self.animating() {
            self.last = now;
        }
        // Rebase on the new selection so a complete lap never resets the
        // animation and coordinates never grow with the number of laps.
        self.camera.x -= step as f32;
        let limit = MAX_TRAVEL as f32;
        if self.camera.x.abs() > limit {
            self.camera.snap(limit.copysign(self.camera.x));
        }
        self.camera.retarget(0.0);
    }

    pub fn tick(&mut self, now: Instant) {
        self.camera.tick_with_precision(
            now.saturating_duration_since(self.last).as_secs_f32(),
            0.002,
        );
        self.last = now;
    }

    pub fn animating(&self) -> bool {
        !self.camera.settled_with_precision(0.002)
    }

    /// Returns lower/upper angular bounds and the current emphasis of a sector.
    /// The extra width moves continuously between the two cards at the camera.
    pub fn wedge(&self, step: isize) -> [f32; 4] {
        let d = step as f32 - self.camera.x;
        let lo = CENTER - FOCUSED_WIDTH * 0.5;
        let hi = CENTER + FOCUSED_WIDTH * 0.5;
        let edge = |d: f32| {
            // Divide the arc remaining on each side into four equal sectors.
            // Evaluating the same boundary at fractional offsets keeps the
            // sectors joined as the camera moves between wallpapers.
            if d <= 0.0 {
                lo + d * (lo + ANGLE_LIMIT) / VISIBLE_PER_SIDE as f32
            } else if d >= 1.0 {
                hi + (d - 1.0) * (ANGLE_LIMIT - hi) / VISIBLE_PER_SIDE as f32
            } else {
                lo + d * FOCUSED_WIDTH
            }
        };
        [edge(d), edge(d + 1.0), (1.0 - d.abs()).max(0.0), 0.0]
    }

    pub fn hit(
        &self,
        size: [f32; 2],
        point: [f32; 2],
    ) -> Option<isize> {
        let [w, h] = size;
        let [x, y] = point;
        if !(0.0..h).contains(&y)
            || !(0.0..w).contains(&x)
            || hub_at(size, point).is_some()
        {
            return None;
        }
        let dx = w - x;
        let dy = y - h * 0.5;
        let angle = dy.atan2(dx);
        (0..SLOTS).map(offset).find(|&step| {
            let [lo, hi, ..] = self.wedge(step);
            (lo..hi).contains(&angle)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sector_hits_follow_the_expanding_card_across_the_seam() {
        let now = Instant::now();
        let size = [1600.0, 900.0];
        let center = [500.0, size[1] * 0.5];
        for (before, step, after) in [(19, 1, 0), (0, -1, 19)] {
            let mut fan = Fan::new(now);
            assert_eq!(ordinal(before, fan.hit(size, center).unwrap(), 20), Some(before));
            fan.travel(step, now);
            fan.tick(now + Duration::from_millis(40));
            assert_eq!(ordinal(after, fan.hit(size, center).unwrap(), 20), Some(before));
            assert!((fan.wedge(-1)[1] - fan.wedge(0)[0]).abs() < 0.000_01);
            for frame in 3..50 {
                fan.tick(now + Duration::from_millis(frame * 16));
            }
            assert!(!fan.animating());
            assert_eq!(ordinal(after, fan.hit(size, center).unwrap(), 20), Some(after));
        }
    }

    #[test]
    fn fullscreen_corners_stay_covered_and_hub_clicks_do_not_apply_a_wallpaper() {
        let now = Instant::now();
        let mut fan = Fan::new(now);
        let size = [1600.0, 900.0];
        for step in [-8, 0, 8] {
            fan.reset(now);
            fan.travel(step, now);
            for point in [[0.0, 0.0], [0.0, 899.0], [1599.0, 1.0], [1599.0, 899.0]] {
                assert!(fan.hit(size, point).is_some());
            }
        }
        assert_eq!(hub_at(size, [1560.0, 425.0]), Some(Hub::Views));
        assert_eq!(hub_at(size, [1560.0, 475.0]), Some(Hub::Back));
        assert_eq!(fan.hit(size, [1560.0, 425.0]), None);
        let [x, y, _, row] = menu_rect(size, 8);
        assert_eq!(menu_at(size, [x + 2.0, y + row * 2.5], 8), Some(2));
    }

    #[test]
    fn settled_fan_shows_four_neighbors_per_side_even_with_short_libraries() {
        let now = Instant::now();
        let fan = Fan::new(now);
        let visible: Vec<_> = (0..SLOTS).map(offset)
            .filter(|&step| {
                let [lo, hi, ..] = fan.wedge(step);
                let limit = std::f32::consts::FRAC_PI_2;
                lo.max(-limit) < hi.min(limit)
            })
            .collect();
        assert_eq!(visible, [-4, -3, -2, -1, 0, 1, 2, 3, 4]);
        let order = |selected, total| {
            visible.iter().filter_map(|&step| ordinal(selected, step, total)).collect::<Vec<_>>()
        };
        assert_eq!(order(0, 20), [16, 17, 18, 19, 0, 1, 2, 3, 4]);
        assert_eq!(order(19, 20), [15, 16, 17, 18, 19, 0, 1, 2, 3]);
        assert_eq!(order(0, 2), [0, 1, 0, 1, 0, 1, 0, 1, 0]);
        assert_eq!(order(0, 1), [0; 9]);
        assert!(order(0, 0).is_empty());
    }
}
