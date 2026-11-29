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

/// Play the click effect at `spot` (from the dock: `Dock::fx_spot` / `shell_fx_spot`).
pub(super) fn click_fx(spot: Option<dock::FxSpot>) {
    let Some((anchor, at, scale)) = spot else {
        return;
    };
    let played = FX.with(|f| {
        f.try_borrow_mut()
            .is_ok_and(|mut f| f.play(&fx::IMPACT, anchor, at, scale))
    });
    if played {
        request_frame();
    }
}

/// A click on the island's `part` at `x`: its effect, at the button.
pub(super) fn island_fx(part: status::Part, x: f32) {
    let at = STATUS.with(|s| Some(s.try_borrow().ok()?.fx_spot(part, x)));
    // Anchor 0: nothing the dock knows, so it stays where it started (the island doesn't move).
    click_fx(at.map(|at| (0, at, ISLAND_FX)));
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
}
