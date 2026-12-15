//! Widgets (4.2): small live readouts that sit in the dock's sections next to the app icons —
//! CPU now; RAM, network, battery and the rest in Phase 5.
//!
//! A widget only knows what it shows: how often it changes (`every`), how to re-read it
//! (`update`), how wide it is, how to draw itself and what a click does. The dock does the
//! rest — sections, dividers, sliding in and out, hover, hit-testing — exactly as for icons
//! (each widget is one dock tile, see ui/dock/mod.rs). Widgets don't magnify: like the Search
//! pill they keep their size and slide aside, so their text stays crisp (user, 4.2).
//!
//! **The scheduler** (`run_due`) is what keeps widgets cheap. There's one timer for all of
//! them (app/frame.rs `tick_widgets`), set to whenever the next one is due; between those
//! moments the dock sleeps. Widgets due within `SLACK` of each other update together, so five
//! once-a-second widgets cost one wake-up a second, not five. A frame is drawn only if a
//! widget says what it shows changed (12% → 13%), and nothing updates while the dock is
//! hidden behind a fullscreen app.
//!
//! Files:
//!   awake.rs    keep the PC and screen awake, click to toggle (5.11)
//!   bluetooth/  battery of connected Bluetooth devices (5.14)
//!   brightness.rs laptop screen brightness: level line, scroll to change (5.13)
//!   cpu.rs      CPU usage
//!   disk.rs     free space on one drive (5.5)
//!   graph.rs    mini graphs: a short history of readings, drawn as thin bars (5.1)
//!   level.rs    the icon + % + level line look of volume and brightness
//!   media/      now playing + previous / play-pause / next (5.6)
//!   mic.rs      microphone mute: icon, click to toggle (5.12)
//!   net.rs      network up / down speed of the active connection (5.3)
//!   pin.rs      Keep dock up: a pin, click to toggle (user, 2026-12-03)
//!   ram.rs      RAM usage (5.2)
//!   volume.rs   output volume: level line, scroll to change, click to mute (5.7)
//!   unknown.rs  stands in for a widget name this version doesn't know (a typo in the config)

mod awake;
mod bluetooth;
mod brightness;
mod cpu;
pub mod disk;
mod graph;
mod level;
mod media;
mod mic;
mod net;
pub mod pin;
mod ram;
mod unknown;
mod volume;

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use crate::apps::winops::Action;
use crate::render::ink::ink;
use crate::theme::{Role, Tone};

/// One kind of widget. `Box<dyn Widget>` = "some widget, we don't care which": the dock holds
/// them all the same way and calls these methods (Rust picks the right type's version at run
/// time, like a virtual method in C++/Java).
pub trait Widget {
    /// How often `update` should run. ≤ 1 Hz unless there's a good reason (PROJECT_SCOPE §4).
    fn every(&self) -> Duration;
    /// Re-read whatever it shows. Returns true if the drawing changed (= draw a frame).
    fn update(&mut self) -> bool;
    /// Width at rest (logical px); the height is the dock's icon row. Keep it fixed — not
    /// following the text — so the dock doesn't twitch as numbers change.
    fn width(&self) -> f32;
    /// Draw itself into `rect` (surface coordinates, logical px).
    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F);
    /// What a click at `x` (logical px from the widget's left edge) does (`None` = nothing).
    /// Most widgets ignore `x`; one with buttons (media, 5.6) uses it to tell them apart.
    fn click(&self, _x: f32) -> Option<Action> {
        None
    }
    /// The hover label (`None` = no label): details that don't fit in the tile.
    fn hover(&self) -> Option<String> {
        None
    }
    /// Re-read soon after Windows says devices changed (connected, removed).
    fn on_device_change(&self) -> bool {
        false
    }
    /// Re-read right away when something calls `wake()` — for widgets Windows tells about
    /// changes on its own threads (media, 5.6), so they don't have to poll.
    fn on_wake(&self) -> bool {
        false
    }
    /// The scroll wheel turned `notches` over it (positive = up). Returns true if it did
    /// something and what it shows changed (→ redraw). Most widgets ignore it.
    fn scroll(&mut self, _notches: i32) -> bool {
        false
    }
    /// Something worth an emote happened since the last call (6.7: the CPU widget saw the CPU
    /// flat out). Asked after each `update`; true once per event.
    fn take_alarm(&mut self) -> bool {
        false
    }
    /// Whether its mini graph is shown; `None` = it has no graph (no "Show graph" menu item).
    fn graph(&self) -> Option<bool> {
        None
    }
    /// Show or hide the mini graph (from the config, or the menu).
    fn set_graph(&mut self, _on: bool) {}
    /// The drive it shows, e.g. "C" (`None` = not a disk widget: no "Drive" menu).
    fn drive(&self) -> Option<String> {
        None
    }
    /// Show drive `letter` ("" = the Windows drive), from the config or the menu.
    fn set_drive(&mut self, _letter: &str) {}
    /// Its one-line form in the top bar (8.0c, user: "toned down" — no graph, no plate, no
    /// magnification): a few pieces left to right, e.g. "CPU" + "7%". Fixed widths, so the bar
    /// doesn't twitch as numbers change.
    fn compact(&self) -> Vec<Piece> {
        vec![Piece::new("?", Text::Value, 14.0)]
    }
    /// A click on the one-line form at `x` (from its left edge). Most widgets do what a click on
    /// their dock tile does; the media widget's single button is told apart here.
    fn compact_click(&self, _x: f32) -> Option<Action> {
        self.click(self.width() / 2.0)
    }
}

