//! Frames and the window: when to draw (`request_frame`), drawing one (`render_frame`),
//! the clickable region, the window's size and place on screen, the clock and widget ticks.

use super::*;

/// Reserve the bottom strip (bar + gap above and below) and place our window over it.
///
/// The window is deliberately bigger than the strip we reserve (1.9 spike, option "one tall
/// window"): full monitor width, and `HEADROOM` taller than the bar, so magnified icons can
/// grow up and out without being cut off. Only the strip is reserved — the AppBar API takes
/// whatever rectangle we give it, regardless of our window's real size — so maximized windows
/// still stop at the strip. The extra area is transparent, and the window region (set in
/// `update_region`, after each frame) makes it click-through.
///
/// A fixed-size window also means opening/closing apps never resizes the GPU surface.
/// Returns the window size in physical pixels, and whether its placement changed.
pub(super) fn layout(hwnd: HWND, dpi: u32) -> Result<(i32, i32, bool)> {
    place_bar(hwnd, dpi, true)
}

/// `layout`; `reserve` = false places the bar where its strip will be without reserving it
/// (the first frame at cold start, while the taskbar is still in the way).
///
/// `screen_dpi` is the monitor's; the dock may draw bigger than that (`dock_dpi`, 7.1b).
pub(super) fn place_bar(hwnd: HWND, screen_dpi: u32, reserve: bool) -> Result<(i32, i32, bool)> {
    let dpi = dock_dpi(screen_dpi);
    let scale = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    let bar_height = scale(dock::BAR_HEIGHT);
    let gap = scale(GAP as f32);

    // Dodge windows / Auto-hide (7.1b): the same place, but nothing reserved.
    let strip = if reserve && reserving() {
        appbar::reserve_bottom(hwnd, bar_height + 2 * gap)
    } else {
        if reserve {
            appbar::reserve_nothing(hwnd);
        }
        appbar::bottom_strip(hwnd, bar_height + 2 * gap)
    };
    // Floating modes (7.1b): lifted off the edge, and the window reaches down to the screen's
    // bottom (click-through there), so the slide away isn't cut off above the edge.
    let lift = bar_lift(screen_dpi);
    let bar_bottom = strip.bottom - gap - lift;
    let below = if reserving() { 0 } else { gap + lift };
    set_below_bar(below);
    let height = bar_height + scale(dock::HEADROOM) + below;
    let (x, y, width) = (
        strip.left,
        bar_bottom + below - height,
        strip.right - strip.left,
    );
    let moved = LAST_PLACEMENT.replace((x, y, width, height, dpi)) != (x, y, width, height, dpi);
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    if moved {
        LAST_REGION.set(None); // force the region to be re-set
    }
    // The guard fills the gap under the bar, full width, down to the screen edge — in the
    // floating modes (7.1b) only the bottom rows, where the taskbar's sliver is, so the lifted
    // dock's gap doesn't swallow clicks meant for the app behind.
    edge_guard::place(RECT {
        top: bar_bottom.max(strip.bottom - crate::shell::edge_reveal::HEIGHT),
        ..strip
    });
    // Show-desktop sliver in the bottom-right corner, the strip's full height (placed after
    // the guard, so it's on top of it).
    corner::place(RECT {
        left: strip.right - scale(corner::WIDTH),
        ..strip
    });
    Ok((width, height, moved))
}

/// Cold start, once the first frame is on screen (TAKE_OVER_MSG): move the real taskbar aside
/// and reserve the edge — the same strip the bar was placed on, so it doesn't move.
pub(super) fn take_over_taskbar(hwnd: HWND) {
    let mode = TASKBAR_MODE.get();
    taskbar::take_over(mode);
    // Auto-hide mode: block the taskbar's edge reveal (see edge_guard.rs). Hidden mode
    // doesn't need it — there's nothing left to reveal.
    if mode == taskbar::Mode::AutoHide
        && let Err(e) = edge_guard::create(hwnd)
    {
        eprintln!("edge guard failed ({e}); taskbar may pop up at the screen edge");
    }
    relayout(hwnd, screen_dpi(hwnd));
    reconsider(hwnd); // Dodge / Auto-hide: maybe slide away already (7.1b)
}

