//! The dock's contents: its sections' pins and widgets (config order), plus the other running
//! apps in first-seen order — one icon per app. Each of those is a `Tile`: an app icon or a
//! widget (4.2). Tiles share everything about being in the dock (sections, sliding in and
//! out, hover, hit-testing); widgets are just wider, don't magnify, and draw themselves.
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
//! Two layouts exist at once: the *rest* layout (`Tile::x`, where icons sit unmagnified)
//! and the *shown* layout (`Dock::shown`, magnified), recomputed from the rest layout and the
//! pointer every frame. The pointer is measured against the rest layout (stable: it doesn't
//! move as icons grow), hit-testing against the shown one (what the user sees).
//!
//! Dragging (2.5): press on an icon and move — the icon lifts into its own little window
//! (ghost.rs) and follows the mouse, while a gap opens in the dock where it would land. Drop
//! it among the pins to reorder, or across a divider into another section (4.1); a running,
//! unpinned app goes anywhere too but stays unpinned — dragging never pins (the right-click
//! menu does), and its spot lasts while it's open (4.4b, arrange.rs); drag a pin or widget a
//! bar's height above the dock and it turns see-through — let go to unpin / remove it, in a
//! puff of dust. The app saves the new sections. Whenever icons change places in the list, they
//! *slide* to their new spots (`Tile::shift`, see `rebuild`) instead of jumping.
//!
//! Files: this one has the constants and the types (so every file below can use their
//! fields); the behaviour is split by area —
//!   model.rs     sections + windows → icons, animation targets, `tick`
//!   layout.rs    rest / magnified layout, dividers, hit-testing, window region
//!   actions.rs   clicks, pin / unpin, facts for menus and previews
//!   drag.rs      drag and drop
//!   effects.rs   where anime effects play: clicked tiles, Start, Search (6.3+, anim/fx)
//!   arrange.rs   where dragged running apps sit (in memory, while they're open)
//!   attention.rs flashing windows (3.10)
//!   folders.rs   collapsed sections (4.3): folder tiles, collapse / expand, names on hover
//!   left.rs      the left island (6.7b): a section of its own at the screen's left edge
//!   sections.rs  menu edits (4.4c): add widget, new / rename / move / delete section
//!   tile.rs      one tile's state, launch bounce, matching pins to programs
//!   paint.rs     drawing
//!   tests/       unit tests, one file per area

mod actions;
mod arrange;
mod attention;
mod drag;
mod effects;
mod folders;
mod layout;
mod left;
mod model;
mod paint;
mod sections;
#[cfg(test)]
mod tests;
mod tile;

pub use effects::{DockFx, FxSpot, Press};
pub use sections::NAME_MAX;
// Shared with the other dock files (they all `use super::*`).
use tile::{pin_id, pin_runs};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::anim::dust::{self, Puffs};
use crate::anim::{Spring, Squash, Tween, ease_out_cubic};
use crate::apps::icons::{self, Pixels};
use crate::apps::tracker::{AppWindow, Tracker, is_path_id};
use crate::apps::winops::Action;
use crate::config::{Item, Pin, Section, WidgetItem};
use crate::render::cache::Cached;
use crate::render::ink::ink;
use crate::theme::{self, Role, Tone};
use crate::ui::ghost;
use crate::widgets;

// Sizes in logical pixels.
/// Height of the bar itself — same as Windows 11's own taskbar (was 56 until 2.2; the user
/// found icons too big once magnified).
pub const BAR_HEIGHT: f32 = 48.0;
/// Transparent space above the bar inside our window, for magnified icons to grow into
/// (1.9 spike: the window is taller than the reserved strip; see app/frame.rs `layout`).
/// Fits the largest magnification (24 × 2.5 = 60 tall, minus the 34 below the icon top) —
/// and since 6.3 the click effects flying up out of an icon (was 32: the first, small test
/// burst was "so minimal", user). Only the window region takes clicks, so the extra space
/// stays click-through; its cost is a taller GPU surface (~1 MB).
pub const HEADROOM: f32 = 96.0;
pub(crate) const ICON: f32 = 24.0; // like Windows 11's taskbar (was 32 until 2.2)
const SPACING: f32 = 14.0; // between icons
/// Room between the dock and the status island when the dock has to slide left (6.0).
const ISLAND_GAP: f32 = 8.0;
/// The closest the dock comes to the screen's left edge (6.0).
const EDGE_MARGIN: f32 = 6.0;
/// Most secant steps when finding the magnification peak under the pointer (`place`); it
/// usually settles in 2–3.
const PEAK_STEPS: usize = 6;
const SIDE_PAD: f32 = 12.0; // bar edge to first/last icon
const ICON_TOP: f32 = 10.0; // icon occupies 10..34; the pill sits below it
const PILL_CENTER_Y: f32 = 41.0;
const PILL_HEIGHT: f32 = 3.0;
const PILL_RUNNING_WIDTH: f32 = 6.0;
const PILL_FOCUSED_WIDTH: f32 = 16.0;
/// Hover highlight extends this far around the icon.
pub(crate) const HOVER_PAD: f32 = 6.0;
/// A tile's plate (6.8d) extends this far around an icon (at its unmagnified size; it grows
/// with it): 34 px plates in 38 px slots.
const PLATE_PAD: f32 = 5.0;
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

