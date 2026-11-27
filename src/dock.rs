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
//!
//! Dragging (2.5): press on an icon and move — the icon lifts into its own little window
//! (ghost.rs) and follows the mouse, while a gap opens in the dock where it would land. Drop
//! it in the pins to reorder (a running, unpinned app dropped there gets pinned); drag a pin
//! a bar's height above the dock and it turns see-through — let go to unpin it, in a puff of
//! dust. Main.rs saves the new pin list. Whenever icons change places in the list, they
//! *slide* to their new spots (`AppGroup::shift`, see `rebuild`) instead of jumping.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::anim::{Spring, Tween, ease_out_cubic};
use crate::config::{Item, Pin, Section};
use crate::fx::{self, Puffs};
use crate::ghost;
use crate::icons::{self, Pixels};
use crate::render::rgba;
use crate::tracker::{AppWindow, Tracker, is_path_id};
use crate::winops::Action;

// Sizes in logical pixels.
/// Height of the bar itself — same as Windows 11's own taskbar (was 56 until 2.2; the user
/// found icons too big once magnified).
pub const BAR_HEIGHT: f32 = 48.0;
/// Corner radius of the bar and the status island (logical px).
pub const BAR_RADIUS: f32 = 18.0;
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
/// Between sections (4.1): this much extra room, with a thin line in the middle of the gap
/// (so the line has a full icon spacing on each side), `DIVIDER_HEIGHT` tall.
const DIVIDER: f32 = SPACING;
const DIVIDER_HEIGHT: f32 = 22.0;
/// Load icons this much larger than drawn, so magnified icons stay sharp (up to 2×).
const ICON_FETCH_SCALE: f32 = 2.0;
/// Magnification reaches this far from the pointer (logical px, to an icon's rest centre):
/// 2.5 slots = the icon under the pointer plus about two neighbours on each side.
const MAGNIFY_REACH: f32 = 2.5 * (ICON + SPACING);
/// One icon slot: the icon plus the spacing after it.
const SLOT: f32 = ICON + SPACING;
/// The Search pill (3.1), after Start: like the search box on Windows' own taskbar. A fixed
/// size — only icons magnify.
const SEARCH_W: f32 = 108.0;
const SEARCH_H: f32 = 28.0;
/// Where the first app icon sits at rest (bar coordinates): after the side padding, the
/// Start button's slot and the Search pill.
const FIRST_APP_LEFT: f32 = SIDE_PAD + SLOT + SEARCH_W + SPACING;
/// Allowed `magnification` setting range. The headroom would fit (34 + 32) / 24 = 2.75×.
const MAGNIFICATION_RANGE: (f32, f32) = (1.0, 2.5);

/// Launch bounce (2.4): hop height (logical px), seconds per hop, and when to give up (an app
/// that never shows a window, or a launch that failed).
const BOUNCE_HEIGHT: f32 = 12.0;
const BOUNCE_PERIOD: f32 = 0.55;
const BOUNCE_TIMEOUT: f32 = 6.0;

/// Dragging (2.5): a pin dragged this far above the bar's top edge (logical px — one bar
/// height, well clear of the headroom) is "off the dock": let go to unpin it.
const DETACH: f32 = 48.0;
/// The dragged icon while it's off the dock: see-through, "about to go".
const DETACHED_OPACITY: f32 = 0.45;

// Colours (theme engine comes in 6.1).
const PILL_RUNNING: (u32, f32) = (0xFFFFFF, 0.45);
pub const PILL_FOCUSED: (u32, f32) = (0x8AB4FF, 1.0);
const HOVER: (u32, f32) = (0xFFFFFF, 0.10);
const DIVIDER_LINE: (u32, f32) = (0xFFFFFF, 0.30);

