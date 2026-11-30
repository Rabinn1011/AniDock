use super::particle::Kind;
use super::timeline::{Burst, Cue, Do};
use super::*;

const DT: f32 = 1.0 / 60.0;

/// Two bursts, the second a little later: 3 + 2 particles.
static TWO_CUES: Effect = Effect {
    name: "two cues",
    needs: Preset::Subtle,
    reach: 40.0,
    cues: &[
        Cue {
            at: 0.0,
            what: Do::Burst(BURST),
        },
        Cue {
            at: 0.1,
            what: Do::Burst(Burst { count: 2, ..BURST }),
        },
    ],
};

const BURST: Burst = Burst {
    kind: Kind::Star,
    count: 3,
    angles: (-180.0, 0.0),
    start: (5.0, 5.0),
    speed: (100.0, 100.0),
    size: (4.0, 4.0),
    life: (0.3, 0.3),
    spin: (90.0, 90.0),
    drag: 0.0,
    gravity: 0.0,
    face: false,
    tint: super::particle::Tint::Dark,
};

fn alive(fx: &Fx) -> usize {
    fx.particles.live().count()
}

#[test]
fn cues_fire_on_time_then_everything_ends() {
    set_level(Preset::Subtle);
    let mut fx = Fx::default();
    assert!(fx.play(&TWO_CUES, 1, (100.0, 100.0), 1.0));
    fx.step(DT, |_| None);
    assert_eq!(alive(&fx), 3, "first cue at once");
    for _ in 0..4 {
        fx.step(DT, |_| None); // ~0.08 s
    }
    assert_eq!(alive(&fx), 3, "second cue not yet");
    for _ in 0..3 {
        fx.step(DT, |_| None); // ~0.13 s
    }
    assert_eq!(alive(&fx), 5, "second cue fired");
    // Length = 0.1 + 0.3 s: then nothing is left, and the frame loop may go idle.
    let mut frames = 8;
    while fx.step(DT, |_| None) {
        frames += 1;
        assert!(frames < 100, "never ended");
    }
    assert!((23..=27).contains(&frames), "{frames} frames");
    assert!(!fx.any() && fx.bounds().is_none());
}

#[test]
fn effects_follow_their_anchor() {
    set_level(Preset::Subtle);
    let mut fx = Fx::default();
    fx.play(&TWO_CUES, 7, (100.0, 100.0), 1.0);
    fx.step(DT, |_| None);
    // The tile moved before the second cue: its particles start around the new spot.
    for _ in 0..8 {
        fx.step(DT, |a| (a == 7).then_some((300.0, 100.0)));
    }
    let far = fx.particles.live().filter(|p| p.x > 250.0).count();
    assert_eq!(far, 2);
    // The region's box stays where it started (no region change per frame).
    let b = fx.bounds().unwrap();
    assert_eq!((b.left, b.right), (60.0, 140.0));
}

#[test]
fn level_gates_effects() {
    let mut fx = Fx::default();
    set_level(Preset::None);
    assert!(
        !fx.play(&TWO_CUES, 1, (0.0, 0.0), 1.0),
        "none: nothing plays"
    );
    set_level(Preset::Subtle);
    assert!(
        !fx.play(&IMPACT, 1, (0.0, 0.0), 1.0),
        "the test burst needs anime"
    );
    assert!(fx.play(&TWO_CUES, 1, (0.0, 0.0), 1.0));
    set_level(Preset::Anime);
    assert!(
        fx.play(&IMPACT, 1, (0.0, 0.0), 1.0),
        "anime plays everything"
    );
    assert!(allows(Preset::Subtle) && !allows(Preset::None));
    assert!(
        !fx.play(&WORD_LAUNCH, 1, (0.0, 0.0), 1.0),
        "lettering needs manga (user: opt-in)"
    );
    set_level(Preset::Manga);
    assert!(fx.play(&WORD_LAUNCH, 1, (0.0, 0.0), 1.0));
    assert!(
        fx.play(&IMPACT, 1, (0.0, 0.0), 1.0),
        "manga plays anime's too"
    );
    fx.clear();
    assert!(!fx.any());
}

