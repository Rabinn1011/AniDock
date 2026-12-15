//! The mouse over the dock: where it is, what's under it (icon, Start, Search, status
//! island), hover, magnification, previews, and dragging icons.

use super::*;

/// The mouse's x in logical px from our window's left edge. `lparam` of a mouse message holds
/// the position in physical pixels relative to the window: x in the low 16 bits (signed).
pub(super) fn mouse_x(hwnd: HWND, lparam: LPARAM) -> f32 {
    let x_physical = (lparam.0 & 0xFFFF) as i16 as f32;
    x_physical / dock_scale(hwnd)
}

/// The mouse's y in logical px from our window's top edge (high 16 bits, signed: negative
/// above the window, which happens while we hold the mouse capture during a drag).
pub(super) fn mouse_y(hwnd: HWND, lparam: LPARAM) -> f32 {
    let y_physical = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    y_physical / dock_scale(hwnd)
}

/// The mouse position in physical px, as the message gave it.
pub(super) fn mouse_px(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Where a WM_MOUSEWHEEL happened, in logical px from our window's top-left. Unlike the other
/// mouse messages, its `lparam` is in *screen* coordinates.
pub(super) fn wheel_point(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let (x, y) = mouse_px(lparam);
    let mut p = POINT { x, y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    let scale = dock_scale(hwnd);
    (p.x as f32 / scale, p.y as f32 / scale)
}

thread_local! {
    /// Wheel movement not yet worth a whole notch (touchpads scroll in small pieces).
    static WHEEL_REST: Cell<i32> = const { Cell::new(0) };
    /// A touchpad scroll is going on until then (see `from_touchpad`).
    static TOUCHPAD_UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Wheel messages this close together belong to one scroll gesture (ms).
const GESTURE_GAP_MS: u64 = 300;

/// Whole wheel notches in a WM_MOUSEWHEEL (positive = away from you = up), keeping the
/// leftover for the next one. A notch is WHEEL_DELTA (120) of the signed high word of `wparam`.
///
/// From a touchpad, positive = fingers moving *up* (user: swiping down raised the volume —
/// with Windows' default touchpad setting, "down motion scrolls up", a swipe down arrives as
/// wheel-up). So for a touchpad set that way the sign is turned round; a mouse wheel, or a
/// touchpad set to "down motion scrolls down", is left as it is.
pub(super) fn wheel_notches(wparam: WPARAM) -> i32 {
    const WHEEL_DELTA: i32 = 120;
    let mut delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    if from_touchpad(delta) && touchpad_scrolls_naturally() {
        delta = -delta;
    }
    let total = WHEEL_REST.get() + delta;
    WHEEL_REST.set(total % WHEEL_DELTA); // `%` keeps the sign: -130 → -1 notch, -10 left
    total / WHEEL_DELTA
}

/// Is this wheel message (`delta`) part of a touchpad scroll? Windows doesn't say:
/// `GetCurrentInputMessageSource` called every two-finger scroll "not a touchpad" (tried
/// live). But a mouse wheel moves in whole notches (120) and a touchpad in small pieces
/// (3, 4, 39, ... in the log) — so a gesture with any piece that isn't a whole notch is a
/// touchpad, and stays one until the scrolling pauses (a flick also sends an exact 120 now and
/// then). A free-spinning, high-resolution mouse wheel would count as a touchpad too.
fn from_touchpad(delta: i32) -> bool {
    let now = Instant::now();
    let going = TOUCHPAD_UNTIL.get().is_some_and(|until| now < until);
    if going || delta % 120 != 0 {
        TOUCHPAD_UNTIL.set(Some(now + Duration::from_millis(GESTURE_GAP_MS)));
        true
    } else {
        false
    }
}

/// Windows' touchpad "Scrolling direction" (Settings → Bluetooth & devices → Touchpad):
/// `ScrollDirection` 0 (or never set) = "down motion scrolls up", the default — content follows
/// the fingers, so a swipe down arrives as wheel-up. 1 = "down motion scrolls down".
fn touchpad_scrolls_naturally() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\PrecisionTouchPad"),
            w!("ScrollDirection"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    read.is_err() || value == 0
}

/// Has the mouse moved far enough from where the button went down to count as a drag?
/// Windows' own threshold (a few px; the same one Explorer uses), so a slightly shaky click
/// stays a click.
pub(super) fn past_drag_threshold(lparam: LPARAM) -> bool {
    let ((x, y), (x0, y0)) = (mouse_px(lparam), PRESS_AT.get());
    let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    (x - x0).abs() > dx || (y - y0).abs() > dy
}

/// Pressed on icon `index` and moved: lift it off the dock and open the drag window.
pub(super) fn start_drag(hwnd: HWND, index: usize, lparam: LPARAM) {
    let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
    // `Option<Option<Pixels>>`: outer = did the drag start, inner = does the icon have pixels.
    let started = DOCK.with(|d| {
        let mut dock = d.try_borrow_mut().ok()?;
        dock.begin_drag(index, x, y).then(|| dock.drag_pixels())
    });
    let Some(pixels) = started else {
        return;
    };
    PRESSED.set(None); // no click when the button comes up
    DRAGGING.set(true);
    release_squash(); // the drag window shows the icon now, at rest
    if cfg!(debug_assertions) {
        eprintln!("{} drag icon {index}", log_time());
    }
    // Made after the dock borrow ends: creating a window sends messages.
    match ghost::Ghost::new(pixels.as_ref(), dock_dpi(screen_dpi(hwnd))) {
        Ok(g) => GHOST.with(|cell| *cell.borrow_mut() = Some(g)),
        Err(e) => eprintln!("drag window failed: {e}"), // the drag still works, unseen
    }
    drag_to(hwnd, lparam);
}

pub(super) fn drag_to(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
    DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.drag_to(x, y)).ok());
    request_frame();
}

/// The button came up (or, `cancelled`, the capture was taken away): drop the icon, save
/// the pins if they changed, give the mouse back.
pub(super) fn finish_drag(hwnd: HWND, cancelled: bool) {
    DRAGGING.set(false); // first: ReleaseCapture below re-enters with WM_CAPTURECHANGED
    let pins = DOCK.with(|d| {
        let mut dock = d.try_borrow_mut().ok()?;
        if cancelled {
            dock.cancel_drag();
            None
        } else {
            dock.end_drag()
        }
    });
    if cfg!(debug_assertions) {
        let what = if cancelled { "cancelled" } else { "dropped" };
        let saved = pins.as_ref().map_or(0, Vec::len);
        eprintln!("{} drag {what}; sections saved: {saved}", log_time());
    }
    if let Some(pins) = pins {
        config::save_sections(&pins);
    }
    unsafe {
        let _ = ReleaseCapture();
    }
    resync();
    // Dropped somewhere off the dock: it isn't hovered any more.
    if !mouse_over(hwnd) {
        set_pointer(None);
    }
    request_frame();
}

/// Show (or end) the drag window for this frame. Called from `render_frame` with the dock.
pub(super) fn update_ghost(dock: &Dock) {
    let Some(view) = dock.ghost_view() else {
        return; // `render_frame` drops the window after the dock borrow ends
    };
    let (x, y, ..) = LAST_PLACEMENT.get(); // our window's top-left on screen
    GHOST.with(|g| {
        if let Ok(mut g) = g.try_borrow_mut()
            && let Some(ghost) = g.as_mut()
            && let Err(e) = ghost.show(&view, (x, y))
        {
            eprintln!("drag window draw failed: {e}");
        }
    });
}

/// Which part of the status island is at (`x`, `y`) (the dock window's coordinates, logical
/// px)? None while the status items are in the top bar (8.0a: its own window handles them).
pub(super) fn status_part(x: f32, y: f32) -> Option<status::Part> {
    if status_on_top() {
        return None;
    }
    STATUS.with(|s| s.try_borrow().ok()?.hit(x, y))
}

/// Is the mouse on the Start button?
pub(super) fn on_start(hwnd: HWND, lparam: LPARAM) -> bool {
    let x = mouse_x(hwnd, lparam);
    DOCK.with(|d| d.try_borrow().is_ok_and(|d| d.start_hit(x)))
}

/// Is the mouse on the Start button or the Search pill? Gives the keys that open it.
///
/// Both open Start (the Windows key): Start's panel has its search field at the top and
/// typing goes straight into it. Win+S was tried first (3.1), but with the user's taskbar set
/// to "Search box", Windows draws Search's input field where the hidden taskbar's search
/// box would be — right over our dock.
pub(super) fn shell_button_at(hwnd: HWND, lparam: LPARAM) -> Option<&'static [VIRTUAL_KEY]> {
    let x = mouse_x(hwnd, lparam);
    let search = DOCK.with(|d| d.try_borrow().is_ok_and(|d| d.search_hit(x)));
    (on_start(hwnd, lparam) || search).then_some(&[VK_LWIN])
}

