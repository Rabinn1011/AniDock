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
fn impact_stays_inside_its_reach() {
    set_level(Preset::Anime);
    let mut fx = Fx::default();
    let (x, y) = (500.0, 120.0);
    // Several clicks, full size and small: every particle at every frame within the box the
    // window region opens for it.
    for (round, scale) in [1.0, 0.7, 1.0, 0.7, 1.0].into_iter().enumerate() {
        fx.play(&IMPACT, round as u64, (x, y), scale);
        let reach = fx.bounds().unwrap().right - x;
        assert!((reach - IMPACT.reach * scale).abs() < 1e-3);
        while fx.step(DT, |_| None) {
            for p in fx.particles.live() {
                // Rings draw a band up to ~5 px past their radius.
                let edge = if p.kind == Kind::Ring { 5.0 } else { 0.0 };
                let out = (p.x - x).abs().max((p.y - y).abs()) + p.radius() + edge;
                assert!(out <= reach, "{:?} {out} px out (reach {reach})", p.kind);
            }
        }
    }
}