/// Re-run layout after something changed (taskbar moved, resolution or scaling changed,
/// apps opened/closed). If the bar's placement changed, resize the surface and redraw.
/// Returns whether it did.
///
/// The no-change check matters: Explorer sends a burst of ABN_POSCHANGED while the taskbar
/// animates (e.g. right after we switch on auto-hide), and redrawing for each one showed up
/// as idle CPU.
pub(super) fn relayout(hwnd: HWND, dpi: u32) -> bool {
    if IN_LAYOUT.get() {
        return false;
    }
    IN_LAYOUT.set(true);
    let redrawn = match layout(hwnd, dpi) {
        Ok((_, _, false)) => false, // same place, same size: nothing to do
        Ok((width, height, true)) => {
            // Borrow the renderer only after layout is done (it can trigger nested messages).
            // If it's busy (we were re-entered mid-paint), forget the placement and retry
            // once the paint is over.
            let resized = RENDERER.with(|r| {
                let Ok(mut r) = r.try_borrow_mut() else {
                    return false;
                };
                let dpi = dock_dpi(dpi);
                if let Some(renderer) = r.as_mut()
                    && let Err(e) = renderer.resize(width as u32, height as u32, dpi as f32)
                {
                    eprintln!("resize failed: {e}");
                }
                true
            });
            if resized {
                request_frame();
                want_backdrop(); // the bar moved: maybe over something else (6.2b)
            } else {
                LAST_PLACEMENT.set((0, 0, 0, 0, 0));
                unsafe {
                    let _ = PostMessageW(Some(hwnd), RELAYOUT_LATER_MSG, WPARAM(0), LPARAM(0));
                }
            }
            resized
        }
        Err(e) => {
            eprintln!("layout failed: {e}");
            false
        }
    };
    IN_LAYOUT.set(false);
    redrawn
}

/// Something visible changed: draw a frame at the next screen refresh. (Cheap — just a flag;
/// many changes in one go still cost one frame. Safe to call from anywhere, even re-entrantly.)
pub(super) fn request_frame() {
    NEEDS_FRAME.set(true);
}

/// Advance animations and draw one frame. Called only from the message loop, so nothing else
/// is borrowed here (painting may still re-enter `wndproc` via icon loading — those handlers
/// use `try_borrow` and treat "busy" as "skip").
pub(super) fn render_frame() {
    let now = Instant::now();
    // Time since the previous frame, while animating. After idle there's no previous frame
    // worth measuring from, so assume one 60 Hz frame. Capped so a hiccup (or waking from
    // sleep) doesn't fling animations forward.
    let dt = match LAST_FRAME.get() {
        Some(last) if ANIMATING.get() => (now - last).as_secs_f32().min(1.0 / 30.0),
        _ => 1.0 / 60.0,
    };
    LAST_FRAME.set(Some(now));
    NEEDS_FRAME.set(false);

    let drawn = RENDERER.with(|r| {
        let mut r = r.try_borrow_mut().ok()?;
        let renderer = r.as_mut()?;
        DOCK.with(|d| {
            let mut dock = d.try_borrow_mut().ok()?;
            // The dock and the island keep their bar at the bottom of what they're given: leave
            // out the click-through strip under the bar in the floating modes (7.1b).
            let size = renderer.size();
            let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
            let surface = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                width: size.width,
                height: size.height - below_bar() as f32 / dock_scale(main),
            };
            dock.set_surface(surface);
            // The status items are in the top bar (8.0a): no island down here, the top bar's
            // frames draw them. A plain flag, read once for the whole frame.
            let island_here = !status_on_top();
            // The dock slides left rather than run into the status island (6.0). The island's
            // width changes rarely (clock text, battery), so reading it per frame is plenty.
            let island = island_here
                .then(|| {
                    STATUS.with(|s| {
                        let mut status = s.try_borrow_mut().ok()?;
                        status.set_surface(surface);
                        Some(status.rect().left)
                    })
                })
                .flatten();
            dock.set_island_left(island);
            let mut moving = profile::timed("tick", || dock.tick(dt));
            moving |= look::tick(dt); // fading from one look to another
            top_follow_look(); // the top bar wears the same look
            play_dock_fx(&mut dock); // windows opened / closed, drops landed (6.5)
            moving |= step_fx(dt, &dock); // anime effects (6.3+), before the region below
            STATUS.with(|s| {
                let mut status = s.try_borrow_mut().ok()?;
                if island_here {
                    status.set_surface(surface);
                    moving |= profile::timed("tick", || status.tick(dt));
                }
                // The region clips drawing too, so set it *before* this frame goes on screen:
                // otherwise a growing icon would be cut off for one frame.
                let island = island_here.then(|| status.rect());
                profile::timed("region", || update_region(&dock, island));
                // The blur under the bar and the island (Acrylic / Mica), in step with them.
                let shapes = [Some(dock.bar_rect()), island, dock.left_bar_rect()];
                let style = look::style();
                let (blur, opacity) = (style.blur, style.blur_opacity);
                let placed = profile::timed("backdrops", || {
                    renderer.set_backdrops(blur, opacity, shapes, crate::theme::bar_radius())
                });
                if let Err(e) = placed {
                    eprintln!("backdrop failed: {e}");
                }
                Some(())
            })?;
            // "draw" = paint + EndDraw (Direct2D sends the work to the GPU) + Present.
            let drawn = profile::timed("draw", || {
                renderer.draw_with(|dc, _| {
                    profile::timed("paint", || {
                        dock.paint(dc)?;
                        if island_here {
                            STATUS.with(|s| s.try_borrow().map_or(Ok(()), |s| s.paint(dc)))?;
                        }
                        paint_fx(dc); // over both
                        Ok(())
                    })
                })
            });
            update_ghost(&dock);
            Some((drawn, moving, dock.ghost_view().is_some()))
        })
    });
    // The lifted icon has landed / poofed: close the drag window (outside the dock borrow —
    // destroying a window sends messages).
    if let Some((_, _, false)) = drawn {
        GHOST.with(|g| g.try_borrow_mut().map(|mut g| g.take()).ok());
    }
    // Sections folded / opened for room this frame: widgets that came into view get their
    // timer (a folded widget isn't updated, so none may be set).
    if DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.take_refolded())) {
        tick_widgets(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _));
    }
    let drawn = drawn.map(|(result, moving, _)| (result, moving));
    match drawn {
        Some((Ok(()), moving)) => {
            profile::end_frame();
            let was = ANIMATING.replace(moving);
            if was && !moving {
                arm_trim();
            }
            if cfg!(debug_assertions) {
                count_frame(was, moving, now);
            }
        }
        Some((Err(e), _)) => eprintln!("draw failed: {e}"),
        None => request_frame(), // busy (re-entered): try again next frame
    }
}