/// Which icon is under the mouse?
pub(super) fn icon_at(hwnd: HWND, lparam: LPARAM) -> Option<usize> {
    let x = mouse_x(hwnd, lparam);
    // `try_borrow`: if we got here re-entrantly while the dock is busy, just say "nothing".
    DOCK.with(|d| d.try_borrow().ok()?.hit_test(x))
}

/// Ask Windows for one WM_MOUSELEAVE when the mouse leaves our window (it's one-shot).
pub(super) fn track_mouse_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    TRACKING_MOUSE.set(unsafe { TrackMouseEvent(&mut tme) }.is_ok());
}

/// Is the mouse over our window's clickable part right now? (`WindowFromPoint` respects the
/// window region, so the click-through headroom doesn't count.)
pub(super) fn mouse_over(hwnd: HWND) -> bool {
    let mut pos = POINT::default();
    unsafe { GetCursorPos(&mut pos).is_ok() && WindowFromPoint(pos) == hwnd }
}

/// The hover key of the status island's battery (5.4): its label says what's left.
pub(super) const BATTERY_KEY: &str = "status:battery";
/// The hover key of the status island's speaker (5.7): its label says the volume.
pub(super) const SPEAKER_KEY: &str = "status:speaker";
/// The hover keys of the island's privacy icons, in `Sensor::ALL` order: their labels say
/// which apps use the microphone / camera.
const PRIVACY_KEYS: [&str; 2] = ["status:privacy:mic", "status:privacy:camera"];

