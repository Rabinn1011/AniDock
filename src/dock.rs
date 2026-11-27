//! The dock's contents: pinned apps first (config order), then other running apps in
//! first-seen order — one icon per app.
//!
//! Windows are grouped by app ID (see `tracker::app_id`), so three Explorer windows are one
//! icon. A window belongs to a pin if their app IDs match or — for windows without a real
//! AppUserModelID — if the pin's exe is the window's exe. Icons are loaded the first time an app is drawn and kept on the GPU for as long as
//! the app is in the dock.
//!
//! Under each icon, a Windows-style indicator pill: short and dim = running, longer and
//! accent-coloured = focused.
//!
//! Magnification (macOS-style): the mouse's x position makes nearby icons grow — most under
//! the pointer, fading smoothly to nothing ~2.5 icons away. Grown icons push their neighbours
//! apart and the bar widens to match, growing equally on both sides, so the icon under the
//! pointer stays under it. Icons grow upwards into the transparent headroom above the bar.
//!
//! Two layouts exist at once: the *rest* layout (`AppGroup::x`, where icons sit unmagnified)
//! and the *shown* layout (`Dock::shown`, magnified), recomputed from the rest layout and the
//! pointer every frame. The pointer is measured against the rest layout (stable: it doesn't
//! move as icons grow), hit-testing against the shown one (what the user sees).

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::anim::{Spring, Tween, ease_out_cubic};
use crate::config::Pin;
use crate::fx::Puffs;
use crate::icons;
use crate::render::rgba;
use crate::tracker::{AppWindow, Tracker, is_path_id};
use crate::winops::Action;

// Sizes in logical pixels.
/// Height of the bar itself — same as Windows 11's own taskbar (was 56 until 2.2; the user
/// found icons too big once magnified).
pub const BAR_HEIGHT: f32 = 48.0;
/// Transparent space above the bar inside our window, for magnified icons to grow into
/// (1.9 spike: the window is taller than the reserved strip; see main.rs `layout`).
/// Fits the largest magnification: 24 × 2.5 = 60 tall, minus the 34 below the icon top.
pub const HEADROOM: f32 = 32.0;
const ICON: f32 = 24.0; // like Windows 11's taskbar (was 32 until 2.2)
const SPACING: f32 = 14.0; // between icons
const SIDE_PAD: f32 = 12.0; // bar edge to first/last icon
const ICON_TOP: f32 = 10.0; // icon occupies 10..34; the pill sits below it
const PILL_CENTER_Y: f32 = 41.0;
const PILL_HEIGHT: f32 = 3.0;
const PILL_RUNNING_WIDTH: f32 = 6.0;
const PILL_FOCUSED_WIDTH: f32 = 16.0;
/// Hover highlight extends this far around the icon.
const HOVER_PAD: f32 = 6.0;
/// Load icons this much larger than drawn, so magnified icons stay sharp (up to 2×).
const ICON_FETCH_SCALE: f32 = 2.0;
/// Magnification reaches this far from the pointer (logical px, to an icon's rest centre):
/// 2.5 slots = the icon under the pointer plus about two neighbours on each side.
const MAGNIFY_REACH: f32 = 2.5 * (ICON + SPACING);
/// Allowed `magnification` setting range. The headroom would fit (34 + 32) / 24 = 2.75×.
const MAGNIFICATION_RANGE: (f32, f32) = (1.0, 2.5);

/// Launch bounce (2.4): hop height (logical px), seconds per hop, and when to give up (an app
/// that never shows a window, or a launch that failed).
const BOUNCE_HEIGHT: f32 = 12.0;
const BOUNCE_PERIOD: f32 = 0.55;
const BOUNCE_TIMEOUT: f32 = 6.0;

/// Hover trail (2.3): sweeps slower than this (logical px/s) leave no puffs...
const TRAIL_MIN_SPEED: f32 = 220.0;
/// ...and puffs reach full size this much faster than that.
const TRAIL_FULL_SPEED: f32 = 900.0;
/// One puff per this many px swept.
const TRAIL_STEP: f32 = 15.0;
/// Puffs start this far behind the pointer...
const TRAIL_BEHIND: f32 = 8.0;
/// ...at this height in the bar: along the "floor" by the pills, where dust gets kicked up.
const TRAIL_Y: f32 = 39.0;

// Colours (theme engine comes in 6.1).
const PILL_RUNNING: (u32, f32) = (0xFFFFFF, 0.45);
const PILL_FOCUSED: (u32, f32) = (0x8AB4FF, 1.0);
const HOVER: (u32, f32) = (0xFFFFFF, 0.10);

/// Hover highlight fade time (seconds).
const HOVER_FADE: f32 = 0.12;
/// Spring precision for positions/sizes in logical px: a quarter pixel is invisible at any
/// scaling, and settling sooner means fewer frames (= less CPU) at the end of each motion.
const PX: f32 = 0.25;

struct AppGroup {
    /// Identity: the pin's app ID (or exe) for pins, the windows' app ID otherwise.
    app_id: String,
    exe_path: String,
    /// Set for pinned apps; they stay in the dock with no windows open.
    pin: Option<Pin>,
    /// The app's windows, in first-seen order (the click-cycle order).
    windows: Vec<HWND>,
    /// The app's window that was focused most recently: a click brings this one back.
    last_active: Option<HWND>,
    icon: Option<ID2D1Bitmap1>,
    /// We tried loading the icon (so a missing icon isn't retried on every frame).
    icon_tried: bool,
    /// An unpinned app whose last window closed: kept in the list while it shrinks away,
    /// not clickable, dropped by the next `update` once `presence` reaches 0.
    leaving: bool,
    /// Launch bounce in progress (clicked to start; hops until its window shows up).
    bounce: Option<Bounce>,

    // Animated (see anim.rs). Targets are set in `update` / `set_hovered`, values are
    // advanced in `tick` and drawn in `paint`.
    /// How much of the icon is in the dock, 0..1: scales the icon *and* its slot, so it grows
    /// in when an app opens, shrinks out when it closes, and the neighbours slide to make (or
    /// close) the room. Icon positions and the bar's width all follow from these.
    presence: Spring,
    /// The icon's own size, 0..1 (overshoots past 1 on the way in): makes a new icon *pop*
    /// into the room `presence` opens. Separate from `presence` so the slot (and with it the
    /// neighbours) glides without wobbling while only the icon springs.
    pop: Spring,
    /// Indicator pill width; 0 = no pill (app not running).
    pill_width: Spring,
    /// Pill colour blend: 0 = "running" colour, 1 = "focused" colour.
    pill_focus: Spring,
    /// Hover highlight opacity, 0..1.
    hover: Tween,
}