/// One piece of a widget's one-line form (8.0c): text in a shared style, maybe in its own
/// colour, in a box `width` logical px wide.
pub struct Piece {
    pub text: String,
    pub style: Text,
    pub tone: Option<Tone>,
    pub width: f32,
}

impl Piece {
    pub fn new(text: impl Into<String>, style: Text, width: f32) -> Self {
        Self {
            text: text.into(),
            style,
            tone: None,
            width,
        }
    }

    /// The same in another colour (a low battery in amber, a muted mic in red).
    pub fn tinted(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }
}

/// Space between the pieces of a one-line form.
pub const PIECE_GAP: f32 = 4.0;

/// How wide a one-line form is.
pub fn compact_width(pieces: &[Piece]) -> f32 {
    let gaps = pieces.len().saturating_sub(1) as f32 * PIECE_GAP;
    pieces.iter().map(|p| p.width).sum::<f32>() + gaps
}

/// "7%", or "–" before the first reading.
pub fn percent(p: Option<u32>) -> String {
    p.map_or_else(|| "–".to_owned(), |p| format!("{p}%"))
}

/// Added to the hover label of widgets the scroll wheel changes (user, after 6.5).
pub const SCROLL_HINT: &str = " · scroll to change";

/// Every widget there is: (config name, menu label) — the "Add widget" menu (4.4c). Add new
/// widgets here *and* in `create`.
pub const KNOWN: &[(&str, &str)] = &[
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("net", "Network speed"),
    ("disk", "Disk space"),
    ("bluetooth", "Bluetooth battery"),
    ("media", "Now playing"),
    ("volume", "Volume"),
    ("mic", "Microphone mute"),
    ("awake", "Keep awake"),
    ("brightness", "Screen brightness"),
    ("pin", "Keep dock up"),
];

/// How wide the widget `name` starts out (graphs off, one Bluetooth column) — for "Add
/// widget ▸", greyed out when it wouldn't fit (6.0). Making one is cheap: widgets only start
/// watching the system on their first update.
pub fn new_width(name: &str) -> f32 {
    create(name).width()
}

/// Make the widget called `name` in the config. Unknown names get a "?" stand-in, so a typo
/// shows up in the dock (and stays in the file) instead of silently vanishing.
pub fn create(name: &str) -> Box<dyn Widget> {
    match name {
        "cpu" => Box::new(cpu::Cpu::default()),
        "ram" => Box::new(ram::Ram::default()),
        "net" => Box::new(net::Net::default()),
        "disk" => Box::new(disk::Disk::default()),
        "bluetooth" => Box::new(bluetooth::Bluetooth::default()),
        "media" => Box::new(media::Media::default()),
        "volume" => Box::new(volume::Volume::default()),
        "mic" => Box::new(mic::Mic::default()),
        "awake" => Box::new(awake::Awake::default()),
        "brightness" => Box::new(brightness::Brightness::default()),
        "pin" => Box::new(pin::Pin::default()),
        _ => {
            eprintln!(
                "unknown widget {name:?} in the config \
                 (known: cpu, ram, net, disk, bluetooth, media, volume, mic, awake, brightness, pin)"
            );
            Box::new(unknown::Unknown)
        }
    }
}

/// A widget in the dock, plus when it's next due for an update.
pub struct Live {
    pub widget: Box<dyn Widget>,
    due: Instant,
    /// Goes up whenever what the widget shows may have changed: it was re-read, scrolled,
    /// clicked or re-configured. The dock keeps a cached picture of each widget (6.0a) and
    /// redraws it only when this moved. A `Cell` so it can go up through `&self` too (a click
    /// only borrows the dock).
    revision: Cell<u64>,
}

impl Live {
    /// Due right away: a new widget gets its first reading at the next scheduler run.
    pub fn new(widget: Box<dyn Widget>, now: Instant) -> Self {
        Self {
            widget,
            due: now,
            revision: Cell::new(0),
        }
    }