/// The hover key of a privacy icon.
pub(super) fn privacy_key(sensor: status::privacy::Sensor) -> &'static str {
    let i = status::privacy::Sensor::ALL
        .iter()
        .position(|&s| s == sensor);
    PRIVACY_KEYS[i.unwrap_or(0)]
}

/// Tell the dock where the mouse is (`None` = it left): drives magnification and hover.
pub(super) fn set_pointer(x: Option<f32>) {
    set_pointer_or(x, None);
}

/// `set_pointer`, plus what the mouse is over outside the dock (`other`: the battery's key)
/// for the hover label.
pub(super) fn set_pointer_or(x: Option<f32>, other: Option<&str>) {
    let changed = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.set_pointer(x)));
    if changed {
        request_frame();
    }
    // Hover preview (3.8): only when what's under the mouse changes — an icon, or (4.3) a
    // folder or a divider, which show their section names.
    let app = x
        .and_then(|x| DOCK.with(|d| d.try_borrow().ok()?.hover_key(x)))
        .or_else(|| other.map(str::to_owned));
    let changed = HOVER_APP.with(|h| {
        let mut h = h.borrow_mut();
        (*h != app).then(|| *h = app.clone()).is_some()
    });
    if changed {
        preview::hover(app.as_deref());
    }
}