/// What `Dock::update` found changed.
#[derive(PartialEq, Eq, Debug)]
pub enum Change {
    None,
    /// Same apps, but something drawn differs (e.g. which one is focused).
    Repaint,
    /// Apps added, removed or reordered: the bar's width may change.
    Relayout,
}

impl AppGroup {
    fn new(app_id: String, exe_path: String, pin: Option<Pin>) -> Self {
        Self {
            app_id,
            exe_path,
            pin,
            windows: Vec::new(),
            last_active: None,
            icon: None,
            icon_tried: false,
            leaving: false,
            bounce: None,
            // Critically damped: the gap opens/closes smoothly in ~0.45 s, neighbours don't
            // wobble. 0.005 of a slot ≈ 0.2 px. (2.4's first version used one quicker spring
            // for both — the user didn't notice any animation.)
            presence: Spring::new(0.0, 120.0, 1.0, 0.005),
            // Bouncy: overshoots ~15% before settling, a visible "pop".
            pop: Spring::new(0.0, 170.0, 0.5, 0.005),
            pill_width: Spring::snappy(0.0, PX),
            pill_focus: Spring::snappy(0.0, 0.01),
            hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
        }
    }

    /// Does this window belong to this icon?
    fn owns(&self, win: &AppWindow) -> bool {
        if self.app_id == win.app_id {
            return true;
        }
        // Windows without a real AppUserModelID (app ID = exe path) still match a pin for
        // the same program — e.g. VS Code and File Explorer windows don't advertise one.
        // Windows *with* one only match by ID, so a web app running on a browser's exe
        // doesn't get folded into the browser's pin.
        is_path_id(&win.app_id)
            && self
                .pin
                .as_ref()
                .is_some_and(|pin| pin_runs(pin, &win.app_id))
    }

    /// Presence for drawing and layout. The spring may overshoot below 0 on the way out;
    /// a negative size would draw a flipped icon, so clamp.
    fn presence(&self) -> f32 {
        self.presence.value().max(0.0)
    }

    /// How far the launch bounce lifts the icon right now (logical px, ≥ 0).
    fn lift(&self) -> f32 {
        self.bounce.as_ref().map_or(0.0, Bounce::height)
    }

    /// What to run for a launch click: the pin's shortcut, else its exe, else (running,
    /// unpinned apps) the Store app ID or the exe of its windows.
    fn launch_target(&self) -> Option<(String, String)> {
        if let Some(pin) = &self.pin {
            if let Some(shortcut) = pin.shortcut_path().filter(|p| p.exists()) {
                return Some((shortcut.to_string_lossy().into_owned(), String::new()));
            }
            if !pin.exe.is_empty() {
                return Some((pin.exe.clone(), pin.args.clone()));
            }
        }
        if !self.app_id.is_empty() && !is_path_id(&self.app_id) {
            // Starts an app by its AppUserModelID, Store apps included.
            return Some((format!(r"shell:AppsFolder\{}", self.app_id), String::new()));
        }
        (!self.exe_path.is_empty()).then(|| (self.exe_path.clone(), String::new()))
    }
}

/// Where an icon is drawn right now (bar coordinates, logical px): magnified size and the
/// left edge after neighbours made room.
#[derive(Clone, Copy, Debug)]
struct Place {
    left: f32,
    size: f32,
    /// Launch bounce: how far the icon is lifted off its resting spot.
    lift: f32,
    /// Pop-in scale of the icon itself (the slot is `size` wide regardless).
    pop: f32,
}

impl Place {
    /// Icons grow upwards: the bottom edge stays where the unmagnified icon's is (unless
    /// it's bouncing).
    fn bottom(&self) -> f32 {
        ICON_TOP + ICON - self.lift
    }

    /// The icon as drawn: `size × pop`, centred on its slot, standing on `bottom`.
    fn drawn(&self) -> (f32, f32, f32, f32) {
        let w = self.size * self.pop;
        let left = self.left + (self.size - w) / 2.0;
        (left, self.bottom() - w, left + w, self.bottom())
    }

    #[cfg(test)] // only the tests need it on its own
    fn top(&self) -> f32 {
        self.drawn().1
    }
}

/// Launch bounce: the clicked icon hops until the app answers — a new window appears, or (for
/// an app that just reuses its open window) it takes focus. Theme-neutral motion: plain
/// parabolic hops, like a ball thrown up again and again. Gives up after `BOUNCE_TIMEOUT`.
struct Bounce {
    /// Seconds since the click.
    t: f32,
    /// Stop at the end of the current hop (never freeze mid-air).
    done: bool,
    /// The app's window count when clicked: one more = it launched.
    windows_at_start: usize,
    /// Whether the app had focus when clicked (if not, gaining it also counts).
    focused_at_start: bool,
}

impl Bounce {
    /// Lift above the resting position: 0 on the ground, `BOUNCE_HEIGHT` at the top of a hop.
    fn height(&self) -> f32 {
        let u = (self.t / BOUNCE_PERIOD).fract();
        // 4u(1−u) is a parabola: 0 at u = 0 and 1, peak 1 at u = ½ — the path of a ball.
        BOUNCE_HEIGHT * 4.0 * u * (1.0 - u)
    }

    /// Advance; returns false once the bounce has finished (landed after `done`).
    fn step(&mut self, dt: f32) -> bool {
        let hop = (self.t / BOUNCE_PERIOD).floor();
        self.t += dt;
        if self.t >= BOUNCE_TIMEOUT {
            self.done = true;
        }
        // Finished once a hop completes (we crossed into the next one) after `done`.
        !(self.done && (self.t / BOUNCE_PERIOD).floor() > hop)
    }
}

pub struct Dock {
    pins: Vec<Pin>,
    /// Bar width at rest (logical px): follows the icons' presence, so it animates with them.
    /// Updated by `place`.
    rest_width: f32,
    /// Set after the first `update`: the dock's initial state appears without animation.
    started: bool,
    groups: Vec<AppGroup>,
    /// Index of the group that has the focused window, if any.
    focused: Option<usize>,
    /// Index of the icon under the mouse, if any.
    hovered: Option<usize>,
    /// Surface size (logical px): the bar sits bottom-centre in it.
    surface: (f32, f32),
    /// Size of the icon right under the pointer (1.0 = magnification off).
    magnification: f32,
    /// Last mouse x over the dock (logical px from the window's left edge). Kept after the
    /// mouse leaves, so icons shrink back where they were rather than sliding.
    pointer: f32,
    /// How much magnification is on, 0..1: grows in when the mouse arrives, out when it leaves.
    magnify: Spring,
    /// Shown (magnified) layout, one per group; rebuilt by `place`. Kept between frames so
    /// its memory is reused (no allocation per frame).
    shown: Vec<Place>,
    /// Total extra width of the magnified icons: the bar grows by this, half on each side.
    spread: f32,
    /// The mouse is over the dock right now.
    inside: bool,
    /// Hover trail (dust puffs behind a sweeping mouse) switched on.
    trail: bool,
    puffs: Puffs,
    /// Pointer x at the previous frame, while inside: how far it moved since.
    trail_from: Option<f32>,
    /// Distance swept since the last puff.
    trail_dist: f32,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            rest_width: SIDE_PAD * 2.0 + ICON,
            started: false,
            groups: Vec::new(),
            focused: None,
            hovered: None,
            surface: (0.0, 0.0),
            magnification: 1.0,
            pointer: 0.0,
            // Critically damped (no bounce): a dock that wobbles on every hover gets tiring.
            // 0.005 of the effect ≈ 0.1 px at 1.75× — invisible.
            magnify: Spring::new(0.0, 300.0, 1.0, 0.005),
            shown: Vec::new(),
            spread: 0.0,
            inside: false,
            trail: false,
            puffs: Puffs::default(),
            trail_from: None,
            trail_dist: 0.0,
        }
    }
}

