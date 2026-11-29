//! The effects themselves, as timelines (constant data, nothing to set up at runtime).
//! Our own designs (PROJECT_SCOPE §8: originality rule).

use super::particle::Kind;
use super::timeline::{Burst, Clouds, Cue, Do, Effect};
use crate::theme::Preset;

/// A burst's settings that most cues share; each cue changes what it needs (`..BASE`).
const BASE: Burst = Burst {
    kind: Kind::Star,
    count: 1,
    angles: (0.0, 0.0),
    start: (0.0, 0.0),
    speed: (0.0, 0.0),
    size: (1.0, 1.0),
    life: (0.3, 0.3),
    spin: (0.0, 0.0),
    drag: 0.0,
    gravity: 0.0,
    face: false,
};

/// The click impact (6.3, user: "really cool looking", on everything you click): a manga
/// impact frame in four beats, in two colour families — the dust clouds' lavender, violet and
/// white for the burst, and a dark aura (black core, blood-red rim and glow) for the crackle
/// (user: "purple-ish white with red lines"; themes: `[effects]` dust_* and aura*):
///  1. a lavender-white flash over the icon, a dark aura ring crackling outwards, three black
///     lightning bolts forking up and out, and white speed lines all round;
///  2. a billowing cloud and violet crystal shards thrown up, the shards tumbling back down;
///  3. big outlined violet stars with white-hot cores popping out;
///  4. a wider lavender halo, and big glints twinkling where the burst was.
///
/// Played for switching to a window, widgets, Start, Search and the island. Launching and
/// minimizing have their own twist on it (6.4, user's pick: "same impact, a twist per
/// action").
pub static IMPACT: Effect = Effect {
    name: "impact",
    needs: Preset::Anime,
    // The furthest anything gets (fx/tests.rs checks it): the window has 96 px of headroom
    // above the bar for it.
    reach: 104.0,
    cues: &[
        FLASH, RING, BOLTS, LINES, CLOUDS, SHARDS, STARS, HALO, GLINTS,
    ],
};

/// Launching an app (6.4): the impact, plus a jet of speed lines and stars shooting straight
/// up (the app taking off) and a second, wider aura ring right behind the first.
pub static LAUNCH: Effect = Effect {
    name: "launch",
    needs: Preset::Anime,
    reach: 104.0,
    cues: &[
        FLASH,
        RING,
        BOLTS,
        LINES,
        CLOUDS,
        SHARDS,
        Cue {
            at: 0.03,
            what: Do::Burst(Burst {
                kind: Kind::Line,
                count: 6,
                angles: (-112.0, -68.0),
                start: (22.0, 28.0),
                speed: (300.0, 360.0),
                size: (12.0, 16.0),
                life: (0.24, 0.3),
                drag: 6.0,
                face: true,
                ..BASE
            }),
        },
        STARS,
        Cue {
            at: 0.07,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (72.0, 72.0),
                life: (0.4, 0.4),
                ..BASE
            }),
        },
        Cue {
            at: 0.08,
            what: Do::Burst(Burst {
                kind: Kind::Star,
                count: 4,
                angles: (-115.0, -65.0),
                start: (16.0, 20.0),
                speed: (230.0, 280.0),
                size: (9.0, 12.0),
                life: (0.45, 0.55),
                spin: (90.0, 300.0),
                drag: 4.0,
                gravity: 150.0,
                ..BASE
            }),
        },
        HALO,
        GLINTS,
    ],
};

/// Minimizing a window (6.4): the impact played backwards into the icon (an aura ring
/// closing in, speed lines converging, stars and clouds pulled in), then a small pop as it
/// all arrives: flash, bolts, halo, glints.
pub static MINIMIZE: Effect = Effect {
    name: "minimize",
    needs: Preset::Anime,
    reach: 104.0,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Implode,
                size: (72.0, 72.0),
                life: (IMPLODE, IMPLODE),
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Line,
                count: 12,
                angles: (0.0, 360.0),
                start: (62.0, 70.0),
                // Inwards (negative speed, no drag): from ~66 px out to the middle in its life.
                speed: (-270.0, -300.0),
                size: (10.0, 14.0),
                life: (0.2, 0.22),
                face: true,
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 7,
                angles: (-200.0, 20.0),
                start: (44.0, 52.0),
                // Puffs have the trail's drag: this fast to get ~48 px in their life.
                speed: (-280.0, -320.0),
                size: (1.2, 1.7),
                life: (0.3, 0.36),
                lift: 0.0,
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Star,
                count: 8,
                angles: (-200.0, 20.0),
                start: (56.0, 62.0),
                speed: (-205.0, -215.0),
                size: (8.0, 12.0),
                life: (0.27, 0.29),
                spin: (200.0, 400.0),
                ..BASE
            }),
        },
        Cue {
            at: IMPLODE - 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Flash,
                size: (20.0, 20.0),
                life: (0.12, 0.12),
                ..BASE
            }),
        },
        Cue {
            at: IMPLODE - 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Bolt,
                count: 3,
                angles: (-190.0, 10.0),
                start: (10.0, 12.0),
                size: (28.0, 40.0),
                life: (0.26, 0.34),
                face: true,
                ..BASE
            }),
        },
        Cue {
            at: IMPLODE,
            what: Do::Burst(Burst {
                kind: Kind::Halo,
                size: (46.0, 46.0),
                life: (0.3, 0.3),
                ..BASE
            }),
        },
        Cue {
            at: IMPLODE + 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Glint,
                count: 5,
                angles: (-180.0, 0.0),
                start: (14.0, 36.0),
                speed: (8.0, 16.0),
                size: (8.0, 12.0),
                life: (0.26, 0.36),
                spin: (0.0, 40.0),
                ..BASE
            }),
        },
    ],
};

