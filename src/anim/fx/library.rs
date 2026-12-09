//! The effects themselves, as timelines (constant data, nothing to set up at runtime).
//! Our own designs (PROJECT_SCOPE §8: originality rule).

use super::particle::{Emote, Kind, Tint, Word};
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
    tint: Tint::Dark,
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
/// up (the app taking off) and a second, wider aura ring right behind the first. Its aura (the
/// rings and bolts) is the opening green, like a window opened any other way (user); the rest
/// keeps the impact's colours.
pub static LAUNCH: Effect = Effect {
    name: "launch",
    needs: Preset::Anime,
    reach: 104.0,
    cues: &[
        FLASH,
        open_tint(RING),
        open_tint(BOLTS),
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
                tint: Tint::Open,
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

// ---- Windows opening and closing, drops landing (6.5). Each is a theme-neutral dust effect
// (the *subtle* level, like the unpin poof) and an anime extra played with it (the anime level
// only): `Dock::take_fx` says which, the app plays both. ----

/// The furthest the dust effects get (logical px at scale 1).
const DUST_REACH: f32 = 84.0;

/// A window opened (6.5): its icon lands with a squash (the dock) and kicks up dust to both
/// sides along the bar. Played at the icon's foot.
pub static OPEN_DUST: Effect = Effect {
    name: "open dust",
    needs: Preset::Subtle,
    reach: DUST_REACH,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 3,
                angles: (-200.0, -160.0), // left, a little up
                start: (6.0, 10.0),
                speed: (90.0, 130.0),
                size: (0.8, 1.2),
                life: (0.4, 0.55),
                lift: 14.0,
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 3,
                angles: (-20.0, 20.0), // right
                start: (6.0, 10.0),
                speed: (90.0, 130.0),
                size: (0.8, 1.2),
                life: (0.4, 0.55),
                lift: 14.0,
            }),
        },
    ],
};

/// A window opened other than from the dock (6.5, user: green-yellow aura lines and bolts,
/// "along with the clouds"; a dock launch has its own effect on the click): the click impact's
/// shape in a green aura — a pale flash, a crackling green ring, green lightning forking out,
/// the clouds billowing, gold embers floating up, a green halo and
/// glints. As long as the click impact. Played at the icon's middle, with the dust.
pub static OPEN_AURA: Effect = Effect {
    name: "open aura",
    needs: Preset::Anime,
    reach: 104.0,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Flash,
                size: (22.0, 22.0),
                life: (0.14, 0.14),
                tint: Tint::Open,
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (46.0, 46.0),
                // Slower than the click's ring (user: 0.36 s was "too fast to even notice").
                life: (0.6, 0.6),
                tint: Tint::Open,
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Bolt,
                count: 3,
                angles: (-190.0, 10.0),
                start: (12.0, 16.0),
                size: (38.0, 58.0),
                life: (0.34, 0.46),
                face: true,
                tint: Tint::Open,
                ..BASE
            }),
        },
        // (Four short bolts flickering straight up were here too: "a lot of rods" with the
        // three above, user — three, like the click's.)
        CLOUDS,
        Cue {
            at: 0.05,
            what: Do::Burst(Burst {
                kind: Kind::Flash,
                // Embers: small gold sparks drifting up (negative gravity) and fading.
                count: 9,
                angles: (-170.0, -10.0),
                start: (8.0, 16.0),
                speed: (100.0, 170.0),
                size: (2.2, 3.6),
                life: (0.45, 0.65),
                drag: 2.5,
                gravity: -60.0,
                tint: Tint::Ember,
                ..BASE
            }),
        },
        Cue {
            at: 0.1,
            what: Do::Burst(Burst {
                kind: Kind::Halo,
                size: (64.0, 64.0),
                life: (0.45, 0.45),
                tint: Tint::Open,
                ..BASE
            }),
        },
        GLINTS,
        Cue {
            // A second crackling ring, wider, right behind the first (user: "make it
            // noticeable").
            at: 0.16,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (72.0, 72.0),
                life: (0.6, 0.6),
                tint: Tint::Open,
                ..BASE
            }),
        },
    ],
};

/// A window closed (6.5): a puff of smoke from the middle of its icon (which, for an app's
/// last unpinned window, shrinks away inside it), rising, with a few wisps after.
pub static CLOSE_SMOKE: Effect = Effect {
    name: "close smoke",
    needs: Preset::Subtle,
    reach: DUST_REACH,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 8,
                angles: (0.0, 360.0),
                start: (4.0, 10.0),
                speed: (50.0, 90.0),
                size: (1.2, 1.8),
                life: (0.55, 0.75),
                lift: 36.0,
            }),
        },
        Cue {
            at: 0.08,
            what: Do::Clouds(Clouds {
                count: 4,
                angles: (-160.0, -20.0),
                start: (2.0, 6.0),
                speed: (30.0, 50.0),
                size: (0.9, 1.3),
                life: (0.5, 0.6),
                lift: 50.0,
            }),
        },
    ],
};