    /// What the widget shows may have changed: its cached picture is redrawn.
    pub fn touch(&self) {
        self.revision.set(self.revision.get() + 1);
    }

    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Update it by `at` at the latest (e.g. devices changed: re-read soon).
    pub fn due_by(&mut self, at: Instant) {
        self.due = self.due.min(at);
    }
}

/// Posted to the dock window by `wake`: widgets with `on_wake` should re-read now.
pub const WAKE_MSG: u32 = WM_APP + 9;

/// The dock window, for `wake` (a raw number: window handles aren't thread-safe in Rust).
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// A WAKE_MSG is already on its way: a burst of wakes costs one re-read.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// Where `wake` posts to (the dock window, at start-up).
pub fn set_target(hwnd: HWND) {
    TARGET.store(hwnd.0 as isize, Ordering::SeqCst);
}

/// Ask the dock to update the `on_wake` widgets soon. Safe from any thread: it only posts a
/// message (and only one until the dock has handled it).
pub fn wake() {
    if WAKE_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let hwnd = HWND(TARGET.load(Ordering::SeqCst) as *mut _);
    let posted = !hwnd.is_invalid()
        && unsafe { PostMessageW(Some(hwnd), WAKE_MSG, WPARAM(0), LPARAM(0)) }.is_ok();
    if !posted {
        WAKE_PENDING.store(false, Ordering::SeqCst);
    }
}

/// The dock got WAKE_MSG: the next `wake` posts a new one.
pub fn woken() {
    WAKE_PENDING.store(false, Ordering::SeqCst);
}

/// Widgets due within this of each other update in the same wake-up.
const SLACK: Duration = Duration::from_millis(250);

/// Update every widget that's due (or due within `SLACK`). Returns whether any of them changed
/// what it shows, and when the next one is due (`None` = there are no widgets: no timer).
pub fn run_due<'a>(
    widgets: impl IntoIterator<Item = &'a mut Live>,
    now: Instant,
) -> (bool, Option<Instant>) {
    let mut changed = false;
    let mut next: Option<Instant> = None;
    for live in widgets {
        if live.due <= now + SLACK {
            // Touched even if `update` says "no change": a re-read is the moment a widget's
            // state can move, so the cache never trusts a widget's own bookkeeping. (An
            // unchanged widget asks for no frame, so its redraw waits for one anyway.)
            live.touch();
            changed |= live.widget.update();
            live.due = now + live.widget.every();
        }
        next = Some(next.map_or(live.due, |n| n.min(live.due)));
    }
    (changed, next)
}

/// Text styles widgets use, so they all match: a small dim label ("CPU") and the value
/// ("12%"). Colours become theme tokens in 6.1.
#[derive(Clone, Copy)]
pub enum Text {
    Label,
    Value,
    /// An icon: a character of Windows' icon font (e.g. a headphones sign), label-sized.
    Icon,
    /// A smaller value, for two values stacked (network ↑ / ↓).
    Small,
    /// A button's icon (media previous / play / next), bigger than `Icon`.
    Button,
    /// One line of left-aligned text, cut off with "…" when it doesn't fit (a song title).
    Line,
}

const LABEL_COLOUR: Tone = (Role::Ink, 0.6);
const VALUE_COLOUR: Tone = (Role::Ink, 0.95);
const ICON_COLOUR: Tone = (Role::Ink, 0.8);
const SMALL_COLOUR: Tone = (Role::Ink, 0.9);
const BUTTON_COLOUR: Tone = (Role::Ink, 0.9);
const LINE_COLOUR: Tone = (Role::Ink, 0.9);

