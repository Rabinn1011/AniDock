//! The anime effects' player (6.3+, anim/fx): one for the dock and the status island, as
//! both draw on the same surface. Clicks start effects here (wndproc); each frame steps them
//! (`render_frame`), lets the window region show them (`update_region`) and draws them on
//! top of everything.

use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;

use super::*;
use crate::anim::fx::{self, Fx};

thread_local! {
    static FX: RefCell<Fx> = RefCell::new(Fx::default());
}

/// The island's buttons are small: a smaller effect than on an app icon.
const ISLAND_FX: f32 = 0.7;

/// The mouse button went down on the dock's `dock` or the island's `island`: it squashes
/// while held (6.4).
pub(super) fn press_squash(dock: Option<dock::Press>, island: Option<status::Part>) {
    let dock =
        dock.is_some_and(|p| DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.press(p))));
    let island =
        island.is_some_and(|p| STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.press(p))));
    if dock {
        request_frame();
    }
    if island {
        request_status_frame(); // the island or the top bar (8.0a)
    }
}

/// The button came up (or the press became a drag): whatever squashed springs back.
pub(super) fn release_squash() {
    let dock = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.release()));
    let island = STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.release()));
    if dock {
        request_frame();
    }
    if island {
        request_status_frame();
    }
}

/// Play a click effect at `spot` (from the dock: `Dock::fx_spot` / `shell_fx_spot`):
/// `fx::IMPACT`, or for a click that launches or minimizes, `fx::LAUNCH` / `fx::MINIMIZE`.
pub(super) fn click_fx(spot: Option<dock::FxSpot>, effect: &'static fx::Effect) {
    let Some((anchor, at, scale)) = spot else {
        return;
    };
    let played = FX.with(|f| {
        f.try_borrow_mut()
            .is_ok_and(|mut f| f.play(effect, anchor, at, scale))
    });
    if played {
        request_frame();
    }
}

/// The effects the dock asked for since the last frame (6.5: windows opened or closed, a
/// drop landed): each a dust effect (subtle level) with its anime extra (anime level). Call
/// after the dock's `tick` (its layout says where).
pub(super) fn play_dock_fx(dock: &mut Dock) {
    use dock::DockFx;
    for (spot @ (_, (x, _), scale), foot, kind) in dock.take_fx() {
        // Dust is kicked up at the icon's foot and stays on the ground (anchor 0: not
        // following the icon, which may still be growing in); the rest plays on the icon.
        let ground = Some((0, (x, foot), scale));
        let (on_ground, on_icon): (&[&'static fx::Effect], &[&'static fx::Effect]) = match kind {
            DockFx::Opened => (&[&fx::OPEN_DUST], &[&fx::OPEN_AURA, &fx::WORD_OPEN]),
            // (Its click already got バン！: no シュッ on top.)
            DockFx::Launched => (&[&fx::OPEN_DUST], &[]),
            DockFx::Closed => (
                &[],
                &[&fx::CLOSE_SMOKE, &fx::CLOSE_SPARKLE, &fx::WORD_CLOSE],
            ),
            DockFx::Landed => (&[&fx::LAND_DUST, &fx::LAND_SPARKLE], &[&fx::WORD_LAND]),
            // Emote marks (6.7).
            DockFx::Attention => (&[], &[&fx::EMOTE_ALERT]),
            DockFx::GaveUp => (&[&fx::OPEN_DUST], &[&fx::EMOTE_SWEAT]),
            DockFx::Spike => (&[], &[&fx::EMOTE_VEIN, &fx::WORD_RUMBLE]),
        };
        for &effect in on_ground {
            click_fx(ground, effect);
        }
        for &effect in on_icon {
            click_fx(Some(spot), effect);
        }
    }
}

/// A window started minimizing, any way at all — its own "–" button, Win+M, a shortcut, the
/// app itself (6.4, user: "not only when I click the icon"): its icon plays the minimize
/// effect. Not if a click on that icon just played one (the click came first), and only a few
/// at once (Win+M minimizes everything: a few icons imploding is plenty).
pub(super) fn minimized_fx(hwnd: HWND) {
    /// A click's effect counts as this window's if it started this recently (seconds).
    const SAME_CLICK: f32 = 0.6;
    const MOST_AT_ONCE: usize = 4;
    let spot = DOCK.with(|d| d.try_borrow().ok()?.window_fx_spot(hwnd));
    let Some((anchor, ..)) = spot else {
        return;
    };
    let wanted = FX.with(|f| {
        f.try_borrow()
            .is_ok_and(|f| !f.started_within(anchor, SAME_CLICK) && f.playing() < MOST_AT_ONCE)
    });
    if wanted {
        click_fx(spot, &fx::MINIMIZE);
        click_fx(spot, &fx::WORD_MINIMIZE);
    }
}

/// A click on the island's `part` at `x`: its effect, at the button.
pub(super) fn island_fx(part: status::Part, x: f32) {
    let at = STATUS.with(|s| Some(s.try_borrow().ok()?.fx_spot(part, x)));
    // Anchor 0: nothing the dock knows, so it stays where it started (the island doesn't move).
    click_fx(at.map(|at| (0, at, ISLAND_FX)), &fx::IMPACT);
}

/// Advance the effects by `dt`, following the dock's tiles. Returns whether any still play.
pub(super) fn step_fx(dt: f32, dock: &Dock) -> bool {
    FX.with(|f| {
        f.try_borrow_mut()
            .is_ok_and(|mut f| f.step(dt, |anchor| dock.locate_fx(anchor)))
    })
}

/// Where the effects draw (surface coordinates), for the window region.
pub(super) fn fx_rect() -> Option<D2D_RECT_F> {
    FX.with(|f| f.try_borrow().ok()?.bounds())
}

pub(super) fn paint_fx(dc: &ID2D1DeviceContext) {
    FX.with(|f| f.try_borrow().map(|f| f.paint(dc)).ok());
}

/// The effect level changed: stop what it no longer allows.
pub(super) fn fx_level_changed() {
    FX.with(|f| f.try_borrow_mut().map(|mut f| f.level_changed()).ok());
    top_fx_level_changed(); // the top bar's own player (8.0a)
}
