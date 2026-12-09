//! Spring from Skwd Wall 79fdbd6, src/frontend/animation/animation.rs.
//! Copyright (c) 2025-2026 liixini; MIT (skwd-wall-LICENSE.txt).

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    k: f32,
    c: f32,
}

impl Spring {
    pub fn new(x: f32, k: f32, c: f32) -> Self {
        Self {
            x,
            v: 0.0,
            target: x,
            k,
            c,
        }
    }

    pub fn for_duration_ms(x: f32, ms: f32) -> Self {
        let omega = 6.64 / (ms / 1000.0);
        Self::new(x, omega * omega, 2.0 * omega)
    }

    pub fn retarget(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.x = value;
        self.v = 0.0;
        self.target = value;
    }

    pub fn tick(&mut self, dt: f32) {
        self.tick_with_precision(dt, 0.05);
    }

    pub fn tick_with_precision(&mut self, dt: f32, precision: f32) {
        let mut remaining = dt.min(0.05);
        let hop = 1.0 / 240.0;
        while remaining > 0.0 {
            let step = remaining.min(hop);
            self.v += (-self.k * (self.x - self.target) - self.c * self.v) * step;
            self.x += self.v * step;
            remaining -= step;
        }
        if self.settled_with_precision(precision) {
            self.x = self.target;
            self.v = 0.0;
        }
    }

    pub fn settled(&self) -> bool {
        self.settled_with_precision(0.05)
    }

    pub fn settled_with_precision(&self, precision: f32) -> bool {
        (self.x - self.target).abs() < precision && self.v.abs() < precision * 10.0
    }

    pub fn value(&self) -> f32 {
        if self.settled() { self.target } else { self.x }
    }

    pub fn set_zeta(&mut self, zeta: f32) {
        self.c = 2.0 * self.k.sqrt() * zeta.max(0.05);
    }
}
