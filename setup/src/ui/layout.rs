//! Where everything sits, in logical pixels (×1 at 100% display scale), measured from the
//! window's client area — the user's pick "A" from the mockups, minus its drawn title bar (the
//! real window has Windows' own). Pure numbers, so it's tested without a window.

use super::{Mode, Stage};

pub const WIDTH: f32 = 560.0;
pub const PAD: f32 = 28.0;
/// The options panel (and the text column under the header) spans this.
pub const INNER_W: f32 = WIDTH - 2.0 * PAD;
const BUTTON_H: f32 = 34.0;
const BUTTON_GAP: f32 = 8.0;

pub fn height(mode: Mode) -> f32 {
    match mode {
        Mode::Install => 368.0,
        Mode::Uninstall => 328.0,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Cancel,
    Install,
    Uninstall,
    Close,
    Open,
}

/// Something you can click or reach with Tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Element {
    Check(usize),
    Button(Btn),
}

pub struct Button {
    pub which: Btn,
    pub rect: Rect,
    pub primary: bool,
    pub enabled: bool,
    pub label: &'static str,
}

pub struct Layout {
    /// Each checkbox's whole row (box and label both toggle it).
    pub checks: Vec<Rect>,
    pub buttons: Vec<Button>,
}

// The header: the logo on its plate, then the name and lines beside it.
pub const PLATE_INSTALL: Rect = Rect::new(PAD, 16.0, 72.0, 72.0);
pub const PLATE_UNINSTALL: Rect = Rect::new(PAD, 16.0, 56.0, 56.0);
/// The options panel on the first screen.
pub const PANEL_INSTALL: Rect = Rect::new(PAD, 108.0, INNER_W, 134.0);
pub const PANEL_UNINSTALL: Rect = Rect::new(PAD, 96.0, INNER_W, 88.0);

/// Where the two install checkboxes' rows are, and the uninstall one's.
fn check_rows(mode: Mode) -> Vec<Rect> {
    let x = PANEL_INSTALL.x + 16.0;
    let w = INNER_W - 32.0;
    match mode {
        Mode::Install => vec![Rect::new(x, 119.0, w, 26.0), Rect::new(x, 149.0, w, 26.0)],
        Mode::Uninstall => vec![Rect::new(x, PANEL_UNINSTALL.y + 12.0, w, 64.0)],
    }
}

pub fn layout(mode: Mode, stage: &Stage) -> Layout {
    use Btn::*;
    // (button, primary, enabled), left to right.
    let row: Vec<(Btn, bool, bool)> = match (mode, stage) {
        (Mode::Install, Stage::Start) => vec![(Cancel, false, true), (Install, true, true)],
        (Mode::Uninstall, Stage::Start) => vec![(Cancel, false, true), (Uninstall, true, true)],
        (_, Stage::Busy(_)) => vec![(Cancel, false, false)],
        (Mode::Install, Stage::Done { launched: false }) => {
            vec![(Close, false, true), (Open, true, true)]
        }
        (_, Stage::Done { .. }) | (_, Stage::Failed(_)) => vec![(Close, true, true)],
    };
    let y = height(mode) - 24.0 - BUTTON_H;
    let mut right = WIDTH - PAD;
    let mut buttons: Vec<Button> = row
        .iter()
        .rev()
        .map(|&(which, primary, enabled)| {
            let (label, w) = match which {
                Cancel => ("Cancel", 84.0),
                Install => ("Install", 96.0),
                Uninstall => ("Uninstall", 108.0),
                Close => ("Close", 84.0),
                Open => ("Open AniDock", 124.0),
            };
            right -= w;
            let rect = Rect::new(right, y, w, BUTTON_H);
            right -= BUTTON_GAP;
            Button {
                which,
                rect,
                primary,
                enabled,
                label,
            }
        })
        .collect();
    buttons.reverse();
    let checks = if matches!(stage, Stage::Start) {
        check_rows(mode)
    } else {
        Vec::new()
    };
    Layout { checks, buttons }
}