#[test]
fn particles_fly_out_spin_and_shrink_away() {
    set_level(Preset::Subtle);
    let mut fx = Fx::default();
    fx.play(&TWO_CUES, 1, (100.0, 100.0), 1.0);
    fx.step(DT, |_| None);
    for _ in 0..6 {
        fx.step(DT, |_| None);
    }
    for p in fx.particles.live().take(3) {
        assert!(p.y < 100.0, "the fan goes upwards");
        assert!(p.angle.abs() > 0.0 && p.radius() > 3.0);
    }
    let mut p = *fx.particles.live().next().unwrap();
    p.age = p.life * 0.99;
    assert!(p.radius() < 0.2, "shrinks to nothing");
}

#[test]
fn a_full_pool_reuses_the_oldest() {
    let mut pool: Pool<Particle, 4> = Pool::new(Particle::default());
    for i in 0..4 {
        pool.spawn(Particle {
            x: i as f32,
            life: 1.0,
            age: 0.1 * i as f32,
            ..Default::default()
        });
    }
    // Slot 3 is the furthest through its life.
    let at = pool.spawn(Particle {
        x: 99.0,
        life: 1.0,
        ..Default::default()
    });
    assert_eq!(at, 3);
    assert_eq!(pool.slot(3).x, 99.0);
    assert_eq!(pool.live().count(), 4);
}

#[test]
fn every_effect_stays_inside_its_reach() {
    set_level(Preset::Manga); // plays everything
    let (x, y) = (500.0, 120.0);
    for effect in super::library::ALL {
        let mut fx = Fx::default();
        // Several clicks, full size and small: every particle at every frame within the box
        // the window region opens for it.
        for (round, scale) in [1.0, 0.7, 1.0, 0.7, 1.0].into_iter().enumerate() {
            fx.play(effect, round as u64, (x, y), scale);
            let reach = fx.bounds().unwrap().right - x;
            assert!((reach - effect.reach * scale).abs() < 1e-3);
            while fx.step(DT, |_| None) {
                for p in fx.particles.live() {
                    // Rings draw a band past their radius (an imploding one gets thick).
                    let edge = match p.kind {
                        Kind::Ring => 5.0,
                        Kind::Implode => 9.0,
                        // A word is ~3 letters wide (its radius = the letters' height).
                        Kind::Word(_) => p.radius() * 0.8,
                        // A mark's picture has room round it for the outline and shadow.
                        Kind::Emote(_) => p.radius() * 0.35,
                        _ => 0.0,
                    };
                    let out = (p.x - x).abs().max((p.y - y).abs()) + p.radius() + edge;
                    let name = effect.name;
                    assert!(
                        out <= reach,
                        "{name}: {:?} {out} px out (reach {reach})",
                        p.kind
                    );
                }
            }
        }
    }
}

#[test]
fn every_effects_cues_are_in_time_order() {
    // The player fires them in list order: one out of order would wait for the one before.
    for effect in super::library::ALL {
        let times: Vec<f32> = effect.cues.iter().map(|c| c.at).collect();
        assert!(times.is_sorted(), "{}: {times:?}", effect.name);
    }
}

#[test]
fn the_minimize_pulls_everything_into_the_icon() {
    set_level(Preset::Anime);
    let mut fx = Fx::default();
    let (x, y) = (500.0, 120.0);
    fx.play(&MINIMIZE, 1, (x, y), 1.0);
    fx.step(DT, |_| None);
    let far = |fx: &Fx, kind| {
        fx.particles
            .live()
            .filter(|p| p.kind == kind)
            .map(|p| (p.x - x).hypot(p.y - y))
            .fold(0.0, f32::max)
    };
    assert!(far(&fx, Kind::Star) > 50.0, "they start out wide");
    for _ in 0..15 {
        fx.step(DT, |_| None);
    }
    // A quarter of a second later: in close, and the ring has closed in too.
    assert!(far(&fx, Kind::Star) < 20.0, "{}", far(&fx, Kind::Star));
    let ring = fx
        .particles
        .live()
        .find(|p| p.kind == Kind::Implode)
        .unwrap();
    assert!(ring.radius() < 30.0, "{}", ring.radius());
}
