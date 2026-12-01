//! Animation building blocks: springs and tweens.
//!
//! Both are plain values you `step` forward by the time since the last frame (`dt`, seconds).
//! `step` returns whether the value is still moving; when every animation in the dock says
//! "no", the frame loop in app/frame.rs stops drawing — zero frames while idle.
//!
//!  - `Spring`: chases a target like a weight on a spring. Retargeting mid-flight keeps the
//!    current speed, so motion never jerks — good for anything interactive (hover, positions).
//!  - `Tween`: goes from A to B in a fixed time along an easing curve — good for fades and
//!    effects with a known length.

pub mod dust;
pub mod fx;

/// Largest step the spring integrator takes. Bigger frames are split into steps this small:
/// springs integrated in large steps can gain energy and explode.
const MAX_STEP: f32 = 1.0 / 240.0;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    stiffness: f32,
    damping: f32,
    /// "Close enough" distance (and speed per second) at which the spring snaps to rest.
    precision: f32,
}

impl Spring {
    /// `stiffness`: how hard it pulls (higher = faster). `damping_ratio`: 1.0 = arrives as fast
    /// as possible without overshooting, below 1 = a little bounce, above 1 = sluggish.
    /// `precision`: the smallest difference that matters, in the value's own units (e.g. 0.05
    /// for pixels, 0.002 for an opacity).
    pub fn new(value: f32, stiffness: f32, damping_ratio: f32, precision: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness,
            // For a mass of 1, critical damping is 2·√stiffness.
            damping: 2.0 * damping_ratio * stiffness.sqrt(),
            precision,
        }
    }

    /// Quick and settled, no overshoot: hover feedback, indicator pills.
    pub fn snappy(value: f32, precision: f32) -> Self {
        Self::new(value, 400.0, 1.0, precision)
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Change how it pulls from here on (same meaning as in `new`), keeping value and speed.
    pub fn retune(&mut self, stiffness: f32, damping_ratio: f32) {
        self.stiffness = stiffness;
        self.damping = 2.0 * damping_ratio * stiffness.sqrt();
    }

    /// Jump straight to `value`, at rest (no animation).
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Move the value by `delta` without touching the target or speed: the spring then
    /// carries it back. Used to slide icons whose place in the list changed (see
    /// `Dock::rebuild`): the icon jumps to its new slot, a nudge puts it back where it was
    /// drawn, and the spring glides it over.
    pub fn nudge(&mut self, delta: f32) {
        self.value += delta;
    }

    pub fn is_moving(&self) -> bool {
        self.value != self.target || self.velocity != 0.0
    }

    /// Advance by `dt` seconds. Returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_moving() {
            return false;
        }
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(MAX_STEP);
            // Hooke's law plus friction: pull towards the target, resist speed. "Semi-implicit
            // Euler" (update speed first, then position with the new speed) stays stable.
            let accel = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            left -= h;
        }
        let close = (self.value - self.target).abs() < self.precision;
        let slow = self.velocity.abs() < self.precision * 10.0;
        if close && slow {
            self.snap(self.target);
            return false;
        }
        true
    }
}

/// Squash & stretch (6.4, PROJECT_SCOPE §8): while the button is held the thing squashes
/// down (shorter, wider); let go and it springs back, overshooting into a stretch (taller,
/// narrower) and wobbling once or twice before it rests. Theme-neutral motion, at the
/// *subtle* effect level and up.
///
/// The amount is 0 at rest, 1 fully squashed, below 0 stretched. Pressing is quick and firm
/// (no overshoot: it doesn't squash past "flat"); letting go is the bouncy part.
#[derive(Clone, Copy, Debug)]
pub struct Squash {
    spring: Spring,
    held: bool,
}

/// Fully squashed: 0.8× as tall, 1.12× as wide (Scope §8's effect map).
const SQUASH_TALL: f32 = 0.2;
const SQUASH_WIDE: f32 = 0.12;
/// Pressing: critically damped, there in ~0.1 s.
const PRESS_STIFFNESS: f32 = 1200.0;
/// Letting go: overshoots ~30% of the squash into a stretch, a second smaller wobble, at
/// rest after ~0.5 s.
const RELEASE_STIFFNESS: f32 = 500.0;
const RELEASE_DAMPING: f32 = 0.32;
/// A click shorter than the squash (a touchpad tap: button down and up within milliseconds)
/// still squashes this far before springing back, so every click is seen.
const MIN_SQUASH: f32 = 0.6;

impl Default for Squash {
    fn default() -> Self {
        Self {
            spring: Spring::new(0.0, RELEASE_STIFFNESS, RELEASE_DAMPING, 0.002),
            held: false,
        }
    }
}

impl Squash {
    pub fn press(&mut self) {
        self.held = true;
        self.spring.retune(PRESS_STIFFNESS, 1.0);
        self.spring.set_target(1.0);
    }

    /// Let go (nothing happens if it wasn't pressed).
    pub fn release(&mut self) {
        self.held = false;
        if self.spring.value() >= MIN_SQUASH {
            self.spring_back();
        }
        // Else `step` springs it back once it got that far.
    }

    /// A landing (6.5: a drop, the end of a launch bounce, a window opening): a quick squash
    /// and the spring back — a tap, with nobody tapping.
    pub fn land(&mut self) {
        self.press();
        self.release();
    }