// Colours: roles the theme fills in (6.1), with how strongly each is painted.
const PILL_RUNNING: Tone = (Role::Ink, 0.45);
pub const PILL_FOCUSED: Tone = (Role::Accent, 1.0);
const HOVER: Tone = (Role::Ink, 0.10);
const DIVIDER_LINE: Tone = (Role::Ink, 0.30);

/// Attention (3.10): an app flashed its window (`FlashWindowEx` — a new chat message, a
/// finished download). Its icon gets an amber glow behind it that pulses `ALERT_PULSES` times,
/// then stays softly lit — no more frames — until that window gets the focus. The pill turns
/// amber too. Theme-neutral for now; the anime theme adds an emote mark in 6.7.
const ALERT_GLOW: Role = Role::Warn;
const ALERT_PILL: Tone = (Role::Warn, 1.0);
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

/// One thing in the dock row: an app's icon, a widget (then `widget` is set), a collapsed
/// section's folder (then `folder` is set), or an empty section's drop slot while dragging
/// (`drop_slot`). Widgets, folders and slots leave the app fields empty: no pin, no windows,
/// no icon.
struct Tile {
    /// Identity: the pin's app ID (or exe) for pins, the windows' app ID otherwise;
    /// `widget:<name>` (`widget:<name>#2`, ... for more of the same) for widgets.
    app_id: String,
    exe_path: String,
    /// Set for pinned apps; they stay in the dock with no windows open.
    pin: Option<Pin>,
    /// Set for widgets (4.2).
    widget: Option<WidgetTile>,
    /// Set for a collapsed section's folder tile (4.3).
    folder: Option<Folder>,
    /// An empty section's place to drop into, shown only while dragging (`slot:<section>`;
    /// see `Dock::add_drop_slots`). Never saved.
    drop_slot: bool,
    /// In a collapsed section: shrunk away behind the section's folder tile, not clickable.
    /// Kept in the list (not dropped) so its icon, windows and widget state stay known.
    folded: bool,
    /// Which section (4.1) it's in: an index into `Dock::sections`. Tiles are kept in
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
    /// The outline `icon` was made with (6.8b): (thickness in the icon's pixels, colour);
    /// 0 thick = plain. A theme with another outline re-makes it from `pixels`.
    icon_edge: (f32, u32),
    /// How far the outline sticks out of the icon's square on each side, as a share of the
    /// icon's width (`icon` is that much bigger; drawn that much bigger around its rect).
    icon_pad: f32,
    /// An unpinned app whose last window closed: kept in the list while it shrinks away,
    /// not clickable, dropped by the next `update` once `presence` reaches 0.
    leaving: bool,
    /// Launch bounce in progress (clicked to start; hops until its window shows up).
    bounce: Option<Bounce>,
    /// Squash & stretch while pressed / just let go (6.4).
    squash: Squash,
    /// When it was last clicked to launch (6.5): its window showing up then isn't "opened from
    /// elsewhere" (see `DockFx`).
    launched_at: Option<std::time::Instant>,