/// Does launching `pin` run the program `exe` (a lowercased full path, as in window app IDs)?
///
/// Usually that's just the pin's own exe. Apps installed with Squirrel (Discord, Slack, ...)
/// are pinned as a launcher instead: `<folder>\Update.exe --processStart Discord.exe`, which
/// starts `<folder>\app-<version>\Discord.exe` — the version folder changes with every
/// update, so match the pattern rather than a fixed path. (Found in 2.2: a running Discord
/// showed up as a second icon next to its pin.) Deliberately narrow: a looser rule such as
/// "any exe under the pin's folder" would let File Explorer's pin (C:\Windows) claim half
/// the system's programs.
fn pin_runs(pin: &Pin, exe: &str) -> bool {
    use std::path::Path;
    let pin_exe = pin.exe.to_lowercase();
    if pin_exe.is_empty() {
        return false;
    }
    if pin_exe == exe {
        return true;
    }
    let launcher = Path::new(&pin_exe);
    if launcher.file_name().is_none_or(|name| name != "update.exe") {
        return false;
    }
    let Some(target) = squirrel_target(&pin.args) else {
        return false;
    };
    // `exe` must be <launcher folder>\app-<something>\<target>.
    let exe = Path::new(exe);
    let version_dir = exe.parent();
    exe.file_name().is_some_and(|name| name == target.as_str())
        && version_dir
            .and_then(Path::file_name)
            .and_then(|d| d.to_str())
            .is_some_and(|d| d.starts_with("app-"))
        && version_dir.and_then(Path::parent) == launcher.parent()
}

/// The program named by `--processStart <name>` (or `--processStart=<name>`) in a Squirrel
/// launcher's arguments, lowercased and without quotes.
fn squirrel_target(args: &str) -> Option<String> {
    let mut words = args.split_whitespace();
    while let Some(word) = words.next() {
        let value = match word.split_once('=') {
            Some((flag, value)) if flag.eq_ignore_ascii_case("--processStart") => value,
            _ if word.eq_ignore_ascii_case("--processStart") => words.next()?,
            _ => continue,
        };
        return Some(value.trim_matches('"').to_lowercase());
    }
    None
}

/// How strongly an icon `d` px from the pointer is magnified: 1 right under it, fading to
/// exactly 0 at `MAGNIFY_REACH`. A raised cosine ("bell"): flat at the top, so the hovered
/// icon doesn't twitch with small mouse moves, and smooth at the edge, so far icons don't
/// pop when they start to grow.
fn falloff(d: f32) -> f32 {
    let t = (d.abs() / MAGNIFY_REACH).min(1.0);
    0.5 + 0.5 * (std::f32::consts::PI * t).cos()
}

impl Dock {
    pub fn set_pins(&mut self, pins: Vec<Pin>) {
        self.pins = pins;
    }

    pub fn set_magnification(&mut self, magnification: f32) {
        let (lo, hi) = MAGNIFICATION_RANGE;
        // `clamp` would panic on NaN (e.g. `nan` in the config); `max/min` just ignore it.
        self.magnification = magnification.max(lo).min(hi);
    }

    /// The drawing surface's size (logical px). Call before `tick`.
    pub fn set_surface(&mut self, size: D2D_SIZE_F) {
        self.surface = (size.width, size.height);
    }

    /// Rebuild the icon list (pins, then running apps) and note which app has focus.
    pub fn update(&mut self, tracker: &Tracker) -> Change {
        // (app, running?) per icon, to tell what kind of change happened.
        let snapshot = |groups: &[AppGroup]| -> Vec<(String, bool)> {
            groups
                .iter()
                .map(|g| (g.app_id.clone(), !g.windows.is_empty()))
                .collect()
        };
        let before = snapshot(&self.groups);
        // `mem::take` moves the groups out (leaving an empty Vec) so we can rebuild the list
        // while still reusing the old entries (and their loaded icons). Each keeps its old
        // position, so a closing app can shrink away where it was.
        let mut old: Vec<(usize, AppGroup)> = std::mem::take(&mut self.groups)
            .into_iter()
            .enumerate()
            .collect();
        let mut reuse = |app_id: &str| -> Option<AppGroup> {
            let i = old.iter().position(|(_, g)| g.app_id == app_id)?;
            let (_, mut g) = old.remove(i);
            g.windows.clear();
            g.leaving = false; // e.g. reopened while it was shrinking away: grows back
            Some(g)
        };

        for pin in &self.pins {
            let app_id = if pin.app_id.is_empty() {
                pin.exe.to_lowercase()
            } else {
                pin.app_id.clone()
            };
            let mut group =
                reuse(&app_id).unwrap_or_else(|| AppGroup::new(app_id, pin.exe.clone(), None));
            group.pin = Some(pin.clone());
            self.groups.push(group);
        }
        for win in &tracker.windows {
            if let Some(group) = self.groups.iter_mut().find(|g| g.owns(win)) {
                group.windows.push(win.hwnd);
                continue;
            }
            let mut group = reuse(&win.app_id)
                .unwrap_or_else(|| AppGroup::new(win.app_id.clone(), win.exe_path.clone(), None));
            group.pin = None;
            group.windows.push(win.hwnd);
            self.groups.push(group);
        }
        // Whatever is left in `old` belongs to apps that closed. They stay a moment to shrink
        // away (`leaving`), back at their old position; once fully shrunk, the next update
        // drops them — and their GPU icons are freed when `old` goes out of scope here. (Rust
        // frees things automatically when their owner ends — no manual cleanup.)
        for (at, mut g) in old {
            let gone = g.leaving && !g.presence.is_moving() && g.presence.value() <= 0.0;
            if gone || !self.started {
                continue;
            }
            g.leaving = true;
            g.bounce = None;
            g.pin = None;
            // Its windows are gone (only `reuse` clears them, and this one wasn't reused);
            // stale handles would keep its "running" pill showing after the icon is gone.
            g.windows.clear();
            g.last_active = None;
            self.groups.insert(at.min(self.groups.len()), g);
        }

        let focused_before = self.focused;
        self.focused = tracker.foreground.and_then(|fg| {
            let i = self.groups.iter().position(|g| g.windows.contains(&fg))?;
            self.groups[i].last_active = Some(fg);
            Some(i)
        });
        // A bouncing app has answered once it has a new window, or (apps that reuse their
        // open window, e.g. Shift+click on Discord) once it takes focus.
        let focused = self.focused;
        for (i, g) in self.groups.iter_mut().enumerate() {
            if let Some(b) = &mut g.bounce
                && (g.windows.len() > b.windows_at_start
                    || (focused == Some(i) && !b.focused_at_start))
            {
                b.done = true;
            }
        }
        self.set_targets();
        self.place(); // hit-tests before the next frame must see the new icon list

        let after = snapshot(&self.groups);
        let same_icons = after
            .iter()
            .map(|(id, _)| id)
            .eq(before.iter().map(|(id, _)| id));
        if !same_icons {
            self.hovered = None; // icons moved under the mouse; the next mouse move fixes it
            Change::Relayout
        } else if after != before || self.focused != focused_before {
            Change::Repaint
        } else {
            Change::None
        }
    }

