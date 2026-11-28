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
//!   bluetooth.rs battery of connected Bluetooth devices (5.14)
//!   cpu.rs      CPU usage
//!   disk.rs     free space on one drive (5.5)
//!   graph.rs    mini graphs: a short history of readings, drawn as thin bars (5.1)
//!   net.rs      network up / down speed of the active connection (5.3)
//!   ram.rs      RAM usage (5.2)
//!   unknown.rs  stands in for a widget name this version doesn't know (a typo in the config)

mod bluetooth;
mod cpu;
pub mod disk;
mod graph;
mod net;
mod ram;
mod unknown;

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use crate::apps::winops::Action;
use crate::render::rgba;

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
    /// What a click does (`None` = nothing).
    fn click(&self) -> Option<Action> {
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
}

/// Every widget there is: (config name, menu label) — the "Add widget" menu (4.4c). Add new
/// widgets here *and* in `create`.
pub const KNOWN: &[(&str, &str)] = &[
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("net", "Network speed"),
    ("disk", "Disk space"),
    ("bluetooth", "Bluetooth battery"),
];

/// Make the widget called `name` in the config. Unknown names get a "?" stand-in, so a typo
/// shows up in the dock (and stays in the file) instead of silently vanishing.
pub fn create(name: &str) -> Box<dyn Widget> {
    match name {
        "cpu" => Box::new(cpu::Cpu::default()),
        "ram" => Box::new(ram::Ram::default()),
        "net" => Box::new(net::Net::default()),
        "disk" => Box::new(disk::Disk::default()),
        "bluetooth" => Box::new(bluetooth::Bluetooth::default()),
        _ => {
            eprintln!(
                "unknown widget {name:?} in the config (known: cpu, ram, net, disk, bluetooth)"
            );
            Box::new(unknown::Unknown)
        }
    }
}

/// A widget in the dock, plus when it's next due for an update.
pub struct Live {
    pub widget: Box<dyn Widget>,
    due: Instant,
}

impl Live {
    /// Due right away: a new widget gets its first reading at the next scheduler run.
    pub fn new(widget: Box<dyn Widget>, now: Instant) -> Self {
        Self { widget, due: now }
    }

    /// Update it by `at` at the latest (e.g. devices changed: re-read soon).
    pub fn due_by(&mut self, at: Instant) {
        self.due = self.due.min(at);
    }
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
}

const LABEL_COLOUR: (u32, f32) = (0xFFFFFF, 0.6);
const VALUE_COLOUR: (u32, f32) = (0xFFFFFF, 0.95);
const ICON_COLOUR: (u32, f32) = (0xFFFFFF, 0.8);
const SMALL_COLOUR: (u32, f32) = (0xFFFFFF, 0.9);

/// The widgets' fonts (DirectWrite text formats), made once by the dock on its first paint.
pub struct Fonts {
    label: IDWriteTextFormat,
    value: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    small: IDWriteTextFormat,
}

impl Fonts {
    pub fn new() -> Result<Self> {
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
            Ok(Self {
                label: format(w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 9.0)?,
                value: format(w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.0)?,
                icon: format(icons, DWRITE_FONT_WEIGHT_NORMAL, 11.0)?,
                small: format(w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 10.5)?,
            })
        }
    }
}

/// Whether the system has the font `family` installed.
fn has_font(dwrite: &IDWriteFactory, family: PCWSTR) -> bool {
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
        let (format, colour) = match style {
            Text::Label => (&self.fonts.label, LABEL_COLOUR),
            Text::Value => (&self.fonts.value, VALUE_COLOUR),
            Text::Icon => (&self.fonts.icon, ICON_COLOUR),
            Text::Small => (&self.fonts.small, SMALL_COLOUR),
        };
        self.text_in(text, format, rgba(colour.0, colour.1), rect);
    }

    /// `text` in one of the shared styles but another colour (e.g. a low battery in amber).
    pub fn text_tinted(&self, text: &str, style: Text, colour: (u32, f32), rect: D2D_RECT_F) {
        let format = match style {
            Text::Label => &self.fonts.label,
            Text::Value => &self.fonts.value,
            Text::Icon => &self.fonts.icon,
            Text::Small => &self.fonts.small,
        };
        self.text_in(text, format, rgba(colour.0, colour.1), rect);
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