/// Every effect (for the tests).
#[cfg(test)]
pub static ALL: [&Effect; 3] = [&IMPACT, &LAUNCH, &MINIMIZE];

/// Seconds the minimize's ring takes to close in (its pop comes as it arrives).
const IMPLODE: f32 = 0.28;

// ---- The impact's cues, shared by the effects above. ----

const FLASH: Cue = Cue {
    at: 0.0,
    what: Do::Burst(Burst {
        kind: Kind::Flash,
        size: (24.0, 24.0),
        life: (0.14, 0.14),
        ..BASE
    }),
};

const RING: Cue = Cue {
    at: 0.0,
    what: Do::Burst(Burst {
        kind: Kind::Ring,
        size: (44.0, 44.0),
        life: (0.34, 0.34),
        ..BASE
    }),
};

const BOLTS: Cue = Cue {
    at: 0.0,
    what: Do::Burst(Burst {
        kind: Kind::Bolt,
        // Three (user: six "too much", then four → three), fanned up and out — below is the
        // screen edge.
        count: 3,
        angles: (-190.0, 10.0),
        start: (12.0, 16.0),
        size: (38.0, 58.0), // length
        life: (0.32, 0.44),
        face: true,
        ..BASE
    }),
};

const LINES: Cue = Cue {
    at: 0.0,
    what: Do::Burst(Burst {
        kind: Kind::Line,
        count: 12,
        angles: (0.0, 360.0),
        start: (24.0, 30.0),
        speed: (240.0, 330.0),
        size: (10.0, 16.0),
        life: (0.2, 0.28),
        drag: 6.0,
        face: true,
        ..BASE
    }),
};

const CLOUDS: Cue = Cue {
    at: 0.02,
    what: Do::Clouds(Clouds {
        count: 9, // (user: 8 → 9)
        angles: (-200.0, 20.0),
        start: (10.0, 16.0),
        speed: (90.0, 150.0),
        size: (1.4, 2.2),
        life: (0.55, 0.75),
        lift: 30.0,
    }),
};

const SHARDS: Cue = Cue {
    at: 0.02,
    what: Do::Burst(Burst {
        kind: Kind::Shard,
        count: 7,
        angles: (-168.0, -12.0), // thrown upwards (below is the bar)
        start: (10.0, 14.0),
        speed: (230.0, 330.0),
        size: (7.0, 10.0),
        life: (0.55, 0.75),
        spin: (200.0, 520.0),
        drag: 3.6,
        gravity: 460.0,
        face: true,
    }),
};

const STARS: Cue = Cue {
    at: 0.05,
    what: Do::Burst(Burst {
        kind: Kind::Star,
        count: 9,
        angles: (-175.0, -5.0),
        start: (14.0, 20.0),
        speed: (140.0, 220.0),
        size: (8.0, 13.0),
        life: (0.5, 0.65),
        spin: (90.0, 300.0),
        drag: 3.5,
        gravity: 150.0,
        ..BASE
    }),
};

const HALO: Cue = Cue {
    at: 0.1,
    what: Do::Burst(Burst {
        kind: Kind::Halo,
        size: (64.0, 64.0),
        life: (0.34, 0.34),
        ..BASE
    }),
};

const GLINTS: Cue = Cue {
    at: 0.14,
    what: Do::Burst(Burst {
        kind: Kind::Glint,
        count: 8,
        angles: (-180.0, 0.0),
        start: (26.0, 62.0),
        speed: (8.0, 20.0),
        size: (9.0, 14.0),
        life: (0.3, 0.45),
        spin: (0.0, 40.0),
        ..BASE
    }),
};