/// The hover preview asks what's at an icon (see ui/preview). `None` = busy right now.
/// Open the volume mixer (A.1) by the widget `key` — a dock tile's id, or a top bar widget's
/// `WIDGET_KEY` + index — where its hover label would go: above it in the dock, below it in the
/// top bar. Clicked again while open: close it.
pub(super) fn open_mixer(key: &str) {
    let Some(Some(f)) = preview_facts(key) else {
        return;
    };
    preview::hide();
    crate::ui::mixer::toggle(crate::ui::mixer::Request {
        x: f.x,
        edge: f.bottom,
        below: f.below,
        dpi: f.dpi,
    });
}

pub(super) fn preview_facts(app_id: &str) -> Option<Option<preview::Facts>> {
    let facts = if app_id == BATTERY_KEY {
        // The battery's label: read now, so the time left is fresh.
        let spot = STATUS.with(|s| Some(s.try_borrow().ok()?.battery_label_spot()))?;
        spot.and_then(|(x, bottom)| {
            Some(dock::PreviewFacts {
                name: status::battery::details()?,
                windows: Vec::new(), // no windows = just the label
                pixels: None,
                x,
                bottom,
            })
        })
    } else if let Some(i) = PRIVACY_KEYS.iter().position(|&k| k == app_id) {
        // A privacy icon's label: which apps use it, read now.
        let sensor = status::privacy::Sensor::ALL[i];
        let spot = STATUS.with(|s| Some(s.try_borrow().ok()?.privacy_label_spot(sensor)))?;
        spot.map(|(x, bottom)| dock::PreviewFacts {
            name: status::privacy::label(sensor),
            windows: Vec::new(),
            pixels: None,
            x,
            bottom,
        })
    } else if app_id == SPEAKER_KEY {
        // The speaker's label (5.7): "Volume 45%", read now (it follows the scroll wheel).
        let spot = STATUS.with(|s| Some(s.try_borrow().ok()?.speaker_label_spot()))?;
        spot.map(|(x, bottom)| dock::PreviewFacts {
            name: status::quick::volume_label(status::quick::volume()),
            windows: Vec::new(),
            pixels: None,
            x,
            bottom,
        })
    } else if let Some(i) = app_id.strip_prefix(WIDGET_KEY) {
        // A widget of the top bar's (8.0c): its label, read now, under it.
        let i: usize = i.parse().ok()?;
        bar_widget_label(i).map(|(name, x, top)| dock::PreviewFacts {
            name,
            windows: Vec::new(),
            pixels: None,
            x,
            bottom: top,
        })
    } else {
        DOCK.with(|d| Some(d.try_borrow().ok()?.preview_facts(app_id)))?
    };
    // A status item's label while they're in the top bar (8.0a): measured from the bar's
    // window, at the screen's own scale, hanging below it. The bar's widgets' too (8.0c).
    let status_key = app_id.starts_with("status:") || app_id.starts_with(WIDGET_KEY);
    let top = TOP_HWND.load(Ordering::SeqCst);
    let (window, dpi, below) = if status_key && status_on_top() && top != 0 {
        let top = HWND(top as *mut _);
        (top, unsafe { GetDpiForWindow(top) }, true)
    } else {
        let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
        (main, dock_dpi(screen_dpi(main)), false)
    };
    let scale = dpi as f32 / 96.0;
    let mut r = RECT::default();
    unsafe { GetWindowRect(window, &mut r).ok()? };
    Some(facts.map(|f| preview::Facts {
        app_id: app_id.to_owned(),
        name: f.name,
        windows: f.windows,
        pixels: f.pixels,
        x: r.left + (f.x * scale).round() as i32,
        bottom: r.top + (f.bottom * scale).round() as i32,
        dpi,
        below,
    }))
}