    /// Point every animation at where things should end up now. The first time, jump there.
    fn set_targets(&mut self) {
        let animate = self.started;
        self.started = true;
        for (i, g) in self.groups.iter_mut().enumerate() {
            // New icons start at presence 0 (`AppGroup::new`), so they grow in.
            let target = if g.leaving { 0.0 } else { 1.0 };
            g.presence.set_target(target);
            g.pop.set_target(target);
            if !animate {
                g.presence.snap(target);
                g.pop.snap(target);
            }
            let running = !g.windows.is_empty();
            let focused = self.focused == Some(i);
            let pill = match (running, focused) {
                (false, _) => 0.0,
                (true, false) => PILL_RUNNING_WIDTH,
                (true, true) => PILL_FOCUSED_WIDTH,
            };
            g.pill_width.set_target(pill);
            g.pill_focus.set_target(if focused { 1.0 } else { 0.0 });
            if !animate {
                g.pill_width.snap(pill);
                g.pill_focus.snap(g.pill_focus.target());
            }
        }
    }

    /// Advance every animation by `dt` seconds. Returns true while anything is still moving
    /// (the frame loop keeps drawing until this says false).
    pub fn tick(&mut self, dt: f32) -> bool {
        // `|=` (not `||`) so every animation steps, even after one reports "moving".
        let mut moving = self.magnify.step(dt);
        for g in &mut self.groups {
            moving |= g.presence.step(dt);
            moving |= g.pop.step(dt);
            if let Some(b) = &mut g.bounce {
                if b.step(dt) {
                    moving = true;
                } else {
                    g.bounce = None; // landed
                }
            }
            moving |= g.pill_width.step(dt);
            moving |= g.pill_focus.step(dt);
            moving |= g.hover.step(dt);
        }
        self.place();
        // Note: the pointer moving isn't an "animation" — each mouse move asks for one frame
        // itself (main.rs), so a still mouse over the dock costs nothing.
        moving |= self.puffs.step(dt);
        moving |= self.kick_up_puffs(dt);
        moving
    }

    /// Hover trail: if the pointer swept fast enough since the last frame, drop puffs along
    /// the way, one per `TRAIL_STEP` px, just behind it. Returns whether any were added.
    fn kick_up_puffs(&mut self, dt: f32) -> bool {
        let now = self.inside.then_some(self.pointer);
        let from = std::mem::replace(&mut self.trail_from, now);
        let (Some(from), Some(now), true) = (from, now, self.trail) else {
            self.trail_dist = 0.0;
            return false;
        };
        let moved = now - from;
        let speed = moved.abs() / dt.max(0.001); // logical px per second
        if speed < TRAIL_MIN_SPEED {
            self.trail_dist = 0.0; // slow, careful moves leave no trail
            return false;
        }
        let dir = moved.signum();
        // Faster sweep = bigger puffs.
        let size = 0.7 + 0.6 * ((speed - TRAIL_MIN_SPEED) / TRAIL_FULL_SPEED).min(1.0);
        let y = self.bar_origin().1 + TRAIL_Y;
        self.trail_dist += moved.abs();
        let mut spawned = false;
        while self.trail_dist >= TRAIL_STEP {
            self.trail_dist -= TRAIL_STEP;
            // Where the sweep crossed the step mark: `trail_dist` behind the pointer now.
            let x = now - dir * (self.trail_dist + TRAIL_BEHIND);
            self.puffs.spawn(x, y, dir, size);
            spawned = true;
        }
        spawned
    }

    /// Switch the hover trail on or off (setting, or Windows' "Animation effects" off).
    pub fn set_trail(&mut self, on: bool) {
        self.trail = on;
        if !on {
            self.puffs.clear();
        }
    }

    /// Compute the shown (magnified) layout from the rest layout and the pointer.
    fn place(&mut self) {
        // Rest layout: each icon takes `presence` of a full slot (icon + spacing), so the bar
        // width follows icons growing in and shrinking out. Empty dock: one icon's worth.
        let slots: f32 = self.groups.iter().map(AppGroup::presence).sum();
        self.rest_width =
            (SIDE_PAD * 2.0 + slots * (ICON + SPACING) - SPACING).max(SIDE_PAD * 2.0 + ICON);

        // Growth of an icon right under the pointer, e.g. 0.75 at 1.75× with the effect fully on.
        let growth = (self.magnification - 1.0) * self.magnify.value();
        let pointer = self.pointer - self.bar_origin().0; // window → bar coordinates
        self.shown.clear(); // keeps the Vec's memory
        let mut rest_left = SIDE_PAD; // where this icon sits unmagnified
        let mut extra = 0.0; // how much the icons so far have grown in total
        for g in &self.groups {
            let base = ICON * g.presence();
            let center = rest_left + base / 2.0;
            let size = base * (1.0 + growth * falloff(center - pointer));
            // Every icon to the left grew by its share: shift right by all of that.
            self.shown.push(Place {
                left: rest_left + extra,
                size,
                lift: g.lift(),
                pop: g.pop.value().max(0.0),
            });
            extra += size - base;
            rest_left += g.presence() * (ICON + SPACING);
        }
        // Then shift everything back by half the total, so the dock grows equally on both
        // sides and stays centred. With the pointer mid-dock, the icons left and right of it
        // grew by the same amount, so the one under the pointer ends up exactly where it was.
        for p in &mut self.shown {
            p.left -= extra / 2.0;
        }
        self.spread = extra;
    }