/// The widgets' fonts (DirectWrite text formats), made once by the dock on its first paint.
pub struct Fonts {
    label: IDWriteTextFormat,
    value: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    small: IDWriteTextFormat,
    button: IDWriteTextFormat,
    line: IDWriteTextFormat,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        Self::build(false)
    }

    /// The top bar's (8.0c): one size up to match its clock, and text starts at the left of its
    /// box (numbers line up after their label) — icons stay centred.
    pub fn bar() -> Result<Self> {
        Self::build(true)
    }

    fn build(bar: bool) -> Result<Self> {
        let sizes: [f32; 6] = if bar {
            [11.0, 12.0, 12.0, 11.0, 13.0, 12.0]
        } else {
            [9.0, 13.0, 11.0, 10.5, 13.0, 11.0]
        };
        let [label, value, icon, small, button, line] = sizes;
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // Windows 11's icon font; Windows 10 has the same icons under another name.
            let icons = if has_font(&dwrite, w!("Segoe Fluent Icons")) {
                w!("Segoe Fluent Icons")
            } else {
                w!("Segoe MDL2 Assets")
            };
            let format = |family, weight, size| -> Result<IDWriteTextFormat> {
                let f = dwrite.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            // A line that ends in "…" when too long: left-aligned, trimmed per character.
            // The theme's text font (6.1); the icon font is Windows' own.
            let font = crate::theme::font();
            let text = PCWSTR(font.as_ptr()); // borrows `font`, which lives to the end
            let line = format(text, DWRITE_FONT_WEIGHT_SEMI_BOLD, line)?;
            line.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let ellipsis = dwrite.CreateEllipsisTrimmingSign(&line)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            line.SetTrimming(&trimming, &ellipsis)?;
            let fonts = Self {
                label: format(text, DWRITE_FONT_WEIGHT_SEMI_BOLD, label)?,
                value: format(text, DWRITE_FONT_WEIGHT_SEMI_BOLD, value)?,
                icon: format(icons, DWRITE_FONT_WEIGHT_NORMAL, icon)?,
                small: format(text, DWRITE_FONT_WEIGHT_SEMI_BOLD, small)?,
                button: format(icons, DWRITE_FONT_WEIGHT_NORMAL, button)?,
                line,
            };
            if bar {
                for f in [&fonts.label, &fonts.value, &fonts.small] {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                }
            }
            Ok(fonts)
        }
    }
}

/// Whether the system has the font `family` installed.
pub(crate) fn has_font(dwrite: &IDWriteFactory, family: PCWSTR) -> bool {
    unsafe {
        let mut fonts = None;
        if dwrite.GetSystemFontCollection(&mut fonts, false).is_err() {
            return false;
        }
        let (mut index, mut exists) = (0u32, BOOL::default());
        fonts.is_some_and(|f| {
            f.FindFamilyName(family, &mut index, &mut exists).is_ok() && exists.as_bool()
        })
    }
}

/// What a widget draws with: a drawing surface, one brush, the shared fonts. Widgets go
/// through these helpers rather than raw Direct2D, so the look stays consistent (and the
/// theme engine, 6.1, has one place to hook in).
///
/// The surface is a plain `ID2D1RenderTarget` — the base type of both the dock's GPU context
/// and the drag window's CPU target — so the same widget can draw itself in either (4.4: a
/// dragged widget rides in the drag window).
pub struct Canvas<'a> {
    pub dc: &'a ID2D1RenderTarget,
    pub brush: &'a ID2D1SolidColorBrush,
    pub fonts: &'a Fonts,
}

impl Canvas<'_> {
    /// `text` centred in `rect`, in one of the shared styles.
    pub fn text(&self, text: &str, style: Text, rect: D2D_RECT_F) {
        let (format, colour) = self.style(style);
        self.text_in(text, format, ink(colour.0, colour.1), rect);
    }

    /// `text` in one of the shared styles but another colour (e.g. a low battery in amber).
    pub fn text_tinted(&self, text: &str, style: Text, colour: Tone, rect: D2D_RECT_F) {
        let (format, _) = self.style(style);
        self.text_in(text, format, ink(colour.0, colour.1), rect);
    }

    /// One piece of a widget's one-line form (8.0c) in `rect`.
    pub fn piece(&self, piece: &Piece, rect: D2D_RECT_F) {
        let (format, usual) = self.style(piece.style);
        let (role, a) = piece.tone.unwrap_or(usual);
        self.text_in(&piece.text, format, ink(role, a), rect);
    }

    /// A style's font and its usual colour.
    fn style(&self, style: Text) -> (&IDWriteTextFormat, Tone) {
        match style {
            Text::Label => (&self.fonts.label, LABEL_COLOUR),
            Text::Value => (&self.fonts.value, VALUE_COLOUR),
            Text::Icon => (&self.fonts.icon, ICON_COLOUR),
            Text::Small => (&self.fonts.small, SMALL_COLOUR),
            Text::Button => (&self.fonts.button, BUTTON_COLOUR),
            Text::Line => (&self.fonts.line, LINE_COLOUR),
        }
    }

    fn text_in(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        colour: D2D1_COLOR_F,
        rect: D2D_RECT_F,
    ) {
        unsafe {
            self.brush.SetColor(&colour);
            self.dc.DrawText(
                &HSTRING::from(text),
                format,
                &rect,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

/// Split a widget's rect into the label line (top) and the value line (bottom) of the
/// "label over value" look (user, 4.2).
pub fn label_over_value(rect: D2D_RECT_F) -> (D2D_RECT_F, D2D_RECT_F) {
    let split = rect.top + 12.0;
    (
        D2D_RECT_F {
            bottom: split,
            ..rect
        },
        D2D_RECT_F {
            top: split - 1.0,
            ..rect
        },
    )
}

#[cfg(test)]
mod tests;
