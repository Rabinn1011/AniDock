# Kiradock — Project Scope

> キラ (*kira*) = sparkle. A featherweight, customizable taskbar replacement for Windows 10/11
> with a macOS-style magnifying dock, widget sections, and original anime-style motion effects.

Last updated: 2026-11-27

---

## 1. Why this exists

Existing options are either paid (lumabar) or heavy (Seelen UI reportedly reaches ~1 GB RAM
because every module is its own WebView2 window). Kiradock's whole reason to exist is to be
**the lightest good-looking taskbar replacement**: native rendering, no browser engine in the
always-running process.

## 2. Goals

1. Replace the Windows taskbar with a dock: pinned apps + open windows, macOS-style
   magnification on hover with smooth spring physics. Icons only (no app-name labels), with a
   Windows-style indicator pill under each icon: dim/short = running, accent/longer = focused.
2. Customizable: position (bottom/top), size, theme, user-defined **sections** (e.g. "Apps",
   "Tools", "System") that hold app icons and widgets.
3. Simple, useful widgets: CPU, RAM, network, disk, battery, clock/date, now playing, volume,
   todo/notes, pomodoro, weather.
4. A theme engine, shipping with a default clean theme and an **anime theme** with original
   effects (impact frames, speed lines, bursts, onomatopoeia lettering, optional click sounds).
5. Never strand the user: the real taskbar always comes back on exit, crash, or Explorer restart.

## 3. Non-goals (for now)