    /// Top-left corner of the bar inside the surface (logical px): bottom-centre.
    fn bar_origin(&self) -> (f32, f32) {
        let (w, h) = self.surface;
        (((w - self.rest_width) / 2.0).round(), h - BAR_HEIGHT)
    }

    /// Which icon is at `x` (logical pixels from the window's left edge), as currently shown
    /// (magnified)? Each icon owns the space halfway to its neighbours, so there are no dead
    /// gaps between icons. Icons on their way out can't be clicked.
    pub fn hit_test(&self, x: f32) -> Option<usize> {
        let x = x - self.bar_origin().0;
        self.shown.iter().zip(&self.groups).position(|(p, g)| {
            !g.leaving && x >= p.left - SPACING / 2.0 && x < p.left + p.size + SPACING / 2.0
        })
    }

    /// The part of the window that takes the mouse (logical px). Everything else is
    /// click-through — and, because the window region also clips drawing, invisible (main.rs
    /// turns this into the window region).
    ///
    /// At rest that's just the bar. While magnifying, it's the biggest the magnified dock can
    /// get (see `max_growth`): fixed while the mouse moves, so the region changes twice per
    /// hover (in, and out once the shrink finishes) instead of every frame — setting a
    /// region costs ~1.3 ms, too much at 60 frames a second. While hovering, the thin band
    /// above the bar belongs to the dock, so drifting above a shorter icon doesn't drop out.
    ///
    /// A launch bounce lifts icons too, so while one bounces the rect also reaches that high
    /// (again changing only when the bounce starts and ends).
    pub fn hot_rect(&self) -> D2D_RECT_F {
        let (ox, oy) = self.bar_origin();
        let magnifying = self.magnify.value() > 0.0 || self.magnify.target() > 0.0;
        let (spread, scale) = if magnifying {
            (self.max_spread(), self.magnification)
        } else {
            (0.0, 1.0)
        };
        let lift = if self.groups.iter().any(|g| g.bounce.is_some()) {
            BOUNCE_HEIGHT
        } else {
            0.0
        };
        // An icon popping in overshoots its size for a moment.
        let pop = self
            .groups
            .iter()
            .map(|g| g.pop.value())
            .fold(1.0, f32::max);
        // Tallest icon top above the bar's top edge (icons grow up from their bottom).
        let rise = (ICON * scale * pop + lift - (ICON_TOP + ICON)).max(0.0);
        D2D_RECT_F {
            left: ox - spread / 2.0,
            top: oy - rise,
            right: ox + self.rest_width + spread / 2.0,
            bottom: oy + BAR_HEIGHT,
        }
    }

    /// The most extra width the magnified dock can need.
    ///
    /// Each icon grows by `ICON × (magnification − 1) × falloff`, and the falloffs of all
    /// icons add up to at most `MAGNIFY_REACH / slot` (= 2.5). That's exact, not a guess:
    /// the bell is a raised cosine 5 slots wide, and 5 evenly spaced samples of a full cosine
    /// period sum to 0 — so mid-dock the total is the same wherever the pointer is; near the
    /// ends some samples fall outside the dock and it's less. (A unit test checks this.)
    /// Icons that are only partly present grow less, so they stay inside it too.
    fn max_spread(&self) -> f32 {
        ICON * (self.magnification - 1.0) * MAGNIFY_REACH / (ICON + SPACING)
    }

    /// The mouse moved over the dock (`x` = logical px from the window's left edge) or left
    /// it (`None`). Returns true if that needs a redraw.
    pub fn set_pointer(&mut self, x: Option<f32>) -> bool {
        let magnifying = self.magnification > 1.0;
        let mut changed = false;
        self.inside = x.is_some();
        if let Some(x) = x {
            // Magnification and the hover trail both follow every move.
            changed |= (magnifying || self.trail) && x != self.pointer;
            self.pointer = x;
        }
        let amount = if magnifying && x.is_some() { 1.0 } else { 0.0 };
        if self.magnify.target() != amount {
            self.magnify.set_target(amount);
            changed = true;
        }
        if magnifying {
            // The growing icon is the hover feedback; the highlight (and its fade frames)
            // is only for magnification = off.
            return changed;
        }
        let hovered = x.and_then(|x| self.hit_test(x));
        // `|` (not `||`): always update the hover state, even if we already know to redraw.
        changed | self.set_hovered(hovered)
    }

    /// Set the hovered icon. Returns true if that changed (so the bar needs a repaint).
    fn set_hovered(&mut self, hovered: Option<usize>) -> bool {
        if std::mem::replace(&mut self.hovered, hovered) == hovered {
            return false;
        }
        for (i, g) in self.groups.iter_mut().enumerate() {
            g.hover
                .set_target(if hovered == Some(i) { 1.0 } else { 0.0 });
        }
        true
    }

    /// We're about to launch the app at `index` (the click returned `Action::Launch`): start
    /// its bounce. Returns true if it started (needs frames).
    pub fn launching(&mut self, index: usize) -> bool {
        let focused = self.focused == Some(index);
        let Some(g) = self.groups.get_mut(index) else {
            return false;
        };
        match &mut g.bounce {
            // Clicked again mid-bounce: keep hopping (don't restart mid-air), reset the clock.
            Some(b) => {
                b.t %= BOUNCE_PERIOD;
                b.done = false;
            }
            None => {
                g.bounce = Some(Bounce {
                    t: 0.0,
                    done: false,
                    windows_at_start: g.windows.len(),
                    focused_at_start: focused,
                })
            }
        }
        true
    }

    /// The icon at `index` was clicked. Behaves like the Windows taskbar:
    ///  - not running, or `new_instance` (Shift+click) → launch it
    ///  - app not focused          → bring back its most recently used window
    ///  - focused, one window      → minimize it
    ///  - focused, several windows → focus the next one (cycle)
    ///
    /// Only decides; the caller performs the returned action (see `winops::Action`).
    pub fn click(&self, index: usize, new_instance: bool) -> Option<Action> {
        let group = self.groups.get(index)?;
        let first = match group.windows.first() {
            Some(&first) if !new_instance => first,
            _ => {
                let (target, args) = group.launch_target()?;
                return Some(Action::Launch { target, args });
            }
        };
        if self.focused != Some(index) {
            return Some(Action::Activate(group.last_active.unwrap_or(first)));
        }
        let current = group.last_active.unwrap_or(first);
        if group.windows.len() == 1 {
            Some(Action::Minimize(current))
        } else {
            let at = group
                .windows
                .iter()
                .position(|&w| w == current)
                .unwrap_or(0);
            Some(Action::Activate(
                group.windows[(at + 1) % group.windows.len()],
            ))
        }
    }

