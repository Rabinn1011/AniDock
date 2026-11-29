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
/// 6.4–6.5 split this into the effect map's per-action effects (PROJECT_SCOPE §8).
pub static IMPACT: Effect = Effect {
    name: "impact",
    needs: Preset::Anime,
    // The furthest anything gets (fx/tests.rs checks it): the window has 96 px of headroom
    // above the bar for it.
    reach: 104.0,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Flash,
                size: (24.0, 24.0),
                life: (0.14, 0.14),
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (44.0, 44.0),
                life: (0.34, 0.34),
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Bolt,
                // Three (user: six "too much", then four → three), fanned up and out — below
                // is the screen edge.
                count: 3,
                angles: (-190.0, 10.0),
                start: (12.0, 16.0),
                size: (38.0, 58.0), // length
                life: (0.32, 0.44),
                face: true,
                ..BASE
            }),
        },
        Cue {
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
        },
        Cue {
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
        },
        Cue {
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
        },
        Cue {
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
        },
        Cue {
            at: 0.1,
            what: Do::Burst(Burst {
                kind: Kind::Halo,
                size: (64.0, 64.0),
                life: (0.34, 0.34),
                ..BASE
            }),
        },
        Cue {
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
        },
    ],
};