/// ...and at the anime level, a pop inside the smoke: a small flash and halo, two dark purple
/// aura rings crackling out one after the other, stars jumping out, glints after.
pub static CLOSE_SPARKLE: Effect = Effect {
    name: "close sparkle",
    needs: Preset::Anime,
    reach: 104.0, // the second ring's
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Flash,
                size: (16.0, 16.0),
                life: (0.1, 0.1),
                ..BASE
            }),
        },
        Cue {
            at: 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Halo,
                // (user, pre-6.6: 40 px / 0.3 s was "so fast and not noticeable")
                size: (56.0, 56.0),
                life: (0.45, 0.45),
                ..BASE
            }),
        },
        Cue {
            // The aura rings, dark purple (user): slow, like the open aura's (0.6 s); the
            // second (last cue) wider and right behind the first ("a second ring that follows
            // it").
            at: 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (50.0, 50.0),
                life: (0.6, 0.6),
                tint: Tint::Close,
                ..BASE
            }),
        },
        Cue {
            at: 0.02,
            what: Do::Burst(Burst {
                kind: Kind::Star,
                count: 5,
                angles: (-170.0, -10.0),
                start: (10.0, 14.0),
                speed: (130.0, 190.0),
                size: (7.0, 10.0),
                life: (0.45, 0.55),
                spin: (90.0, 300.0),
                drag: 3.5,
                gravity: 140.0,
                ..BASE
            }),
        },
        Cue {
            at: 0.1,
            what: Do::Burst(Burst {
                kind: Kind::Glint,
                count: 3,
                angles: (-180.0, 0.0),
                start: (20.0, 40.0),
                speed: (6.0, 14.0),
                size: (8.0, 11.0),
                life: (0.28, 0.38),
                spin: (0.0, 40.0),
                ..BASE
            }),
        },
        Cue {
            at: 0.16,
            what: Do::Burst(Burst {
                kind: Kind::Ring,
                size: (74.0, 74.0),
                life: (0.6, 0.6),
                tint: Tint::Close,
                ..BASE
            }),
        },
    ],
};

/// A dragged icon landed back in the dock (6.5): it squashes (the dock) and dust skids out to
/// both sides, quicker and wider than a window's.
pub static LAND_DUST: Effect = Effect {
    name: "land dust",
    needs: Preset::Subtle,
    reach: DUST_REACH,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 4,
                angles: (-195.0, -165.0),
                start: (6.0, 10.0),
                speed: (130.0, 180.0),
                size: (0.9, 1.4),
                life: (0.45, 0.6),
                lift: 10.0,
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Clouds(Clouds {
                count: 4,
                angles: (-15.0, 15.0),
                start: (6.0, 10.0),
                speed: (130.0, 180.0),
                size: (0.9, 1.4),
                life: (0.45, 0.6),
                lift: 10.0,
            }),
        },
    ],
};

/// ...and at the anime level, short speed lines skidding out flat and two glints.
pub static LAND_SPARKLE: Effect = Effect {
    name: "land sparkle",
    needs: Preset::Anime,
    reach: DUST_REACH,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Line,
                count: 3,
                angles: (-188.0, -172.0),
                start: (18.0, 22.0),
                speed: (220.0, 280.0),
                size: (7.0, 10.0),
                life: (0.16, 0.22),
                drag: 6.0,
                face: true,
                ..BASE
            }),
        },
        Cue {
            at: 0.0,
            what: Do::Burst(Burst {
                kind: Kind::Line,
                count: 3,
                angles: (-8.0, 8.0),
                start: (18.0, 22.0),
                speed: (220.0, 280.0),
                size: (7.0, 10.0),
                life: (0.16, 0.22),
                drag: 6.0,
                face: true,
                ..BASE
            }),
        },
        Cue {
            at: 0.05,
            what: Do::Burst(Burst {
                kind: Kind::Glint,
                count: 2,
                angles: (-150.0, -30.0),
                start: (24.0, 40.0),
                speed: (6.0, 12.0),
                size: (7.0, 10.0),
                life: (0.26, 0.34),
                spin: (0.0, 40.0),
                ..BASE
            }),
        },
    ],
};

// ---- Lettering (6.6, manga level): one word slammed down above the icon. ----

/// A word: just above the icon and a little to the right (where a manga panel would letter
/// the sound), drifting up a touch while it holds. `kind` picks the word.
const WORD: Burst = Burst {
    kind: Kind::Word(Word::Ban),
    count: 1,
    angles: (-72.0, -72.0),
    start: (34.0, 34.0),
    speed: (26.0, 26.0),
    // The letters' height (logical px).
    size: (20.0, 20.0),
    life: (0.85, 0.85),
    drag: 3.0,
    ..BASE
};