/// Attention (3.10): an app flashed its window (`FlashWindowEx` — a new chat message, a
/// finished download). Its icon gets an amber glow behind it that pulses `ALERT_PULSES` times,
/// then stays softly lit — no more frames — until that window gets the focus. The pill turns
/// amber too. Theme-neutral for now; the anime theme adds an emote mark in 6.7.
const ALERT_GLOW: u32 = 0xFFA31A;
const ALERT_PILL: (u32, f32) = (0xFFB02E, 1.0);
/// Glow opacity: resting level once the pulses are over, and the peak of each pulse.
const ALERT_STEADY: f32 = 0.28;
const ALERT_PEAK: f32 = 0.70;
const ALERT_PULSES: f32 = 3.0;
/// Seconds per pulse (about the pace of Windows' own caption flashing, ~0.53 s per blink).
const ALERT_PULSE_PERIOD: f32 = 0.5;
const ALERT_FADE: f32 = 0.15;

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
    /// Which section (4.1) it's in: an index into `Dock::sections`. Groups are kept in
    /// section order, so each section's icons sit side by side.
    section: usize,
    /// The app's windows, in first-seen order (the click-cycle order).
    windows: Vec<HWND>,
    /// The app's window that was focused most recently: a click brings this one back.
    last_active: Option<HWND>,
    icon: Option<ID2D1Bitmap1>,
    /// The icon's pixels, kept on the CPU too (~15 KB): the drag window makes its own copy
    /// from them (GPU bitmaps can't be shared with it).
    pixels: Option<Pixels>,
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
    /// Left edge at rest (bar coordinates, logical px), from the presences before it. Set by
    /// `place`.
    rest_left: f32,
    /// Sideways offset from the rest spot (logical px), springing back to 0: how an icon
    /// *slides* to a new place in the list instead of jumping (see `rebuild`).
    shift: Spring,
    /// Indicator pill width; 0 = no pill (app not running).
    pill_width: Spring,
    /// Pill colour blend: 0 = "running" colour, 1 = "focused" colour.
    pill_focus: Spring,
    /// Hover highlight opacity, 0..1.
    hover: Tween,
    /// Attention (3.10): 1 while one of its windows wants attention. Fades the glow and the
    /// amber pill in and out.
    alert: Tween,
    /// Seconds into the attention pulses; `None` = not pulsing (steady glow, or none).
    pulse: Option<f32>,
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
            section: 0,
            windows: Vec::new(),
            last_active: None,
            icon: None,
            pixels: None,
            icon_tried: false,
            leaving: false,
            bounce: None,
            rest_left: 0.0,
            // Critically damped like `presence`, a bit quicker: a reorder settles in ~0.35 s.
            shift: Spring::new(0.0, 200.0, 1.0, PX),
            // Critically damped: the gap opens/closes smoothly in ~0.45 s, neighbours don't
            // wobble. 0.005 of a slot ≈ 0.2 px. (2.4's first version used one quicker spring
            // for both — the user didn't notice any animation.)
            presence: Spring::new(0.0, 120.0, 1.0, 0.005),
            // Bouncy: overshoots ~15% before settling, a visible "pop".
            pop: Spring::new(0.0, 170.0, 0.5, 0.005),
            pill_width: Spring::snappy(0.0, PX),
            pill_focus: Spring::snappy(0.0, 0.01),
            hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
            alert: Tween::new(0.0, ALERT_FADE, ease_out_cubic),
            pulse: None,
        }
    }

    /// Glow opacity right now (0 = no glow): pulsing, then steady, scaled by the fade.
    fn glow(&self) -> f32 {
        let level = match self.pulse {
            // sin² rises 0 → 1 → 0 once per period: each pulse starts and ends at the
            // steady level, so the hand-over to the steady glow is seamless.
            Some(t) => {
                let s = (std::f32::consts::PI * t / ALERT_PULSE_PERIOD).sin();
                ALERT_STEADY + (ALERT_PEAK - ALERT_STEADY) * s * s
            }
            None => ALERT_STEADY,
        };
        level * self.alert.value()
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

    /// What to run for a launch click: the pin's shortcut, else its app ID, else its exe,
    /// else (running, unpinned apps) the app ID or the exe of its windows.
    ///
    /// App ID before exe: a pin made by dragging a running app in (2.5) has no shortcut, and
    /// for Store apps the window's exe is just their host (ApplicationFrameHost.exe).
    fn launch_target(&self) -> Option<(String, String)> {
        if let Some(pin) = &self.pin {
            if let Some(shortcut) = pin.shortcut_path().filter(|p| p.exists()) {
                return Some((shortcut.to_string_lossy().into_owned(), String::new()));
            }
            if !pin.app_id.is_empty() && !is_path_id(&pin.app_id) {
                return Some((format!(r"shell:AppsFolder\{}", pin.app_id), String::new()));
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

/// What a right-click menu shows for one icon (see `Dock::menu_facts`).
pub struct MenuFacts {
    pub app_id: String,
    /// Its open windows (empty = not running).
    pub windows: Vec<HWND>,
    pub pinned: bool,
    /// There's something to launch ("Open" / "New window").
    pub can_launch: bool,
    /// Top centre of the icon as drawn (window coordinates, logical px): the menu opens
    /// above it.
    pub anchor: (f32, f32),
}

/// What a hover preview (3.8) shows for one icon. Positions in window coordinates, logical px.
pub struct PreviewFacts {
    /// For the name label of an app that isn't running.
    pub name: String,
    /// Open windows with their titles, in click-cycle order.
    pub windows: Vec<(HWND, String)>,
    pub pixels: Option<Pixels>,
    /// The icon's centre x, and where the popup's bottom edge goes (just above the icon at its
    /// most magnified).
    pub x: f32,
    pub bottom: f32,
}

/// Where a dragged icon would go if dropped now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    /// Into a section's pins, at this position (counting that section's other pins).
    Pin { section: usize, at: usize },
    /// An unpinned app's own place among the running apps: no change.
    Home,
    /// Off the dock (pins only): unpin.
    Off,
}

/// A drag in progress: the mouse button is held on a lifted icon.
struct Drag {
    /// The dragged app (its group's `app_id`).
    app_id: String,
    was_pinned: bool,
    /// The pointer (window coordinates, logical px — may be far outside the window).
    x: f32,
    y: f32,
    /// Where the icon was grabbed: pointer minus the icon's centre. Keeps the icon under the
    /// mouse the way it was picked up.
    grab: (f32, f32),
    slot: Slot,
    /// Where it started (a cancelled drag goes back there).
    origin: Slot,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// Following the mouse.
    Drag,
    /// Dropped in the dock: flying into its slot.
    Land,
    /// Dropped off the dock: vanishing in a puff of dust.
    Poof,
}

/// The lifted icon as the drag window shows it (window coordinates, logical px).
struct DragIcon {
    app_id: String,
    phase: Phase,
    /// Centre and size. Set straight from the mouse while dragging, sprung while landing.
    x: Spring,
    y: Spring,
    size: Spring,
    opacity: Spring,
    /// Poof: the icon shrinks from 1 to nothing inside the dust.
    vanish: Spring,
}

pub struct Dock {
    /// The sections (4.1) and the pins in them, as saved in the config.
    sections: Vec<Section>,
    /// Dividers between sections, from `place`: (index of the first icon after it, how much
    /// of it is there 0..1). Kept between frames so its memory is reused.
    dividers: Vec<(usize, f32)>,
    /// The last window list and focus from the tracker: `rebuild` re-derives the icons from
    /// them whenever pins change or a drag moves an icon, not only on window events.
    windows: Vec<AppWindow>,
    foreground: Option<HWND>,
    drag: Option<Drag>,
    /// The lifted icon: while dragging, then until it has landed or poofed.
    drag_icon: Option<DragIcon>,
    /// The unpin poof's dust (window coordinates). Separate from the hover trail's pool,
    /// which is clipped to the dock window — this one is drawn by the drag window.
    poof: Puffs,
    /// The Start button (3.1): always the first slot, magnifies like an icon. Where it's
    /// drawn (set by `place`), whether Windows' Start menu is open (accent pill under it),
    /// and its hover highlight (magnification off).
    start: Place,
    start_open: bool,
    start_pill: Spring,
    start_hover: Tween,
    /// The sparkle shape, made once on first paint (Direct2D geometry, unit size).
    sparkle: Option<ID2D1PathGeometry>,
    /// The Search pill: left edge as drawn (bar coordinates; slides as Start magnifies),
    /// hover highlight, and the font for its label (made on first paint).
    search_left: f32,
    search_hover: Tween,
    search_font: Option<IDWriteTextFormat>,
    /// Bar width at rest (logical px): follows the icons' presence, so it animates with them.
    /// Updated by `place`.
    rest_width: f32,
    /// Set after the first `update`: the dock's initial state appears without animation.
    started: bool,
    groups: Vec<AppGroup>,
    /// Index of the group that has the focused window, if any.
    focused: Option<usize>,
    /// Windows that flashed for attention (3.10), oldest first, until they get the focus or
    /// stop flashing.
    attention: Vec<HWND>,
    /// Of those, the ones whose flash may have stopped (see `flash_maybe_off`), waiting for
    /// `settle_flash_off`.
    flash_off: Vec<HWND>,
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
    /// Turns the pointer's sweeps into puffs.
    sweep: fx::Sweep,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            sections: vec![Section::apps(Vec::new())],
            dividers: Vec::new(),
            windows: Vec::new(),
            foreground: None,
            drag: None,
            drag_icon: None,
            poof: Puffs::default(),
            start: Place {
                left: SIDE_PAD,
                size: ICON,
                lift: 0.0,
                pop: 1.0,
            },
            start_open: false,
            start_pill: Spring::snappy(0.0, PX),
            start_hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
            sparkle: None,
            search_left: SIDE_PAD + SLOT,
            search_hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
            search_font: None,
            rest_width: SIDE_PAD * 2.0 + ICON,
            started: false,
            groups: Vec::new(),
            focused: None,
            attention: Vec::new(),
            flash_off: Vec::new(),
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
            sweep: fx::Sweep::default(),
        }
    }
}

/// A pin's identity in the dock: its AppUserModelID, or for apps without one its exe
/// (lowercased, like the app IDs of windows that have none).
fn pin_id(pin: &Pin) -> String {
    if pin.app_id.is_empty() {
        pin.exe.to_lowercase()
    } else {
        pin.app_id.clone()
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
    /// The sections and their pins (from the config). There's always at least one.
    pub fn set_sections(&mut self, sections: Vec<Section>) {
        self.sections = sections;
        if self.sections.is_empty() {
            self.sections.push(Section::apps(Vec::new()));
        }
    }

    /// The section that gets unpinned open apps: the one marked `running`, else the first.
    fn running_section(&self) -> usize {
        self.sections.iter().position(|s| s.running).unwrap_or(0)
    }

    /// Every pin, in dock order. (Only `pin_from_running` needs it, outside tests.)
    #[cfg(not(test))]
    fn all_pins(&self) -> Vec<Pin> {
        self.sections
            .iter()
            .flat_map(Section::pins)
            .cloned()
            .collect()
    }

    /// Re-derive each section's pins from the icons' order (after a drag or a pin).
    fn sections_from_groups(&mut self) {
        for (s, section) in self.sections.iter_mut().enumerate() {
            section.items = self
                .groups
                .iter()
                .filter(|g| g.section == s && !g.leaving)
                .filter_map(|g| g.pin.clone().map(Item::App))
                .collect();
        }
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

    /// Take the tracker's latest window list and focus, and rebuild the icons from them.
    pub fn update(&mut self, tracker: &Tracker) -> Change {
        // `clone_from` reuses our Vec's memory instead of allocating a new one.
        self.windows.clone_from(&tracker.windows);
        self.foreground = tracker.foreground;
        let start_changed =
            std::mem::replace(&mut self.start_open, tracker.start_open) != tracker.start_open;
        self.start_pill.set_target(if tracker.start_open {
            PILL_FOCUSED_WIDTH
        } else {
            0.0
        });
        match self.rebuild() {
            Change::None if start_changed => Change::Repaint,
            change => change,
        }
    }

    /// A window flashed for attention (shell hook `HSHELL_FLASH`, 3.10). Call after the
    /// window list is up to date. Returns true if the dock needs frames.
    ///
    /// Windows sends this on every blink ("on"), and `HSHELL_REDRAW` in between ("off"; spike
    /// in 3.10): a counted flash ends on "on" and the icon stays lit. Each "on" cancels a
    /// pending "off". Only the *first* "on" pulses: apps that flash until they're looked at
    /// (Electron's `flashFrame`: Discord, Teams...) blink about once a second forever, and
    /// re-pulsing on each would keep the dock drawing all that time. Windows' own taskbar
    /// does the same — it blinks a few times, then just stays lit.
    pub fn flash(&mut self, hwnd: HWND) -> bool {
        self.flash_off.retain(|&h| h != hwnd);
        // The window in front needs no nudge (apps usually don't flash it anyway).
        if self.foreground == Some(hwnd) {
            return false;
        }
        let Some(g) = self
            .groups
            .iter_mut()
            .find(|g| !g.leaving && g.windows.contains(&hwnd))
        else {
            return false; // not one of ours (a tool window, a window we don't show)
        };
        if self.attention.contains(&hwnd) {
            return false; // still blinking: already lit (and maybe still pulsing)
        }
        if g.pulse.is_none() {
            g.pulse = Some(0.0);
        }
        self.attention.push(hwnd);
        self.set_targets();
        true
    }

    /// The shell said "redraw" (`HSHELL_REDRAW`) for `hwnd`, whose title is now `title`. Call
    /// *before* the window list is refreshed. Returns true if this may be a flash stopping —
    /// the caller then calls `settle_flash_off` a little later (a blinking window flashes
    /// "on" again within ~0.53 s, which cancels it).
    ///
    /// The same message also means "the title changed" (a chat app showing "(2) Discord"):
    /// that must not end the attention, so only a redraw with an unchanged title counts.
    pub fn flash_maybe_off(&mut self, hwnd: HWND, title: &str) -> bool {
        if !self.attention.contains(&hwnd) || self.flash_off.contains(&hwnd) {
            return false;
        }
        let same_title = self
            .windows
            .iter()
            .any(|w| w.hwnd == hwnd && w.title == title);
        if same_title {
            self.flash_off.push(hwnd);
        }
        same_title
    }

    /// Windows that went "off" and didn't flash again stopped flashing (`FLASHW_STOP`, e.g.
    /// the chat was read on the phone): drop their attention. Returns true if anything changed.
    pub fn settle_flash_off(&mut self) -> bool {
        if self.flash_off.is_empty() {
            return false;
        }
        let off = std::mem::take(&mut self.flash_off);
        self.attention.retain(|h| !off.contains(h));
        self.set_targets();
        true
    }

    /// Rebuild the icon list (pins, then running apps) and note which app has focus.
    fn rebuild(&mut self) -> Change {
        // (app, running?) per icon, to tell what kind of change happened.
        let snapshot = |groups: &[AppGroup]| -> Vec<(String, bool)> {
            groups
                .iter()
                .map(|g| (g.app_id.clone(), !g.windows.is_empty()))
                .collect()
        };
        let before = snapshot(&self.groups);
        // Where each icon sat, to slide the ones that change places (below).
        let rest_before: Vec<(String, f32)> = self
            .groups
            .iter()
            .map(|g| (g.app_id.clone(), g.rest_left))
            .collect();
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

        // Pins, section by section.
        for (s, section) in self.sections.iter().enumerate() {
            for pin in section.pins() {
                let app_id = pin_id(pin);
                let mut group =
                    reuse(&app_id).unwrap_or_else(|| AppGroup::new(app_id, pin.exe.clone(), None));
                group.pin = Some(pin.clone());
                group.section = s;
                self.groups.push(group);
            }
        }
        // Each window goes to its pin, else to a running app's icon (made on first sight).
        let home = self.running_section();
        let mut running: Vec<AppGroup> = Vec::new();
        for win in &self.windows {
            let owner = self
                .groups
                .iter_mut()
                .chain(running.iter_mut())
                .find(|g| g.owns(win));
            if let Some(group) = owner {
                group.windows.push(win.hwnd);
                continue;
            }
            let mut group = reuse(&win.app_id)
                .unwrap_or_else(|| AppGroup::new(win.app_id.clone(), win.exe_path.clone(), None));
            group.pin = None;
            group.section = home;
            group.windows.push(win.hwnd);
            running.push(group);
        }
        // Running apps go at the end of their section, before the next section's pins.
        let at = self
            .groups
            .iter()
            .position(|g| g.section > home)
            .unwrap_or(self.groups.len());
        self.groups.splice(at..at, running);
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
            let at = at.min(self.groups.len());
            // Keep the sections in order: one that ends up among another section's icons
            // (its neighbours moved) joins them, so no stray divider appears around it.
            let before = at.checked_sub(1).map(|i| self.groups[i].section);
            let after = self.groups.get(at).map(|n| n.section);
            g.section = g
                .section
                .max(before.unwrap_or(0))
                .min(after.unwrap_or(usize::MAX));
            self.groups.insert(at, g);
        }
        self.place_dragged();

        let focused_before = self.focused;
        let foreground = self.foreground;
        self.focused = foreground.and_then(|fg| {
            let i = self.groups.iter().position(|g| g.windows.contains(&fg))?;
            self.groups[i].last_active = Some(fg);
            Some(i)
        });
        // Attention ends once the window has the focus (like Windows: clicking it, Alt+Tab,
        // anything) or is gone.
        let (windows, fg) = (&self.windows, self.foreground);
        let wants = |h: &HWND| Some(*h) != fg && windows.iter().any(|w| w.hwnd == *h);
        self.attention.retain(wants);
        self.flash_off.retain(wants);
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

        // Slide icons that changed places. Their rest spot jumped to the new place; nudging
        // `shift` by the jump puts them back where they were drawn, and the spring glides
        // them over. (Animators call this trick "FLIP".) Opening/closing apps doesn't move
        // anyone's rest spot at this instant — new icons start at zero width and closing
        // ones stay in place — so only real reorders slide.
        let mut slid = false;
        for g in &mut self.groups {
            if let Some((_, was)) = rest_before.iter().find(|(id, _)| *id == g.app_id) {
                let jump = was - g.rest_left;
                if jump.abs() > 0.01 {
                    g.shift.nudge(jump);
                    slid = true;
                }
            }
        }
        if slid {
            self.place();
        }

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

    /// During a drag, move the dragged icon (= the gap where it would land) to its slot.
    /// Part of `rebuild`, so window events mid-drag keep it there.
    fn place_dragged(&mut self) {
        let Some(drag) = &self.drag else {
            return;
        };
        let Slot::Pin { section, at: k } = drag.slot else {
            return; // Home and Off: it stays where the rebuild put it
        };
        let Some(d) = self
            .groups
            .iter()
            .position(|g| g.app_id == drag.app_id && !g.leaving)
        else {
            return;
        };
        let mut g = self.groups.remove(d);
        g.section = section;
        // Before the k-th of the section's other pins, or right after its last one, or (no
        // pins there yet) at the start of the section.
        let pins: Vec<usize> = (0..self.groups.len())
            .filter(|&i| self.groups[i].pin.is_some() && self.groups[i].section == section)
            .collect();
        let at = match (pins.get(k), pins.last()) {
            (Some(&i), _) => i,
            (None, Some(&last)) => last + 1,
            (None, None) => self
                .groups
                .iter()
                .position(|o| o.section >= section)
                .unwrap_or(self.groups.len()),
        };
        self.groups.insert(at, g);
    }

    /// Point every animation at where things should end up now. The first time, jump there.
    fn set_targets(&mut self) {
        let animate = self.started;
        self.started = true;
        // A pin dragged off the dock gives up its slot (the gap closes) until it comes back.
        let off = self
            .drag
            .as_ref()
            .filter(|d| d.slot == Slot::Off)
            .map(|d| d.app_id.as_str());
        for (i, g) in self.groups.iter_mut().enumerate() {
            // New icons start at presence 0 (`AppGroup::new`), so they grow in.
            let target = if g.leaving || off == Some(g.app_id.as_str()) {
                0.0
            } else {
                1.0
            };
            g.presence.set_target(target);
            g.pop.set_target(target);
            if !animate {
                g.presence.snap(target);
                g.pop.snap(target);
            }
            let running = !g.windows.is_empty();
            let focused = self.focused == Some(i);
            let alert = g.windows.iter().any(|w| self.attention.contains(w));
            // Wants attention: the long pill (in amber, see `paint`), like a focused app's.
            let pill = match (running, focused || alert) {
                (false, _) => 0.0,
                (true, false) => PILL_RUNNING_WIDTH,
                (true, true) => PILL_FOCUSED_WIDTH,
            };
            g.pill_width.set_target(pill);
            g.pill_focus.set_target(if focused { 1.0 } else { 0.0 });
            g.alert.set_target(if alert { 1.0 } else { 0.0 });
            if !alert {
                g.pulse = None;
            }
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
        moving |= self.start_pill.step(dt);
        moving |= self.start_hover.step(dt);
        moving |= self.search_hover.step(dt);
        for g in &mut self.groups {
            moving |= g.presence.step(dt);
            moving |= g.pop.step(dt);
            moving |= g.shift.step(dt);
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
            moving |= g.alert.step(dt);
            if let Some(t) = &mut g.pulse {
                *t += dt;
                if *t < ALERT_PULSES * ALERT_PULSE_PERIOD {
                    moving = true;
                } else {
                    g.pulse = None; // steady from here on: no more frames
                }
            }
        }
        self.place();
        // Note: the pointer moving isn't an "animation" — each mouse move asks for one frame
        // itself (main.rs), so a still mouse over the dock costs nothing.
        moving |= self.puffs.step(dt);
        moving |= self.kick_up_puffs(dt);
        moving |= self.poof.step(dt);
        moving |= self.step_drag_icon(dt);
        moving
    }

    /// Animate the lifted icon: fade while dragging, fly into its slot after a drop in the
    /// dock, shrink inside the dust after an unpin. Ends it once that's done. Returns true
    /// while it still needs frames.
    fn step_drag_icon(&mut self, dt: f32) -> bool {
        let Some(icon) = &self.drag_icon else {
            return false;
        };
        // Landing: aim at the slot as it is now (it moves while the dock magnifies).
        let target = match icon.phase {
            Phase::Land => {
                let Some(target) = self.slot_center(&icon.app_id) else {
                    self.drag_icon = None; // its app is gone: nothing to land on
                    return true;
                };
                Some(target)
            }
            _ => None,
        };
        let poof_alive = self.poof.any();
        let Some(icon) = &mut self.drag_icon else {
            return false;
        };
        let mut moving = icon.opacity.step(dt);
        match icon.phase {
            Phase::Drag => {}
            Phase::Land => {
                if let Some((x, y, size)) = target {
                    icon.x.set_target(x);
                    icon.y.set_target(y);
                    icon.size.set_target(size);
                }
                moving |= icon.x.step(dt);
                moving |= icon.y.step(dt);
                moving |= icon.size.step(dt);
                if !moving {
                    self.drag_icon = None; // landed: the dock draws the icon from now on
                    return true;
                }
            }
            Phase::Poof => {
                moving |= icon.vanish.step(dt);
                if !moving && !poof_alive {
                    self.drag_icon = None;
                    return true;
                }
                moving = true; // the dust is still settling
            }
        }
        moving
    }

    /// Where the icon of `app_id` is drawn right now: centre (window coordinates) and size.
    fn slot_center(&self, app_id: &str) -> Option<(f32, f32, f32)> {
        let i = self
            .groups
            .iter()
            .position(|g| g.app_id == app_id && !g.leaving)?;
        let (ox, oy) = self.bar_origin();
        let (l, t, r, b) = self.shown.get(i)?.drawn();
        Some((ox + (l + r) / 2.0, oy + (t + b) / 2.0, r - l))
    }

    /// Hover trail: if the pointer swept fast enough since the last frame, drop puffs along
    /// the way, one per `TRAIL_STEP` px, just behind it. Returns whether any were added.
    fn kick_up_puffs(&mut self, dt: f32) -> bool {
        let now = (self.inside && self.trail).then_some(self.pointer);
        let y = self.bar_origin().1 + fx::TRAIL_Y;
        self.sweep.kick(now, dt, y, &mut self.puffs)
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
        self.place_dividers();
        // Rest layout: each icon takes `presence` of a full slot (icon + spacing), so the bar
        // width follows icons growing in and shrinking out. Empty dock: one icon's worth.
        // Plus one slot for the Start button, and the dividers' extra room.
        let slots: f32 = self.groups.iter().map(AppGroup::presence).sum::<f32>() + 1.0;
        let dividers: f32 = self.dividers.iter().map(|&(_, w)| w).sum::<f32>() * DIVIDER;
        self.rest_width = SIDE_PAD * 2.0 + slots * SLOT - SPACING + SEARCH_W + SPACING + dividers;

        // Growth of an icon right under the pointer, e.g. 0.75 at 1.75× with the effect fully on.
        let growth = (self.magnification - 1.0) * self.magnify.value();
        let pointer = self.pointer - self.bar_origin().0; // window → bar coordinates
        self.shown.clear(); // keeps the Vec's memory
        let mut extra = 0.0; // how much the icons so far have grown in total
        // The Start button: first slot, magnifies like any icon.
        let size = ICON * (1.0 + growth * falloff(SIDE_PAD + ICON / 2.0 - pointer));
        self.start.left = SIDE_PAD;
        self.start.size = size;
        extra += size - ICON;
        // The Search pill: doesn't grow, just moves over as Start does.
        self.search_left = SIDE_PAD + SLOT + extra;
        let mut rest_left = FIRST_APP_LEFT; // where this icon sits unmagnified
        let mut dividers = self.dividers.iter().peekable();
        for (i, g) in self.groups.iter_mut().enumerate() {
            // A divider before this icon: its room comes first.
            if let Some(&(_, weight)) = dividers.next_if(|&&(at, _)| at == i) {
                rest_left += weight * DIVIDER;
            }
            g.rest_left = rest_left;
            let base = ICON * g.presence();
            // An icon sliding to a new place (`shift`) magnifies by where it's drawn.
            let center = rest_left + g.shift.value() + base / 2.0;
            let size = base * (1.0 + growth * falloff(center - pointer));
            // Every icon to the left grew by its share: shift right by all of that.
            self.shown.push(Place {
                left: rest_left + g.shift.value() + extra,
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
        self.start.left -= extra / 2.0;
        self.search_left -= extra / 2.0;
        for p in &mut self.shown {
            p.left -= extra / 2.0;
        }
        self.spread = extra;
    }

    /// Where the dividers go (4.1): one where the icons of one section end and the next
    /// section's begin. Each comes and goes smoothly with the icons around it: it's as present
    /// as the *less* present of (its section's most present icon) and (the most present icon
    /// anywhere before it). So when a section's last icon shrinks away, the divider shrinks
    /// with it — and a section's own icons coming and going don't touch it while one stays.
    /// Empty sections have no icons, so they take no room and get no divider.
    fn place_dividers(&mut self) {
        self.dividers.clear();
        let mut before = 0.0f32; // most present icon so far, in earlier sections
        let mut i = 0;
        while i < self.groups.len() {
            // One run: this icon and the ones after it in the same section.
            let section = self.groups[i].section;
            let mut end = i;
            let mut most = 0.0f32;
            while end < self.groups.len() && self.groups[end].section == section {
                most = most.max(self.groups[end].presence());
                end += 1;
            }
            let weight = most.min(before);
            if weight > 0.0 {
                self.dividers.push((i, weight));
            }
            before = before.max(most);
            i = end;
        }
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

    /// Is `x` (window coordinates) on the Start button? It owns the space halfway to the first
    /// icon, like the icons do.
    pub fn start_hit(&self, x: f32) -> bool {
        let x = x - self.bar_origin().0;
        let s = &self.start;
        x >= s.left - SPACING / 2.0 && x < s.left + s.size + SPACING / 2.0
    }

    /// Is `x` (window coordinates) on the Search pill?
    pub fn search_hit(&self, x: f32) -> bool {
        let x = x - self.bar_origin().0;
        x >= self.search_left - SPACING / 2.0 && x < self.search_left + SEARCH_W + SPACING / 2.0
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
    ///
    /// While dragging (and until the icons have stopped sliding), the whole window: icons
    /// sliding past each other can momentarily need more room than the bound above allows,
    /// and the mouse is captured anyway.
    pub fn hot_rect(&self) -> D2D_RECT_F {
        self.hot_rect_inner()
    }

    /// The bar as drawn by the last `paint` (surface coordinates, logical px), widened by the
    /// magnified icons — where the renderer puts the blur (3.7).
    pub fn bar_rect(&self) -> D2D_RECT_F {
        let (ox, oy) = self.bar_origin();
        let half_spread = self.spread / 2.0;
        D2D_RECT_F {
            left: ox - half_spread,
            top: oy,
            right: ox + self.rest_width + half_spread,
            bottom: oy + BAR_HEIGHT,
        }
    }

    fn hot_rect_inner(&self) -> D2D_RECT_F {
        let busy = self.drag.is_some()
            || self.drag_icon.is_some()
            || self.groups.iter().any(|g| g.shift.is_moving());
        if busy {
            return D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: self.surface.0,
                bottom: self.surface.1,
            };
        }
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
        // The Search pill doesn't magnify, so it always lights up when hovered.
        let target = if x.is_some_and(|x| self.search_hit(x)) {
            1.0
        } else {
            0.0
        };
        if self.search_hover.target() != target {
            self.search_hover.set_target(target);
            changed = true;
        }
        if magnifying {
            // The growing icon is the hover feedback; the highlight (and its fade frames)
            // is only for magnification = off.
            return changed;
        }
        let hovered = x.and_then(|x| self.hit_test(x));
        let on_start = x.is_some_and(|x| self.start_hit(x));
        let target = if on_start { 1.0 } else { 0.0 };
        if self.start_hover.target() != target {
            self.start_hover.set_target(target);
            changed = true;
        }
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
    ///  - a window wants attention → bring that one (3.10)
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
        // One of its windows wants attention: that's the one you're after (newest first).
        if let Some(&wants) = self
            .attention
            .iter()
            .rev()
            .find(|h| group.windows.contains(h))
        {
            return Some(Action::Activate(wants));
        }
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

    /// Lift the icon at `index` off the dock: the mouse (`x`, `y`, window coordinates) moved
    /// far enough with the button held. Returns false if it can't be dragged (an icon on its
    /// way out).
    pub fn begin_drag(&mut self, index: usize, x: f32, y: f32) -> bool {
        let Some(g) = self.groups.get(index).filter(|g| !g.leaving) else {
            return false;
        };
        let Some((cx, cy, size)) = self.slot_center(&g.app_id) else {
            return false;
        };
        let was_pinned = g.pin.is_some();
        let origin = if was_pinned {
            let section = g.section;
            let at = self.groups[..index]
                .iter()
                .filter(|g| g.pin.is_some() && g.section == section)
                .count();
            Slot::Pin { section, at }
        } else {
            Slot::Home
        };
        let app_id = g.app_id.clone();
        // A new drag right after an unpin: the old poof's window gets reused, so end it.
        self.poof.clear();
        self.drag_icon = Some(DragIcon {
            app_id: app_id.clone(),
            phase: Phase::Drag,
            // Critically damped, ~0.3 s: the landing flight.
            x: Spring::new(cx, 260.0, 1.0, PX),
            y: Spring::new(cy, 260.0, 1.0, PX),
            size: Spring::new(size, 260.0, 1.0, PX),
            opacity: Spring::snappy(1.0, 0.01),
            vanish: Spring::new(1.0, 500.0, 1.0, 0.01),
        });
        self.drag = Some(Drag {
            app_id,
            was_pinned,
            x,
            y,
            grab: (x - cx, y - cy),
            slot: origin,
            origin,
        });
        self.set_hovered(None);
        true
    }

    /// A copy of the dragged icon's pixels, for the drag window.
    pub fn drag_pixels(&self) -> Option<Pixels> {
        let drag = self.drag.as_ref()?;
        let g = self.groups.iter().find(|g| g.app_id == drag.app_id)?;
        g.pixels.clone()
    }

    /// The mouse moved during a drag (window coordinates, logical px).
    pub fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.x = x;
        drag.y = y;
        let (gx, gy) = drag.grab;
        let slot = self.drag_slot();
        let detached = self.detached(y);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let moved = std::mem::replace(&mut drag.slot, slot) != slot;
        if let Some(icon) = &mut self.drag_icon {
            icon.x.snap(x - gx);
            icon.y.snap(y - gy);
            icon.opacity.set_target(if slot == Slot::Off {
                DETACHED_OPACITY
            } else {
                1.0
            });
        }
        // Over the dock, magnification (and the dust trail) follow the dragged icon as they
        // follow the mouse; off the dock, the dock settles.
        self.inside = !detached;
        if !detached {
            self.pointer = x;
        }
        self.magnify
            .set_target(if !detached && self.magnification > 1.0 {
                1.0
            } else {
                0.0
            });
        if moved {
            self.rebuild();
        }
    }

    /// Is the pointer at `y` (window coordinates) far enough above the bar to be off the dock?
    fn detached(&self, y: f32) -> bool {
        self.bar_origin().1 - y > DETACH
    }

    /// Where the dragged icon would go if dropped now.
    ///
    /// Measured against the rest layout *with the gap where it currently is*. That makes it
    /// steady: once the pointer passes an icon's centre, that icon moves over by one slot to
    /// the other side of the pointer, so the answer doesn't flip back and forth.
    fn drag_slot(&self) -> Slot {
        let Some(drag) = &self.drag else {
            return Slot::Home;
        };
        if self.detached(drag.y) {
            return if drag.was_pinned {
                Slot::Off
            } else {
                Slot::Home // a running, unpinned app has nothing to unpin
            };
        }
        let x = drag.x - self.bar_origin().0;
        let section = self.section_at(x);
        let others = self.groups.iter().filter(|g| {
            g.pin.is_some() && !g.leaving && g.section == section && g.app_id != drag.app_id
        });
        let (mut at, mut pins_end) = (0, None);
        for g in others {
            let width = ICON * g.presence();
            if g.rest_left + width / 2.0 < x {
                at += 1;
            }
            pins_end = Some(g.rest_left + width);
        }
        let slot = Slot::Pin { section, at };
        // A pin goes wherever it's dropped (over a section's running apps: after its pins).
        // So does a running app dropped into another section.
        if drag.was_pinned || section != self.running_section() {
            return slot;
        }
        // In its own section, a running app is pinned only when dropped among the pins: left
        // of the middle of the spacing after the last one. Its own spot right after them
        // means "no change" — so a small accidental drag never pins anything.
        let start = self.section_start(section).unwrap_or(FIRST_APP_LEFT);
        let boundary = pins_end.map_or(start + ICON / 2.0, |end| end + SPACING / 2.0);
        if x < boundary { slot } else { Slot::Home }
    }

    /// Which section `x` (bar coordinates) is over, in the rest layout: sections meet at the
    /// middle of the divider between them; before the first / after the last = those.
    fn section_at(&self, x: f32) -> usize {
        let mut shown = self.groups.iter().filter(|g| !g.leaving);
        let Some(first) = shown.next() else {
            return self.running_section();
        };
        let (mut section, mut prev_end) =
            (first.section, first.rest_left + ICON * first.presence());
        for g in shown {
            if g.section != section {
                if x < (prev_end + g.rest_left) / 2.0 {
                    break;
                }
                section = g.section;
            }
            prev_end = g.rest_left + ICON * g.presence();
        }
        section
    }

    /// Where `section`'s first icon sits at rest (bar coordinates), if it has any.
    fn section_start(&self, section: usize) -> Option<f32> {
        self.groups
            .iter()
            .find(|g| g.section == section && !g.leaving)
            .map(|g| g.rest_left)
    }

    /// The button came up: drop the dragged icon. Returns the new pin list if it changed
    /// (the caller saves it).
    pub fn end_drag(&mut self) -> Option<Vec<Section>> {
        let drag = self.drag.take()?;
        let before = self.sections.clone();
        let Some(i) = self
            .groups
            .iter()
            .position(|g| g.app_id == drag.app_id && !g.leaving)
        else {
            // Its app closed mid-drag: nothing to drop.
            self.drag_icon = None;
            self.rebuild();
            return None;
        };
        let mut phase = Phase::Land;
        match drag.slot {
            Slot::Off => {
                self.remove_pin(&drag.app_id);
                phase = Phase::Poof;
            }
            Slot::Home => {}
            Slot::Pin { .. } => {
                if self.groups[i].pin.is_none() {
                    let pin = self.pin_from_running(i);
                    // The group takes the pin's identity, so the rebuild keeps it (and its
                    // icon) rather than swapping in a new one.
                    self.groups[i].app_id = pin_id(&pin);
                    self.groups[i].pin = Some(pin);
                }
                // The dragged icon already sits at its slot (and in its section): the pins
                // are in list order.
                self.sections_from_groups();
            }
        }
        if let Some(icon) = &mut self.drag_icon {
            icon.phase = phase;
            icon.app_id.clone_from(&self.groups[i].app_id);
            if phase == Phase::Poof {
                icon.vanish.set_target(0.0);
                self.poof.burst(icon.x.value(), icon.y.value());
            }
        }
        self.rebuild();
        (self.sections != before).then(|| self.sections.clone())
    }

    /// Take `app_id`'s pin out of whichever section has it.
    fn remove_pin(&mut self, app_id: &str) {
        for section in &mut self.sections {
            section.items.retain(|item| match item {
                Item::App(pin) => pin_id(pin) != app_id,
            });
        }
    }

    /// The drag was interrupted (the mouse capture was taken away): put the icon back where
    /// it came from.
    pub fn cancel_drag(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.slot = drag.origin;
        }
        self.rebuild();
        self.end_drag();
    }

    /// A pin for the running app at `index`. Prefers a shortcut left over from when it was
    /// pinned before (unpinning keeps it); else app ID + exe from its windows.
    fn pin_from_running(&self, index: usize) -> Pin {
        let g = &self.groups[index];
        let aumid = (!is_path_id(&g.app_id)).then(|| g.app_id.clone());
        // Not in unit tests: they must not read the real pins folder.
        #[cfg(not(test))]
        {
            let exe = g.exe_path.to_lowercase();
            let found = crate::pins::find_shortcut(&self.all_pins(), |p| match &aumid {
                Some(id) => p.app_id == *id,
                None => !exe.is_empty() && pin_runs(p, &exe),
            });
            if let Some(pin) = found {
                return pin;
            }
        }
        let name = std::path::Path::new(&g.exe_path)
            .file_stem()
            .map_or_else(|| g.app_id.clone(), |s| s.to_string_lossy().into_owned());
        Pin {
            name,
            app_id: aumid.unwrap_or_default(),
            exe: g.exe_path.clone(),
            ..Default::default()
        }
    }

    /// What the right-click menu (2.6) needs to know about the icon at `index`. `None` for an
    /// icon on its way out.
    pub fn menu_facts(&self, index: usize) -> Option<MenuFacts> {
        let g = self.groups.get(index).filter(|g| !g.leaving)?;
        let (x, y, size) = self.slot_center(&g.app_id)?;
        Some(MenuFacts {
            app_id: g.app_id.clone(),
            windows: g.windows.clone(),
            pinned: g.pin.is_some(),
            can_launch: g.launch_target().is_some(),
            anchor: (x, y - size / 2.0),
        })
    }

    /// Which app the icon at `index` is (`None` for one on its way out).
    pub fn app_id_at(&self, index: usize) -> Option<&str> {
        let g = self.groups.get(index).filter(|g| !g.leaving)?;
        Some(&g.app_id)
    }

    /// What the hover preview (3.8) shows for `app_id`, if it's in the dock.
    pub fn preview_facts(&self, app_id: &str) -> Option<PreviewFacts> {
        let g = self
            .groups
            .iter()
            .find(|g| g.app_id == app_id && !g.leaving)?;
        let (x, _, _) = self.slot_center(app_id)?;
        let title = |h: &HWND| {
            let w = self.windows.iter().find(|w| w.hwnd == *h);
            w.map_or_else(String::new, |w| w.title.clone())
        };
        // Pinned: the pin's name. Otherwise the program's file name, e.g. "notepad".
        let name = match &g.pin {
            Some(pin) => pin.name.clone(),
            None => {
                let file = g.exe_path.rsplit('\\').next().unwrap_or(&g.app_id);
                file.trim_end_matches(".exe").to_owned()
            }
        };
        // Icons grow upwards from their bottom edge: the most magnified one reaches
        // `ICON * magnification` above it. Popup 8 px above that, or above the bar.
        let top = self.bar_origin().1;
        let icon_top = top + ICON_TOP + ICON - ICON * self.magnification;
        Some(PreviewFacts {
            name,
            windows: g.windows.iter().map(|h| (*h, title(h))).collect(),
            pixels: g.pixels.clone(),
            x,
            bottom: icon_top.min(top) - 8.0,
        })
    }

    /// The icon of `app_id` right now (by identity: indexes go stale while a menu is open).
    pub fn index_of(&self, app_id: &str) -> Option<usize> {
        self.groups
            .iter()
            .position(|g| g.app_id == app_id && !g.leaving)
    }

    /// Pin the running app at `index` (menu "Pin to dock"): it slides to the end of its
    /// section's pins. Returns the new sections to save.
    pub fn pin(&mut self, index: usize) -> Option<Vec<Section>> {
        self.groups
            .get(index)
            .filter(|g| !g.leaving && g.pin.is_none())?;
        let pin = self.pin_from_running(index);
        // Take the pin's identity, so the rebuild keeps this icon (see `end_drag`).
        self.groups[index].app_id = pin_id(&pin);
        self.groups[index].pin = Some(pin.clone());
        let section = self.groups[index].section.min(self.sections.len() - 1);
        self.sections[section].items.push(Item::App(pin));
        self.rebuild();
        Some(self.sections.clone())
    }

    /// Unpin the app at `index` (menu "Unpin from dock"): if it's running it slides over to
    /// the running apps, else it shrinks away. Returns the new sections to save.
    pub fn unpin(&mut self, index: usize) -> Option<Vec<Section>> {
        let id = self
            .groups
            .get(index)
            .filter(|g| g.pin.is_some())?
            .app_id
            .clone();
        self.remove_pin(&id);
        self.rebuild();
        Some(self.sections.clone())
    }

    /// What the drag window should show this frame, if anything.
    pub fn ghost_view(&self) -> Option<ghost::View<'_>> {
        let icon = self.drag_icon.as_ref()?;
        Some(ghost::View {
            x: icon.x.value(),
            y: icon.y.value(),
            size: icon.size.value() * icon.vanish.value().max(0.0),
            opacity: icon.opacity.value(),
            puffs: &self.poof,
        })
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
                radiusX: BAR_RADIUS,
                radiusY: BAR_RADIUS,
            };
            // Fill and edge from the dock's look (3.7; Acrylic/Mica: the blur is underneath,
            // put there by the renderer at `bar_rect`).
            let look = crate::look::style();
            let halo_strength = look.halo();
            brush.SetColor(&look.fill);
            dc.FillRoundedRectangle(&bar, &brush);
            brush.SetColor(&look.outline);
            dc.DrawRoundedRectangle(&bar, &brush, 1.0, None);

            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _dpi_y);
            let fetch_px = (ICON * ICON_FETCH_SCALE * dpi / 96.0).round() as i32;

            // Hover-trail puffs: on the bar but behind the icons (and pills), so the icons
            // stay crisp and the dust reads as kicked up behind them.
            self.puffs.paint(dc, &brush);

            // Everything on the bar from here on gets a readability halo in see-through
            // looks (render.rs `Halo`): the Search label, the pills, the sparkle.
            let halo = crate::render::Halo::begin(dc, halo_strength)?;

            // The Start button (3.1): our own "kira" sparkle in the accent colour.
            let s = self.start;
            let hover = self.start_hover.value();
            if hover > 0.0 && highlight {
                brush.SetColor(&rgba(HOVER.0, HOVER.1 * hover));
                let hover = D2D1_ROUNDED_RECT {
                    rect: at(
                        s.left - HOVER_PAD,
                        ICON_TOP - HOVER_PAD + 2.0,
                        s.left + ICON + HOVER_PAD,
                        BAR_HEIGHT - 3.0,
                    ),
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                dc.FillRoundedRectangle(&hover, &brush);
            }
            if self.sparkle.is_none() {
                self.sparkle = sparkle_geometry(dc).ok();
            }
            if let Some(sparkle) = &self.sparkle {
                let (l, t, r, b) = s.drawn();
                draw_sparkle(dc, &brush, sparkle, &at(l, t, r, b));
            }
            self.paint_search(dc, &brush, ox, oy);

            // Accent pill while Windows' Start menu is open, like a focused app's.
            let width = self.start_pill.value();
            if width > 0.5 {
                brush.SetColor(&rgba(PILL_FOCUSED.0, PILL_FOCUSED.1));
                let center_x = s.left + s.size / 2.0;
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

            // Dividers between sections (4.1): a thin line in the middle of the gap, fading
            // with the room it takes.
            for &(i, weight) in &self.dividers {
                let (Some(prev), Some(next)) =
                    (self.shown.get(i.wrapping_sub(1)), self.shown.get(i))
                else {
                    continue;
                };
                let x = (prev.left + prev.size + next.left) / 2.0;
                let mid = ICON_TOP + ICON / 2.0;
                brush.SetColor(&rgba(DIVIDER_LINE.0, DIVIDER_LINE.1 * weight));
                let line = D2D1_ROUNDED_RECT {
                    rect: at(
                        x - 0.5,
                        mid - DIVIDER_HEIGHT / 2.0,
                        x + 0.5,
                        mid + DIVIDER_HEIGHT / 2.0,
                    ),
                    radiusX: 0.5,
                    radiusY: 0.5,
                };
                dc.FillRoundedRectangle(&line, &brush);
            }

            // The lifted icon is drawn by the drag window; its slot stays empty (the gap).
            let lifted = match (&self.drag, &self.drag_icon) {
                (Some(drag), _) => Some(drag.app_id.as_str()),
                (None, Some(icon)) if icon.phase == Phase::Land => Some(icon.app_id.as_str()),
                _ => None,
            };

            // `zip` walks both lists side by side. Rust allows borrowing two different fields
            // of `self` (one mutably) at the same time.
            for (group, place) in self.groups.iter_mut().zip(&self.shown) {
                if lifted == Some(group.app_id.as_str()) {
                    continue;
                }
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

                // Attention glow (3.10): a backplate behind the icon, like Windows' flashing
                // button. It stays inside the bar (the slot widens as the icon magnifies; a
                // big icon pokes out of the top), so it never needs a bigger window region.
                let glow = group.glow();
                if glow > 0.0 {
                    brush.SetColor(&rgba(ALERT_GLOW, glow));
                    let plate = D2D1_ROUNDED_RECT {
                        rect: at(
                            x - HOVER_PAD,
                            ICON_TOP - HOVER_PAD + 2.0,
                            x + place.size + HOVER_PAD,
                            BAR_HEIGHT - 3.0,
                        ),
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    dc.FillRoundedRectangle(&plate, &brush);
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
                    let pixels = icons::load(&source, fetch_px);
                    group.icon = pixels.as_ref().and_then(|px| upload(dc, px).ok());
                    group.pixels = pixels;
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
                    let color = mix(PILL_RUNNING, PILL_FOCUSED, group.pill_focus.value());
                    brush.SetColor(&blend(
                        color,
                        rgba(ALERT_PILL.0, ALERT_PILL.1),
                        group.alert.value(),
                    ));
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
            if let Some(halo) = halo {
                halo.finish()?;
            }
        }
        Ok(())
    }
}

impl Dock {
    /// The Search pill: a rounded box with a magnifier and "Search", like Windows' own.
    fn paint_search(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        ox: f32,
        oy: f32,
    ) {
        use windows_numerics::Vector2;
        if self.search_font.is_none() {
            self.search_font = search_font().ok();
        }
        let left = ox + self.search_left;
        let top = oy + ICON_TOP + ICON / 2.0 - SEARCH_H / 2.0;
        let hover = self.search_hover.value();
        let box_ = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top,
                right: left + SEARCH_W,
                bottom: top + SEARCH_H,
            },
            radiusX: SEARCH_H / 2.0,
            radiusY: SEARCH_H / 2.0,
        };
        let mid = top + SEARCH_H / 2.0;
        unsafe {
            brush.SetColor(&rgba(0xFFFFFF, 0.07 + 0.07 * hover));
            dc.FillRoundedRectangle(&box_, brush);
            brush.SetColor(&rgba(0xFFFFFF, 0.12));
            dc.DrawRoundedRectangle(&box_, brush, 1.0, None);
            // Magnifier: a ring and a short handle down-right.
            let (cx, cy, r) = (left + 15.0, mid - 1.0, 4.5);
            brush.SetColor(&rgba(0xFFFFFF, 0.8));
            let ring = D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: r,
                radiusY: r,
            };
            dc.DrawEllipse(&ring, brush, 1.5, None);
            let d = r * 0.72;
            dc.DrawLine(
                Vector2 {
                    X: cx + d,
                    Y: cy + d,
                },
                Vector2 {
                    X: cx + d + 3.5,
                    Y: cy + d + 3.5,
                },
                brush,
                1.6,
                None,
            );
            if let Some(font) = &self.search_font {
                brush.SetColor(&rgba(0xFFFFFF, 0.7));
                let text = windows::core::HSTRING::from("Search");
                let rect = D2D_RECT_F {
                    left: left + 27.0,
                    top,
                    right: left + SEARCH_W - 8.0,
                    bottom: top + SEARCH_H,
                };
                dc.DrawText(
                    &text,
                    font,
                    &rect,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }
}

/// The Search pill's label font: Segoe UI (Windows' UI font), vertically centred.
fn search_font() -> Result<IDWriteTextFormat> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let font = dwrite.CreateTextFormat(
            windows::core::w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            12.5,
            windows::core::w!("en-us"),
        )?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(font)
    }
}

/// Blend two (colour, alpha) pairs: `t` = 0 gives `a`, 1 gives `b`.
fn mix(a: (u32, f32), b: (u32, f32), t: f32) -> D2D1_COLOR_F {
    blend(rgba(a.0, a.1), rgba(b.0, b.1), t)
}

/// Blend two colours: `t` = 0 gives `ca`, 1 gives `cb`.
fn blend(ca: D2D1_COLOR_F, cb: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    D2D1_COLOR_F {
        r: lerp(ca.r, cb.r),
        g: lerp(ca.g, cb.g),
        b: lerp(ca.b, cb.b),
        a: lerp(ca.a, cb.a),
    }
}

/// How far in the sparkle's curves are pulled: smaller = thinner, sharper points. (Shared with
/// the tray icon, trayicon.rs, which draws the same shape without Direct2D.)
pub const SPARKLE_PINCH: f32 = 0.16;

/// The Start button's shape: a four-point sparkle ("kira") in a unit box (−1..1). Each side
/// is a curve pulled in towards the centre, which pinches the points sharp — the classic
/// twinkle of manga/anime highlights, built from plain curves (no image).
fn sparkle_geometry(dc: &ID2D1DeviceContext) -> Result<ID2D1PathGeometry> {
    use windows_numerics::Vector2;
    const PINCH: f32 = SPARKLE_PINCH;
    let point = |x: f32, y: f32| Vector2 { X: x, Y: y };
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(0.0, -1.0), D2D1_FIGURE_BEGIN_FILLED);
        // Top → right → bottom → left → back to top.
        let tips = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
        let controls = [
            (PINCH, -PINCH),
            (PINCH, PINCH),
            (-PINCH, PINCH),
            (-PINCH, -PINCH),
        ];
        for ((x, y), (cx, cy)) in tips.into_iter().zip(controls) {
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: point(cx, cy),
                point2: point(x, y),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

/// Draw the Start sparkle filling `rect`: a big accent sparkle, a little low-left, and a small
/// white one twinkling at its top right.
fn draw_sparkle(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    sparkle: &ID2D1PathGeometry,
    rect: &D2D_RECT_F,
) {
    use windows_numerics::Matrix3x2;
    let r = (rect.right - rect.left) / 2.0;
    let (cx, cy) = (
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    // Scale the unit shape by `k`, centred on (x, y).
    let place = |k: f32, x: f32, y: f32| Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: x,
        M32: y,
    };
    unsafe {
        dc.SetTransform(&place(r * 0.86, cx - r * 0.12, cy + r * 0.12));
        brush.SetColor(&rgba(PILL_FOCUSED.0, PILL_FOCUSED.1));
        dc.FillGeometry(sparkle, brush, None);
        dc.SetTransform(&place(r * 0.34, cx + r * 0.6, cy - r * 0.6));
        brush.SetColor(&rgba(0xFFFFFF, 0.95));
        dc.FillGeometry(sparkle, brush, None);
        dc.SetTransform(&Matrix3x2::identity());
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
        dock.bar_origin().0 + FIRST_APP_LEFT + i as f32 * SLOT + ICON / 2.0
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
            assert_eq!(p.left, FIRST_APP_LEFT + i as f32 * SLOT);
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
        Tracker::fake(
            apps.iter()
                .enumerate()
                .map(|(i, app)| AppWindow {
                    hwnd: HWND((i + 1) as *mut _),
                    exe_path: format!(r"c:\{app}.exe"),
                    app_id: format!(r"c:\{app}.exe"),
                    title: app.to_string(),
                })
                .collect(),
        )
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

    // ---- Dragging (2.5) ----

    fn pin(app: &str) -> Pin {
        Pin {
            name: app.into(),
            exe: format!(r"c:\{app}.exe"),
            ..Default::default()
        }
    }

    /// A settled dock with these pins and running apps, in a 1000 × 80 surface.
    fn dock_with(pins: &[&str], running: &[&str]) -> Dock {
        let mut dock = Dock::default();
        dock.set_surface(D2D_SIZE_F {
            width: 1000.0,
            height: HEADROOM + BAR_HEIGHT,
        });
        dock.set_magnification(1.75);
        dock.set_sections(vec![Section::apps(pins.iter().map(|a| pin(a)).collect())]);
        dock.update(&tracker(running));
        settle(&mut dock);
        dock
    }

    /// Window coordinates of icon `i`'s centre as drawn now.
    fn icon_center(dock: &Dock, i: usize) -> (f32, f32) {
        let (x, y, _) = dock.slot_center(&dock.groups[i].app_id).unwrap();
        (x, y)
    }

    /// Every pin's name, section after section.
    fn pin_names(sections: &[Section]) -> Vec<&str> {
        sections
            .iter()
            .flat_map(Section::pins)
            .map(|p| p.name.as_str())
            .collect()
    }

    /// Press on icon `from`, drag to (`x`, `y`) in a few steps (like a real mouse), let go.
    fn drag_and_drop(dock: &mut Dock, from: usize, x: f32, y: f32) -> Option<Vec<Section>> {
        let (x0, y0) = icon_center(dock, from);
        assert!(dock.begin_drag(from, x0, y0));
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            dock.drag_to(x0 + (x - x0) * t, y0 + (y - y0) * t);
            dock.tick(1.0 / 60.0);
        }
        dock.end_drag()
    }

    #[test]
    fn dragging_a_pin_reorders_and_saves() {
        let mut dock = dock_with(&["a", "b", "c"], &[]);
        let (cx, cy) = icon_center(&dock, 2);
        let saved = drag_and_drop(&mut dock, 0, cx + 10.0, cy).expect("pins changed");
        assert_eq!(pin_names(&saved), ["b", "c", "a"]);
        assert_eq!(pin_names(&dock.sections), ["b", "c", "a"]);
        assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\c.exe", r"c:\a.exe"]);
        settle(&mut dock);
        assert!(dock.drag_icon.is_none(), "landed");
        assert!(dock.groups.iter().all(|g| g.shift.value() == 0.0));
    }

    #[test]
    fn neighbours_slide_instead_of_jumping() {
        let mut dock = dock_with(&["a", "b", "c"], &[]);
        let b_left = dock.shown[1].left;
        let (x0, y0) = icon_center(&dock, 0);
        dock.begin_drag(0, x0, y0);
        // Past b's centre: b moves into a's old slot...
        let (bx, _) = icon_center(&dock, 1);
        dock.drag_to(bx + 5.0, y0);
        assert_eq!(dock.groups[0].app_id, r"c:\b.exe");
        // ...gliding from where it was drawn, not jumping.
        assert!((dock.shown[0].left - b_left).abs() < 0.5);
        for _ in 0..5 {
            dock.tick(1.0 / 60.0);
        }
        let left = dock.shown[0].left;
        assert!(
            left < b_left - 1.0 && left > dock.groups[0].rest_left,
            "{left}"
        );
    }

    #[test]
    fn the_drop_spot_is_steady_while_the_mouse_moves_slowly() {
        let mut dock = dock_with(&["a", "b", "c", "d"], &[]);
        let (x0, y0) = icon_center(&dock, 0);
        dock.begin_drag(0, x0, y0);
        let mut slots = vec![];
        let mut x = x0;
        while x < x0 + 4.0 * (ICON + SPACING) {
            dock.drag_to(x, y0);
            dock.tick(1.0 / 60.0);
            if let Some(Slot::Pin { at: k, .. }) = dock.drag.as_ref().map(|d| d.slot)
                && slots.last() != Some(&k)
            {
                slots.push(k);
            }
            x += 1.0;
        }
        // Each position once, in order: no flip-flopping.
        assert_eq!(slots, [0, 1, 2, 3]);
    }

    #[test]
    fn dragging_a_pin_off_unpins_it_in_a_poof() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let (x, y) = icon_center(&dock, 0);
        let above = dock.bar_origin().1 - DETACH - 10.0;
        let saved = drag_and_drop(&mut dock, 0, x, above).expect("pins changed");
        assert_eq!(pin_names(&saved), ["b"]);
        assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Poof);
        assert!(dock.poof.any());
        // The icon vanishes, the dust settles, then the drag window can close.
        settle(&mut dock);
        assert!(dock.drag_icon.is_none());
        dock.update(&tracker(&[])); // the shrunk-away icon is dropped
        assert_eq!(ids(&dock), [r"c:\b.exe"]);
        let _ = y;
    }

    #[test]
    fn coming_back_onto_the_dock_doesnt_unpin() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let (x, y) = icon_center(&dock, 0);
        let (x0, y0) = (x, y);
        dock.begin_drag(0, x0, y0);
        dock.drag_to(x, dock.bar_origin().1 - DETACH - 10.0);
        assert_eq!(dock.drag.as_ref().unwrap().slot, Slot::Off);
        dock.tick(0.1);
        assert!(
            dock.drag_icon.as_ref().unwrap().opacity.value() < 0.9,
            "see-through"
        );
        dock.drag_to(x, y);
        assert_eq!(
            dock.drag.as_ref().unwrap().slot,
            Slot::Pin { section: 0, at: 0 }
        );
        assert!(
            dock.end_drag().is_none(),
            "back where it was: nothing to save"
        );
    }

    #[test]
    fn unpinning_a_running_app_keeps_its_icon() {
        let mut dock = dock_with(&["a", "b"], &["a"]);
        let (x, _) = icon_center(&dock, 0);
        let above = dock.bar_origin().1 - DETACH - 10.0;
        let saved = drag_and_drop(&mut dock, 0, x, above);
        assert_eq!(pin_names(&saved.unwrap()), ["b"]);
        // Still open, so it's now a running app after the pins, growing back in.
        assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\a.exe"]);
        assert!(dock.groups[1].pin.is_none() && !dock.groups[1].leaving);
        settle(&mut dock);
        assert_eq!(dock.groups[1].presence(), 1.0);
    }

    #[test]
    fn dropping_a_running_app_among_the_pins_pins_it() {
        let mut dock = dock_with(&["a", "b"], &["x"]);
        let (bx, by) = icon_center(&dock, 1);
        // Onto b's left half: pinned before b.
        let saved = drag_and_drop(&mut dock, 2, bx - 4.0, by).expect("pinned");
        assert_eq!(pin_names(&saved), ["a", "x", "b"]);
        assert_eq!(saved[0].pins().nth(1).unwrap().exe, r"c:\x.exe");
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
        assert!(dock.groups[1].pin.is_some());
        assert_eq!(
            dock.groups[1].windows.len(),
            1,
            "its window still belongs to it"
        );
    }

    #[test]
    fn a_small_drag_of_a_running_app_changes_nothing() {
        let mut dock = dock_with(&["a"], &["x"]);
        let (x, y) = icon_center(&dock, 1);
        assert!(drag_and_drop(&mut dock, 1, x - 3.0, y - 3.0).is_none());
        // And dragging it off the dock doesn't remove it either.
        assert!(drag_and_drop(&mut dock, 1, x, y - 200.0).is_none());
        assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Land);
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe"]);
    }

    #[test]
    fn window_changes_mid_drag_keep_the_gap() {
        let mut dock = dock_with(&["a", "b", "c"], &[]);
        let (x0, y0) = icon_center(&dock, 0);
        dock.begin_drag(0, x0, y0);
        let (cx, _) = icon_center(&dock, 2);
        dock.drag_to(cx + 10.0, y0);
        assert_eq!(ids(&dock)[2], r"c:\a.exe");
        dock.update(&tracker(&["b", "z"])); // apps open while dragging
        assert_eq!(
            ids(&dock),
            [r"c:\b.exe", r"c:\c.exe", r"c:\a.exe", r"c:\z.exe"]
        );
        let saved = dock.end_drag().unwrap();
        assert_eq!(pin_names(&saved), ["b", "c", "a"]);
    }

    #[test]
    fn a_cancelled_drag_puts_the_icon_back() {
        let mut dock = dock_with(&["a", "b", "c"], &[]);
        let (x0, y0) = icon_center(&dock, 0);
        dock.begin_drag(0, x0, y0);
        let (cx, _) = icon_center(&dock, 2);
        dock.drag_to(cx + 10.0, y0);
        dock.cancel_drag();
        assert!(dock.drag.is_none());
        assert_eq!(pin_names(&dock.sections), ["a", "b", "c"]);
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe", r"c:\c.exe"]);
    }

    #[test]
    fn the_landing_icon_flies_to_its_slot() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let (bx, by) = icon_center(&dock, 1);
        drag_and_drop(&mut dock, 0, bx + 10.0, by - 30.0);
        // Now hidden in the dock (the drag window shows it) until it arrives.
        let view = dock.ghost_view().unwrap();
        assert!(view.y < by - 20.0, "starts where it was dropped");
        let mut frames = 0;
        while dock.drag_icon.is_some() {
            dock.tick(1.0 / 60.0);
            frames += 1;
            assert!(frames < 60, "never landed");
        }
        assert!(dock.ghost_view().is_none());
        assert!(frames > 8, "a visible flight, {frames} frames");
    }

    #[test]
    fn the_whole_window_takes_the_mouse_while_dragging() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let (x0, y0) = icon_center(&dock, 0);
        dock.begin_drag(0, x0, y0);
        let hot = dock.hot_rect();
        assert_eq!((hot.top, hot.bottom), (0.0, HEADROOM + BAR_HEIGHT));
        assert_eq!((hot.left, hot.right), (0.0, 1000.0));
        dock.end_drag();
        settle(&mut dock);
        assert!(dock.hot_rect().left > 0.0, "back to the bar");
    }

    // ---- Right-click menu (2.6) ----

    #[test]
    fn menu_pin_slides_a_running_app_to_the_end_of_the_pins() {
        let mut dock = dock_with(&["a"], &["x", "y"]);
        let f = dock.menu_facts(2).unwrap();
        assert!(!f.pinned && f.windows.len() == 1 && f.can_launch);
        let saved = dock.pin(2).unwrap();
        assert_eq!(pin_names(&saved), ["a", "y"]);
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\y.exe", r"c:\x.exe"]);
        // It moved one slot left — sliding, not jumping.
        assert!(dock.groups[1].shift.value() > 1.0);
        settle(&mut dock);
        assert!(dock.menu_facts(1).unwrap().pinned);
        assert!(dock.pin(1).is_none(), "already pinned");
    }

    #[test]
    fn menu_unpin_keeps_running_apps_and_drops_closed_ones() {
        let mut dock = dock_with(&["a", "b"], &["b"]);
        assert_eq!(pin_names(&dock.unpin(1).unwrap()), ["a"]);
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe"]);
        assert!(dock.groups[1].pin.is_none() && !dock.groups[1].leaving);
        assert_eq!(pin_names(&dock.unpin(0).unwrap()), Vec::<&str>::new());
        assert!(dock.groups[0].leaving, "not running: shrinks away");
        assert_eq!(dock.index_of(r"c:\a.exe"), None);
        assert_eq!(dock.index_of(r"c:\b.exe"), Some(1));
    }

    #[test]
    fn menu_opens_above_the_icon() {
        let dock = dock_with(&["a", "b"], &[]);
        let f = dock.menu_facts(1).unwrap();
        let (x, y) = icon_center(&dock, 1);
        assert!((f.anchor.0 - x).abs() < 0.01);
        assert!(f.anchor.1 < y && f.anchor.1 > dock.bar_origin().1 - 1.0);
        assert!(f.windows.is_empty() && f.pinned);
    }

    // ---- Start button (3.1) ----

    fn ox_of(dock: &Dock) -> f32 {
        dock.bar_origin().0
    }

    #[test]
    fn start_comes_first_and_owns_its_slot() {
        let mut dock = dock_with(&["a", "b"], &[]);
        dock.magnify.snap(0.0);
        dock.place();
        assert_eq!(dock.start.left, SIDE_PAD);
        assert_eq!(dock.shown[0].left, FIRST_APP_LEFT);
        // Bar = padding + Start + 2 icons.
        assert_eq!(
            dock.rest_width,
            SIDE_PAD * 2.0 + 3.0 * SLOT - SPACING + SEARCH_W + SPACING
        );
        // The Search pill sits between Start and the apps.
        let search = ox_of(&dock) + SIDE_PAD + SLOT + SEARCH_W / 2.0;
        assert!(dock.search_hit(search) && !dock.start_hit(search));
        assert_eq!(dock.hit_test(search), None);
        let ox = dock.bar_origin().0;
        let start_center = ox + SIDE_PAD + ICON / 2.0;
        assert!(dock.start_hit(start_center));
        assert_eq!(dock.hit_test(start_center), None);
        let first_icon = ox + FIRST_APP_LEFT + ICON / 2.0;
        assert!(!dock.start_hit(first_icon));
        assert_eq!(dock.hit_test(first_icon), Some(0));
    }

    #[test]
    fn start_magnifies_like_an_icon() {
        let mut dock = dock_with(&["a", "b"], &[]);
        let x = dock.bar_origin().0 + SIDE_PAD + ICON / 2.0;
        dock.pointer = x;
        dock.magnify.snap(1.0);
        dock.place();
        assert!((dock.start.size - ICON * 1.75).abs() < 0.01);
        assert!(dock.start_hit(x));
    }

    #[test]
    fn start_pill_shows_while_start_is_open() {
        let mut dock = dock_with(&["a"], &[]);
        let mut t = tracker(&[]);
        t.start_open = true;
        assert_eq!(dock.update(&t), Change::Repaint);
        settle(&mut dock);
        assert_eq!(dock.start_pill.value(), PILL_FOCUSED_WIDTH);
        t.start_open = false;
        assert_eq!(dock.update(&t), Change::Repaint);
        settle(&mut dock);
        assert_eq!(dock.start_pill.value(), 0.0);
    }

    #[test]
    fn flashing_window_glows_until_it_gets_the_focus() {
        let mut dock = Dock::default();
        let mut t = tracker(&["a", "b"]);
        dock.update(&t);
        settle(&mut dock);
        let b = HWND(2 as *mut _);

        assert!(dock.flash(b));
        dock.tick(ALERT_PULSE_PERIOD / 2.0); // top of the first pulse
        assert!(dock.groups[1].glow() > ALERT_STEADY);
        assert_eq!(dock.groups[0].glow(), 0.0, "only the flashing app");
        settle(&mut dock); // pulses end: the frames stop...
        assert!(
            (dock.groups[1].glow() - ALERT_STEADY).abs() < 1e-4,
            "...but it stays lit"
        );
        assert_eq!(dock.groups[1].pill_width.value(), PILL_FOCUSED_WIDTH);
        // It keeps blinking (an app flashing until it's looked at): no new pulse, no frames.
        assert!(!dock.flash(b));
        assert!(!dock.tick(1.0 / 60.0));

        t.foreground = Some(b);
        dock.update(&t);
        settle(&mut dock);
        assert_eq!(dock.groups[1].glow(), 0.0, "focus ends it");
        assert!(dock.attention.is_empty());

        // The focused window flashing doesn't light anything.
        assert!(!dock.flash(b));
    }

    #[test]
    fn flash_stops_on_a_redraw_but_not_on_a_retitle() {
        let mut dock = Dock::default();
        let mut t = tracker(&["a"]);
        dock.update(&t);
        let a = t.windows[0].hwnd;
        dock.flash(a);

        // Blinking: "off", then "on" again before it settles → still lit.
        assert!(dock.flash_maybe_off(a, "a"));
        dock.flash(a);
        assert!(!dock.settle_flash_off());
        assert_eq!(dock.attention, [a]);

        // A new title isn't a flash stopping.
        assert!(!dock.flash_maybe_off(a, "(1) a"));
        t.windows[0].title = "(1) a".into();
        dock.update(&t);
        assert_eq!(dock.attention, [a]);

        // "Off" with nothing after it: FLASHW_STOP.
        assert!(dock.flash_maybe_off(a, "(1) a"));
        assert!(dock.settle_flash_off());
        assert!(dock.attention.is_empty());
        settle(&mut dock);
        assert_eq!(dock.groups[0].glow(), 0.0);
    }

    #[test]
    fn clicking_brings_the_window_that_wants_attention() {
        let mut dock = Dock::default();
        dock.update(&tracker(&["a", "a"])); // one app, two windows (handles 1 and 2)
        assert!(matches!(dock.click(0, false), Some(Action::Activate(h)) if h.0 as usize == 1));
        dock.flash(HWND(2 as *mut _));
        assert!(matches!(dock.click(0, false), Some(Action::Activate(h)) if h.0 as usize == 2));
    }

    // ---- Sections (4.1) ----

    /// A settled dock with these sections (pins; `true` = gets the running apps) and running
    /// apps.
    fn dock_sections(sections: &[(&[&str], bool)], running: &[&str]) -> Dock {
        let mut dock = dock_with(&[], &[]);
        dock.set_sections(
            sections
                .iter()
                .enumerate()
                .map(|(i, (pins, gets_running))| Section {
                    name: format!("s{i}"),
                    running: *gets_running,
                    items: pins.iter().map(|a| Item::App(pin(a))).collect(),
                })
                .collect(),
        );
        dock.update(&tracker(running));
        settle(&mut dock);
        dock
    }

    #[test]
    fn a_divider_sits_between_sections_with_room_on_both_sides() {
        let one = dock_sections(&[(&["a", "b", "c"], true)], &[]);
        let two = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
        assert!(one.dividers.is_empty());
        assert_eq!(two.dividers, [(2, 1.0)]);
        assert_eq!(two.rest_width, one.rest_width + DIVIDER);
        let gap = two.groups[2].rest_left - (two.groups[1].rest_left + ICON);
        assert_eq!(gap, SPACING + DIVIDER);
        // Empty sections take no room and get no divider.
        let empty = dock_sections(&[(&["a", "b", "c"], true), (&[], false)], &[]);
        assert!(empty.dividers.is_empty());
    }

    #[test]
    fn running_apps_go_to_the_end_of_their_section() {
        let dock = dock_sections(&[(&["a"], false), (&["b"], true), (&["c"], false)], &["x"]);
        assert_eq!(
            ids(&dock),
            [r"c:\a.exe", r"c:\b.exe", r"c:\x.exe", r"c:\c.exe"]
        );
        assert_eq!(
            dock.dividers.iter().map(|d| d.0).collect::<Vec<_>>(),
            [1, 3]
        );
        // No section says so: the first one gets them.
        let dock = dock_sections(&[(&["a"], false), (&["b"], false)], &["x"]);
        assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
    }

    #[test]
    fn a_divider_shrinks_away_with_its_sections_last_icon() {
        let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
        let width = dock.rest_width;
        dock.unpin(2); // c isn't running: it shrinks away, and its divider with it
        dock.tick(0.1);
        let (_, weight) = dock.dividers[0];
        assert!(weight > 0.0 && weight < 1.0, "{weight}");
        settle(&mut dock);
        assert!(dock.dividers.is_empty());
        assert!(dock.rest_width < width - SLOT - DIVIDER + 0.01);
    }

    #[test]
    fn dragging_a_pin_across_a_divider_moves_it_to_that_section() {
        let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
        let (cx, cy) = icon_center(&dock, 2);
        // Onto c's left half: first in the second section.
        let saved = drag_and_drop(&mut dock, 0, cx - 4.0, cy).expect("moved");
        assert_eq!(pin_names(&saved[..1]), ["b"]);
        assert_eq!(pin_names(&saved[1..]), ["a", "c"]);
        assert_eq!(dock.groups[1].section, 1);
        assert_eq!(dock.dividers.iter().map(|d| d.0).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_running_app_dropped_into_another_section_is_pinned_there() {
        let mut dock = dock_sections(&[(&["a"], true), (&["c"], false)], &["x"]);
        assert_eq!(ids(&dock)[1], r"c:\x.exe");
        let (cx, cy) = icon_center(&dock, 2);
        let saved = drag_and_drop(&mut dock, 1, cx + 10.0, cy).expect("pinned");
        assert_eq!(pin_names(&saved[..1]), ["a"]);
        assert_eq!(pin_names(&saved[1..]), ["c", "x"]);
    }

    #[test]
    fn the_section_under_a_drag_doesnt_flip_flop_at_the_divider() {
        let mut dock = dock_sections(&[(&["a", "b"], true), (&["c", "d"], false)], &[]);
        let (x0, y0) = icon_center(&dock, 1);
        dock.begin_drag(1, x0, y0);
        let mut sections = vec![];
        let mut x = x0;
        while x < x0 + 3.0 * SLOT {
            dock.drag_to(x, y0);
            dock.tick(1.0 / 60.0);
            if let Some(Slot::Pin { section, .. }) = dock.drag.as_ref().map(|d| d.slot)
                && sections.last() != Some(&section)
            {
                sections.push(section);
            }
            x += 1.0;
        }
        assert_eq!(sections, [0, 1]);
    }
}