    // Animated (see anim/mod.rs). Targets are set in `update` / `set_hovered`, values are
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

/// A widget tile's widget, and the config item it came from (written back when the dock saves
/// its sections).
struct WidgetTile {
    item: WidgetItem,
    live: widgets::Live,
    /// Its last drawing (6.0a), redrawn when `live.revision()` moves.
    cache: Cached<u64>,
    /// The same drawing at the magnification's peak size, pasted (shrunk) while it's
    /// magnified, so it stays sharp; made on its first hover (6.7c).
    big: Cached<(u64, u32)>,
}

/// A collapsed section's tile (4.3): a mini grid of the section's first four tiles. The
/// pictures are refreshed before each paint (`Dock::fill_folders`); `None` = a widget or an
/// app without an icon (drawn as a little blank square).
struct Folder {
    minis: Vec<Option<ID2D1Bitmap1>>,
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

/// Where an icon is drawn right now (bar coordinates, logical px): magnified size and the
/// left edge after neighbours made room.
#[derive(Clone, Copy, Debug)]
struct Place {
    left: f32,
    size: f32,
    /// How magnified it is: `size` over its unmagnified width (1 = not at all). A widget is
    /// scaled by it as a whole (it's wider than tall, so `size` alone doesn't say).
    mag: f32,
    /// Launch bounce: how far the icon is lifted off its resting spot.
    lift: f32,
    /// Pop-in scale of the icon itself (the slot is `size` wide regardless).
    pop: f32,
    /// Squash & stretch (6.4): width and height multipliers, (1, 1) at rest. Only the
    /// painting uses them (`Place::squashed`); hit-testing, menus and effects go by the
    /// icon at rest (`drawn`).
    squash: (f32, f32),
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
    /// The app answered (a window, or the focus): the bounce ends happy. Not answered by the
    /// time it lands = it gave up (6.7: sweat drop).
    answered: bool,
    /// Windows refused to start it (`Dock::launch_failed`): land now, sweating.
    failed: bool,
}

/// What a right-click menu shows for one tile (see `Dock::menu_facts`).
pub struct MenuFacts {
    pub app_id: String,
    /// An app (launch / pin / close items); false for widgets and folders.
    pub app: bool,
    /// A widget ("Remove widget").
    pub widget: bool,
    /// Its section's name, and whether that's collapsed ("Collapse Dev" / "Expand Dev").
    pub section: String,
    pub collapsed: bool,
    /// "Expand" can open it (a section folded for room may have no room to open, 6.0).
    pub can_expand: bool,
    /// Per `widgets::KNOWN` entry: it would fit in this section ("Add widget ▸", 6.0).
    pub widget_fits: Vec<bool>,
    /// Which section it is (0 = first) and how many the dock has (not counting the left
    /// island): "Move left / right", "Delete section" (4.4c).
    pub section_at: usize,
    pub sections: usize,
    /// It's on the left island (6.7b): its section can't be moved or deleted.
    pub left: bool,
    /// "Move to new section" makes sense (see `Dock::can_split`).
    pub can_split: bool,
    /// A widget with a mini graph: whether it's shown ("Show graph" ✓, 5.3).
    pub graph: Option<bool>,
    /// A disk widget: its drive ("Drive ▸" ✓, 5.5).
    pub drive: Option<String>,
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
    /// Into a section, at this position (counting that section's other pins and widgets).
    Pin { section: usize, at: usize },
    /// A running, unpinned app (4.4b): into a section, at this position (counting all of that
    /// section's other tiles — it can sit between running apps too). Not saved.
    Spot { section: usize, at: usize },
    /// An unpinned app's own place (where it was before the drag): no change.
    Home,
    /// Off the dock (pins and widgets only): unpin / remove.
    Off,
}

/// A drag in progress: the mouse button is held on a lifted icon.
struct Drag {
    /// The dragged app (its tile's `app_id`).
    app_id: String,
    /// Saved in a section (a pin or a widget): it can move between sections, or go off
    /// the dock. A running app that isn't pinned only goes back to its place.
    item: bool,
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
    /// The pixel size the icons were fetched at: a new drawing DPI (display scaling, or the
    /// floating modes' dock size, 7.1b) fetches them again so they stay sharp.
    icons_px: i32,
    /// Dividers between sections, from `place`: (index of the first icon after it, how much
    /// of it is there 0..1). Kept between frames so its memory is reused.
    dividers: Vec<(usize, f32)>,
    /// The last window list and focus from the tracker: `rebuild` re-derives the icons from
    /// them whenever pins change or a drag moves an icon, not only on window events.
    windows: Vec<AppWindow>,
    foreground: Option<HWND>,
    drag: Option<Drag>,
    /// The order of the tiles at the last drop, (id, section) — where dragged running apps
    /// go back to (arrange.rs). Memory only.
    arranged: Vec<(String, usize)>,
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
    start_squash: Squash,
    /// The logo's shapes (ui/logo.rs), made once on first paint (Direct2D, unit size).
    logo: Vec<(ID2D1Geometry, crate::ui::logo::Paint)>,
    /// The Search pill: left edge as drawn (bar coordinates; slides as Start magnifies),
    /// hover highlight, and the font for its label (made on first paint).
    search_left: f32,
    search_hover: Tween,
    search_squash: Squash,
    search_font: Option<IDWriteTextFormat>,
    /// What's typed into Windows' Search box (6.2, shell/search_box.rs), shown in the pill;
    /// "" = the "Search" placeholder. Bumped `search_rev` on each change (the cache's key).
    search_text: String,
    search_rev: u32,
    /// The Search pill's magnifier and label / typed text, drawn once per change (6.0a).
    search_cache: Cached<u32>,
    /// The icons' plate (6.8d), drawn once at the magnification's peak size and pasted under
    /// every icon (drawing ~30 rounded rectangles a frame cost ~0.5% CPU while animating), and
    /// what it was drawn for: (theme stamp, DPI, peak magnification).
    plate: Option<((u32, f32, u32), ID2D1Bitmap1)>,
    /// The widgets' shared fonts (made on first paint, like `search_font`).
    widget_fonts: Option<widgets::Fonts>,
    /// Bar width at rest (logical px): follows the icons' presence, so it animates with them.
    /// Updated by `place`.
    rest_width: f32,
    /// Set after the first `update`: the dock's initial state appears without animation.
    started: bool,
    tiles: Vec<Tile>,
    /// Index of the tile that has the focused window, if any.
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
    /// Shown (magnified) layout, one per tile; rebuilt by `place`. Kept between frames so
    /// its memory is reused (no allocation per frame).
    shown: Vec<Place>,
    /// Total extra width of the magnified icons: the bar grows by this...
    spread: f32,
    /// ...this much of it to the left (half while centred; all of it against the island, 6.0).
    spread_left: f32,
    /// The left island's magnified icons' extra width (6.7b): it grows rightwards only.
    left_spread: f32,
    /// The bar's right edge must stay left of this (surface x): the status island minus a gap
    /// (6.0). `None` = no limit (tests, or no island).
    right_limit: Option<f32>,
    /// Sections folded because the dock didn't fit (6.0; see folders.rs). Not saved.
    auto_folded: Vec<usize>,
    /// A folded-for-room section the user opened with a click: kept open (folders.rs).
    opened: Option<usize>,
    /// Sections folded or opened by themselves since the app last asked (`take_refolded`):
    /// widgets that came into view need their timer (they aren't updated while folded).
    refolded: bool,
    /// `rebuild` is re-running itself after a re-fit (stops it recursing further).
    refitting: bool,
    /// The mouse is over the dock right now.
    inside: bool,
    /// Hover trail (dust puffs behind a sweeping mouse) switched on.
    trail: bool,
    puffs: Puffs,
    /// Turns the pointer's sweeps into puffs.
    sweep: dust::Sweep,
    /// Effects to play (6.5: windows opened / closed, a drop landed), on which tile; the app
    /// collects them each frame (`take_fx`).
    fx_events: Vec<(crate::anim::fx::Anchor, DockFx)>,
    /// Windows that left for another virtual desktop (6.5): not closed, so no smoke when they
    /// leave and no dust when they come back.
    parked: Vec<HWND>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            icons_px: 0,
            sections: vec![Section::apps(Vec::new()), Section::left_island()],
            dividers: Vec::new(),
            windows: Vec::new(),
            foreground: None,
            drag: None,
            arranged: Vec::new(),
            drag_icon: None,
            poof: Puffs::default(),
            start: Place {
                left: SIDE_PAD,
                size: ICON,
                mag: 1.0,
                lift: 0.0,
                pop: 1.0,
                squash: (1.0, 1.0),
            },
            start_open: false,
            start_pill: Spring::snappy(0.0, PX),
            start_hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
            start_squash: Squash::default(),
            logo: Vec::new(),
            search_left: SIDE_PAD + SLOT,
            search_hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
            search_squash: Squash::default(),
            search_font: None,
            search_text: String::new(),
            search_rev: 0,
            search_cache: Cached::default(),
            plate: None,
            widget_fonts: None,
            rest_width: SIDE_PAD * 2.0 + ICON,
            started: false,
            tiles: Vec::new(),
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
            spread_left: 0.0,
            left_spread: 0.0,
            right_limit: None,
            auto_folded: Vec::new(),
            opened: None,
            refolded: false,
            refitting: false,
            inside: false,
            trail: false,
            puffs: Puffs::default(),
            sweep: dust::Sweep::default(),
            fx_events: Vec::new(),
            parked: Vec::new(),
        }
    }
}