/// An animation (dock or top bar) just ended: trim the drawing memory once things have stayed
/// still for `TRIM_AFTER_MS` (`SetTimer` on a running timer restarts it, so a busy spell of many
/// short animations ends in one trim).
pub(super) fn arm_trim() {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    unsafe { SetTimer(Some(hwnd), TRIM_TIMER, TRIM_AFTER_MS, None) };
}

/// `TRIM_TIMER` fired: still quiet → give back the drawing memory (`Renderer::trim`); moving
/// again or a popup open → wait for the next quiet spell.
pub(super) fn trim_memory(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TRIM_TIMER);
    }
    let busy = NEEDS_FRAME.get()
        || ANIMATING.get()
        || top_busy()
        || crate::ui::switcher::is_open()
        || GHOST.with(|g| g.try_borrow().map_or(true, |g| g.is_some()));
    let done = !busy
        && RENDERER
            .with(|r| r.try_borrow().ok()?.as_ref().map(Renderer::trim))
            .is_some();
    if !done {
        arm_trim();
    } else if cfg!(debug_assertions) {
        eprintln!("{} memory: trimmed the drawing caches", log_time());
    }
}

/// Debug builds: print how many frames each burst of animation took, to prove the loop goes
/// idle again (no message = no frames).
pub(super) fn count_frame(was_animating: bool, animating: bool, now: Instant) {
    let (mut frames, mut start) = BURST.get();
    if !was_animating {
        (frames, start) = (0, Some(now));
    }
    frames += 1;
    if !animating && frames > 1 {
        let ms = start.map_or(0, |s| now.duration_since(s).as_millis());
        eprintln!("anim: {frames} frames in {ms} ms, now idle");
    }
    BURST.set((frames, start));
}