    /// Draw the bar and its icons at the bottom centre of the surface (the space above is
    /// transparent headroom for magnified icons). Uses the layout from the last `tick`.
    pub fn paint(&mut self, dc: &ID2D1DeviceContext) -> Result<()> {
        let (ox, oy) = self.bar_origin();
        // Rect in bar coordinates → surface coordinates.
        let at = |left: f32, top: f32, right: f32, bottom: f32| D2D_RECT_F {
            left: ox + left,
            top: oy + top,
            right: ox + right,
            bottom: oy + bottom,
        };
        // The bar widens by the magnified icons' extra width, half on each side.
        let half_spread = self.spread / 2.0;
        let bar_width = self.rest_width;
        // With magnification on, the growing icon is the hover feedback; the highlight
        // rectangle is only for magnification = off.
        let highlight = self.magnification <= 1.0;
        unsafe {
            // One brush, recoloured as we go (cheap).
            let brush = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;

            let inset = 0.5; // keeps the 1px outline inside the bar, crisp
            let bar = D2D1_ROUNDED_RECT {
                rect: at(
                    inset - half_spread,
                    inset,
                    bar_width + half_spread - inset,
                    BAR_HEIGHT - inset,
                ),
                radiusX: 18.0,
                radiusY: 18.0,
            };
            brush.SetColor(&rgba(0x1E1E2A, 0.80));
            dc.FillRoundedRectangle(&bar, &brush);
            brush.SetColor(&rgba(0xFFFFFF, 0.16));
            dc.DrawRoundedRectangle(&bar, &brush, 1.0, None);

            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _dpi_y);
            let fetch_px = (ICON * ICON_FETCH_SCALE * dpi / 96.0).round() as i32;

            // Hover-trail puffs: on the bar but behind the icons (and pills), so the icons
            // stay crisp and the dust reads as kicked up behind them.
            self.puffs.paint(dc, &brush);

            // `zip` walks both lists side by side. Rust allows borrowing two different fields
            // of `self` (one mutably) at the same time.
            for (group, place) in self.groups.iter_mut().zip(&self.shown) {
                let x = place.left;
                let hover = group.hover.value();
                if hover > 0.0 && highlight {
                    brush.SetColor(&rgba(HOVER.0, HOVER.1 * hover));
                    let hover = D2D1_ROUNDED_RECT {
                        rect: at(
                            x - HOVER_PAD,
                            ICON_TOP - HOVER_PAD + 2.0,
                            x + ICON + HOVER_PAD,
                            BAR_HEIGHT - 3.0,
                        ),
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    dc.FillRoundedRectangle(&hover, &brush);
                }

                if !group.icon_tried {
                    group.icon_tried = true;
                    let shortcut = group.pin.as_ref().and_then(Pin::shortcut_path);
                    let shortcut = shortcut.as_deref().and_then(|p| p.to_str()).unwrap_or("");
                    let source = icons::Source {
                        shortcut,
                        app_id: &group.app_id,
                        exe_path: &group.exe_path,
                        window: group.windows.first().copied(),
                    };
                    group.icon = icons::load(&source, fetch_px).and_then(|px| upload(dc, &px).ok());
                }
                // Magnified icons push each other apart, so they never overlap.
                draw_icon(dc, &brush, group, &{
                    let (l, t, r, b) = place.drawn();
                    at(l, t, r, b)
                });

                // Indicator pill (width 0 = app not running). Width and colour animate between
                // "running" and "focused". It stays on the bar, centred under the icon.
                let width = group.pill_width.value();
                if width > 0.5 {
                    brush.SetColor(&mix(PILL_RUNNING, PILL_FOCUSED, group.pill_focus.value()));
                    let center_x = x + place.size / 2.0;
                    let pill = D2D1_ROUNDED_RECT {
                        rect: at(
                            center_x - width / 2.0,
                            PILL_CENTER_Y - PILL_HEIGHT / 2.0,
                            center_x + width / 2.0,
                            PILL_CENTER_Y + PILL_HEIGHT / 2.0,
                        ),
                        radiusX: PILL_HEIGHT / 2.0,
                        radiusY: PILL_HEIGHT / 2.0,
                    };
                    dc.FillRoundedRectangle(&pill, &brush);
                }
            }
        }
        Ok(())
    }
}

/// Blend two (colour, alpha) pairs: `t` = 0 gives `a`, 1 gives `b`.
fn mix(a: (u32, f32), b: (u32, f32), t: f32) -> D2D1_COLOR_F {
    let (ca, cb) = (rgba(a.0, a.1), rgba(b.0, b.1));
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    D2D1_COLOR_F {
        r: lerp(ca.r, cb.r),
        g: lerp(ca.g, cb.g),
        b: lerp(ca.b, cb.b),
        a: lerp(ca.a, cb.a),
    }
}