impl Layout {
    /// What's under the point, if it can be clicked.
    pub fn hit(&self, x: f32, y: f32) -> Option<Element> {
        if let Some(i) = self.checks.iter().position(|r| r.contains(x, y)) {
            return Some(Element::Check(i));
        }
        self.buttons
            .iter()
            .find(|b| b.enabled && b.rect.contains(x, y))
            .map(|b| Element::Button(b.which))
    }

    /// The Tab order: checkboxes, then the buttons, left to right.
    pub fn focus_order(&self) -> Vec<Element> {
        (0..self.checks.len())
            .map(Element::Check)
            .chain(
                self.buttons
                    .iter()
                    .filter(|b| b.enabled)
                    .map(|b| Element::Button(b.which)),
            )
            .collect()
    }

    /// The button Enter presses.
    pub fn primary(&self) -> Option<Btn> {
        self.buttons
            .iter()
            .find(|b| b.primary && b.enabled)
            .map(|b| b.which)
    }

    pub fn rect_of(&self, element: Element) -> Option<Rect> {
        match element {
            Element::Check(i) => self.checks.get(i).copied(),
            Element::Button(which) => self
                .buttons
                .iter()
                .find(|b| b.which == which)
                .map(|b| b.rect),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_screen() -> Vec<(Mode, Stage)> {
        let mut all = Vec::new();
        for mode in [Mode::Install, Mode::Uninstall] {
            for stage in [
                Stage::Start,
                Stage::Busy(0.5),
                Stage::Done { launched: false },
                Stage::Done { launched: true },
                Stage::Failed("x".into()),
            ] {
                all.push((mode, stage));
            }
        }
        all
    }

    #[test]
    fn everything_fits_in_the_window() {
        for (mode, stage) in every_screen() {
            let l = layout(mode, &stage);
            for r in l.checks.iter().chain(l.buttons.iter().map(|b| &b.rect)) {
                assert!(
                    r.x >= PAD - 0.01 && r.right() <= WIDTH - PAD + 0.01,
                    "{mode:?} {r:?}"
                );
                assert!(
                    r.y >= 0.0 && r.bottom() <= height(mode) - 20.0,
                    "{mode:?} {r:?}"
                );
            }
        }
    }

    #[test]
    fn buttons_dont_overlap_and_end_at_the_right_edge() {
        for (mode, stage) in every_screen() {
            let l = layout(mode, &stage);
            for pair in l.buttons.windows(2) {
                assert!(pair[0].rect.right() < pair[1].rect.x);
            }
            let last = l.buttons.last().unwrap();
            assert!((last.rect.right() - (WIDTH - PAD)).abs() < 0.01);
        }
    }

    #[test]
    fn enter_always_has_something_to_do_except_while_busy() {
        for (mode, stage) in every_screen() {
            let l = layout(mode, &stage);
            assert_eq!(l.primary().is_none(), matches!(stage, Stage::Busy(_)));
        }
    }

    #[test]
    fn clicks_find_their_element() {
        let l = layout(Mode::Install, &Stage::Start);
        let r = l.checks[1];
        assert_eq!(l.hit(r.x + 5.0, r.y + 5.0), Some(Element::Check(1)));
        let b = l.rect_of(Element::Button(Btn::Install)).unwrap();
        assert_eq!(
            l.hit(b.x + 1.0, b.y + 1.0),
            Some(Element::Button(Btn::Install))
        );
        assert_eq!(l.hit(1.0, 1.0), None);
        // A disabled button can't be clicked or reached with Tab.
        let busy = layout(Mode::Install, &Stage::Busy(0.2));
        let c = busy.buttons[0].rect;
        assert_eq!(busy.hit(c.x + 1.0, c.y + 1.0), None);
        assert!(busy.focus_order().is_empty());
    }

    #[test]
    fn tab_goes_checkboxes_then_buttons() {
        let l = layout(Mode::Install, &Stage::Start);
        assert_eq!(
            l.focus_order(),
            vec![
                Element::Check(0),
                Element::Check(1),
                Element::Button(Btn::Cancel),
                Element::Button(Btn::Install)
            ]
        );
    }
}