- Tiling window manager, app launcher, wallpaper engine (Seelen's extras).
- Hundreds of widgets, a widget marketplace, or third-party widget plugins.
- Taking over the real system tray (notification-area icons). Deep hack; revisit post-v1.
  v1 offers a button that opens the Windows tray overflow instead.
- macOS / Linux.
- Accounts, cloud sync, telemetry. Everything stays local.

## 4. Performance budgets (the top priority)

These are hard targets, measured in Task Manager / `perfmon` on the dev laptop.
A feature that breaks a budget doesn't ship until it fits.

| Metric | Budget |
|---|---|
| Idle RAM (private working set, dock process) | **≤ 40 MB** |
| RAM while an effect is playing | ≤ 100 MB (user decision 2026-11-27; back under 40 MB when idle) |
| Idle CPU | **~0%** (no frames rendered when nothing moves) |
| CPU while animating (magnify, effects) | < 3% on the dev laptop |
| Cold start to dock visible | < 300 ms |
| Release binary size | < 10 MB |
| Widget polling | ≤ 1 Hz by default; nothing polls faster than it's displayed |

Rules that keep us inside budget:
- **No browser engine** in the dock process. The settings window may use WebView2, but it runs as a
  **separate process that exists only while open**.
- Render on demand: redraw only when state changes or an animation is active.
- Particle/effect pools are preallocated; no per-frame heap allocations in the render loop.
- Prefer direct Win32 calls over large crates.

## 5. Tech stack

| Concern | Choice |
|---|---|
| Language | Rust (stable, `x86_64-pc-windows-msvc`) |
| Win32 / WinRT bindings | [`windows`](https://crates.io/crates/windows) crate |
| Rendering | Direct2D (drawing) + DirectWrite (text) + WIC (icons → bitmaps) |
| Transparent window composition | DirectComposition + DXGI swap chain (`CreateSwapChainForComposition`, premultiplied alpha) |
| GPU choice | Hardware GPU by default, preferring the low-power adapter; WARP (CPU) fallback. Revisit only if RAM > budget or battery drain becomes noticeable (see ROADMAP log) |
| Config / themes | TOML files in `%APPDATA%\Kiradock\` (hot-reloaded on change) |
| Settings UI | Separate on-demand process (WebView2 via `wry`, or native — decide in Phase 7) |
| Audio (optional SFX) | Short WAVs, played async (XAudio2 or `PlaySound`) |
| Weather data | Open-Meteo (free, no API key) |

Why Direct2D: it's GPU-accelerated, tiny, and its API maps closely to how 2D effects are usually
authored (paths, gradients, transforms), so effects stay cheap to write and cheap to run.

## 6. Architecture (initial sketch)

```
kiradock.exe  (always running, the dock)          src/
 ├─ main.rs      modes: the dock, --watchdog, --restore-taskbar
 ├─ app/         the dock process: startup + shared state, window messages (wndproc), frames and
 │               window region (frame), mouse / drag (mouse), menus, window events + re-sync (events)
 ├─ shell/       AppBar registration, hide/restore real taskbar, TaskbarCreated handling,
 │               fullscreen detection, watchdog, autostart, desktop state (scene), tray, own tray icon
 ├─ apps/        open windows (shell hook + EnumWindows), grouping by AppUserModelID, icons,
 │               pins' shortcuts, jump lists, activate/minimize/close/launch (winops)
 ├─ render/      D3D/D2D device, Windows.UI.Composition visuals + blur; look.rs =
 │               the dock's looks per state
 ├─ anim/        springs, tweens, easing; dust.rs = hover-trail / poof particles
 │               (Phase 6: fixed-capacity particle pool + the anime effect library, see §8)
 ├─ ui/          what's on screen: dock/ (sections → tiles = apps + widgets, magnification,
 │               drag, paint),
 │               status/ (clock, quick buttons, tray chevron), preview/, ghost, menu, corner
 ├─ config.rs    user config (sections, pins, looks, behavior)
 ├─ widgets/     Widget trait, the shared scheduler (one timer for all), built-ins: cpu
 │               (Phase 5: ram, net, disk, battery, media, ...); each is one dock tile
 └─ theme/       (Phase 6) theme tokens, loading, hot reload
 Rule of thumb: one folder per area; files stay under ~500 lines; tests in their own file(s).

kiradock.exe --watchdog   (tiny companion process, same exe)
 └─ if the dock dies unexpectedly → restore the real taskbar, exit

kiradock-settings.exe     (only runs while the settings window is open)
 └─ edits config/theme files; the dock hot-reloads them
```

### Key Windows mechanisms

| Need | Mechanism |
|---|---|
| Reserve screen edge | `SHAppBarMessage` (`ABM_NEW`, `ABM_QUERYPOS`, `ABM_SETPOS`); `ABN_FULLSCREENAPP` notifications |
| Get taskbar out of the way — auto-hide (`--auto-hide-taskbar`; was the default until 1.9) | Windows auto-hide via `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)`. Save the user's original state (`ABM_GETSTATE`) first and restore it on exit/crash/uninstall. Original saved to `%LOCALAPPDATA%\Kiradock\taskbar-state.txt` before changing (survives a crash; `--restore-taskbar` undoes it). Safe failure mode: if we die, the taskbar is still reachable at the screen edge. Downside that made it non-default: Windows slides a *focused* auto-hide taskbar up over the dock (after closing Search/Start or the last window). |
| Block auto-hide edge reveal (auto-hide mode only) | invisible topmost "edge guard" window over the bottom gap catches the mouse, so the hidden taskbar never slides over the dock; dies with us, so the reveal works again after a crash |
| Hide completely (**default** since 1.9) | auto-hide + `ShowWindow(SW_HIDE)` on `Shell_TrayWnd` + `Shell_SecondaryTrayWnd`; Explorer re-shows it on its own, so an out-of-context `SetWinEventHook(EVENT_OBJECT_SHOW)` on Explorer's PID re-hides it; restore paths mandatory: clean exit, panic hook, watchdog (acts only on its own dock's saved file: `<state> <pid>`), `--restore-taskbar` |
| Explorer restarted | on `RegisterWindowMessage("TaskbarCreated")`: re-apply auto-hide/hide, re-hook (new PID), re-register our AppBar (Explorer forgets all appbars) |
| Window lifecycle events | `RegisterShellHookWindow` (`HSHELL_WINDOWCREATED/DESTROYED/ACTIVATED/FLASH`) |
| Filter "real" app windows | visible, not DWM-cloaked (`DWMWA_CLOAKED`), unowned / not tool / not no-activate unless `WS_EX_APPWINDOW`, titled, not `Progman`; each shell-hook event triggers a full `EnumWindows` re-scan; titles via `InternalGetWindowText` (no messages to hung apps) |
| Group windows per app | `SHGetPropertyStoreForWindow` → `PKEY_AppUserModel_ID`, then `GetApplicationUserModelId` (packaged process), fallback lowercased exe path; re-checked each sync (apps may set it late) |
| Icons (Win32 + Store apps) | `IShellItemImageFactory::GetImage(SIIGBF_ICONONLY)` on the Apps-folder item (`FOLDERID_AppsFolder` + AUMID), else the exe; fallback `WM_GETICON` via `SendMessageTimeout(SMTO_ABORTIFHUNG)`; alpha normalised to premultiplied |
| Pinned apps | our own list in `%APPDATA%\Kiradock\config.toml`; first run imports `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\*.lnk` (copied to `Kiradock\pins`), ordered by each name's position in the `Explorer\Taskband\Favorites` registry blob; window↔pin by AUMID, or exe when the window has none |
| Media | `GlobalSystemMediaTransportControlsSessionManager` (WinRT) |
| Volume | Core Audio `IAudioEndpointVolume` |
| CPU / RAM / net / disk / battery | `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetIfTable2`, `GetDiskFreeSpaceExW`, `GetSystemPowerStatus` |
| Respect "reduce motion" | `SPI_GETCLIENTAREAANIMATION` → effects off, springs stay |

### Design questions resolved by spikes (1.7, 1.9)

1. **Magnification overflow → one tall window.** The AppBar API reserves whatever rect we give
   it, independent of our window size: we reserve the strip, but the window spans the monitor
   width and extends `HEADROOM` (48 px) above the bar. No second window, no resizing while hovered.
2. **Click-through → window region.** `SetWindowRgn` to the hot rects (bar + magnified icons);
   everything else passes clicks through. The region also clips drawing, so effects that leave
   the dock need a bigger region while they play, or a separate click-through overlay
   (`WS_EX_LAYERED | WS_EX_TRANSPARENT`, works with DirectComposition). ~1.3 ms per update, so
   never per frame: 2.2 uses the bar at rest and one fixed band (the magnified dock's exact maximum
   footprint) while hovering.
3. **Foreground rules → fine from a click.** We received the input event, so
   `SetForegroundWindow` is allowed; `AllowSetForegroundWindow(ASFW_ANY)` before launching so the
   new app can take focus. When minimizing the focused window, pick the successor ourselves
   (else Windows may focus the taskbar).

## 7. Feature scope by version

**v0.1 — usable daily driver (MVP):** Phases 0–3 plus CPU/RAM/clock/battery widgets.
**v1.0:** all phases in ROADMAP.md (widgets, sections, themes, anime theme, settings, polish).
**Later / maybe:** real system tray hosting, per-monitor docks with different layouts,
community themes, more widgets.

## 8. Anime theme: design language

**Originality rule:** all effects, lettering, art and sounds in Kiradock are our own.
We take inspiration from general anime/manga visual grammar (which nobody owns), not from any
specific project's code, assets, or exact effect recipes. No characters from existing anime.

Visual vocabulary:
- **Ink & screentone:** thick dark outlines, halftone dot fills, two-tone cel shading on the
  dock surface.
- **Impact frame:** 1–2 frame color inversion / ink flash on decisive actions.
- **Speed lines:** radial or directional strokes, used for launches and fast movement.
- **Bursts & sparkles:** star/diamond shards and glints (キラッ) with spring-based scale.
- **Smoke & dust puffs:** soft circular clusters that expand and fade.
- **Squash & stretch:** every press squashes; every release overshoots on a spring.
- **Onomatopoeia lettering:** katakana SFX drawn with DirectWrite (bold system Japanese font,
  skewed, with thick outline), later optionally hand-drawn paths of our own.
- **Emote marks:** "!" pop for attention/flash, sweat drop for errors, anger vein for CPU spikes.

Effect levels: none → subtle → anime → **manga** (user, 2026-11-30). Lettering only appears at manga
(anime + lettering); everything else in the map below is anime and up.

Effect map (first pass — tune in Phase 6):

| Trigger | Effect | Lettering |
|---|---|---|
| Hover icon | magnify (all themes) + small glint | — |
| Press icon | squash 0.8× tall / 1.12× wide | — |
| Release / launch app | impact flash, speed lines, shard burst, icon bounce | バン! |
| Window opens | icon drops in on a spring, dust puff | シュッ |
| Window closes | icon shrinks into a smoke puff | ポン |
| App wants attention (flash) | "!" emote bounces above icon | — |
| CPU > 90% for 5 s | jittery aura around CPU widget | ゴゴゴ |
| Pomodoro done | burst + sparkles | キラッ |
| Drag-reorder drop | landing dust + small shake | ズシャ |

Sounds: optional, off by default, short and quiet, our own recordings/synth.

Accessibility: if Windows animations are off, effects are disabled; functional motion (springs,
magnify) stays subtle.

## 9. Risks

| Risk | Mitigation |
|---|---|
| User left without a taskbar after a crash | watchdog process + panic hook + `WM_ENDSESSION` handling + "restore taskbar" in tray/CLI |
| Window-tracking edge cases (Store apps, virtual desktops, UWP host windows) | cloaked check, AUMID grouping, a debug overlay to inspect tracked windows |
| Multi-monitor & mixed DPI | per-monitor-v2 DPI awareness from day one; test on external monitor |
| Effects creep breaks perf budget | budgets in §4 checked at the end of every phase |
| Rust learning curve | each increment small, runnable and explained |