/// An app's icon in `rect`, or a plain rounded tile if it has none.
fn draw_icon(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    group: &AppGroup,
    rect: &D2D_RECT_F,
) {
    unsafe {
        match &group.icon {
            Some(bitmap) => dc.DrawBitmap(
                bitmap,
                Some(rect),
                1.0,
                // Made for shrinking bitmaps (icons are fetched at 2x): as smooth as
                // high-quality cubic here, at a quarter of the GPU-flush cost (measured in 2.2).
                D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR,
                None,
                None,
            ),
            None => {
                brush.SetColor(&rgba(0xFFFFFF, 0.25));
                let tile = D2D1_ROUNDED_RECT {
                    rect: *rect,
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                dc.FillRoundedRectangle(&tile, brush);
            }
        }
    }
}

/// Copy icon pixels into a GPU bitmap.
fn upload(dc: &ID2D1DeviceContext, px: &icons::Pixels) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        // 96 = "1 bitmap pixel per logical pixel"; we always draw into an explicit rect, so
        // this only matters for code that would draw it at its natural size.
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U {
                width: px.width,
                height: px.height,
            },
            Some(px.bgra.as_ptr() as *const _),
            px.width * 4,
            &props,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dock with `n` dummy icons in a 1000 px wide surface, magnification fully on with
    /// the pointer at `pointer` (window x), so the layout is what you'd see mid-hover.
    fn magnified_dock(n: usize, pointer: f32) -> Dock {
        let mut dock = Dock::default();
        for i in 0..n {
            dock.groups
                .push(AppGroup::new(format!("app{i}"), String::new(), None));
        }
        dock.set_targets(); // first call: everything snaps into its rest slot
        dock.set_magnification(1.75);
        dock.set_surface(D2D_SIZE_F {
            width: 1000.0,
            height: 104.0,
        });
        dock.pointer = pointer;
        dock.magnify.snap(1.0);
        dock.place();
        dock
    }

    /// Window x of icon `i`'s centre, at rest.
    fn rest_center(dock: &Dock, i: usize) -> f32 {
        dock.bar_origin().0 + SIDE_PAD + i as f32 * (ICON + SPACING) + ICON / 2.0
    }

    #[test]
    fn falloff_is_one_under_the_pointer_and_zero_at_reach() {
        assert_eq!(falloff(0.0), 1.0);
        assert!(falloff(MAGNIFY_REACH).abs() < 1e-6);
        assert_eq!(falloff(MAGNIFY_REACH * 2.0), falloff(MAGNIFY_REACH));
        assert_eq!(falloff(-30.0), falloff(30.0));
    }

    #[test]
    fn icon_under_pointer_stays_put_mid_dock() {
        let probe = magnified_dock(9, 0.0);
        let x = rest_center(&probe, 4); // middle icon
        let dock = magnified_dock(9, x);
        let shown = dock.shown[4];
        assert!((shown.size - ICON * 1.75).abs() < 0.01);
        let shown_center = dock.bar_origin().0 + shown.left + shown.size / 2.0;
        assert!(
            (shown_center - x).abs() < 0.01,
            "moved to {shown_center}, was {x}"
        );
        assert_eq!(dock.hit_test(x), Some(4));
    }

    #[test]
    fn neighbours_spread_without_overlapping() {
        let probe = magnified_dock(9, 0.0);
        // Between two icons, and off-centre, to break any symmetry.
        let dock = magnified_dock(9, rest_center(&probe, 3) + 17.0);
        for pair in dock.shown.windows(2) {
            let gap = pair[1].left - (pair[0].left + pair[0].size);
            assert!((gap - SPACING).abs() < 0.01, "gap {gap}");
        }
        // The bar grew by exactly the icons' extra width.
        let grown: f32 = dock.shown.iter().map(|p| p.size - ICON).sum();
        assert!((grown - dock.spread).abs() < 0.01);
    }

    #[test]
    fn magnified_dock_stays_inside_the_hot_rect() {
        // The window region is fixed while magnifying and also clips drawing: if any icon
        // (or the widened bar) ever poked outside it, it would be cut off on screen.
        for n in [1, 2, 4, 9] {
            for magnification in [1.3, 1.75, 2.5] {
                let mut dock = magnified_dock(n, 0.0);
                dock.set_magnification(magnification);
                let hot = dock.hot_rect();
                let (ox, oy) = dock.bar_origin();
                let (from, to) = (ox - 100.0, ox + dock.rest_width + 100.0);
                let mut x = from;
                while x < to {
                    dock.pointer = x;
                    dock.place();
                    let eps = 0.01;
                    assert!(ox - dock.spread / 2.0 >= hot.left - eps, "bar, n={n} x={x}");
                    assert!(ox + dock.rest_width + dock.spread / 2.0 <= hot.right + eps);
                    for p in &dock.shown {
                        assert!(ox + p.left >= hot.left - eps, "icon, n={n} x={x}");
                        assert!(ox + p.left + p.size <= hot.right + eps);
                        assert!(oy + p.top() >= hot.top - eps);
                    }
                    x += 0.5;
                }
            }
        }
    }

    #[test]
    fn off_means_rest_layout() {
        let mut dock = magnified_dock(5, 500.0);
        dock.magnify.snap(0.0);
        dock.place();
        for (i, p) in dock.shown.iter().enumerate() {
            assert_eq!(p.size, ICON);
            assert_eq!(p.left, SIDE_PAD + i as f32 * (ICON + SPACING));
        }
        assert_eq!(dock.spread, 0.0);
    }

    #[test]
    fn fast_sweeps_leave_puffs_slow_ones_dont() {
        let frame = 1.0 / 60.0;
        let mut dock = magnified_dock(5, 400.0);
        dock.set_trail(true);
        dock.set_pointer(Some(400.0));
        dock.tick(frame); // first frame inside: nothing to compare with yet
        // Slow: 2 px per frame = 120 px/s.
        for i in 1..=30 {
            dock.set_pointer(Some(400.0 + 2.0 * i as f32));
            assert!(!dock.kick_up_puffs(frame), "slow move spawned a puff");
        }
        // Fast: 15 px per frame = 900 px/s → a puff every frame.
        let mut spawned = 0;
        for i in 1..=10 {
            dock.set_pointer(Some(460.0 + 15.0 * i as f32));
            spawned += dock.kick_up_puffs(frame) as i32;
        }
        assert!(spawned >= 9, "{spawned} puffs");
        // Leaving and re-entering elsewhere must not count as one huge sweep.
        dock.set_pointer(None);
        dock.kick_up_puffs(frame);
        dock.set_pointer(Some(100.0));
        assert!(!dock.kick_up_puffs(frame));
    }

    /// A fake window list: one window per app name (handle = position + 1).
    fn tracker(apps: &[&str]) -> Tracker {
        Tracker {
            windows: apps
                .iter()
                .enumerate()
                .map(|(i, app)| AppWindow {
                    hwnd: HWND((i + 1) as *mut _),
                    exe_path: format!(r"c:\{app}.exe"),
                    app_id: format!(r"c:\{app}.exe"),
                    title: app.to_string(),
                })
                .collect(),
            foreground: None,
        }
    }

    /// Run the animations until everything is at rest (at most 5 s of frames).
    fn settle(dock: &mut Dock) {
        for _ in 0..300 {
            if !dock.tick(1.0 / 60.0) {
                return;
            }
        }
        panic!("animations never settled");
    }

    fn ids(dock: &Dock) -> Vec<&str> {
        dock.groups.iter().map(|g| g.app_id.as_str()).collect()
    }

    #[test]
    fn closed_apps_shrink_away_in_place_then_go() {
        let mut dock = Dock::default();
        dock.update(&tracker(&["a", "b", "c"]));
        settle(&mut dock);
        let c_before = dock.shown[2].left;

        dock.update(&tracker(&["a", "c"])); // b closed
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe", r"c:\c.exe"]);
        assert!(dock.groups[1].leaving);
        assert_eq!(
            dock.hit_test(dock.bar_origin().0 + dock.shown[1].left + 1.0),
            None
        );
        dock.tick(0.1);
        assert!(dock.groups[1].presence() < 1.0, "shrinking");
        assert!(dock.shown[2].left < c_before, "c slides into the gap");
        settle(&mut dock);
        assert_eq!(dock.groups[1].presence(), 0.0);
        assert_eq!(
            dock.groups[1].pill_width.value(),
            0.0,
            "no pill left behind"
        );

        dock.update(&tracker(&["a", "c"])); // next update drops it
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\c.exe"]);
    }

    #[test]
    fn new_apps_grow_in_and_reopened_ones_grow_back() {
        let mut dock = Dock::default();
        dock.update(&tracker(&["a", "b"]));
        assert_eq!(
            dock.groups[1].presence(),
            1.0,
            "first update: no intro animation"
        );
        settle(&mut dock);

        dock.update(&tracker(&["a", "b", "c"]));
        assert_eq!(dock.groups[2].presence(), 0.0, "starts invisible");
        let width_before = dock.rest_width;
        settle(&mut dock);
        assert_eq!(dock.groups[2].presence(), 1.0);
        assert!(dock.rest_width > width_before);

        dock.update(&tracker(&["a", "c"])); // b closes...
        dock.tick(0.05);
        dock.update(&tracker(&["a", "b", "c"])); // ...and reopens mid-shrink
        assert!(!dock.groups.iter().any(|g| g.leaving));
        settle(&mut dock);
        assert_eq!(dock.groups[1].presence(), 1.0);
    }

    #[test]
    fn new_icons_pop_in_visibly() {
        let mut dock = Dock::default();
        dock.update(&tracker(&["a"]));
        dock.update(&tracker(&["a", "b"]));
        let (mut peak, mut frames_to_full): (f32, Option<i32>) = (0.0, None);
        for frame in 1..=60 {
            dock.tick(1.0 / 60.0);
            let pop = dock.shown[1].pop;
            peak = peak.max(pop);
            if frames_to_full.is_none() && pop >= 1.0 {
                frames_to_full = Some(frame);
            }
        }
        // Long enough to see (the first version was done in ~0.25 s, unnoticed)...
        assert!(frames_to_full.unwrap() >= 10, "{frames_to_full:?}");
        // ...with a visible overshoot, and settled after a second.
        assert!(peak > 1.1 && peak < 1.25, "peak {peak}");
        settle(&mut dock);
        assert_eq!(dock.shown[1].pop, 1.0);
    }

    #[test]
    fn launch_bounce_hops_until_the_window_appears() {
        let mut dock = Dock::default();
        dock.update(&tracker(&["a"]));
        assert!(dock.launching(0));
        let mut highest: f32 = 0.0;
        for _ in 0..60 {
            dock.tick(1.0 / 60.0); // one second: still waiting for the app
            highest = highest.max(dock.shown[0].lift);
        }
        assert!(dock.groups[0].bounce.is_some());
        assert!(highest > BOUNCE_HEIGHT * 0.95 && highest <= BOUNCE_HEIGHT);
        // The bounce reaches above the bar, so the hot rect must too.
        assert!(dock.hot_rect().top < dock.bar_origin().1);

        dock.update(&tracker(&["a", "a2"])); // unrelated app: still bouncing
        assert!(!dock.groups[0].bounce.as_ref().unwrap().done);
        let mut t = tracker(&["a", "a"]); // a second "a" window: launched
        t.windows[1].hwnd = HWND(9 as *mut _);
        dock.update(&t);
        // Finishes the current hop (lands), then stops — within one hop.
        let mut frames = 0;
        while dock.groups[0].bounce.is_some() {
            dock.tick(1.0 / 60.0);
            frames += 1;
            assert!(frames <= (BOUNCE_PERIOD * 60.0) as i32 + 1, "didn't land");
        }
        assert!(dock.groups[0].lift() == 0.0);
    }

    #[test]
    fn growing_and_bouncing_icons_stay_inside_the_hot_rect() {
        for presence in [0.15, 0.5, 0.85] {
            let mut dock = magnified_dock(7, 0.0);
            for i in [2, 3, 5] {
                dock.groups[i].presence.snap(presence);
            }
            dock.launching(4);
            let (ox, oy) = dock.bar_origin();
            let mut x = ox - 100.0;
            while x < ox + 500.0 {
                dock.pointer = x;
                dock.tick(1.0 / 60.0); // advances the bounce, re-places
                let hot = dock.hot_rect();
                let (ox, oy2) = dock.bar_origin();
                assert_eq!(oy, oy2);
                let eps = 0.01;
                for p in &dock.shown {
                    assert!(ox + p.left >= hot.left - eps, "p={presence} x={x}");
                    assert!(
                        ox + p.left + p.size <= hot.right + eps,
                        "p={presence} x={x}"
                    );
                    assert!(oy + p.top() >= hot.top - eps, "p={presence} x={x}");
                }
                x += 0.5;
            }
        }
    }

    #[test]
    fn bounce_gives_up_after_the_timeout() {
        let mut b = Bounce {
            t: 0.0,
            done: false,
            windows_at_start: 0,
            focused_at_start: false,
        };
        let mut frames = 0;
        while b.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 60 * 10);
        }
        assert!(b.t >= BOUNCE_TIMEOUT && b.t < BOUNCE_TIMEOUT + BOUNCE_PERIOD + 0.02);
    }

    #[test]
    fn squirrel_pins_match_their_versioned_app() {
        let discord = Pin {
            name: "Discord".into(),
            exe: r"C:\Users\u\AppData\Local\Discord\Update.exe".into(),
            args: "--processStart Discord.exe".into(),
            ..Default::default()
        };
        let local = r"c:\users\u\appdata\local";
        assert!(pin_runs(
            &discord,
            &format!(r"{local}\discord\app-1.0.9270\discord.exe")
        ));
        assert!(pin_runs(&discord, &format!(r"{local}\discord\update.exe")));
        // Not: another program, another app's folder, or outside a version folder.
        assert!(!pin_runs(
            &discord,
            &format!(r"{local}\discord\app-1.0.9270\other.exe")
        ));
        assert!(!pin_runs(
            &discord,
            &format!(r"{local}\slack\app-4.0\discord.exe")
        ));
        assert!(!pin_runs(
            &discord,
            &format!(r"{local}\discord\discord.exe")
        ));
        assert_eq!(
            squirrel_target(r#"--processStart "Slack.exe""#).as_deref(),
            Some("slack.exe")
        );
        assert_eq!(
            squirrel_target("--processStart=Teams.exe").as_deref(),
            Some("teams.exe")
        );
        assert_eq!(squirrel_target("--other x"), None);
        // An ordinary pin still matches only its own exe.
        let explorer = Pin {
            exe: r"C:\WINDOWS\explorer.exe".into(),
            ..Default::default()
        };
        assert!(pin_runs(&explorer, r"c:\windows\explorer.exe"));
        assert!(!pin_runs(&explorer, r"c:\windows\system32\notepad.exe"));
    }

    #[test]
    fn magnification_setting_is_clamped() {
        let mut dock = Dock::default();
        dock.set_magnification(9.0);
        assert_eq!(dock.magnification, 2.5);
        dock.set_magnification(f32::NAN);
        assert_eq!(dock.magnification, 1.0);
    }
}
