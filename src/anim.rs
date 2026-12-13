//! Tiny spring physics for natural, interruptible animations.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
    /// Higher = snappier.
    pub stiffness: f32,
    /// 1.0 = critically damped, < 1.0 = a little bounce.
    pub damping_ratio: f32,
}

impl Spring {
    pub fn new(value: f32, stiffness: f32, damping_ratio: f32) -> Self {
        Self { pos: value, vel: 0.0, target: value, stiffness, damping_ratio }
    }

    pub fn set(&mut self, target: f32) {
        self.target = target;
    }

    pub fn settled(&self) -> bool {
        (self.pos - self.target).abs() < 0.05 && self.vel.abs() < 0.05
    }

    /// Advance by `dt` seconds. `speed` scales stiffness (animation speed setting).
    pub fn step(&mut self, dt: f32, speed: f32) {
        if self.settled() {
            self.pos = self.target;
            self.vel = 0.0;
            return;
        }
        let k = self.stiffness * speed * speed;
        let c = 2.0 * self.damping_ratio * k.sqrt();
        // Fixed sub-steps keep the integration stable on slow frames.
        let mut remaining = dt.min(0.1);
        while remaining > 0.0 {
            let h = remaining.min(1.0 / 240.0);
            let force = -k * (self.pos - self.target) - c * self.vel;
            self.vel += force * h;
            self.pos += self.vel * h;
            remaining -= h;
        }
    }
}

/// Normalized progress (0..1) of `v` between `a` and `b`.
pub fn progress(v: f32, a: f32, b: f32) -> f32 {
    if (b - a).abs() < f32::EPSILON { 1.0 } else { ((v - a) / (b - a)).clamp(0.0, 1.0) }
}
