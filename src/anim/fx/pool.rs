//! A fixed-capacity pool, and a tiny random-number generator, shared by every effect.
//!
//! The pool is a plain array made once: spawning reuses a dead slot, or else the one closest
//! to its end — so nothing is ever allocated while effects play (PROJECT_SCOPE §4), and a
//! burst of clicks just recycles the oldest sparks instead of growing memory.

/// Something that lives for a while in a pool: a particle, a playing effect.
pub trait Spent {
    /// How far through its life, 0 = just born, ≥ 1 = dead (its slot is free).
    fn progress(&self) -> f32;
    /// End it now (its slot becomes free).
    fn end(&mut self);

    fn alive(&self) -> bool {
        self.progress() < 1.0
    }
}

pub struct Pool<T, const N: usize> {
    slots: [T; N],
}

impl<T: Spent + Copy, const N: usize> Pool<T, N> {
    /// `dead` fills every slot at the start (it must not be alive).
    pub fn new(dead: T) -> Self {
        debug_assert!(!dead.alive());
        Self { slots: [dead; N] }
    }

    /// Put `item` in a free slot, or else over the one nearest its end (it's nearly gone
    /// anyway). Returns the slot's index.
    pub fn spawn(&mut self, item: T) -> usize {
        let i = self
            .slots
            .iter()
            .position(|s| !s.alive())
            .unwrap_or_else(|| {
                (0..N)
                    .max_by(|&a, &b| {
                        self.slots[a]
                            .progress()
                            .total_cmp(&self.slots[b].progress())
                    })
                    .unwrap_or(0)
            });
        self.slots[i] = item;
        i
    }

    /// The live items.
    pub fn live(&self) -> impl Iterator<Item = &T> + Clone {
        self.slots.iter().filter(|s| s.alive())
    }

    pub fn live_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter(|s| s.alive())
    }

    pub fn any(&self) -> bool {
        self.slots.iter().any(Spent::alive)
    }

    /// End every item (effects switched off).
    pub fn clear(&mut self) {
        self.slots.iter_mut().for_each(Spent::end);
    }

    /// Slot `i`, alive or not (tests look inside).
    #[cfg(test)]
    pub fn slot(&self, i: usize) -> &T {
        &self.slots[i]
    }
}

/// Random numbers for effects: xorshift32 (shift-and-xor scrambling, a classic 3-line
/// generator). Quality doesn't matter here, only that puffs and sparks don't look stamped.
#[derive(Clone, Copy)]
pub struct Rng(u32);

impl Default for Rng {
    fn default() -> Self {
        Self(0x9E37_79B9)
    }
}

impl Rng {
    /// A random number in `lo..hi`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        lo + (hi - lo) * (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    /// A generator starting from `seed` (the same seed gives the same numbers).
    pub fn seeded(seed: u32) -> Self {
        Self(seed.max(1)) // xorshift's state must not be 0
    }

    /// A random whole number.
    pub fn next_u32(&mut self) -> u32 {
        self.range(0.0, 1.0);
        self.0
    }

    /// A random number in the range `(lo, hi)`.
    pub fn pick(&mut self, (lo, hi): (f32, f32)) -> f32 {
        self.range(lo, hi)
    }
}
