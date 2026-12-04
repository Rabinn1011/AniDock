//! One tile's state (`Tile`: an app icon or a widget), where it's drawn (`Place`), its launch
//! bounce, and how pins are matched to running programs.

use super::*;

impl Tile {
    pub(super) fn new(app_id: String, exe_path: String, pin: Option<Pin>) -> Self {
        Self {
            app_id,
            exe_path,
            pin,
            widget: None,
            folder: None,
            drop_slot: false,
            folded: false,
            section: 0,
            windows: Vec::new(),
            last_active: None,
            icon: None,
            pixels: None,
            icon_tried: false,
            icon_edge: (0.0, 0),
            icon_pad: 0.0,
            leaving: false,
            bounce: None,
            squash: Squash::default(),
            launched_at: None,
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

    /// A widget's tile: `id` is its identity in the dock (see `Tile::app_id`).
    pub(super) fn widget(id: String, item: &WidgetItem) -> Self {
        let mut widget = widgets::create(&item.widget);
        widget.set_graph(item.graph);
        widget.set_drive(&item.drive);
        let live = widgets::Live::new(widget, std::time::Instant::now());
        Self {
            widget: Some(WidgetTile {
                item: item.clone(),
                live,
                cache: Cached::default(),
                big: Cached::default(),
            }),
            ..Self::new(id, String::new(), None)
        }
    }

    /// A collapsed section's folder tile (`id` = `folder:<section>`).
    pub(super) fn folder(id: String) -> Self {
        Self {
            folder: Some(Folder { minis: Vec::new() }),
            ..Self::new(id, String::new(), None)
        }
    }

    /// An empty section's drop slot (`id` = `slot:<section>`), shown while dragging.
    pub(super) fn drop_slot(id: String) -> Self {
        Self {
            drop_slot: true,
            ..Self::new(id, String::new(), None)
        }
    }

    /// One of `section`'s tiles that a tile dragged in (`dragged`) is placed among: not on its
    /// way out, not a drop slot (the slot *becomes* the dragged tile's gap), not the dragged
    /// tile itself. Folded tiles count — a drop on a folder goes after them, at the end.
    pub(super) fn in_place_of(&self, section: usize, dragged: &str) -> bool {
        self.section == section && !self.leaving && !self.drop_slot && self.app_id != dragged
    }

    /// Not there for the mouse: shrinking away, or folded into a collapsed section.
    pub(super) fn hidden(&self) -> bool {
        self.leaving || self.folded
    }

    /// Width at rest (logical px): an icon's, or the widget's own.
    pub(super) fn width(&self) -> f32 {
        self.widget.as_ref().map_or(ICON, |w| w.live.widget.width())
    }

    /// Saved in a section (a pin or a widget), as opposed to a running app that just shows up.
    pub(super) fn is_item(&self) -> bool {
        self.pin.is_some() || self.widget.is_some()
    }

    /// Glow opacity right now (0 = no glow): pulsing, then steady, scaled by the fade.
    pub(super) fn glow(&self) -> f32 {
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
    pub(super) fn owns(&self, win: &AppWindow) -> bool {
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
    pub(super) fn presence(&self) -> f32 {
        self.presence.value().max(0.0)
    }

    /// How far the launch bounce lifts the icon right now (logical px, ≥ 0).
    pub(super) fn lift(&self) -> f32 {
        self.bounce.as_ref().map_or(0.0, Bounce::height)
    }

    /// What to run for a launch click: the pin's shortcut, else its app ID, else its exe,
    /// else (running, unpinned apps) the app ID or the exe of its windows.
    ///
    /// App ID before exe: a pin made by dragging a running app in (2.5) has no shortcut, and
    /// for Store apps the window's exe is just their host (ApplicationFrameHost.exe).
    pub(super) fn launch_target(&self) -> Option<(String, String)> {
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

impl Place {
    /// Icons grow upwards: the bottom edge stays where the unmagnified icon's is (unless
    /// it's bouncing).
    pub(super) fn bottom(&self) -> f32 {
        ICON_TOP + ICON - self.lift
    }

    /// The icon as drawn: `size × pop`, centred on its slot, standing on `bottom`.
    pub(super) fn drawn(&self) -> (f32, f32, f32, f32) {
        let w = self.size * self.pop;
        let left = self.left + (self.size - w) / 2.0;
        (left, self.bottom() - w, left + w, self.bottom())
    }

    /// The icon as painted: `drawn`, squashed or stretched (6.4) about its bottom middle —
    /// it stands on the bar while it squashes.
    pub(super) fn squashed(&self) -> (f32, f32, f32, f32) {
        let (l, t, r, b) = self.drawn();
        let (sx, sy) = self.squash;
        let (half, height) = ((r - l) * sx / 2.0, (b - t) * sy);
        let mid = (l + r) / 2.0;
        (mid - half, b - height, mid + half, b)
    }

    #[cfg(test)] // only the tests need it on its own
    pub(super) fn top(&self) -> f32 {
        self.drawn().1
    }
}

impl Bounce {
    /// Lift above the resting position: 0 on the ground, `BOUNCE_HEIGHT` at the top of a hop.
    pub(super) fn height(&self) -> f32 {
        let u = (self.t / BOUNCE_PERIOD).fract();
        // 4u(1−u) is a parabola: 0 at u = 0 and 1, peak 1 at u = ½ — the path of a ball.
        BOUNCE_HEIGHT * 4.0 * u * (1.0 - u)
    }

    /// Advance; returns false once the bounce has finished (landed after `done`).
    pub(super) fn step(&mut self, dt: f32) -> bool {
        let hop = (self.t / BOUNCE_PERIOD).floor();
        self.t += dt;
        if self.t >= BOUNCE_TIMEOUT {
            self.done = true;
        }
        // Finished once a hop completes (we crossed into the next one) after `done`.
        !(self.done && (self.t / BOUNCE_PERIOD).floor() > hop)
    }
}

impl super::Dock {
    /// The name of the pin `win` belongs to, if its app is pinned (8.0b: the top bar shows the
    /// same name as the dock).
    pub fn pinned_name(&self, win: &AppWindow) -> Option<String> {
        self.tiles
            .iter()
            .find(|t| t.pin.is_some() && t.owns(win))
            .and_then(|t| t.pin.as_ref().map(|p| p.name.clone()))
    }

    /// The icon of the tile showing window `hwnd` (the app switcher's rows, 8.0f).
    pub fn pixels_of(&self, hwnd: HWND) -> Option<Pixels> {
        self.tiles
            .iter()
            .find(|t| t.windows.contains(&hwnd))
            .and_then(|t| t.pixels.clone())
    }
}

/// A pin's identity in the dock: its AppUserModelID, or for apps without one its exe
/// (lowercased, like the app IDs of windows that have none).
pub(super) fn pin_id(pin: &Pin) -> String {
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
pub(super) fn pin_runs(pin: &Pin, exe: &str) -> bool {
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
pub(super) fn squirrel_target(args: &str) -> Option<String> {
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