/// Make only the dock's "hot" part (see `Dock::hot_rect`) take mouse input; the rest of our
/// tall window lets clicks through to whatever is behind it.
///
/// A window region is a shape Windows uses for hit-testing — and it also clips what
/// DirectComposition shows of us. Regions are in physical pixels relative to the window. Once
/// set, Windows owns the region object (we must not delete it). Setting one costs ~1.3 ms, so
/// we skip it when nothing changed (most frames).
pub(super) fn update_region(dock: &Dock, island: Option<D2D_RECT_F>) {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let scale = dock_scale(hwnd);
    // Round outwards, so the region never clips the antialiased edge of what we draw.
    let physical = |r: D2D_RECT_F| RECT {
        left: (r.left * scale).floor() as i32,
        top: (r.top * scale).floor() as i32,
        right: (r.right * scale).ceil() as i32,
        bottom: (r.bottom * scale).ceil() as i32,
    };
    // The dock and the status island (3.2): two rectangles, joined — and while an anime
    // effect plays (6.3+), the box it draws in, so it isn't clipped. That box blocks clicks
    // to what's behind it for the effect's half second; it's set when the effect starts and
    // ends, not per frame.
    // (No island while the status items are in the top bar: an empty rectangle.)
    let rects = (
        physical(dock.hot_rect()),
        island.map(physical).unwrap_or_default(),
        fx_rect().map(physical),
        dock.left_hot_rect().map(physical), // the left island (6.7b)
    );
    if LAST_REGION.replace(Some(rects)) == Some(rects) {
        return;
    }
    let started = Instant::now();
    unsafe {
        let (a, b, fx, left) = rects;
        let region = CreateRectRgn(a.left, a.top, a.right, a.bottom);
        let island = CreateRectRgn(b.left, b.top, b.right, b.bottom);
        CombineRgn(Some(region), Some(region), Some(island), RGN_OR);
        let _ = DeleteObject(island.into()); // copied into `region`; ours to free
        for r in [fx, left].into_iter().flatten() {
            let extra = CreateRectRgn(r.left, r.top, r.right, r.bottom);
            CombineRgn(Some(region), Some(region), Some(extra), RGN_OR);
            let _ = DeleteObject(extra.into());
        }
        // `false` = don't repaint: DirectComposition draws us, not WM_PAINT.
        SetWindowRgn(hwnd, Some(region), false);
    }
    if cfg!(debug_assertions) && std::env::var_os(crate::brand::env("LOG_REGION")).is_some() {
        eprintln!("region: {rects:?} in {:?}", started.elapsed());
    }
}

/// Re-read network / volume / battery and redraw the island if they changed.
pub(super) fn refresh_quick() {
    let state = QUICK.with(|q| Some(q.try_borrow_mut().ok()?.as_mut()?.read()));
    let changed = state.is_some_and(|state| {
        STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.set_quick(state)))
    });
    if cfg!(debug_assertions) {
        eprintln!("{} quick: {state:?} changed {changed}", log_time());
    }
    if changed {
        request_status_frame(); // the island or the top bar
    }
}

/// Widgets (4.2): update the ones that are due, redraw if one changed what it shows, and set
/// the timer for the next. One timer for all widgets — the dock sleeps in between.
///
/// The dock's are paused while a fullscreen app hides it or it has slid away (7.1b); the dock
/// calls this again when it comes back. The top bar's (8.0c) keep going while the dock is away
/// — they're still in sight — and pause only for a fullscreen app. Nothing due = no timer.
pub(super) fn tick_widgets(hwnd: HWND) {
    let now = Instant::now();
    let bar_next = tick_bar_widgets(now);
    let dock_next = if FULLSCREEN.get() || is_gone() {
        None
    } else {
        let Some((changed, next)) =
            DOCK.with(|d| Some(d.try_borrow_mut().ok()?.update_widgets(now)))
        else {
            // The dock is busy (we were re-entered mid-paint): try again in a moment.
            unsafe { SetTimer(Some(hwnd), WIDGET_TIMER, 50, None) };
            return;
        };
        if changed {
            request_frame();
        }
        next
    };
    let next = match (dock_next, bar_next) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    unsafe {
        match next {
            Some(next) => {
                // Round up, so we never wake just before it's due.
                let ms = next
                    .saturating_duration_since(now)
                    .as_micros()
                    .div_ceil(1000) as u32;
                SetCoalescableTimer(
                    Some(hwnd),
                    WIDGET_TIMER,
                    ms.max(USER_TIMER_MINIMUM),
                    None,
                    WIDGET_TOLERANCE_MS,
                );
            }
            None => {
                let _ = KillTimer(Some(hwnd), WIDGET_TIMER);
            }
        }
    }
}

/// Clock: re-read the time (redraw if the text changed) and wake again just after the next
/// minute turns. Also called when the time, the locale or the power state changed.
pub(super) fn tick_clock(hwnd: HWND) {
    let changed = STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.refresh()));
    if changed {
        request_status_frame();
    }
    unsafe {
        SetTimer(Some(hwnd), CLOCK_TIMER, status::ms_to_next_minute(), None);
    }
}