    fn spring_back(&mut self) {
        if self.spring.target() > 0.0 {
            self.spring.retune(RELEASE_STIFFNESS, RELEASE_DAMPING);
            self.spring.set_target(0.0);
        }
    }

    /// Advance by `dt` seconds. Returns true while it still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let moving = self.spring.step(dt);
        if !self.held && self.spring.value() >= MIN_SQUASH.min(self.spring.target()) {
            self.spring_back();
        }
        moving || self.spring.is_moving()
    }

    pub fn is_moving(&self) -> bool {
        self.held || self.spring.is_moving()
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// 0 at rest, 1 squashed, below 0 stretched.
    pub fn amount(&self) -> f32 {
        self.spring.value()
    }

    /// Width and height multipliers right now (1, 1 at rest).
    pub fn scale(&self) -> (f32, f32) {
        let v = self.spring.value();
        (1.0 + SQUASH_WIDE * v, 1.0 - SQUASH_TALL * v)
    }

    /// The tallest it gets on the way back (a height multiplier): for the window region.
    pub const MAX_STRETCH: f32 = 1.0 + SQUASH_TALL * 0.35;
}

/// An easing curve: maps progress 0..1 to eased progress 0..1.
pub type Easing = fn(f32) -> f32;

/// Starts fast, slows down at the end — the usual choice for things appearing.
pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Overshoots slightly past 1 before settling there: things "pop" into existence.
pub fn ease_out_back(t: f32) -> f32 {
    let c = 1.7;
    let u = t - 1.0;
    1.0 + (c + 1.0) * u * u * u + c * u * u
}

#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
    easing: Easing,
}

impl Tween {
    /// At rest at `value`. `duration` (seconds) applies to every later `set_target`.
    pub fn new(value: f32, duration: f32, easing: Easing) -> Self {
        Self {
            from: value,
            to: value,
            elapsed: duration,
            duration,
            easing,
        }
    }

    pub fn value(&self) -> f32 {
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * (self.easing)(t)
    }

    /// Where it's heading.
    pub fn target(&self) -> f32 {
        self.to
    }

    /// Head for `to`, starting from wherever we are now (so reversing mid-way doesn't jump).
    pub fn set_target(&mut self, to: f32) {
        if to == self.to {
            return;
        }
        self.from = self.value();
        self.to = to;
        self.elapsed = 0.0;
    }

    pub fn is_moving(&self) -> bool {
        self.elapsed < self.duration
    }

    /// Advance by `dt` seconds. Returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_moving() {
            return false;
        }
        self.elapsed = (self.elapsed + dt).min(self.duration);
        self.is_moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_on_target() {
        let mut s = Spring::snappy(0.0, 0.25);
        s.set_target(100.0);
        let mut frames = 0;
        let mut visibly_there = None; // first frame within 1 px
        while s.step(1.0 / 60.0) {
            frames += 1;
            if visibly_there.is_none() && (s.value() - 100.0).abs() < 1.0 {
                visibly_there = Some(frames);
            }
            assert!(frames < 600, "spring never settled");
        }
        assert_eq!(s.value(), 100.0);
        // Snappy: visibly arrived in about a third of a second, fully at rest within a second.
        assert!(
            visibly_there.unwrap_or(frames) <= 21,
            "arrived after {visibly_there:?}"
        );
        assert!(frames <= 60, "settled after {frames} frames");
    }

    #[test]
    fn spring_survives_a_long_frame() {
        // One huge dt (e.g. the PC woke from sleep) must not blow up the integrator.
        let mut s = Spring::new(0.0, 220.0, 0.85, 0.01); // springy: hardest to keep stable
        s.set_target(50.0);
        s.step(2.0);
        assert!(s.value().is_finite() && (s.value() - 50.0).abs() < 1.0);
    }

    #[test]
    fn a_press_squashes_and_the_release_stretches_then_rests() {
        let mut s = Squash::default();
        s.press();
        for _ in 0..12 {
            s.step(1.0 / 60.0);
        }
        let (w, h) = s.scale();
        assert!(h < 0.82 && w > 1.1, "squashed: {w} × {h}");
        assert!(s.amount() <= 1.0 + 1e-3, "no squashing past flat");
        s.release();
        let (mut tallest, mut frames) = (1.0f32, 0);
        while s.step(1.0 / 60.0) {
            tallest = tallest.max(s.scale().1);
            frames += 1;
            assert!(frames < 60, "never rested");
        }
        assert!(tallest > 1.04, "overshoots into a stretch: {tallest}");
        assert!(tallest <= Squash::MAX_STRETCH, "{tallest}");
        assert_eq!(s.scale(), (1.0, 1.0));
    }

    #[test]
    fn a_tap_still_squashes() {
        // Button down and up before a frame was drawn (a touchpad tap).
        let mut s = Squash::default();
        s.press();
        s.release();
        let mut deepest = 0.0f32;
        while s.step(1.0 / 60.0) {
            deepest = deepest.max(s.amount());
        }
        assert!(deepest >= MIN_SQUASH, "{deepest}");
        assert_eq!(s.amount(), 0.0);
    }

    #[test]
    fn tween_reverses_without_jumping() {
        let mut t = Tween::new(0.0, 0.2, ease_out_cubic);
        t.set_target(1.0);
        t.step(0.1);
        let mid = t.value();
        t.set_target(0.0); // reverse halfway
        assert_eq!(t.value(), mid);
        while t.step(1.0 / 60.0) {}
        assert_eq!(t.value(), 0.0);
    }
}