/// The furthest a word gets: its centre ~42 px out (start + drift), plus half of its
/// widest picture (ズシャ ~3 em, 1.6× at the slam).
const WORD_REACH: f32 = 96.0;

/// Launching an app: バン！
pub static WORD_LAUNCH: Effect = Effect {
    name: "word launch",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Ban),
            ..WORD
        }),
    }],
};

/// A window appeared (not one the dock just launched: that one already got バン！): シュッ
pub static WORD_OPEN: Effect = Effect {
    name: "word open",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.05,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Shu),
            ..WORD
        }),
    }],
};

/// A window went away: ポン
pub static WORD_CLOSE: Effect = Effect {
    name: "word close",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.05,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Pon),
            ..WORD
        }),
    }],
};

/// A dragged icon landed: ズシャ
pub static WORD_LAND: Effect = Effect {
    name: "word land",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Zusha),
            ..WORD
        }),
    }],
};

/// A window minimized (user, 2026-11-30): ヒュン
pub static WORD_MINIMIZE: Effect = Effect {
    name: "word minimize",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Hyun),
            ..WORD
        }),
    }],
};

/// The CPU has been flat out (6.7, with the anger vein): ゴゴゴ
pub static WORD_RUMBLE: Effect = Effect {
    name: "word rumble",
    needs: Preset::Manga,
    reach: WORD_REACH,
    cues: &[Cue {
        at: 0.1,
        what: Do::Burst(Burst {
            kind: Kind::Word(Word::Gogo),
            // Lingers: a rumble, not a bang.
            life: (1.3, 1.3),
            ..WORD
        }),
    }],
};

// ---- Emote marks (6.7, anime level): one mark beside the icon. ----

const MARK: Burst = Burst {
    kind: Kind::Emote(Emote::Alert),
    count: 1,
    ..BASE
};

/// The furthest a mark gets: ~30 px out, plus its picture (radius × 1.35, ×1.2 at most when
/// it pops or throbs).
const MARK_REACH: f32 = 56.0;

/// A window flashed for attention: "!" pops up above its icon and wobbles.
pub static EMOTE_ALERT: Effect = Effect {
    name: "emote alert",
    needs: Preset::Anime,
    reach: MARK_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Emote(Emote::Alert),
            angles: (-90.0, -90.0),
            start: (30.0, 30.0),
            size: (11.0, 11.0),
            life: (1.4, 1.4),
            ..MARK
        }),
    }],
};

/// A launch went wrong: a sweat drop at the icon's upper right, sliding down a little.
pub static EMOTE_SWEAT: Effect = Effect {
    name: "emote sweat",
    needs: Preset::Anime,
    reach: MARK_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Emote(Emote::Sweat),
            angles: (-40.0, -40.0),
            start: (22.0, 22.0),
            size: (8.0, 8.0),
            life: (1.6, 1.6),
            gravity: 12.0,
            ..MARK
        }),
    }],
};

/// The CPU has been flat out: an anger vein throbs at the widget's upper right.
pub static EMOTE_VEIN: Effect = Effect {
    name: "emote vein",
    needs: Preset::Anime,
    reach: MARK_REACH,
    cues: &[Cue {
        at: 0.0,
        what: Do::Burst(Burst {
            kind: Kind::Emote(Emote::Vein),
            angles: (-55.0, -55.0),
            start: (24.0, 24.0),
            size: (10.0, 10.0),
            life: (1.6, 1.6),
            ..MARK
        }),
    }],
};

/// Every effect (for the tests).
#[cfg(test)]
pub static ALL: [&Effect; 18] = [
    &IMPACT,
    &LAUNCH,
    &MINIMIZE,
    &OPEN_DUST,
    &OPEN_AURA,
    &CLOSE_SMOKE,
    &CLOSE_SPARKLE,
    &LAND_DUST,
    &LAND_SPARKLE,
    &WORD_LAUNCH,
    &WORD_OPEN,
    &WORD_CLOSE,
    &WORD_LAND,
    &WORD_MINIMIZE,
    &WORD_RUMBLE,
    &EMOTE_ALERT,
    &EMOTE_SWEAT,
    &EMOTE_VEIN,
];

/// Seconds the minimize's ring takes to close in (its pop comes as it arrives).
const IMPLODE: f32 = 0.28;

// ---- The impact's cues, shared by the effects above. ----

/// A shared burst cue in the opening green (`Tint::Open`) instead of its own colours. A
/// `const fn`, so it runs at compile time: the result is a plain constant like the others.
const fn open_tint(cue: Cue) -> Cue {
    match cue.what {
        Do::Burst(b) => Cue {
            at: cue.at,
            what: Do::Burst(Burst {
                tint: Tint::Open,
                ..b
            }),
        },
        _ => cue,
    }
}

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
        tint: Tint::Dark,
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
