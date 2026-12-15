# AniDock — Roadmap

Source of truth for **what's next**. Build one increment per sitting; each one should end in
something you can run and see. The "why" lives in [PROJECT_SCOPE.md](PROJECT_SCOPE.md).

Status: ☐ not started · ◐ in progress · ✅ done

At the end of every phase: check the performance budgets (PROJECT_SCOPE §4) and note results
in the phase's "Budget check" line.

---

## Phase 0 — Setup
- ✅ 0.1 Install Rust (`rustup`, stable MSVC toolchain) and VS Build Tools (C++ workload + Windows SDK)
- ✅ 0.2 `git init`, Cargo project, `.gitignore`, README
- ✅ 0.3 Hello-window: blank Win32 window via the `windows` crate, per-monitor-v2 DPI aware
- ✅ 0.4 Measure baseline RAM/CPU of the blank window (sets our floor) — `tools/measure.ps1`
- Budget check: blank window (release) = **1.15 MB** private working set, 0% idle CPU, 0.12 MB exe ✅

## Phase 1 — Core dock shell
- ✅ 1.1 Transparent render surface: DXGI swap chain + DirectComposition + Direct2D, draw a rounded translucent bar
- ✅ 1.2 Register as AppBar on the bottom edge; maximized windows stop above it
- ✅ 1.3 Get the real taskbar out of the way: **default was Windows auto-hide** (1.9: now hide completely) (save user's original
  setting first, restore it on exit — lumabar forgot this), optional "hide completely" mode; re-apply
  after Explorer restart (`TaskbarCreated`). Test auto-hide's edge-reveal vs our bottom dock.
- ✅ 1.4 Crash safety: panic hook + `--watchdog` companion process restores the taskbar (and the user's
  original auto-hide setting) if the dock dies
- ✅ 1.5 Track open windows (shell hook + `EnumWindows`, filtering rules); debug list overlay
- ✅ 1.6 Group by AppUserModelID; fetch high-res icons; draw icons in the bar
- ✅ 1.7 Click icon → focus / minimize / cycle windows; Windows-style indicator under each icon:
  short dim pill = running in background, longer accent pill = focused (foreground)
- ✅ 1.8 Pinned apps: config file, first-run import from Windows pins, launch on click
- ✅ 1.9 Spikes: magnification overflow window strategy + click-through (Scope §6 open questions);
  keep the bottom gap covered by the edge guard (above the taskbar) whatever the strategy
- Budget check: **18–19 MB** private WS + **1.1 MB** watchdog (4 pins), idle CPU 0.02–0.04%, GPU 0%, exe 0.59 MB ✅ (2026-11-27)

## Phase 2 — Dock feel
- ✅ 2.1 Spring + tween animation core; on-demand frame loop (zero frames when idle)
- ✅ 2.2 macOS-style magnification (distance falloff, neighbours spread smoothly)
- ✅ 2.3 Hover cloud trail: small original manga-style puffs trailing the pointer on horizontal sweeps
  (tiny fixed-capacity puff pool; Phase 6.3 grows it into the full FX core). Fix Discord pin matching first.
- ✅ 2.4 Launch bounce, window open/close icon animations (theme-neutral)
- ✅ 2.5 Drag to reorder pinned icons; drag off to unpin
- ✅ 2.6 Right-click menu per icon: open/new window, pin/unpin, close window(s). Native Windows menu
  (dark in dark mode). Plus the **Kiradock menu** (shaped like TranslucentTB's tray menu; only Exit for
  now, grows as features land) on the bar's empty ends and as a "Kiradock ›" submenu in icon menus.
  Replaces the temporary right-click = quit.
- Budget check: idle **12.0 MB** + **1.1 MB** watchdog, idle CPU 0.02%, GPU 0%, exe 0.72 MB; hover sweep
  1.6% CPU, drag 1.6–2.3% (budget < 3% animating); ~13.5–14 MB while dragging ✅ (2026-11-27)

## Phase 3 — Taskbar basics (→ v0.1 daily driver)
- ✅ 3.1 Start button (opens Start menu), **Search pill** (opens Start's search), show-desktop corner.
  Layout (user decision): Win11-like *islands* — Start + Search + apps in the centred dock; clock,
  quick buttons and tray in a bottom-right status island; show-desktop sliver in the very corner.
- ✅ 3.2 Clock + date (click opens Windows calendar flyout)
- ✅ 3.3 Quick buttons: volume, network, battery → open Windows' own flyouts
- ✅ 3.4 Tray: spike first — does Windows' notification-area overflow flyout open while the taskbar is
  hidden? Yes → overflow button that opens it. No → our own tray host (receive apps' tray icons
  ourselves). Then: Kiradock's own tray icon opening the Kiradock menu (TranslucentTB-style), and
  optionally tray icons shown inline in the dock.
- ✅ 3.5 Fullscreen detection: dock steps aside for games/video (`ABN_FULLSCREENAPP`)
- ✅ 3.6 Start with Windows toggle ("Open at boot" in the Kiradock menu); single-instance guard
- ✅ 3.7 Dock look per state (like TranslucentTB's feature set — our own implementation, no GPL code):
  desktop / visible window / maximized window / Start / Search / Task View opened / battery saver,
  each × clear / tinted (colour) / opaque, chosen in the Kiradock menu. Spike first: blur & acrylic
  behind our DirectComposition bar (composition backdrop brush vs. undocumented accent policy) —
  RAM cost and robustness across Windows updates. Note (3.1): on newer Win11 builds Start and Search
  are one SearchHost.exe panel (both titled "Search") — "Start vs Search opened" needs another signal.
  - ✅ 3.7a Looks: Acrylic (blur behind) / Mica (blurred wallpaper) / Tinted / Clear / Opaque, picked in
    Kiradock menu → Appearance; renderer moved to Windows.UI.Composition for the blur.
  - ✅ 3.7b Per-state: detect desktop / visible window / maximized / Start-Search / Task View / energy
    saver, and a look per state.
- ✅ 3.8 Window previews on hover: live thumbnails of an app's windows (DWM thumbnails), click to
  switch (user wants Windows taskbar parity — "don't take away useful features").
- ✅ 3.9 Jump lists in the right-click menu: recent/pinned files and app tasks.
- ✅ 3.10 Attention: icon flashes when an app wants attention (theme-neutral now; anime emote in 6.7).
  Progress bars on icons only if feasible — apps report progress to the real taskbar; skip if it
  turns into a headache (user OK'd). → progress skipped (see Log).
- Budget check: **16.8–17.7 MB** private WS + **1.2 MB** watchdog, idle CPU 0–0.02%, GPU 0%, exe 0.91 MB ✅ (2026-11-27)

## Milestone — go public as FOSS (after Phase 3, when v0.1 is a daily driver)
Repo stays **private** until this milestone is done.
- ✅ P.1 License → **MIT** (2026-12-04; LICENSE + `license` in both Cargo.toml)
- ✅ P.1b App icon redesign → **Lens** (2026-12-03; the .exe / installer icon comes with 8.5) (user, 3.4): the four-point sparkle reads as a generic "AI assistant" glyph.
  Design our own Kiradock mark; it's used by the Start button (dock.rs `sparkle_geometry`) and the tray
  icon (trayicon.rs `sparkle_outline`), plus the future .exe/installer icon.
- ✅ P.2 **Rename the app** → **AniDock** (2026-12-03) (user, 3.7b): "KiraDock" is already taken — a Mac-style magnifying dock launcher by
  haga-sys.jp in the Microsoft Store. Pick a new name (check GitHub / Store / trademarks), then rename
  everywhere: crate + exe, window classes (`KiradockBar`, ...), mutex `Local\Kiradock.Dock`, `%APPDATA%\Kiradock`
  + `%LOCALAPPDATA%\Kiradock` (migrate the old folders), HKCU Run value, tray icon tooltip, menus, docs.
- ✅ P.3 Budget proof (2026-12-09): the 8.6 audit numbers in the README's performance table; the side-by-side
  with Seelen UI / stock taskbar dropped (user: release v1 today)
- ✅ P.4 README: screenshots + GIFs, install, "how to restore the taskbar", building (done 2026-12-09)
- ✅ P.5 Release build + GitHub Release: **v1.0.0 published 2026-12-09** (installer + portable zip; repo public
  since 2026-12-04). Code signing: none — user won't pay; maybe SignPath / Microsoft Store later

## Phase 4 — Sections & widget framework
- ✅ 4.1 Layout model: dock → sections → items (apps or widgets), stored in config
- ✅ 4.2 `Widget` trait: update cadence, measure, draw, click; shared low-rate scheduler
- ✅ 4.3 Section headers/dividers; collapse/expand a section
- ✅ 4.4 Add/remove/reorder widgets and sections via right-click menu (pre-settings UI)
  - ✅ 4.4a Drag widgets like pins (anywhere; off the dock = remove); empty sections open a drop slot
    while dragging (user, 2026-11-28)
  - ✅ 4.4b Drag unpinned apps anywhere (stay unpinned; spot kept while open; off the dock = fly back)
  - ✅ 4.4c Right-click menus: add widget, new / rename / delete / move section
- ✅ 4.5 Config hot reload (edit TOML → dock updates live)
- Budget check: 14.8–15.0 MB + 1.1–1.2 MB watchdog, idle CPU 0.07% (the CPU widget's 1 s reading),
  GPU 0.04%, exe 1.12 MB ✅

## Phase 5 — Built-in widgets
- ✅ 5.1 CPU usage (number + mini sparkline)
- ✅ 5.2 RAM usage
- ✅ 5.3 Network up/down speed
- ✅ 5.4 Battery (percent, charging state, time left) — not a widget (user): time left in the status
  island battery's hover label; amber while energy saver is on
- ✅ 5.5 Disk free space
- ✅ 5.6 Now playing + media controls — buttons + short title, no album art, dimmed when nothing plays (user)
- ✅ 5.7 Volume (scroll to change, click to mute) — on the island's speaker *and* as a dock widget with a level
  line (user); per-app volume popup moved after v1.0 (A.1)
- ➜ 5.8 Todo / quick notes — moved after v1.0 (A.2, user)
- ➜ 5.9 Pomodoro timer — moved after v1.0 (A.3, user)
- ➜ 5.10 Weather — moved after v1.0 (A.4, user)
- ✅ 5.11 Keep-awake toggle (`SetThreadExecutionState`) (user, 5.1) — coffee-cup widget, PC + screen, until clicked off
- ✅ 5.12 Mic mute indicator + toggle (default capture device, Core Audio) (user, 5.1) — mic widget, red when muted
- ✅ 5.13 Laptop screen brightness (scroll to change) (user, 5.1) — like volume: sun + % + level line, 5 % a notch
- ✅ 5.14 Bluetooth device battery (e.g. earbuds) — try it; devices differ in what they report (user, 5.1)
- Budget check: every Phase 5 widget in the dock (CPU, RAM, net, 2× disk, Bluetooth, media, volume, mic, awake,
  brightness): 12.8–15.7 MB + 1.2 MB watchdog, idle CPU 0.03–0.07% (graphs on or off), exe 1.23 MB ✅

## Phase 6 — Themes & anime effects
- ✅ 6.0a Hover cost (user, 2026-11-28: Task Manager showed up to 15% while sweeping the dock): cached pictures
  for widgets / island / Search pill, dust trail from pre-drawn disc images — sweep 3.7% → 2.1% of all cores;
  and the real culprit of the 15%: frames drawn while a right-click menu was open skipped the swap chain's
  "ready" wait, so every menu left Present spinning (~16 ms CPU a frame) for the rest of the dock's life
- ✅ 6.0 The dock never overlaps the status island (user, 5.13): centred while it fits, then slides left keeping an
  8 px gap and grows leftwards there; no room even then → sections fold into their folders (last first, not
  saved); "Add widget ▸" greys out what wouldn't fit ("dock is full"). Related: widgets left of Start + Search (7.3).
- ✅ 6.1 Theme engine: colours (by role, with light-backdrop pairs), corner radii, text font, effect preset;
  built-in Default + your own files in the themes folder (`based_on`, only what changes), picked in the
  Kiradock menu → Theme or `theme = ` in config.toml, live reload, commented themes/example.toml. Sizes stay
  config settings (7.2), not theme tokens (user picks).
- ✅ 6.2 Default theme polish (user: "everything is good", two changes): the dust trail rises at a slant and
  has a violet tint (theme tokens `dust`, `dust_shade`, `dust_outline`); the Search pill shows what's typed into
  Windows' Search box, like a focused text field (accent edge, text, caret)
- ✅ 6.2b Readability over light backgrounds (user, 2026-11-28; the 3.8 halo was removed for cost; white
  PowerPoint slide behind the dock: "literally unreadable"): content flips to dark ink over light backdrops, and
  the bar surface with it (Tinted / Opaque fill turns light, the edge dark — free). One brightness value from
  the screen just above / below the bar, read only on scene changes (focus, windows, settings, wallpaper),
  instant switch, always automatic (user picks).
- ✅ 6.3 FX core: fixed-capacity particle pool, effect timelines, reduce-motion support — plus (user) the click
  impact on everything clickable (apps, widgets, Start, Search, island buttons): flash, dark aura ring + black
  lightning (red rim), lavender cloud billow, violet shards / stars / glints, halo, speed lines; Effects ▸ menu
- ✅ 6.4 Effects: squash & stretch (press/release) on everything clickable at the subtle level and up;
  per-action variants of the impact at anime: launch (upward jet + second ring), minimize (implodes, then pops)
- ✅ 6.5 Effects: dust when a window opens (the icon lands with a squash), smoke when one closes, landing dust
  on a drop; at subtle and up. At anime: a green aura for windows opened other than from the dock, sparkle extras
- ✅ 6.6 Onomatopoeia lettering (DirectWrite, outlined + skewed katakana) at a new top effect level, **Manga**
  (user, 2026-11-30: lettering is the loudest effect, so opt-in): none → subtle → anime → manga; manga = anime
  + lettering. Nothing lettering-related loaded or drawn below manga. Emote marks (6.7) stay at anime.
  ゴゴゴ (CPU spike) and キラッ (Pomodoro done) come with their triggers (6.7 / later)
- ✅ 6.7 Emote marks (!, sweat drop, anger vein) for attention/error/CPU spike (anime level; user picks: sweat =
  launch problems, vein = CPU ≥ 90% for 5 s, once until it drops below 70%)
- ✅ 6.7b Left island (user, 2026-12-01): a third island at the screen's left edge for anything — apps, widgets;
  invisible while empty, shows an empty slot while you drag ("there's a place here too"). Widgets / pins dropped
  there are saved there; running apps sit there unpinned while open (pin via right-click, as in the dock). Room
  (my pick, user OK'd "the dock comes first"): the dock never moves for it; it folds into its folder first.
- ✅ 6.7c Widgets magnify on hover like icons (user, 2026-12-01; they kept their size since 4.2): grow from the floor,
  stay sharp (a second picture drawn at the peak size, shrunk smoothly), menu and label just above them.
- ✅ 6.8 Anime theme: ink outlines, screentone dock surface, wire up effect map (Scope §8). User picks (2026-12-01):
  two switchable built-in themes (Anime Night, Anime Paper), ink outlines on app icons, hover glint.
  - ✅ 6.8a Both themes + the manga surface on the bar and both islands: ink edge, screentone, cel shade, least fill
    (theme `[surface]`, tunable live)
  - ✅ 6.8b Outlines around app icons in the text colour (drawn once per icon). Also (user, after 6.8a: dots made
    widget text hard to read): dots fainter and sparser, lower half of the bar only
  - ✗ 6.8c Hover glint — dropped (user, 2026-12-01: "no need for hover glints")
  - ✅ 6.8d Tile plates (user, from a reference screenshot): a rounded plate a shade darker than the bar behind every
    app icon and widget — on in all three built-in themes (Paper lighter)
- ✗ 6.9 Optional SFX sounds — skipped (user, 2026-12-01: a "nice to have" at most; maybe never)
- Budget check (2026-12-01, release, user's config: 3 sections + left island, 11 widgets, effects manga):
  idle **21.6 MB** after a day's use (17.4–17.7 MB fresh) + **1.4 MB** watchdog, idle CPU 0.05%, GPU 0.02%,
  exe 1.72 MB ✅; hover sweeps over the whole dock and left island 1.91–1.96% of all cores ✅ (< 3%); effects
  (8 windows opened + closed at manga) peak 19.8 MB ✅ (≤ 100 MB). **Cold start 1.3–1.5 s → 0.55–0.58 s**, still
  over the 300 ms budget (user's pick: the simple fix): it waited for Explorer switching the taskbar (~630 ms) and
  for the GPU device (~510 ms: NVIDIA's driver loading; this laptop is dGPU-only, WARP takes 41 ms). Now the device
  is made on a background thread from the first line of `run`, and the taskbar steps aside after the first frame
  (TAKE_OVER_MSG); the first frame places the bar on its strip without reserving it, so it doesn't jump when the
  reservation follows. Left over: the driver's ~0.5 s (the WARP-first option, declined for now)

## Phase 7 — Settings window
- ✅ 7.1 Decide: WebView2 (`wry`) vs native for the on-demand settings process → **WebView2** (user, 2026-12-01),
  in its own `kiradock-settings.exe` that exits when closed; RAM as low as WebView2 allows (plain HTML, no framework)
- ✅ 7.1b Dock modes (user, 2026-12-01): **Reserve space** (today) / **Dodge windows** (no reserved strip: maximized
  windows fill the screen, the dock slides away while a window over it reaches the screen's bottom (maximized,
  snapped — user picked this over "any overlap") and comes back as an overlay when the
  mouse rests on the bottom edge ~250 ms) / **Auto-hide** (always hidden until hovered). Fullscreen apps still hide
  it with no reveal. Hidden = nothing drawn. Default stays Reserve space; dock + status island + left island hide
  together (user). In the floating modes the dock is bigger (`overlay_size`, default 125%, 100–150% in Settings)
  and lifted 10 px off the edge (user).
- ✅ 7.1c Hidden-dock extras (user, 2026-12-01): an app's attention flash peeks the hidden dock; a hotkey shows it
- ✅ 7.2 General: position, size, auto-hide, taskbar hide mode, start with Windows (position = top edge, stays 8.3)
- ✅ 7.3 Sections & widgets editor (drag & drop) (user, 4.2): create / rename / delete / reorder your own
  sections; put widgets anywhere — any section, any position. Decided 2026-12-01: deleting a section moves its items
  to the neighbouring section; Start + Search stay fixed (user: not needed, the left island covers "before Start").
  Layout (user, 2026-12-02, after clickable mockups of both): **the mix** — a little copy of the dock on top (sticky)
  and a card per section below; drag on either
- ✅ 7.3b "Pin apps" page (user, 4.1): installed apps (Start menu) with a pin toggle + section picker —
  pin apps without opening them first. Its own page (user's pick over a "+ App" button on the section cards)
- ✅ 7.4 Theme picker + live preview; effect intensity slider; Appearance (look + looks per state, now only in the menu).
  Layout (user, 2026-12-02, after clickable mockups of three): **B** — a preview that stays on top (pick the situation:
  desktop / window open / maximized / Start / Task View / energy saver; click an icon to try the effect level), with
  **C's** theme list (radio cards) and effect-level cards; looks per state as button rows. Appearance is **greyed out**
  for a solid theme (Anime Paper: its paper covers the backdrop, so looks change nothing) with a note saying why;
  the note also says looks show best with Default and Anime Night
- Budget check (2026-12-02, release, user's config: Reserve space at 125%, Default theme, Mica, effects manga):
  idle **13.4–14.3 MB** after a morning's use (18.1–18.6 MB fresh) + **1.4 MB** watchdog, idle CPU 0.03–0.06%, GPU
  0.02–0.03%, exe 1.78 MB ✅; per dock mode (scratch config) idle CPU reserve 0.056% / dodge 0.024% / auto-hide 0.022%,
  6 auto-hide reveal + hide cycles 0.13%, ~19 MB ✅; hover sweeps over left island + dock 1.80–1.98% of all cores ✅
  (< 3%); effects (8 windows opened + closed at manga) peak 23.4 MB ✅ (≤ 100 MB). **Settings** (kiradock-settings.exe
  0.97 MB) costs nothing until opened; while open (all 5 processes): General 52.2, Sections 57.5, Pin apps 65.5,
  Theme 54.9 MB; closing leaves no process behind ✅. Cold start 0.57–0.66 s (over 300 ms: the NVIDIA driver's ~0.5 s,
  accepted in Phase 6). target/ cleaned 3.38 → 0.79 GB

## Phase 8 — Polish & ship (→ v1.0) ✅ released 2026-12-09
- 8.0 **Top bar** (user's idea, 2026-12-02, after clickable mockups; they picked "Bar + left island" and then made
  it flexible): a thin strip along the top of the screen with the status items, so the clock and battery stay in
  sight while the dock is away. Its own switch, works with every dock mode
  - ✅ 8.0a The bar: reserved top strip (28 px, fixed — user: 34 was "too thick", no height setting), status island's
    items move up (one-line clock "Wed 2 Dec 17:59", date dimmer); labels and the tray flyout hang under it; own look
    (Appearance → Top bar, or the dock's), own hover-trail / click-effect switches (off by default)
  - ✅ 8.0b Active app name at the left end; clock at the right or in the center (user, a menu switch)
  - ✅ 8.0c Widgets in the bar: any widget, duplicates of the left island's allowed, a compact one-line form (icon +
    number; no graph, no plate, no magnification), right of the clock before `^` (user); media = play/pause + title
    (user); right-click → Add / Remove, greyed out when it wouldn't fit; drag to reorder (user)
  - ✅ 8.0d Settings: a Top bar group on General (switch, clock place, trail, click effects), Top bar look on Theme,
    a Top bar card on Sections (add / remove / drag, widgets to and from sections; ones without room marked) (user)
  - ✅ 8.0e Budget check of the whole bar (polish left for later: user found no obvious issues in daily use)
  - ✅ 8.0f App switcher (user, 2026-12-02): click the app name → the running apps, click one to switch to it;
    exists only while open. User picked "C" from clickable mockups (list / cards / list + preview): a list with
    each app's windows under it and a live picture of the row under the mouse
- ✗ 8.1 Multi-monitor — moved after v1.0 (user, 2026-12-02: v1 ships on the main monitor only) → A.6
- ✅ 8.2 Scale and resolution changes on the main monitor (v1 = main monitor only; a second monitor or the main one
  changing can't be tested here — no second screen)
- ✗ 8.3 Top-edge position — dropped (user, 2026-12-02: the top bar covers the top edge; the dock stays at the bottom)
- ✅ 8.4 Edge-case pass: virtual desktops, Store apps, admin windows, Explorer crashes
- ✅ 8.5 Installer: own setup.exe (design "A"), per user, uninstall restores the taskbar; + portable zip (2026-12-04)
- ✅ 8.6 Final budget audit (2026-12-04) + README with screenshots and two GIFs (2026-12-05)
- ✗ 8.7 / 8.8 / 8.10 → moved after v1.0 as A.7 / A.8 / A.9 (user, 2026-12-09: release v1 today)
- ✅ 8.9 Tips & tricks page (user, 2026-12-03; done 2026-12-05): a list of the useful features nobody finds by themselves
  (drag a widget or pin off the dock to remove it, Shift+click = new window, wheel on volume / brightness,
  click the app name for the switcher, ...). Where it lives (Settings page, README, both) to decide.
  Also (user, 2026-12-05): in Dodge / Auto-hide the desktop icons' bottom row can sit under the dock and the left
  island (nothing is reserved, so Windows lays icons out to the bottom edge) — tip: turn off Auto arrange and move
  them, or use Reserve. Known limit, no code: reserving only on the desktop would make the icons jump every switch.
- ✅ 8.11 First-install defaults (user, 2026-12-05; done 2026-12-09): a brand-new install starts with the user's own
  setup (Dodge, top bar on with its widgets, Anime Night, manga, looks, sizes, left island), Keep dock up pin, File
  Explorer pinned first; the apps are the new user's own Windows taskbar pins. Existing configs are untouched
- ✅ 8.12 True charging state (user, 2026-12-05): the battery icon showed "charging" whenever Windows said plugged in,
  but a worn charging port can leave the charger detected with no power getting through (battery draining at 23 W
  "on AC"). Four states from the battery's real flow: charging (bolt), plugged in + holding (plug), plugged in but
  draining (red + "!", mockup A), on battery; watts in the hover label. Wi-Fi icon: dot + two arcs (user)
- ✅ 8.13 v1.0.1 fixes (user, the day after release, from a fresh install): Dodge also slides away for a restored
  window reaching more than 12 px into the dock (a restored Discord sat ~40 px under it, message box covered);
  Win+Shift+D always sends it away in Dodge, until brought back; opening the app again while it runs opens Settings
- ✅ 8.14 v1.0.2 fix (user, from a friend's desktop on Wi-Fi): the Wi-Fi icon showed "not connected" (red ×) while
  online — Windows 11 24H2 refuses the Wi-Fi connection query without location access. User: AniDock should never
  ask for location → only the interface state + RSSI (no consent needed); bars refresh on connection changes only
  + (2026-12-15, user's cold boot) the network icon showed "wired" with Wi-Fi not connected: Radmin VPN's
  virtual adapter carries a fallback route → only real network hardware counts now
- Budget check (2026-12-04, 8.6 audit, release 82756ec, user's config: Dodge + keep up, Default, Acrylic, manga,
  top bar with 6 widgets): idle **26.5 MB** after ~40 min incl. 30 min of real use (19.9–20.6 MB fresh) + **1.4 MB**
  watchdog, idle CPU 0.01–0.09%, GPU 0.03–0.05% ✅; hover sweeps (warm) dock 1.54–2.00%, left island 1.51–1.61%,
  top bar 2.17–2.34% of all cores ✅ (< 3%; the first sweeps 40 s after a start read 2.7–3.0% — warm-up);
  effects (8 windows opened + closed at manga) peak **24.9 MB** ✅ (≤ 100 MB), 22.3 MB once trimmed; switcher and
  previews 2 × 10 each: first round +3 MB once (software drawing loads), second flat — handles / GDI / USER flat, no
  leak; Settings 52.8–55.0 MB while open (5 processes), none left after closing ✅; dock exe 2.09 MB, settings
  1.04 MB, installer 1.68 MB, zip 1.26 MB ✅; widgets ≤ 1 Hz (net 1 s, CPU / RAM 2 s, rest 30 s+ or events) ✅.
  Cold start: dock visible 0.48–0.62 s (accepted, NVIDIA driver), taskbar handed over at 1.6–1.8 s. Safety:
  killed dock → watchdog restored the taskbar in 173 ms; watchdog + dock killed → `--restore-taskbar` put the
  user's auto-hide setting back (off), no state file left ✅. Explorer restart not re-run (8.4; closes their
  File Explorer windows)
- Budget check, phase end (2026-12-09, v1.0.0 release build, user's config: Dodge, Anime Night, manga, top bar with
  CPU + RAM): idle **22.9 MB** + 1.4 MB watchdog, **0.09%** CPU, GPU 0.03% ✅; installer 1.69 MB, zip 1.27 MB ✅. Cold
  start to dock visible 0.61–0.74 s, taskbar handed over 2.2–2.5 s — the audit build 82756ec measured the same today
  side by side (0.61–0.72 / 2.2–2.4 s), so the PC is slower today, not the code. First run adds ~1 s (pin import).
  target/ was 6.4 GB → cleaned and rebuilt

## After v1.0 — nice to have
- ✅ A.1 Per-app volume popup (user, 5.7): a panel above the speaker — master slider, then one row per app
  playing sound (icon + slider + mute); exists only while open. User (2026-12-14): a click on the volume
  widget (dock or top bar) opens it, mute moves into the panel, scroll still changes the volume; the status
  speaker keeps opening Quick Settings; rows like Windows' mixer (every app with a sound session, playing
  first); an output device picker on top; look "B · Manga panels" from a canvas of three — then, after
  trying it, A's list look with B's striped sliders, 288 px wide (user, 2026-12-15)
- ☐ A.2 Todo / quick notes popup panel (user, 2026-11-28; was 5.8)
- ☐ A.3 Pomodoro timer (user, 2026-11-28; was 5.9)
- ☐ A.4 Weather (Open-Meteo, location from config) (user, 2026-11-28; was 5.10)
- ☐ A.5 Dock size setting (user, 2026-11-29): one scale for the whole dock and island — bar height, icons,
  widgets, text, island all grow together (and the reserved strip / window with them). Why: widget labels
  ("CPU", "RAM") and small glyphs like the Bluetooth icon are hard to read at today's size
- ☐ A.6 Multi-monitor (was 8.1; user: not for v1): dock per monitor or primary only (setting); whether the top bar
  goes on every screen; each dock showing its own screen's windows or all
- ☐ A.7 Redraw only what changed (was 8.7, moved after v1 by the user 2026-12-09; user, 5.3): dirty-rect presents, so a widget's once-a-second graph
  doesn't repaint the whole dock (idle 0.10–0.13% with graphs on vs 0.05–0.07% off). 6.0a measured: what's
  left per frame is fixed overhead (an empty frame costs ~60% of a full one), so this mostly saves GPU /
  compositor work, not dock CPU — decide with the user whether it's still worth it
- ☐ A.8 Minimize admin windows (was 8.8, blocked: needs signing; user, 2026-11-30): Windows blocks a normal app from minimizing an
  elevated window (Task Manager, admin Terminal) — ShowWindow, ShowWindowAsync, CloseWindow all refused.
  Today the click only moves the focus to the next window, which covers it (nothing visible when it's the
  only window). Fix: a tiny helper exe with `uiAccess="true"` in its manifest (must be signed and live in
  Program Files, so it ships with the installer, 8.5); the dock asks it to minimize. Keep it idle-free.
  **Blocked (2026-12-04):** uiAccess needs a trusted code signature and the user won't pay for one; possible
  later only through free signing (SignPath, once the project qualifies).
- ☐ A.9 Start right-click (Win+X) menu covers the dock's icons (was 8.10, moved after v1 by the user 2026-12-09; user, 2026-12-03). Tried in the 3.1
  follow-up (a XAML popup that places itself; user then: leave it). **Brainstorm first, no code yet.**

---

## Log
- 2026-11-26 — Project created; scope and roadmap drafted. Next: Phase 0.1.
- 2026-11-26 — 0.1 done: Rust 1.100.0 (minimal profile + rustfmt + clippy) on C:; VS Build Tools 2022
  (MSVC 14.44 + Windows SDK 10.0.26100 only) on D:. Test program builds and runs. Next: 0.2.
- 2026-11-26 — Taskbar strategy: default to Windows auto-hide (safe if we crash), restore user's
  original setting on exit; "hide completely" optional.
- 2026-11-26 — 0.2 done: git + Cargo project, private GitHub repo. Next: 0.3 (branch `phase-0-setup`).
- 2026-11-26 — 0.3 + 0.4 done: Win32 window (`windows` 0.62.2), DPI-aware (dev laptop = 125%).
  Baseline 1.15 MB private WS / 12.7 MB total WS (mostly shared system DLLs) / 0% CPU / 120 KB exe.
  Expect the next jump at 1.1 when Direct3D/Direct2D/DComp load (GPU driver). Next: Phase 1.
- 2026-11-26 — Phase 0 merged (PR #1). 1.1 done: translucent rounded bar via D3D11 → DXGI → D2D → DComp,
  prefers the low-power GPU (dev laptop only exposes GTX 1650), WARP fallback. Static bar:
  GPU 9.5 MB private WS / WARP 2.7 MB. Next: 1.2.
- 2026-11-26 — **Decision: GPU rendering is the default** (smooth animation matters). Switch default to
  WARP (CPU) only if RAM exceeds 40 MB or battery drain becomes noticeable: sustained idle GPU usage
  > ~0%, or Kiradock showing as a top drain in `powercfg /batteryreport`. Add GPU % to measure.ps1.
- 2026-11-26 — 1.1 committed (718a1e2); measure.ps1 reports GPU %. 1.2 done: AppBar reserves a
  100 px strip (bar 64 + 2×8 gap, at 125%) → work area 1020→920 while running, restored on close.
  Force-kill test: Explorer frees a dead appbar's strip within ~1 s (good for crash safety).
  Ctrl+C in the console now closes cleanly. Note: .NET `Screen.WorkingArea` is cached — verify
  with raw `SystemParametersInfo(SPI_GETWORKAREA)`. Next: 1.3.
- 2026-11-26 — Sizing: bar 56 logical px tall (Win11 taskbar = 48; extra room for hover magnify),
  4 logical (5 px @125%) gap above/below. **Design: icons only, no app-name labels/tooltips**;
  Windows-style open/focused indicator pill under icons. (Old 2.3 "hover labels" removed.)
- 2026-11-26 — 1.3 done (`src/taskbar.rs`, `src/edge_guard.rs`): auto-hide by default, original setting
  saved to `%LOCALAPPDATA%\Kiradock\taskbar-state.txt` first and restored on quit / Ctrl+C / console
  close / logoff; flags `--hide-taskbar`, `--restore-taskbar`. Findings: auto-hide's edge reveal *does*
  slide the taskbar over our dock → invisible topmost edge-guard window over the bottom gap blocks it
  (must stay unowned, or it loses the z-order fight to the taskbar). Explorer re-shows a hidden taskbar
  ~300 ms after the auto-hide switch → WinEvent hook re-hides it. Force-killed Explorer forgets
  auto-hide; TaskbarCreated re-applies it ~4 s later. All tests pass. RAM 15.7 MB private WS, but the
  unchanged 1.2 build also measures 15.4 MB today (environment, not code; 1.3 adds ~0.4 MB). Next: 1.4.
- 2026-11-26 — 1.4 done (`src/watchdog.rs` + panic hook in `main.rs`): the dock starts
  `kiradock.exe --watchdog <pid>`, which blocks in `WaitForSingleObject` (0% CPU, 0.9 MB) and restores
  from the saved-setting file if the dock exits without deleting it. Tested: force-kill in auto-hide and
  hide modes → restored within 1.5 s. Panic hook restores, frees the AppBar, then `TerminateProcess` —
  without that, a panic in `wndproc` aborts and Windows Error Reporting holds the frozen bar on screen
  for several seconds. Debug-only `--test-panic` flag. Not covered: "End process tree" (kills both;
  next start or `--restore-taskbar` fixes it). Budget: 15.6 + 0.9 MB, 0% CPU/GPU. Next: 1.5.
- 2026-11-26 — 1.5 done (`src/tracker.rs`, `src/debug_overlay.rs`): `RegisterShellHookWindow` events
  trigger a full `EnumWindows` re-scan (sub-ms; can't drift out of sync), list kept in first-seen order,
  focused window mapped through `GA_ROOTOWNER` (dialogs count for their app). Filters: visible, not
  cloaked, unowned / not tool / not no-activate unless `WS_EX_APPWINDOW`, titled, not `Progman`. Titles
  via `InternalGetWindowText` (never messages a frozen app). Matches the real taskbar's running list;
  live test with Notepad, Calculator (Store app: shows as ApplicationFrameHost.exe → AUMID grouping in
  1.6), Explorer folder. `--debug-windows` overlay: click-through via WS_EX_LAYERED+TRANSPARENT works
  with DirectComposition (useful data for 1.9). Idle: 0 redraws / 10 s. Budget 15.7 + 1.0 MB. Next: 1.6.
- 2026-11-27 — 1.6 done (`src/dock.rs`, `src/icons.rs`; app ID in `tracker.rs`): app ID = window
  AUMID → packaged-process AUMID → lowercased exe path (Calculator now groups as
  `Microsoft.WindowsCalculator_…!App`, not ApplicationFrameHost). Icons via `IShellItemImageFactory`:
  Apps folder by AUMID → exe file → `WM_GETICON`; fetched at 2× draw size for future magnification,
  alpha auto-premultiplied, cached per app on the GPU. Bar width follows icon count (40 px icons,
  8 px spacing). Found + fixed: Explorer sends a burst of ABN_POSCHANGED while the taskbar animates
  into auto-hide and we redrew for each → `relayout` now skips unchanged placements; `measure.ps1`
  settle 3 → 6 s. Budget: 19.3 MB (+~3.5 MB: shell icon code) + 1.1 MB watchdog, 0.02–0.04% CPU,
  0% GPU. Next: 1.7.
- 2026-11-27 — 1.7 done (`src/winops.rs`, click/hover/pill in `dock.rs`): click = focus the app's
  most recently used window → minimize if it's the only one and focused → cycle if several. Acts on
  button-up; `SetForegroundWindow` is allowed because our thread got the click (no refusals in tests);
  `ShowWindowAsync` so frozen apps can't hang us. Indicator pill (6 px dim = running, 16 px accent =
  focused), hover highlight via `TrackMouseEvent`. **Sizes changed on user feedback** (icons felt big and
  cramped): icon 40 → 32, spacing 8 → 14, side padding 8 → 12. Gotcha: `WM_MOUSELEAVE` isn't in
  WindowsAndMessaging; an unknown name in a `match` arm became a catch-all binding (compiler warned
  "unreachable pattern"). Real-click test: all 7 steps correct. Budget 16.6–17.0 + 1.1 MB, ≤0.04% CPU.
  Next: 1.8.
- 2026-11-27 — 1.8 done (`src/config.rs`, `src/pins.rs`): `%APPDATA%\Kiradock\config.toml` (serde +
  toml; exe 0.29 → 0.58 MB). First run imports Windows pins: .lnk files copied to `Kiradock\pins`,
  order recovered from the `Taskband\Favorites` registry blob (UTF-16 file-name offsets; matched the
  real taskbar). A broken config is reported (line/column) and never overwritten. Pins first, then
  other running apps; windows match a pin by AUMID, or by exe when the window has no AUMID (VS Code,
  Explorer). Click a closed pin = launch (ShellExecute on the .lnk, `AllowSetForegroundWindow` so it
  comes to the front); Shift+click = new instance (`shell:AppsFolder\<AUMID>` for Store apps).
  **Bug found + fixed:** ShellExecute runs a message loop inside → our wndproc re-entered while DOCK
  was borrowed → "RefCell already borrowed" panic (hook restored the taskbar). Rule now: decide under
  borrow, act after (`winops::Action`); handlers use `try_borrow` and re-post work when busy.
  Note: Win11 Explorer opens Shift+click as a new *tab*. Unverified: Discord/Firefox window↔pin
  matching (not launched in tests). Budget 18.3–18.8 + 1.1 MB, ≤0.02% CPU. Next: 1.9.
- 2026-11-27 — 1.9 done (spikes; Scope §6 open questions answered):
  (1) **Overflow → one tall window.** The AppBar reserves only the strip, but our window is full monitor
  width and `HEADROOM` (48 px) taller than the bar; the bar draws bottom-centre. Magnified icons have
  room up to ~2.8× (no need to shrink icons). Opening/closing apps no longer resizes the GPU surface.
  (2) **Click-through → `SetWindowRgn`** to the "hot" rects (bar + magnified icon). Verified with
  `WindowFromPoint`: headroom and sides pass clicks through, magnified part is clickable. The region
  also *clips drawing* (DComp content outside it is invisible) — fine for magnification; Phase 6
  effects outside the dock need a temporarily bigger region or a click-through overlay window
  (WS_EX_LAYERED|TRANSPARENT works with DComp, see 1.5). Region update ≈ 0.85 ms (debug): for 2.2,
  update it when the hovered set changes, not every animation frame. (3) Foreground: settled in 1.7.
  `--spike-magnify` flag stays as a test aid until 2.2 replaces it.
  **Found + fixed:** minimizing the only window made Windows focus the taskbar; in auto-hide mode a
  focused taskbar slides up over the dock (and steals the next click — it opened Search). Minimize
  now picks the successor itself (next app window, else desktop) + `SW_SHOWMINNOACTIVE`. Since the
  taskbar can also get focus in ways we can't undo (closing Search/Start), **user decision: default is
  now hide completely** (`--auto-hide-taskbar` keeps the old mode; edge guard only there).
  **Found + fixed:** a slow-exiting dock's watchdog "restored" from the *next* dock's saved file, so
  when that dock was killed nobody restored → taskbar left hidden. The file now records its owner PID
  (`<state> <pid>`); watchdogs only act on their own dock's file. Tested: overlapping instances,
  quit→restart→kill ×3, panic hook alone, kill dock+watchdog → `--restore-taskbar`.
  One unexplained budget outlier (2.4% CPU, GPU 0.07% — the dock was redrawing; likely real mouse
  activity over it); not reproducible in 6 runs incl. identical conditions. Phase 1 complete.
- 2026-11-27 — Phase 1 merged (PR #2); branch `phase-2-dock-feel`.
- 2026-11-27 — 2.1 done (`src/anim.rs` + frame loop in `main.rs`): `Spring` (semi-implicit Euler, ≤1/240 s
  sub-steps, snaps to rest within a precision — 0.25 px for positions so the invisible tail doesn't
  cost frames) and `Tween` (eased, reversible mid-way); first unit tests (`cargo test`). Frame loop:
  swap chain with a frame-latency waitable object (max latency 1); `MsgWaitForMultipleObjectsEx`
  waits on messages + that handle only while something is dirty/animating, otherwise just on
  messages → zero frames idle. All drawing now goes through `request_frame()` (a flag) → one frame
  per refresh. First uses: hover highlight fade (0.12 s), pill width/colour springs, icons slide and
  bar width springs when apps open/close (first update snaps, no intro). Measured: hover fade 8
  frames / ~115 ms, app open/close ~24 frames / ~0.5 s, then idle; CPU during a continuous hover
  sweep 1.8% (release; budget < 3%); idle 0.02%, GPU 0%, 18.1–18.4 + 1.1 MB. Next: 2.2.
- 2026-11-27 — 2.2 done (`dock.rs`): the pointer's x drives a raised-cosine falloff (1 under the pointer →
  0 at 2.5 slots); grown icons push neighbours apart and the bar widens by half the growth on each side,
  so the icon under the pointer stays put (unit-tested). A 0→1 spring fades the effect in/out on
  enter/leave. Strength = `[dock] magnification` in config.toml (default 1.75, 1.0 = off → old hover
  highlight; clamped 1–2.5). `--spike-magnify` removed. **Sizes changed on user feedback** (too big when
  magnified): icon 32 → 24, bar 56 → 48 (= Windows 11), headroom 48 → 32; magnified icon 56 → 42 px.
  **Perf findings:** the first version (region following the icons every frame) cost 4.8% CPU while
  sweeping — over budget. (1) `SetWindowRgn` costs ~1.3 ms: the falloffs of all icons sum to exactly
  2.5 mid-dock (5 evenly spaced samples of a cosine period sum to 0), so the max footprint is known →
  region = bar at rest, one fixed band while magnifying (set twice per hover). The thin band above the
  bar belongs to the dock while hovering (macOS-like). Also skip `ABM_WINDOWPOSCHANGED` for
  region-only changes. (2) EndDraw ~1.3–2 ms came from `HIGH_QUALITY_CUBIC` icon scaling →
  `MULTI_SAMPLE_LINEAR`: ~0.33 ms, visually identical at 3× zoom. Our own paint code is ~0.05 ms.
  Sweep CPU 4.8% → 1.3–2.2% (noisy run to run).
  **Found + fixed (pre-existing):** a clean exit took ~9.8 s — `main` returned after 0.6 s, the rest was
  DLL teardown we don't control. Now `TerminateProcess` after our cleanup (like the panic hook): 0.6 s.
  **Found (not fixed):** a running Discord window shows as a second icon instead of lighting up its pin
  (window↔pin matching, unverified since 1.8). Testing note: PowerShell's `Start-Process -PassThru`
  objects misreport `HasExited`/`WaitForExit` — poll `Get-Process -Id`.
  Budget: 16.4 + 1.1 MB, idle CPU 0%, GPU 0%, exe 0.61 MB. Next: 2.4.
- 2026-11-27 — Fixed Discord pin matching (`pin_runs` in `dock.rs`): Discord's window has no AppUserModelID
  and runs `<folder>/app-<version>/Discord.exe`, while the pin is the Squirrel launcher `Update.exe
  --processStart Discord.exe`. Pins on a Squirrel `Update.exe` now match `<same folder>/app-*/<target>`
  (narrow on purpose; covers Slack etc. too). Unit-tested; live: Discord pin shows its running pill,
  no duplicate icon. Next: 2.3 cloud trail.
- 2026-11-27 — **Budget decision (user):** idle stays ≤ 40 MB, but *while an effect plays* up to 100 MB is OK.
- 2026-11-27 — 2.3 done (`src/fx.rs` + trail in `dock.rs`): our own manga dust trail. Sweeps faster than
  220 px/s drop a puff every 15 px, 8 px behind the pointer, on the bar's "floor" (pill line); faster =
  bigger. Each puff = 3 random-ish lobes; pass order ink outlines → shadow fills → offset light discs,
  so neighbouring puffs merge into one outlined, cel-shaded cloud. Pop in (back-out overshoot), drift
  back/up with drag, shrink away in 0.42 s (no alpha fade: it would reveal inner outlines). Drawn behind
  icons/pills (first try was in front: covered icon bottoms). Fixed pool of 24 (oldest reused), xorshift
  RNG, no allocation. `[dock] hover_trail = true`; off when Windows "Animation effects" is off (re-read on
  WM_SETTINGCHANGE; not live-tested — would mean toggling the user's setting). Added `windows-numerics`
  (D2D ellipse points; already in the lock file). Sweep CPU 2.2–2.7% (was 1.3–2.2% without trail;
  budget < 3%, little headroom left), RAM 16 MB while sweeping, idle 12.8 + 0.7 MB / 0.06% / GPU 0%.
  Next: 2.4.
- 2026-11-27 — 2.4 done (`dock.rs`): per-icon `presence` spring (0..1) scales the icon *and* its slot; rest
  positions + bar width are derived from it (replaces the x and bar-width springs). Unpinned apps grow in
  from their bottom edge (slight overshoot) and shrink out in place while neighbours slide; a closing app
  stays as `leaving` (not clickable) until fully shrunk; reopening mid-shrink grows it back. Launch bounce:
  parabolic hops (12 px, 0.55 s) until a new window appears or the app takes focus; finishes the hop;
  6 s timeout. Hot rect reaches up for bounces. User's idea to test with an unpinned app caught a bug:
  the leaving icon's pill stayed (stale window list). **Found + fixed:** (1) ShellExecute blocked the UI
  thread ~1 s, so the bounce only appeared once the app was booting → launch on a thread (also ends the
  1.8 re-entrancy hazard). (2) The swap chain's frame-latency waitable sometimes never signalled after an
  idle spell → a wanted frame was never drawn (dock stayed magnified, ~1 in 5 click-then-leave tries) →
  draw anyway after 100 ms. (3) Spurious WM_MOUSELEAVE when the region changes with the mouse still on the
  dock → ignored if the cursor is over us. (4) Clicks now re-scan windows/focus first (a stale "focused"
  turned a click into minimizing a background window). Debug builds now log clicks, focus refusals and
  any message taking > 50 ms. **Open:** user saw a Firefox click do nothing *and no hover magnification*
  (dock not receiving the mouse?) — not reproduced; two docks were running at times. Budget: 11.7 + 1.2 MB,
  idle 0.04% CPU / 0% GPU, sweep 1.7%.
- 2026-11-27 — 2.4 follow-ups from the user's testing: (1) **Firefox's pill missing after a cold start**
  until some unrelated event: windows can become dock-worthy without a shell event — measured Calculator:
  visible but DWM-*cloaked* for ~250 ms, uncloaks silently. Now out-of-context WinEvent hooks (show,
  name change, cloak/uncloak; top-level only, own process skipped) request a coalesced re-scan *only*
  when a window's eligibility disagrees with what's tracked → Calculator's icon 6 ms after uncloak; 0
  hook-triggered re-scans in 20 s of normal use; idle 0.02% CPU. (2) **Unpinned apps "appear with no
  animation"**: the grow-in was done in ~0.25 s (filmstrip confirmed) → split into a critically damped
  slot (`presence`, ~0.45 s, neighbours glide) and a bouncy icon `pop` spring (~15% overshoot).
- 2026-11-27 — 2.5 done (`src/ghost.rs` + drag in `dock.rs`/`main.rs`; `config::save_pins`,
  `pins::find_shortcut`). Press an icon and move past Windows' drag threshold (SM_CXDRAG) → the mouse is
  captured and the icon lifts into a **drag window**: a small layered window (UpdateLayeredWindow),
  drawn by a *software* Direct2D DC render target — no second GPU device; exists only during a drag /
  landing / poof. A gap opens where it would land; dropped in the dock it flies into its slot. **User
  decisions:** dragging a running unpinned app into the pins pins it; unpinning a running app keeps it
  as a running icon; unpin = dust poof (same puffs as the hover trail, `Puffs::burst`). Pins dragged one
  bar height (48 px) above the bar go see-through = "release to unpin". Drop position is measured
  against the rest layout *including the gap*, which makes it steady (unit-tested: no flip-flop). A
  running app counts as "pinned" only left of the spacing after the last pin — its own spot right after
  them means no change, so a tiny accidental drag never pins. **New general mechanism:** icons that
  change places in the list *slide* there (per-icon `shift` spring, FLIP: nudge by the jump, spring to
  0) — applies to every rebuild, not just drags. `update` now keeps the tracker's window list so
  `rebuild` can re-derive icons on drag moves; window events mid-drag keep the gap. Unpinning keeps the
  .lnk in the pins folder, so dragging the app back in restores its shortcut/app ID (tested live with
  File Explorer). Pins made from running apps without a shortcut launch by AUMID first (Store apps'
  window exe is just ApplicationFrameHost). The pin list save re-parses the file and never overwrites
  one that doesn't parse. Press now captures the mouse, so a click only counts if released over the
  dock. Capture lost mid-drag (Alt+Tab etc.) puts the icon back. **Perf found + fixed:** redrawing the
  drag window every frame pushed drag CPU to 2.9% → skip the redraw when only its position changes
  (SetWindowPos): drag 1.6–2.3% (one 3.1% outlier in 5 runs; hover sweep 1.6%). RAM 12.1 idle → 13.5–
  13.9 MB while dragging → ~13 MB after (Direct2D software rasterizer stays loaded). Idle 12.2 + 1.1 MB,
  0% CPU/GPU, exe 0.71 MB. 34 unit tests.
- 2026-11-27 — 2.6 done (`src/menu.rs`, `show_menu` in main.rs). **User decisions:** native Windows menus;
  quit lives in a **Kiradock menu** shaped like TranslucentTB's tray menu (user's screenshot: per-state
  look submenus, Advanced, Open at boot, Exit) — for now just Exit, opened on the bar's empty ends and
  as "Kiradock ›" in every icon menu; roadmap now has 3.4 tray (spike: does Windows' overflow flyout
  open with the taskbar hidden? else our own tray host; Kiradock tray icon) and 3.7 dock look per state
  (TranslucentTB-like features, our own code — it's GPL). Icon menu: Open / New window (= Shift+click,
  bounces), Pin to dock (slides to the end of the pins) / Unpin from dock, Close window / Close all
  windows (WM_SYSCOMMAND SC_CLOSE, posted: apps can still ask to save). Dark menus via uxtheme's
  undocumented `SetPreferredAppMode` (ordinal 135, + 136 FlushMenuThemes), following the app colour
  mode; falls back to light if missing. Menu commands act on the icon by app ID (the list can change
  while the menu's modal loop runs). Windows only closes a menu on outside clicks if its owner is
  foreground, so the dock takes focus for the menu; the tracker ignores our own windows as "focused"
  (no pill flicker) and focus goes back afterwards. **Found + fixed:** "Close window" on the focused
  app left the *dock* focused (keystrokes went nowhere) — focus now goes to the next app window first,
  plus a guard: whenever the dock is activated without a menu open, it hands focus on. **Known:** the
  bar's empty ends are only a few px once the edge icon magnifies — the Kiradock submenu covers it
  until the tray icon (3.4). Live-tested: menu over Firefox (dark, rounded), pin/unpin Docker Desktop,
  Explorer New window + Close all windows, focus returns to VS Code, Exit restores the taskbar.
  37 unit tests. Phase 2 complete.
- 2026-11-27 — Phase 2 merged (PR #3); branch `phase-3-taskbar-basics`. Roadmap additions from the user
  (Windows taskbar parity — "don't take away useful features"): 3.8 window previews, 3.9 jump lists,
  3.10 attention flash (+ progress bars only if feasible).
- 2026-11-27 — 3.1 done. **User decisions:** islands layout; Start icon = our own "kira" sparkle (Direct2D
  path: 4 quadratic curves pinched to the centre + a small white twin; no logo); a Search pill like
  Windows' search box (fixed 108×28, doesn't magnify; DirectWrite label). Start magnifies like an icon;
  accent pill under it while Start is open. Click = Windows key via `SendInput` (no official API; it also
  closes Start — toggle; if our click already closed it, we don't reopen). Right-click = Win+X menu (it
  appears where Windows' hidden Start button would be). **Search pill = Windows key too** (user's idea):
  Win+S drew Windows' own search field where the hidden taskbar's search box sits — over our dock
  (user's taskbar search mode = "Search box"); Start's panel has its field at the top and typing goes
  there. Findings: on build 26300 Start *and* Search are one SearchHost.exe CoreWindow titled "Search" →
  "Start open" = foreground exe is SearchHost or StartMenuExperienceHost. New `EVENT_SYSTEM_FOREGROUND`
  hook → re-scan (Start isn't an app window; also keeps the focus pill fresh). Show-desktop corner
  (`src/corner.rs`): its own tiny window over the strip's right end (reaches the corner pixel, which the
  dock window doesn't), layered at alpha 1 (0 would stop taking the mouse), 70 on hover; click = Win+D.
  **Known:** after Win+X → Esc the focus stays on the hidden taskbar (same as the real taskbar, but
  invisible) — revisit if it bothers. Testing lessons: a leftover spike dock stacked under the test dock
  (a click launched Explorer); the user's typing landed in a Win+X menu opened by a test (Task Manager
  opened) — real-input tests only when the user is away. Budget: 12.9 + 1.1 MB (+0.9 MB DirectWrite),
  0% CPU/GPU, exe 0.71 MB. 40 unit tests.
- 2026-11-27 — 3.1 follow-up (dropped): the Win+X menu opens over the sparkle/Search pill (where Windows'
  hidden Start button would be). Tried lifting it above the dock: it isn't a classic menu on build 26300
  but a XAML popup (`Xaml_WindowedPopupClass`, no EVENT_SYSTEM_MENUPOPUPSTART; first shown off-screen,
  then places and animates itself) — moving it would mean fighting XAML's layout. User: leave it.
  (With Start already open, Windows places it above the dock by itself.)
- 2026-11-27 — 3.2 done (`src/status.rs`): the **status island** (bottom-right, same look as the bar, drawn
  on the dock's surface — no extra window; window region = dock ∪ island via `CombineRgn`). Clock + date
  in the user's own format (`GetTimeFormatEx`/`GetDateFormatEx`, null locale = user's), two lines,
  right-aligned like Win11, DirectWrite text layouts measured once per change. A one-shot timer re-armed
  to fire 50 ms after each minute turns → at most one frame a minute; also refreshed on WM_TIMECHANGE,
  WM_SETTINGCHANGE (format) and resume from sleep. Hover brightens it (the dock doesn't magnify then);
  click = Win+N (notification center + calendar, what the taskbar clock opens); right-click = Kiradock
  menu. User: "looks clean". Budget 13.2 + 1.1 MB, idle CPU 0.06%, GPU 0%, exe 0.73 MB. 42 unit tests.
- 2026-11-27 — 3.3 done (`src/quick.rs` + quick group in `status.rs`). **User decisions:** our own icon shapes
  (Wi-Fi fan with 4 lit steps / Ethernet screen / ×; speaker with 0–3 waves or ×; battery with charge fill,
  red ≤ 10% unplugged, bolt when plugged), battery **percentage shown** as text. One group like Win11 →
  Quick Settings (Win+A); clock stays Win+N; separate hover highlights. Event-driven, no polling: power
  setting notifications (battery %, AC) via WM_POWERBROADCAST; Core Audio COM callbacks written in Rust
  with `#[implement]` (volume/mute + default-device change; needs `windows-core` as a direct dependency);
  `NotifyIpInterfaceChange` + `NotifyRouteChange2`; WLAN notifications. Callbacks run on Windows' threads
  → post one coalesced QUICK_MSG → re-read all (< 1 ms). Internet link = `GetBestInterface(8.8.8.8)` (a
  routing lookup, nothing sent) → `GetIfEntry2` type; Wi-Fi quality via `WlanQueryInterface`.
  **Found + fixed:** idle CPU 0.35% (budget fail) — the reported Wi-Fi quality swings 55 ↔ 84 every few
  seconds and my 25-point steps flipped 3 ↔ 4 bars → a redraw each time; Windows showed full bars → store
  *bars* with generous edges (20/35/50) and a 5-point margin. **Tried + dropped:** opening the panels via
  `ms-actioncenter:` links to avoid Quick Settings' keyboard-focus ring on the Wi-Fi tile: the ring stays
  (Windows draws it whenever the panel isn't opened from its own taskbar button) and links don't toggle —
  keys do. Budget: 14.1 + 1.2 MB, idle CPU 0.04%, GPU 0%, exe 0.75 MB. 44 unit tests.
- 2026-11-27 — 3.4 part 1 (`src/tray.rs`, `^` at the island's left end). **Spike answer: yes** — Windows'
  hidden-icons flyout (`TopLevelWindowForOverflowXamlIsland`) opens with the taskbar hidden. No API, and UI
  Automation sees nothing inside a hidden taskbar, so: Win+B (focus → first tray item), then UIA
  `GetFocusedElement` must report AutomationId `SystemTrayIcon` ("Show Hidden Icons") before we Invoke
  it — else Esc (with all icons shown there's no `^` and Enter would launch an app's icon). Runs on a
  short thread (MTA COM). Windows opens it where the hidden taskbar's `^` would be — over our island
  and our `^` (a second click hit the flyout) → lifted above the island with SetWindowPos once it has
  the focus (works: it's a plain top-level window, unlike the Win+X XAML popup). Click again = Esc.
  **Found + fixed:** closing the flyout (or Win+X → Esc) leaves focus on the *hidden* taskbar → guard:
  EVENT_SYSTEM_FOREGROUND on Shell_TrayWnd → 600 ms timer → still there → hand focus to the top app
  window; Windows refused (anti-focus-stealing: the last input wasn't ours) → `AttachThreadInput` to
  the focused thread around SetForegroundWindow (the usual workaround). **Found + fixed:** the WLAN
  service reports background scans every ~10 s → a re-read (~60 ms debug) each time → only connection /
  disconnection / signal-change codes count now. Budget 14.1 + 1.2 MB, idle CPU 0.02–0.06%, GPU 0%.
- 2026-11-27 — 3.4 done (part 2, `src/trayicon.rs`): **Kiradock's own tray icon** — shows in the hidden-icons
  flyout (taskbar hidden); left/right click or Enter opens the Kiradock menu above it (`Shell_NotifyIconW`,
  NOTIFYICON_VERSION_4 → one message per action with the icon's position). The icon is the Start sparkle
  rasterized in code (same curves sampled into a polygon, 4×4 samples per pixel, 32-bit icon via
  `CreateIconIndirect`): no image file, crisp at SM_CXSMICON for our DPI (20 px at 125%); twinkle white in
  dark Windows mode, deep blue in light. Re-added on TaskbarCreated, redrawn on DPI/theme change, removed
  on exit / session end / panic. After a menu, focus goes back to the previous window unless it was the
  dock, hidden taskbar or the flyout (closed by then) → top app window. **Found + fixed (from 3.4 part 1):**
  right-click on the sparkle → Win+X menu vanished after ~600 ms: the menu keeps the focus on the hidden
  taskbar, so the focus guard took it away. Guard now waits while an Explorer `Xaml_WindowedPopupClass`
  window is visible, uncloaked and on a monitor (re-checks every 600 ms). User: "everything looks good";
  sparkle looks like an AI-assistant glyph → redesign before going public (P.1b). Budget 13.8 + 1.2 MB,
  idle CPU 0%, GPU 0%, exe 0.76 MB. 48 unit tests.
- 2026-11-27 — 3.5 done (`src/fullscreen.rs`): the dock **and the show-desktop corner hide** while a fullscreen
  app is in front on the dock's monitor, and come back on top when it leaves. Rule (ours, not Windows'):
  the foreground window covers the whole monitor (a maximized window stops at the work area, so it
  doesn't), isn't ours and isn't Explorer's (desktop, Task View, Alt+Tab). `ABN_FULLSCREENAPP` is only a
  nudge to re-check — with the taskbar hidden, a dock that wrongly stays hidden would strand the user, so
  every focus change re-evaluates (Alt+Tab / Windows key always bring it back). Checked at the end of
  every re-scan (foreground events, shell hook — whose fullscreen-activated message fired before
  ABN_FULLSCREENAPP in every test, even on a pure resize). Corner layouts stay hidden while aside.
  Tested: borderless window open/close, same-handle resize to fullscreen and back (F11-like), maximized
  window (dock stays); user: real F11 / video / Alt+Tab "works". Budget 14.5 + 1.2 MB, idle CPU 0.06%,
  GPU 0%, exe 0.76 MB. 49 unit tests.
- 2026-11-27 — 3.6 done. **User decisions:** "Open at boot" = a checkmark in the Kiradock menu, **off by
  default**, per-user Run key (`src/autostart.rs`; no admin, listed in Task Manager → Startup apps); a second
  launch **quits quietly**. Registers the running exe (quoted path) — tick it from the release build for
  daily use. Reads Task Manager's own switch (`Explorer\StartupApproved\Run`, odd first byte = disabled) so
  the checkmark never lies; ticking in our menu clears an earlier "Disabled". Single instance: named mutex
  `Local\Kiradock.Dock` checked before the watchdog / taskbar take-over (ERROR_ALREADY_EXISTS → exit 0);
  `--watchdog` / `--restore-taskbar` skip it. Tested: second copy exits in 45 ms (no second watchdog); user
  ticked + unticked → Run value written / removed. Budget 14.2 + 1.2 MB, idle CPU 0.04%, GPU 0%, exe
  0.77 MB. 50 unit tests.
- 2026-11-27 — 3.7a done. **Spike (blur behind our bar):** (1) undocumented accent policy
  (`SetWindowCompositionAttribute`, what TranslucentTB uses): acrylic works, plain blur draws black on this
  build, and it **ignores the window region** (rounded or two-piece) — it would blur our whole full-width
  strip → dropped. (2) Windows.UI.Composition `HostBackdropBrush`: real blur, smooth rounded clip, +0.2 MB;
  needs the documented `DWMWA_USE_HOSTBACKDROPBRUSH` window attribute (black without it) → chosen. (3) DWM
  system backdrop needs a framed window shaped like the bar → not tried. **Renderer** (`render.rs`): last stage
  DirectComposition → Windows.UI.Composition (dispatcher queue on the UI thread, DesktopWindowTarget, swap
  chain via `CreateCompositionSurfaceForSwapChain`, brush pinned top-left, no stretch); two backdrop sprites
  under the content, clipped to rounded-rect geometries placed every frame from `Dock::bar_rect` /
  `Status::rect` (only changes are sent). **Looks** (`src/look.rs`, saved as `look` in config.toml, Kiradock
  menu → Appearance): Acrylic (default, user) / Mica = `TryCreateBlurredWallpaperBackdropBrush` (user idea:
  "use the wallpaper") / Tinted (old look) / Clear / Opaque. **User:** no dark tint on the blur looks — fill
  0, outline only. Blur falls back to Tinted when Transparency effects are off or energy saver is on
  (re-checked on WM_SETTINGCHANGE / power broadcasts) or Mica isn't available. User asked whether the
  island was still tinted: measured — island 9–13 vs wallpaper beside it 11–17 (of 255); their wallpaper's
  corner is near-black. **Also:** hover trail on the status island too (user request) — sweep logic moved to
  `fx::Sweep`, island has its own puff pool. Budget 14.2 + 1.1 MB, idle CPU 0.08%, GPU 0%, exe 0.79 MB
  (first run failed at 1.27% CPU — user was hovering; re-run clean). 53 unit tests.
- 2026-11-27 — 3.7a follow-ups (user requests): **status colours** on the island — battery fill green while
  plugged in, amber ≤ 20 %, red ≤ 10 % (on battery; the % text follows when low); a red cross on the network
  icon when disconnected. **Fixed (from 3.3):** switching Wi-Fi off kept 4 bars — the internet route outlived
  the link and "Wi-Fi not connected" fell back to full signal. Now a link counts only if it's up and connected
  (`OperStatus` / `MediaConnectState`), and Wi-Fi the WLAN service calls disconnected = no network. User
  re-tested: off → red cross, on → bars back. 54 unit tests. Drawing / read-path only: no idle cost.
- 2026-11-27 — 3.7b done. **User decisions:** the Desktop look is the base, every other state overrides it
  or says "Don't change" (the default for all, so nothing changes until opted in); a short fade between looks.
  Kiradock menu → Appearance → Desktop / Window open / Maximized window / Start / Search open / Task View /
  Energy saver (no blurred looks offered there: blur is off in energy saver); saved as `[dock.look_when]`.
  Highest state that applies *and* has a look wins: energy saver > Task View > Start/Search > maximized >
  window open > desktop (`look::resolve`). **Detection** (`src/scene.rs`, from scratch each time): window
  open / maximized = a tracked window on the dock's monitor that isn't minimized (`IsZoomed`); Start/Search =
  the tracker's existing SearchHost check; Task View = foreground `XamlExplorerHostIslandWindow` titled "Task
  View" (Alt+Tab is the same class, titled differently; title is translated — 8.4). Re-checked on focus
  changes / re-scans, plus new WinEvent hooks for minimize start/end and drag end. Maximize/restore has no
  event of its own, only `EVENT_OBJECT_LOCATIONCHANGE`, which also fires for every cursor move → hooked only
  while a Maximized look is set, debounced by a 60 ms timer. Measured (release, ~500 scripted moves/s for
  10 s): under the 15.6 ms CPU-time resolution either way, hook on or off. **Fade:** 150 ms ease-out mix of
  fill/outline colours and the blur layer's opacity (`SpriteVisual::SetOpacity`), ~10 frames then idle; mid-
  fade changes start from what's on screen; instant when "Animation effects" is off. User tested every state:
  "everything works flawlessly". Budget 14.6 + 1.1 MB, idle CPU 0.04%, GPU 0%, exe 0.83 MB. 58 unit tests.
- 2026-11-27 — 3.8 done (`src/preview.rs`). **User decisions:** Windows-like cards (icon + title, live picture,
  × on hover; click = switch, middle-click = close), a name pill for pinned apps that aren't running, Windows
  timing (show after 400 ms on an icon, switch instantly once open, close 300 ms after leaving icon and popup;
  labels go at once). **Spike:** DWM thumbnails (`DwmRegisterThumbnail`) draw on top of a per-pixel-alpha
  layered window as well as on a system-backdrop popup → layered window drawn on the CPU like the drag ghost
  (no GPU chain; bitmap only while shown). Live pictures cost us nothing — DWM composites them. Cards side
  by side, shrinking (to half) to fit the screen; thumbnails kept across refreshes for windows still there;
  a click on the dock / menu / fullscreen app closes it; window list changes refresh it. **Follow-ups (user):**
  too much padding → the pictures included the windows' invisible ~8 px resize borders (a maximized window's
  hang off every screen edge): crop to `DWMWA_EXTENDED_FRAME_BOUNDS` (`rcSource`), and tighter spacing.
  Island unreadable over a white page in Acrylic/Clear → **readability halo** (user picked it over auto
  light/dark content and a tint floor): island content and the dock's sparkle / Search text / pills / icons are
  recorded into a Direct2D command list and drawn over a blurred dark copy (built-in shadow effect), strength
  by look (full on Clear/Acrylic/Mica, ~0 on Tinted, none on Opaque; `Style::halo`). User: "perfect". Also
  found (user): the name "KiraDock" is taken → ROADMAP P.2 rename. Budget 17.5 + 1.2 MB (+3 MB, likely
  Direct2D's effect pipeline for the halo), idle CPU 0.04%, GPU 0%, exe 0.86 MB. 63 unit tests.
- 2026-11-27 — 3.9 done (`src/jumplist.rs`). **Spike:** the documented `IApplicationDocumentLists` gives an
  app's Recent / Frequent (Explorer, VS Code; empty for Firefox / Discord). Apps' own lists live in
  `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations\<hash>.customDestinations-ms`; the hash = CRC-64
  (reflected, poly 0x92C64265D32139A4, init all ones) of the upper-cased AppUserModelID as UTF-16 — found by
  matching Explorer's well-known `f01b4d95cf55d32a`, verified on all pins. Format: version 2, categories
  (custom name + objects / known Recent-Frequent marker / tasks), each ending 0xBABFFBAB; objects = class ID +
  `IPersistStream` data, which Windows' own ShellLink / ShellItem objects load from a memory stream (they
  report how far they read). Only those two class IDs are accepted; anything unexpected = no jump list
  (tests: cut at every byte, bad version, foreign class). **User decisions:** skip *pinned* jump-list items
  (another undocumented format, pinning would mean writing it); small icons per entry (icon location via
  `SHDefExtractIconW`, else the item's shell icon; menu item bitmaps freed with the menu). Menu: sections
  (greyed headings, ≤ 10 entries), Tasks last, then Open / Pin / Close. Entries open via ShellExecute with
  the link's path or shell location + arguments + folder. Apps keyed by exe path (no AUMID) get none.
  Read on right-click: 35–100 ms in debug builds. **Fixes (user):** while a menu is open the dock froze
  mid-animation (magnified, dust hanging) — Windows runs the menu's own message loop, so our frame loop
  stops; now the hover is released and a 15 ms timer draws until at rest (`settle_for_menu`). Clicking the
  same icon to close its menu also minimized the app (the click reaches the dock after closing the menu)
  → that one press is ignored, as on the taskbar. Hover doesn't work while a menu is open (menus capture
  the mouse; same on the Windows taskbar) — accepted. Budget 17.3 + 1.2 MB, idle CPU 0.07%, GPU 0%, exe
  0.90 MB. 66 unit tests.
- 2026-11-27 — Follow-up (user): the gap around the bar in its reserved strip went from 4 to 1 logical px
  above and below (tried 0/0 and 0 above/2 below live first): maximized windows now stop just above the bar.
- 2026-11-27 — 3.10 done. **Spike:** the shell hook sends `HSHELL_FLASH` (0x8006) on every blink "on" and
  `HSHELL_REDRAW` (6) on every "off"; a counted flash ends on "on" (stays lit); `FLASHW_STOP` sends one
  `HSHELL_REDRAW` — the same code as a title change. Flash-until-focused (`FLASHW_TIMERNOFG`, Electron's
  `flashFrame`: Discord, Teams) sends "on" ~once a second forever. **Design (user: amber glow):** an amber
  backplate behind the icon pulses 3× (1.5 s), then stays softly lit with no frames; the pill turns amber and
  long. Only the first "on" pulses (like Windows: blink a few times, then stay lit). Ends when that window
  gets the focus or closes, or when it stops flashing: a redraw with an *unchanged* title, not followed by
  "on" within 700 ms (`FLASH_OFF_TIMER`) — a retitle like "(1) Discord" keeps it lit. Clicking the icon
  brings the window that wants attention. Focused windows don't light. **Progress bars skipped:** apps'
  `ITaskbarList3` progress goes to whatever `Shell_TrayWnd` they find = Explorer's hidden taskbar; reading
  it means injecting into Explorer or replacing the shell. Budget (Phase 3 check) 16.8–17.7 + 1.2 MB, idle
  CPU 0–0.02%, GPU 0%, exe 0.91 MB. 69 unit tests.
- 2026-11-27 — 4.1 done. **User decisions:** sections are *dividers in one dock* (not separate islands or
  left/centre/right placement); unpinned open apps go to the end of the section marked `running = true`
  (default: the first). Config: `[[section]]` (name, running) with `[[section.item]]` entries tagged
  `kind = "app"` + the pin's keys (widgets join as other kinds in 4.2). Old `[[pinned]]` files migrate once
  into an "Apps" section; the original is kept as `config.before-sections.toml`. Dock: each icon has a
  section; a divider (1 px line, 14 px extra room) sits where one section's icons end. Its weight = min(the
  section's most present icon, the most present icon before it), so it shrinks away with a section's last
  icon and isn't touched by others coming and going. Empty sections take no room (can't be dropped into
  yet — 4.4 menus). Drags: the section under the pointer splits at the divider's middle (steady: no
  flip-flop, test); a pin dropped in another section moves there, a running app dropped there is pinned
  there. User's live config split into Apps | Dev. Budget 16.3 + 1.2 MB, idle CPU 0.06%, GPU 0%, exe
  0.99 MB. 77 unit tests.
- 2026-11-27 — Follow-up (user): **dragging never pins** any more — an unpinned running app flies back to its
  place wherever it's dropped (it used to get pinned when dropped among the pins, a 2.5 decision; with
  sections that pinned apps by accident). Pinning = right-click → Pin to dock only. Considered and left out:
  remembering an unpinned app's spot without pinning it. Later: a "Pin apps" page in the Phase 7 settings
  window (installed apps with pin toggle + section picker).
- 2026-11-27 — Code reorganized (user request, before widgets add more): `src/` was 28 flat files with
  dock.rs at 3,100 and main.rs at 2,000 lines. Now one folder per area — `app/` (was main.rs: startup,
  wndproc, frame, mouse, menus, events), `shell/`, `apps/`, `render/`, `anim/`, `ui/` (dock/, status/,
  preview/, ghost, menu, corner) — and the big files split by job, tests in their own files (dock: one
  test file per area). Pure moves (split by script, every line checked, `git mv` for whole files); no
  behaviour change: 77 tests pass, clippy clean, live dock + status island checked. Largest file now
  ~500 lines. PROJECT_SCOPE's architecture tree updated. Budget 16.2–16.5 + 1.2 MB, idle CPU 0–0.12%
  (3 runs, noisy), GPU 0%, exe 0.99 MB.

- 2026-11-27 — Launch speed fix (user: "Firefox takes 2–3 s from the dock"). Measured click → window:
  taskbar ~1.35 s, dock 2.5–3.1 s; the extra second was ShellExecute itself — passing the verb "open"
  costs ~0.8 s before Windows even starts the app, no verb (= default action) ~0.2 s. Now null verb:
  dock 1.37–1.53 s, same as the taskbar. Budget 15.5 + 1.2 MB, idle CPU 0.04%, GPU 0%.
- 2026-11-27 — 4.2 widgets: `src/widgets/` — `Widget` trait (every / update / width / draw / click),
  shared drawing helpers (fonts, "label over value"), and the scheduler: one coalescable timer for all
  widgets, set to the next one due; widgets due within 250 ms share a wake-up; a frame only when a
  widget's text changes; paused while a fullscreen app hides the dock. First widget: CPU % (1 Hz,
  GetSystemTimes; click → Task Manager). Dock: `AppGroup` → `Tile` (an app icon or a widget); widgets
  get sections, dividers, slide in/out and drop targets for pins for free; they don't magnify and
  always light up on hover (user). Config: `kind = "widget"`, `widget = "cpu"`; unknown names show a
  "?" tile instead of breaking the file. User's config got a "System" section with the CPU widget.
  Widgets aren't draggable yet (4.4 menu). 90 tests. Budget with the live CPU widget: 16.0–16.1 + 1.2
  MB, idle CPU 0.04–0.06%, GPU ~0%, exe 0.99 MB.
- 2026-11-27 — 4.3 (user picks): section names on hover (over a divider "Apps | Dev", over a folder its
  name; the preview's name label, keyed `divider:<s>` / `folder:<s>`); right-click any tile → "Collapse
  Dev", a folder → "Expand Dev"; a collapsed section = one folder tile (2×2 mini grid of its first four
  tiles, magnifies like an icon), click it to open. `collapsed = true` saved per section. Its tiles stay
  in the list folded (presence 0: they shrink into the folder and grow back out, keep icons / windows /
  widget state); the folder shows their running / focused pill and attention glow (pulses on a flash,
  stays collapsed); running apps and pins dropped on a folder go inside; folded widgets don't update.
  Fixed: a divider next to zero-width tiles was drawn off-centre (measured from a folded/shrunk tile).
  Icon loading moved to a pass before drawing (folders show icons of tiles drawn after them). Phase 7.3
  extended (user): own sections, widgets anywhere incl. left of Start. 100 tests. Budget 15.1–15.6 + 1.2
  MB, idle CPU 0–0.04%, GPU 0%, exe 0.99 MB.
- 2026-11-28 — Fixes before 4.4. **Pins gone after a reboot (user):** "Open with Windows" starts
  target\release\kiradock.exe, last built before 4.2; it didn't know `kind = "widget"`, so the whole config
  failed to parse → empty dock, and every change was refused (never overwrite an unreadable file). Now an
  item this build can't read is `Item::Other` (kept verbatim, written back, not shown), and any config
  problem pops a tray notification (release builds have no console). Lesson: rebuild release after every
  increment. **Hover cost 6–9% in Task Manager (user):** new `KIRADOCK_PROFILE` frame profiler (stage
  times vs real process CPU every 120 frames; `=spin` draws non-stop without a mouse). The 3.8 readability
  halo (command list + shadow effect, twice per frame) was half the frame: CPU per frame 7.3–8.3 → 4.2–4.7
  ms, our paint 3.7 → 0.65 ms. User: ditch it → removed; readability is 6.2b. "kiradock.exe (2)" in Task
  Manager = dock + watchdog. 101 tests (+2 config, −1 halo). Budget 16.1 + 1.1 MB, idle CPU ~0.1% right after start.
- 2026-11-28 — 4.4a: widgets drag like pins (user: keep it only if it isn't costly like the halo). The drag
  window draws the widget itself (`widgets::Canvas` now takes the base `ID2D1RenderTarget`, so the CPU-drawn
  ghost and the GPU dock share widget code) on a plate in the bar's fill; dropped off the dock = removed in a
  poof. Measured with a scripted 5 s drag: icon 2.3–2.7%, widget 2.5–2.9% of all cores (noise) → kept.
  **Found (user):** dragging the only widget out of "System" emptied it; an empty section has no room and no
  divider, so it couldn't be dropped back. Fix (user pick: only while dragging): every empty section gets a
  `slot:<s>` drop-slot tile (dashed square) while a pin/widget is dragged — an ordinary tile, so layout,
  dividers and `section_at` need no special cases; it becomes the gap when hovered and shrinks away after the
  drop. Empty sections no longer write `item = []`. 110 tests. Budget 16.0 + 1.1 MB, idle CPU 0.08%, exe 1.09 MB.
- 2026-11-28 — 4.4b (user picks: anywhere, spot kept while the app is open, off the dock = fly back):
  `ui/dock/arrange.rs` — at every drop the dock remembers the order of all tiles (`Dock::arranged`, memory
  only); each rebuild puts a remembered running app right after the nearest tile that preceded it last time
  in its section; entries for gone tiles are dropped (close the app → spot forgotten; dock restart forgets
  all). New `Slot::Spot` (like `Slot::Pin`, not saved); pins and running apps now count *all* of a section's
  tiles for the drop position (`Tile::in_place_of`), so a pin can also land between running apps. Drop slots
  open for running-app drags too. User: "everything is perfect". 114 tests. Budget 15.9 + 1.2 MB, idle ~0%.
- 2026-11-28 — 4.4c (user picks: section submenu, a small name box, a new section takes the clicked tile,
  delete merges into the neighbour): every tile's menu gets "Add widget ▸" (`widgets::KNOWN`), "Move to new
  section…" (greyed when the tile is alone in its section — an empty one would be invisible) and `Section "X" ▸`
  (collapse, rename, move left / right, delete; greyed at the ends / for the last section). Dock edits in
  `ui/dock/sections.rs` (`renumber` moves tiles, folder ids and remembered spots along); menu wiring in
  `app/sections.rs`; `ui/namebox.rs` = modal Win32 popup with an EDIT control (Enter keeps, Esc cancels,
  click away keeps; dark, DWM-rounded; exists only while open). User: "works". 124 tests. Budget 14.8–15.0 +
  1.2 MB, idle CPU 0.07–0.12% (CPU widget ticks), GPU 0.04%, exe 1.11 MB.
- 2026-11-28 — 4.5: `FindFirstChangeNotificationW` on %APPDATA%\Kiradock = a waitable handle that joins the
  main loop's `MsgWaitForMultipleObjectsEx` (no thread, no polling); 300 ms settle timer, then `config::reload`
  compares with the text we last read / wrote (own saves and repeat broken saves are ignored). Broken file →
  toast with the line, dock keeps its state (toast now confirmed visible). Applies sections
  (`Dock::replace_sections`, animated) and all `[dock]` settings (`app/reload.rs::apply_settings`, shared with
  startup); waits while dragging / a menu is open. config.rs → `config/` (mod, reload, tests). Header text
  updated (comments are still lost on the dock's own saves). User: "works". 128 tests.
- 2026-11-28 — 5.1: CPU widget gets a graph of the last 20 readings as thin bars beside "CPU / 12%" (user's
  picks: beside the number, thin bars; green bars, user). `widgets/graph.rs`: `History` = fixed 20-slot ring
  buffer (no allocation), `Canvas::bars` = one FillRectangle per bar over a faint track, colour per widget.
  Widget 36 → 80 px. Now a frame every second while it's visible (was: only when the % changed — most seconds
  anyway). Cost vs 4.5: RAM 14.9–15.2 MB (was 14.8–15.0), idle CPU 0.03 / 0.07 / 0.15% (was 0.065%): no
  measurable difference. User's widget wishlist (5.11–5.14) added after a review of an AI-suggested list;
  skipped: clipboard history (Win+V), window switcher (the dock), virtual desktops (undocumented COM that
  breaks across builds), calculator (Search does maths). 129 tests.
- 2026-11-28 — 5.14 (done early, user's buds at hand): `widgets/bluetooth.rs` — "BT" over the lowest level of
  connected devices (amber ≤ 20%, red ≤ 10%), hover lists them (new `Widget::hover`, shown in the preview
  label), click = ms-settings:bluetooth. Reads the battery device property (`{104EA319-…} 2`, what Settings
  shows) with cfgmgr32 every 30 s and 1 s after `WM_DEVICECHANGE`/DBT_DEVNODES_CHANGED (`Widget::on_device_change`,
  `Dock::devices_changed`). Entries grouped by container ID. Found live: the classic hands-free entry has the
  live level (83% both buds in, 100% right only), two LE entries held stale 99/100%; the connected flag
  (`{83DA6326-…} 15`) sits on each kind's main entry → a level counts only if its own kind (classic / LE) is
  connected. Windows has one level per device, not per bud. Cost: RAM 14.8–15.3 MB (was 14.9–15.2), idle CPU
  0.05–0.13% (noise range as before). 132 tests.
- 2026-11-28 — 5.14 follow-up (user): a device-kind icon instead of "BT", one column per connected device (up to
  3, side by side; the widget widens / narrows as devices come and go). Kind from `DEVPKEY_Bluetooth_ClassOfDevice`
  (major / minor class → headphones, speaker, mouse, keyboard, gamepad, phone, computer; LE-only → Bluetooth
  sign; the user's speakers report "headset"); icons = characters of Segoe Fluent Icons (MDL2 Assets fallback)
  via a new `Text::Icon` widget style. `widgets/bluetooth/` = mod, read, kind, tests. A/B on the same build
  (30 s runs, alternating): with the widget 15.4–15.7 MB / 0.09–0.12% CPU, without 15.1–15.3 MB / 0.07–0.10% →
  ~0.35 MB (icon font + cfgmgr32), CPU within noise. 134 tests.
- 2026-11-28 — 5.2: `widgets/ram.rs` — "RAM" over Windows' memory load % (`GlobalMemoryStatusEx`, once a second,
  same wake-up and frame as CPU) and 20 green bars like CPU (user); hover "Memory: 9.8 of 16.0 GB in use"; click
  = Task Manager. The label + number + graph drawing moved into `graph.rs` (`Canvas::readout`, `READOUT_WIDTH`,
  `GREEN`), shared by CPU and RAM. A/B (30 s, alternating): with 15.3 MB / 0.08–0.10% CPU, without 15.2–15.3 MB /
  0.07% → ~0.05 MB, ≤ +0.02% CPU. 136 tests.
- 2026-11-28 — 5.3 (user's picks: two small numbers, active connection only): `widgets/net.rs` — "↑ 12 KB/s" over
  "↓ 1.2 MB/s" (new `Text::Small`, 10.5 px) for the interface Windows routes internet traffic through
  (`shell/network.rs::internet_interface`, moved out of quick.rs, shared with the status island's icon);
  `GetIfEntry2` byte counters once a second; a frame only when the text changes; the connection changing resets
  the reading; hover = connection name + speeds; click = Task Manager. A/B (30 s, alternating): with 15.4–15.5 MB
  / 0.11–0.12% CPU, without 15.1–15.4 MB / 0.10–0.14% → ≤ 0.3 MB, CPU no difference. Note: the whole dock now
  idles at ~0.1–0.14% (the CPU / RAM graphs draw a frame a second) — at the edge of measure.ps1's 0.1% line.
  139 tests.
- 2026-11-28 — 5.3 follow-up (user): the CPU / RAM mini graph is a per-widget toggle — right-click → "Show graph"
  (`Widget::graph` / `set_graph`, `Dock::toggle_graph`), saved as `graph = true` on the widget item; off by default
  (user), new widgets too. Off = 36 px wide and a frame only when the % changes; readings are still kept, so
  switching on shows history at once. A/B (30 s, alternating): graphs on 0.10–0.13% idle CPU, off 0.05–0.07%, RAM
  the same. The proper fix (redraw only what changed) = new 8.7. 140 tests.
- 2026-11-28 — 5.4 (user: skip the widget, the island already shows the battery): hovering the island's battery
  shows "Battery 76% · 3 h 12 min left · Energy saver on" / "Charging" / "Fully charged" (`quick::battery_details`,
  read fresh; hover key `status:battery` through the dock's preview label, `Status::on_battery`). Energy saver turns
  the battery and its % amber (user; wins over plugged-in green, not over critical red). Found live: Windows 11's
  Energy Saver leaves `SystemStatusFlag` at 0 — the 3.7b energy-saver look never triggered either. Fix:
  `shell/power.rs` keeps the state from the `GUID_ENERGY_SAVER_STATUS` power-setting notification (sent at
  registration and on every switch, value in the message); look.rs and the battery share it. User: "works
  flawlessly". Budget 15.2 MB, idle CPU 0.10%, exe 1.16 MB. 142 tests.
- 2026-11-28 — CPU / RAM read every 2 s instead of every second (user; `graph::READOUT_EVERY`): each change of the
  CPU % redraws the dock, and it changes almost every reading. Graphs keep 20 bars = the last 40 s. User's dock
  (CPU + RAM with graphs hidden, Bluetooth): idle CPU 0.05–0.07% → 0.03–0.05%, 14.9 MB.
- 2026-11-28 — 5.5 (user: one widget per drive): `widgets/disk.rs` — "C:" over the free space ("112 GB"), amber
  under 10 % free, red under 5 %; `GetDiskFreeSpaceExW` once a minute and 1 s after a device change; hover = volume
  name + "free of total"; click opens the drive. Right-click → "Drive ▸" lists fixed + removable drives
  (`available_drives`, `Widget::drive` / `set_drive`, `Dock::set_drive`), saved as `drive = "D"` (left out = the
  Windows drive). A/B with two disk widgets vs none: 14.9–15.2 MB / 0.05–0.08% vs 15.0 MB / 0.07–0.08% — no
  measurable cost. 145 tests.
- 2026-11-28 — 5.6 done: now playing widget (`widgets/media/`): ⏮ ⏯ ⏭ + title cut with "…" (new `Text::Button` /
  `Text::Line` styles), hover "Title — Artist (paused)", title click = play/pause, buttons the app doesn't allow are
  dimmed. Windows' media sessions (GlobalSystemMediaTransportControlsSessionManager, WinRT) — event-driven: handlers on
  Windows' thread pool read the facts and call `widgets::wake()` (WAKE_MSG, coalesced; `Widget::on_wake`), so no
  polling and the UI thread never waits on another app. `Widget::click` now gets the x inside the widget
  (`Dock::click_at`). Fixed: widget menus floated a widget-width above the dock (the tile's top was worked out as for a
  square icon) — now at a hovered icon's height; jump lists find the Recent folder via `SHGetKnownFolderPath` (not
  %APPDATA%). A/B (graphs on): 15.41 vs 15.22 MB, 0.052% vs 0.052% CPU — ~0.2 MB, no measurable CPU. 149 tests.
- 2026-11-28 — 5.7 done: volume on the island's speaker (scroll = ±2 % a notch in whole percents, unmutes like the
  volume keys; click = mute instead of Quick Settings, which stays on Wi-Fi / battery / Win+A; hover "Volume 45%" /
  "Muted (45%)", re-shown after a click and refreshed while scrolling) and as a `volume` widget (speaker + "45%" over a
  level line, `Canvas::meter`; dim when muted). quick.rs keeps a second handle to the default device's
  IAudioEndpointVolume (`volume` / `step_volume` / `toggle_mute`) and wakes widgets on its change callback. New
  WM_MOUSEWHEEL (screen coords → `wheel_point`; touchpad fractions add up in `wheel_notches`) and `Widget::scroll`.
  Per-app popup → A.1 (after v1.0, user). A/B: 15.23 vs 15.26 MB, 0.059% vs 0.065% CPU — no measurable cost. 153 tests.
- 2026-11-28 — 5.9 Pomodoro and 5.10 Weather moved after v1.0 (A.3, A.4, user).
- 2026-11-28 — 5.11 + 5.12 done together (user): `awake` widget = coffee cup (EC32), click toggles
  `SetThreadExecutionState(ES_CONTINUOUS | SYSTEM | DISPLAY)` on the UI thread; amber while on; off when the widget is
  removed, and Windows drops it with the process (checked: CallNtPowerInformation SystemExecutionState 0x3 with the cup
  on → 0x0 a second after the dock closed; `powercfg /requests` needs admin). `mic` widget = default capture device's
  IAudioEndpointVolume, mute callback + default-device watch → `wake()`; E720 / red F781 when muted; hover "Microphone
  on · <name>" (PKEY_Device_FriendlyName); doesn't open the mic (no in-use indicator). A/B both: 15.69 vs 15.29 MB,
  0.059% vs 0.052% CPU — ~0.4 MB, no measurable CPU. 155 tests. Left in Phase 5: 5.13 laptop brightness.
- 2026-11-28 — 5.13 done: `brightness` widget (sun + % + level line, shared with volume as `Canvas::level` in
  widgets/level.rs). Spike: the `\\.\LCD` driver request (IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS) changes it and WMI and
  Windows' slider follow (user checked) — chosen over WMI (no COM / WMI client in the dock). Changes come in through
  the GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS power notification (PowerSettingRegisterNotification with a callback; checked
  by changing it via WMI: the widget followed). Scroll ±5 % on the 5 % grid, click = Display settings. A/B: 15.59 vs
  15.62 MB, 0.091% vs 0.088% — no measurable cost. 157 tests. **Phase 5 done** (5.8–5.10 moved after v1.0). User found:
  a wide dock covers the status island → 6.0.
- 2026-11-28 — **Phase 5 merged** (PR #6). 6.0a hover cost (user: Task Manager up to 15% while sweeping; under 5% is
  fine). Measured with scripted sweeps (CPU time of all 8 cores + CPU *cycles* via QueryProcessCycleTime — this
  laptop's clock wanders, cycles don't): the dock that had run for hours swept at **10.7%**, a fresh one at 3.1–3.7%
  (fast sweeps), lingering with previews 1–4.7%. Not reproduced: 30 config reloads, display off/on, gaming GPU (3.4%),
  software rendering (7–8.5%), Acrylic vs Mica (user uses Acrylic everywhere). Open question — the user's dock now
  runs with KIRADOCK_PROFILE=1 to catch it (→ found, see below). Cost hunt: an empty frame = 1.0–1.5 ms CPU vs 3–3.9 ms full; skipping
  parts one at a time (lap timers inside a Direct2D frame mislead — work lands at flush points): the hover dust was
  ~40% of a sweep (216 ellipses a frame, 72 stroked), everything else drawn ~15%, the rest fixed per-frame cost.
  **Fixes:** `render/cache.rs` `Cached<K>` = a GPU bitmap at screen DPI, pasted at whole pixels (1:1, pixel-diffed
  against the old build), redrawn when its key changes — widgets (key = `Live::revision`, moved on every re-read,
  click, scroll, graph/drive change), the island's content (key = time, date, quick state, width; background +
  hover highlights stay live), the Search pill's magnifier + label. Dust: the ink outline is a filled disc ½
  outline bigger (same pixels as a stroke under the shade fill), and `Puffs::paint_gpu` pastes pre-drawn disc
  images (4 sizes, so no disc shrinks by over 2× — one 48 px disc looked jagged) — filmstrip-checked against the
  old trail. Bug found on the way: a Direct2D context keeps its own DPI when its target changes (`paint_into` now
  switches to the bitmap's). Updating the blur layer every frame costs nothing measurable. **Result** (alternating
  A/B, 4 rounds): sweep 3.71% → 2.10% of all cores, 686 → 367 Mcycles/s; idle 16.1–16.5 MB + 1.2 MB watchdog
  (same as before), 0.02–0.08% CPU, GPU 0.02%, exe 1.24 MB. 159 tests (+2).
- 2026-11-28 — 6.0a, the 15% found (user: right-click the CPU widget, left-click it to close the menu, hover → 13%):
  the profiler on the user's dock showed paint 0.6 ms but **draw 16 ms/frame of CPU**. The swap chain's frame-latency
  waitable is a counter (+1 per free slot, −1 per wait); the 15 ms `MENU_FRAME_TIMER` frames (3.9 `settle_for_menu`)
  were drawn without waiting, each leaving a spare signal for good → the loop's wait returned at once, frames queued
  up, and Present blocked until the next refresh — spinning, on this Intel driver. More menus over a longer uptime =
  the long-running dock's 10.7%. Fix: `Renderer::draw_with` takes the frame's slot itself (`take_frame_slot`: waits
  ≤ 50 ms unless the loop already did — `frame_ready` — then drains spare signals, which also heals a counter that is
  off). User re-tested: stays 2–3% in Task Manager; log: draw 1–2 ms/frame, sweeps 2.2–2.5% of all cores.
- 2026-11-28 — 6.0 done (user's picks: grow leftwards when pushed; fold sections when there's no room; then — after
  seeing an opened section overlap the island — a "dock is full" rule). `Dock::set_island_left` each frame (island
  rect − `ISLAND_GAP` 8); `bar_origin` = centred, or slid left to the limit, not past `EDGE_MARGIN` 6. Leftward share
  of the growth = max(half, total − room on the right) (`spread_left`; bar, hot rect and paint use it). Growing one
  way slid the magnified icon ~22 px off the pointer (onto the neighbour): `place` now magnifies around the *rest*
  point that lands under the pointer (`shown_x`, ≤ 6 secant steps, usually 2–3) — a sweep test proves the hovered icon
  is always the biggest (it failed before even for a centred dock near its ends). Folding (folders.rs): `auto_folded`
  (runtime only) = fewest sections from the last one whose folding makes it fit, decided from final widths
  (`width_with`), re-fitted at the end of `rebuild` and when the island moves; a click opens one (`opened`) only if it
  fits with the others folded, else its label says "no room to open" and "Expand" is greyed; open apps that overflow
  release it. "Add widget ▸" greys each widget that wouldn't fit in that section (`widgets::new_width` = a fresh
  widget's width — cheap: watchers start on the first update). Also (user): a PowerPoint slideshow kept the dock up
  until a screenshot moved the focus — fullscreen is now re-checked 4× 250 ms after every focus change and when a
  moved window settles (a test window going fullscreen 0.7 s after taking focus was already caught by
  ABN_FULLSCREENAPP in 7–20 ms on both builds, so PowerPoint's path is unverified). Hover A/B: 2.17% vs 1.88% median
  (noise). Idle 16.3 MB + 1.2 MB watchdog, 0.09% CPU, GPU 0.02%, exe 1.25 MB. 169 tests (+10). Test-script lesson: an
  `$env:APPDATA` set in a script leaked into the user's restarted dock (a scratch config showed up) — scripts restore it.
- 2026-11-29 — 6.2b done (user's picks: flip the surface too if free — it is, same draw calls; least-cost switch =
  instant; one value; auto only, no setting). render/ink.rs: `ink(hex, a)` replaces `rgba` in every bar painter
  (dock, island, widgets): over a light backdrop white → `DARK_INK` 0x16161E, the bar colour → `LIGHT_BAR`, accents
  ×0.72; look.rs `style()` turns the fill light and the edge dark (same alphas). Switches at luminance ≥ 0.30, back
  < 0.16 (white and dark text read equally at ~0.19; mid-grey 0.22 stays put). Cached drawings carry the ink in
  their key (one redraw per flip). shell/behind.rs: GDI `BitBlt` of the strip's 1 px gaps above / below the bar,
  full width — our window region leaves them clear, so they show what the blur is made of (maximized windows stop
  above the strip → the wallpaper). app/behind.rs: asked for by `update_scene`, settings / wallpaper changes, the
  dock moving or coming back from fullscreen; a 300 ms timer coalesces bursts; waits while the pointer is on the
  dock, a menu is open or a drag runs (then runs on leave / menu close). The read costs ~2 M cycles but *waits*
  ~33 ms for the GPU copy, so it runs on a short-lived 64 KB-stack thread and posts `BEHIND_MSG` back. Tested:
  white / LightGray windows → dark ink, Gray (0.22) → unchanged, closed → light; Opaque look turns light over
  DarkGray. Known gaps: maximize / restore without a focus change isn't seen (no event without the location
  hook); with Mica the bar shows the wallpaper, but a window over the strip still counts. Idle 15.1 MB + 1.2 MB
  watchdog, 0.02% CPU, exe 1.26 MB. 172 tests (+3).
- 2026-11-29 — 6.1 done (user's picks: built-in + themes folder; colours / radii / font / effects, sizes stay in
  config; Theme menu + config; commented example file). New `theme/` module: `default.toml` is compiled in (also the
  source of themes/example.toml, every line commented out); a file theme is a TOML table merged onto its
  `based_on` (default "default", chains ≤ 8, cycles reported), then read into `Theme` with `deny_unknown_fields`
  (a typo names the key and lists the valid ones; "#RRGGBB" checked). Painters ask for a `Role` (Ink, Bar, Accent,
  Good, Warn, Bad) + alpha (`Tone`) instead of hex: ~40 colour constants converted; the island's battery colours
  and the attention glow now share the widgets' green / amber / red (were 3 near-identical shades each). Every
  role has an `_on_light` colour (given, or 72 % of the colour) — 6.2b's flip now comes from the theme. Radii: bar +
  island (`bar_radius`, island hover = −5), tile highlight / glow / blank tile / drop slot (`tile_radius`, −1, −2).
  Font: clock, widgets, Search label (icon font stays Segoe Fluent). Preset `none` turns the dust trail off
  (`trail_on`); subtle / anime = today's effects until 6.3. `theme::stamp()` (theme generation + ink) replaces the
  ink flag in cached drawings' keys; `Dock::theme_changed` / `Status::theme_changed` re-make fonts. The config
  watcher now watches subfolders (themes); every folder change re-reads the theme in use (a broken file → default
  meanwhile, one tray notification per distinct problem). Kiradock menu → Theme ▸ (built-ins, then files; "Open
  themes folder"). Tray icon keeps its own accent (it's the logo). Tested on a scratch config: test theme (yellow
  ink, pink accent, Consolas, radius 4) applied by saving config.toml; editing the theme file (radius 24) applied
  live; a typo → message + default. Spin A/B (frames non-stop, 3 rounds): 357–425 vs 384–473 Mcycles/s before
  (noise, no regression). Idle 15.0 MB + 1.2 MB watchdog, 0.06% CPU, exe 1.44 MB (+0.18: TOML table paths).
  178 tests (+6).
- 2026-11-29 — 6.2 done (user). Trail: puffs rise 90–120 px/s before drag (was 18–34; 55–80 was "a bit more"),
  ~16–21 px over a life — from the bar's floor to about its middle, so the trail slopes up behind the pointer.
  Colours now theme tokens in `[effects]`: lavender #EFE8FF, violet shade #A98BE0, plum outline #1C1230 (were
  off-white / grey-blue / near-black); the pre-drawn disc images are re-made when they change. Search pill (user:
  a friend clicked it, typed, and looked at our pill for the letters): shell/search_box.rs — while Start / Search
  is open (`update_scene`), a thread reads Windows' box over UI Automation every 80 ms: the focused element of the
  Search window's process with AutomationId `SearchTextBox` (spike: a RichEditBox whose Value follows every
  keystroke), only that element, no keyboard hook. Posts SEARCH_TEXT_MSG on change; ends ≤ 3 polls after Search
  leaves the front. Pill: accent edge while open, the typed text (its end in view when long, clipped) and a
  static caret, cached per text revision (no per-frame string copy). Cost: Search open 15.1 vs 17.7–24.0
  Mcycles/s closed (noise); debug reads ~1.4 ms wall each, mostly waiting on SearchHost. Idle A/B vs 6.1 (4
  rounds): 7.1–12.4 vs 9.2–10.9 Mcycles/s, 0.05–0.09% vs 0.03–0.07% (TotalProcessorTime ticks are 15.6 ms =
  ~0.01% steps); a minute of debug log shows nothing new running at idle (one backdrop read at startup). Idle
  15.1 MB + 1.2 MB watchdog, exe 1.46 MB. 178 tests. Also logged A.5 (dock size setting, user).
- 2026-11-29 — 6.3 done. FX core in src/anim/fx/: `Pool<T, N>` (fixed array, a dead slot or else the one
  nearest its end; the dust trail moved onto it) + shared xorshift `Rng`; `Particle` (drift, drag, gravity,
  spin; per kind a size / opacity curve); timelines = constant `Effect { needs, reach, cues }`, each cue a
  `Burst` or `Clouds` at a time; a `Play` follows its anchor (a tile's hashed app id, Start, Search; island
  buttons stay put) and fires cues as they come due. One player for dock + island (app/fx.rs), stepped and
  drawn after both. Drawing: stars / shards / speed lines / glints pre-drawn as images at 4 sizes and pasted
  turned (re-made on theme stamp); the aura ring, halo and bolts are made-once jagged geometries (4 rings, 8
  bolts) stroked in glow / rim / core layers and flickering between variations every 50 ms; the flash is a
  disc. Effect level none / subtle / anime: Kiradock menu → Effects ▸ (Theme's choice / None / Subtle / Anime,
  `[dock] effects`), else the theme's preset, and none while Windows' "Animation effects" are off (trail and
  unpin poof need subtle; magnify, slides, bounce always play). The impact needs anime. User iterations: test
  spark fan "so minimal" → impact on every click; HEADROOM 32 → 96 px so it can fly (click-through; while an
  effect plays its box joins the window region, set at start and end only); dark aura per the user's
  reference (our own take: black lightning, red rim / glow; theme `aura`, `aura_core`), then purple-white
  (stars / shards / glints / flash / halo in the clouds' colours, a 9-puff cloud billow via `Puffs::billow`,
  puffs got their own life), bolts 6 → 4 → 3. User (Task Manager, debug build): clicks 1.5–3.5 %, spamming
  < 4 %. Idle A/B vs 6.2 (release, alternating): 14.18 / 14.23 vs 14.55 / 14.20 MB, 0.01–0.04 vs 0.02–0.03 %
  CPU, GPU 0 — no change. Exe 1.52 MB. 185 tests.
- 2026-11-29 — 6.3 follow-up (user): at the anime level the hover trail gets small dark-aura bolts among its
  clouds (anim/fx/trail.rs): one per 50 px swept, 0.22–0.3 s, pointing back up the trail's slope, rising with
  the puffs; 4 bolt pictures (the impact's shapes) drawn once and pasted, flickering every 50 ms; owned by
  `Puffs`, so the dock and the island both get them. Hover sweep A/B (release, real config, 10 s scripted
  sweeps, alternating, 4 rounds): 2.05–2.17 % of all cores with vs 1.95–2.48 % without (380–413 vs 383–465
  Mcycles/s) — no measurable cost. 186 tests.
- 2026-11-29 — Fix (user): a widget's click effect sat ~10 px high when its graph was on — the effect's middle
  was taken from a square as wide as the tile; widgets now use the icon row's middle (`Dock::locate_fx`).
- 2026-11-29 — 6.4 done (user's picks: squash at subtle + anime; "same impact, a twist per action"). `anim::Squash`
  (a spring with two feels: firm press, bouncy release that overshoots into a stretch; a tap still squashes to
  0.6): 0.8× tall / 1.12× wide (Scope §8), about the bottom middle so icons stay on the bar. Every tile, Start,
  Search and the island's three parts; painting only (`Place::squashed`; hit-testing and effects use the rest
  rect); the island draws its cached content three times, each clipped to its part. The window region reserves
  the stretch only while something squashes (two region changes per press, not one per frame). Effects:
  `IMPACT`'s cues became shared constants; `LAUNCH` adds an upward jet of lines and stars and a wider second
  ring; `MINIMIZE` closes an aura ring in (`Kind::Implode`), pulls lines, stars and clouds into the icon, then
  pops (flash, bolts, halo, glints). Tests check every effect's reach and cue order. Idle 15.35 MB + 1.17 MB
  watchdog, 0.05% CPU, exe 1.54 MB. 192 tests (+5). Follow-up (user): the minimize effect also plays when a
  window is minimized any other way (its "–" button, Win+M, the app itself), from the minimize-start event the
  dock already watched (`minimized_fx`); skipped if a click on the icon just played one, at most 4 at once.
  Win+D plays it on every icon too (user: Windows 11 minimizes the windows for it); Alt+Tab doesn't (it only
  switches focus). 193 tests.
- 2026-11-29 — 6.5 done (user's picks: every window, not just app start/quit; dust at subtle, sparkle extras at
  anime). Each rebuild compares which windows each icon had (`window_snapshot` / `note_window_changes`): a new
  window = `DockFx::Opened` (the icon lands with a squash, `Squash::land`), a gone one = `Closed` (smoke at the
  icon's middle, also while it shrinks away), a drop's landing = `Landed`. A window from a dock launch (clicked
  < 20 s before, `Tile::launched_at`) = `Launched`: the click already had its effect, so only the landing squash
  and dust, when the bounce lands (user). At most 4 per rebuild; the app plays them each frame (`play_dock_fx`):
  dust at the icon's foot, not following it (anchor 0); the rest on the icon. Subtle: `OPEN_DUST`, `CLOSE_SMOKE`,
  `LAND_DUST`. Anime adds `CLOSE_SPARKLE`, `LAND_SPARKLE`, and for windows opened another way `OPEN_AURA` (user:
  green-yellow aura lines and bolts with the clouds, click length): the impact's shape in a green aura — pale
  flash, green crackling ring and three bolts (user: seven, with four flickering up, were "a lot"), the clouds, gold embers floating up, green
  halo, glints, and a second wider ring (user: the first, 0.36 s, was "too fast to even notice": now 0.6 s). New particle `Tint` (dark / open / ember) picks the colours of aura shapes and flashes; theme
  `[effects]` gets `open_aura`, `open_aura_core`, `embers`. No new images. Windows moving to another virtual
  desktop are cloaked, not closed: `parked`, no puff leaving or coming back. A second window opening now asks
  for a frame (`Change::Repaint`). Live (Character Map, not from the dock): opening 1.88% of all cores over 2.5 s
  (icon load and grow-in included), closing 0.55%; idle 16.8 MB + 1.2 MB watchdog, 0.05% CPU, exe 1.56 MB.
  194 tests (+1).
- 2026-11-29 — Extras (user, after 6.5). **Privacy indicators** in the status island, like Windows' taskbar: a
  green microphone / camera between the `^` and the Wi-Fi while an app uses it (`ui/status/privacy.rs`). First
  try: the registry's capability consent store (`LastUsedTimeStop` = 0 while in use) — on the user's Windows 11
  26H2 it stopped being written in Oct 2026 (`PersistedInDatabase`; the data moved to a database under
  ProgramData that only Windows can read), so nothing showed during a recording. Now: microphone = Core Audio
  capture sessions (an active session on any capture device; new-session and state-change callbacks), camera =
  Media Foundation's sensor activity monitor (streaming processes per camera). Both on one thread of their own
  (session notifications need a multithreaded COM apartment) that sleeps on an event until Windows calls; it
  publishes the processes and posts QUICK_MSG. Location dropped (no public source; user's pick). Hover:
  "Microphone: Discord" (process names); click: that privacy page in Settings. Live: during the user's Discord
  call + Camera app both icons showed. Idle A/B, same exe with the watch on / off (env switch, removed after),
  7 alternating rounds of 30 s: 7.0–8.3 vs 6.9–7.8 Mcycles/s in 6 rounds (one 23.4 outlier with it on, not
  repeated), memory +0.2–0.3 MB, one sleeping thread more. Exe 1.57 → 1.61 MB (Media Foundation bindings).
  **Volume / brightness widgets**
  redrawn (user's sketch): the icon inside a ring that fills clockwise from the top in the accent colour, the
  number beside it (`widgets/level.rs`, width 52 → 58; the old line meter is gone); their hover labels end in
  "· scroll to change". 196 tests (+2).
- 2026-11-29 — Tweaks before 6.6 (user). The island's speaker opens Quick Settings again on a click, like Wi-Fi
  and battery (the 5.7 click-to-mute is gone; scrolling still sets the volume, the volume widget still mutes).
  `CLOSE_SPARKLE` gets two dark purple aura rings (new `Tint::Close`, theme `close_aura` / `close_aura_core`,
  violet rim and glow around a black core; user's reference: purple aura with black crackle), 50 px then 74 px
  0.14 s later, 0.6 s each; its halo 40 → 56 px, 0.3 → 0.45 s ("so fast and not noticeable"). Reach 84 → 104.
  User: "perfect". No budget run (user: minor). 196 tests.
- 2026-11-29 — Trail bolts in two colours (user): two red, then one dark purple (the closing rings' `close_aura`),
  round and round (`TrailBolts::turn`). A second set of four pictures, same shapes, made once (~64 KB on the GPU);
  per frame still one paste per bolt. (Green, from the opening aura, was tried first: "doesn't really match".)
  A/B hover sweep, red-only vs red-red-purple, 4 alternating rounds of 8 s each (x 880–1200, pass 0.8 s): old
  349–469 Mcycles/s, 1.93–2.51% CPU; new 381–545 Mcycles/s, 1.97–2.61% CPU — overlapping, within this laptop's
  noise. 196 tests.
- 2026-11-30 — Fixes on phase 6 (user-reported): Win+X menu could open without the focus and get stuck
  (the 600 ms taskbar-focus guard fired before it showed; now waits until a popup is seen, up to 3 s).
  Admin windows (Task Manager, admin Terminal): restoring them is refused (UIPI) → `SwitchToThisWindow`;
  our keypresses (island buttons, Start, Win+X) were dropped while one had the focus → focus the desktop
  first (detected by posting a registered message; WM_NULL is let through, so it can't tell). Minimizing
  them is refused by every API → 8.8. An app's "last used" window that closed while the app kept running
  made its icon do nothing → forgotten on update. 197 tests.
- 2026-11-30 — 6.6 done (`anim/fx/lettering.rs`): new effect level **Manga** (anime + lettering; user: lettering is
  the loudest effect, so opt-in). Words: バン！ launch, シュッ window opens (not after our own launch: it already got
  バン！), ポン closes, ズシャ drop, ヒュン minimize (user's addition); none on plain switching (too frequent). Look:
  letter outlines from Yu Gothic Bold (DirectWrite glyph run → Direct2D path), leaned forward, letters jiggled up/
  down and packed tight, baked once into a picture (violet drop shadow, thick ink outline, white fill); per frame
  one paste, slammed in at 1.6×, held, snapped away (0.85 s). The font is opened only on the first word and let go
  after. Also fixed: the Effects menu only took 4 commands (now follows the level list). A/B, same exe, user's
  config with effects anime vs manga, 8 window open+close per round, 4 alternating rounds: 6842–6937 vs
  7025–7457 Mcycles (+~4%, ~17 Mcycles a word incl. the one-time drawing), memory +0.5 MB working set; idle
  unchanged (nothing runs without a word playing). 197 tests.
- 2026-11-30 — 6.7 done (`anim/fx/emotes.rs`): emote marks at the anime level, our own drawings baked once like the
  lettering (violet shadow, ink outline): yellow "!" (theme `warn`) pops above an icon and wobbles when one of its
  windows starts flashing (once per flashing spell); sky-blue sweat drop when a launch goes wrong — Windows refused
  it (the launch thread posts LAUNCH_FAILED_MSG, the icon lands at once) or no window/focus by the time the bounce
  gives up; red anger vein (the aura's red) throbbing on the CPU widget when the CPU has been ≥ 90% for 5 s, once
  until it drops below 70% (`Widget::take_alarm`), plus ゴゴゴ at manga. User saw "!" and the vein live. Cost:
  nothing until a mark plays (same paste path as the words). A capture once showed the CPU widget at 54–73%
  while Windows' counter read 96–100%: checked — the widget's formula matches the counter window for window
  (86/86, 97/97, 98/98, 91/91 %); the gap was the test (8 load jobs starting and stopping seconds apart). 200 tests.
- 2026-12-01 — 6.7b done (`ui/dock/left.rs`): the left island is a section flagged `left = true`, always the last one
  in the dock's list (adding it renumbers nothing), so tiles, drag & drop, drop slots, folders and widgets work
  there unchanged; only the layout differs — its tiles start at the screen's left edge (bar coordinates, negative),
  no divider, magnify rightwards only. Own bar, blur layer (3rd backdrop) and window-region rect, all absent while
  empty. Empty island isn't saved (made up again on load). Can be collapsed / renamed, not moved / deleted / split.
  Room: the dock keeps its place; the island folds when it doesn't fit left of it; the dock only gives way for the
  folder. Fixed on the way: the magnification peak was clamped to the dock's own span (island icons never grew);
  sections folded / opened for room by themselves never re-armed the widget timer (a widget stayed "–" until some
  other event) — now any self-fold re-runs the scheduler. Live: CPU widget + Discord + a running Character Map
  dragged in and out, slot while dragging, magnification, config round trip. Idle unchanged: 0.046% CPU, 17.2 MB
  private WS + 1.4 MB watchdog (release). 210 tests.
- 2026-12-01 — 6.7c done: widgets join the magnification bell (`Place::mag`; presence scales about the centre, the
  magnification about the floor, like icons). Sharp: while magnified, a widget pastes a second cached picture drawn
  `magnification`× finer (`Cached::draw_sharp_at`, multi-sample shrink); at rest the pixel-exact one as before —
  made on first hover, ~0.1 MB per widget. The window region's width bound assumed icon-sized tiles (exact 2.5-slot
  sum); with widgets it sums the bell over every tile centre (+10%) — a test sweeps the mouse over three wide widgets
  and fails with the old bound (bar 1.5 px outside the region). Region height: widgets stand 4 px taller. Hover
  plate on widgets only with magnification off now. Live: brightness widget magnified, crisp, label above it. No
  idle work added (paste only while hovering). 211 tests. Hover cost, A/B vs 6.7b (same config, 8 s scripted sweeps
  over the dock, 4 alternating rounds): old 1.89–2.00%, new 1.94–2.18% of all cores — about +0.1%.
- 2026-12-01 — 6.8a done (`render/surface.rs`): one painter for the bar, the left island and the status island.
  Theme `[surface]`: `fill` (least fill opacity, so Paper stays paper over Acrylic/Mica's blur), `edge_width` /
  `edge` (thick ink edge inside the rect, with the look's thin light line just inside it — the ink alone vanished on
  the user's dark wallpaper), `tone` / `tone_spacing` (screentone: one dot column the bar's height drawn once into a
  bitmap, dots growing towards the bottom, repeated sideways by a wrap bitmap brush; re-made on theme / ink flip /
  DPI change), `shade` (hard cel band over the lower 38%, a clipped fill). Default theme: all off (unchanged look).
  Built-ins are theme files now, `based_on = "default"`: anime-night (ink-blue, violet accent, panel corners,
  Segoe UI Semibold, preset anime; flips to paper over light windows — checked live over a white window),
  anime-paper (cream fill 0.96, black ink, grey dots). Cost, KIRADOCK_PROFILE=spin (frames non-stop, same exe,
  4 alternating rounds): default 1.94–2.06%, anime-night 1.90–2.24% of all cores (~+0.07%); idle unchanged.
  213 tests.
- 2026-12-01 — 6.8b done (`render/outline.rs`): theme `[surface] icon_edge_width`; each icon's outlined picture is made
  on the CPU from its kept pixels (dilate the alpha by the width with a one-pixel soft rim, ink behind, icon over it,
  premultiplied), uploaded instead of the plain one and drawn that much bigger around its square; re-made only when
  the outline's width or colour changes. Colour = the ink (text) colour, not a theme colour: a black outline vanished
  on Night's dark bar, a light one would vanish over a white window — the ink flips with the backdrop (6.2b), so the
  outline is light on Night, dark on Paper and on Night-over-white (checked live). Region height includes it. No
  per-frame cost (same one bitmap per icon). Dots (user: "trippy" behind small widget text): tone only below half the
  bar's height, Night 0.20 → 0.12 at 5 → 7 px, Paper 0.28 → 0.16 at 4 → 6 px. 215 tests.
- 2026-12-01 — 6.8d done: theme `[surface] plate` (darkness; Default and Night 0.25, Paper 0.08 — grey blocks on cream
  otherwise): a rounded plate (tile radius + 2) 5 px around each icon, magnified and squashed with it; around each
  widget's box. First version drew the plates as rounded rectangles every frame: spin A/B (same exe, plates off vs on,
  4 rounds) +0.4–0.7% of all cores while animating. Now the icons' plate is one picture drawn at the magnification's
  peak size (corners and edge scaled, so pasted at rest it matches) and pasted under each icon, and a widget's plate
  is drawn into its cached picture: +~0.1% (noise level). Hover highlight on a plated widget goes over the plate.
  Region height includes the plate. Start stays bare (like the reference's), Search has its pill. 215 tests.
- 2026-12-01 — Phase 6 budget check + cold start: lap timers in `run` showed `taskbar::take_over` ~630 ms (Explorer's
  ABM_SETSTATE ~430 ms, hiding its windows ~200 ms) and `Renderer::new` ~530 ms (D3D11CreateDevice ~510 ms, the
  rest 30 ms); everything else ~100 ms. Fix: `render::start_device` (device on a "gpu device" thread; D3D11 devices
  are free-threaded, so handed over with `unsafe impl Send`), `place_bar(.., reserve: false)` + `appbar::bottom_strip`
  for the first placement, `render_frame()` right after ShowWindow, then TAKE_OVER_MSG → `take_over_taskbar` (take
  over, edge guard in auto-hide mode, relayout = reserve the same strip). Window rect logged every 3 ms through a
  start: never moves; Explorer flips its taskbar on/off a few times for ~0.4 s while switching (under the dock), ends
  hidden; taskbar back on exit. 215 tests.
- 2026-12-01 — 7.1 done (`settings/`, a second crate in a Cargo workspace → `kiradock-settings.exe`, 0.72 MB): WebView2 via
  wry in a plain Win32 window, page = one HTML file built into the exe; Kiradock menu → Settings… (a second start
  brings the open window forward). General page: magnification slider (live, ≤ every 100 ms) + hover trail switch.
  Edits only the changed `[dock]` key via `toml_edit` (comments, sections kept), re-reads before each change, writes
  temp-then-rename so the dock never reads half a file; the dock's live reload applies it. RAM of all its processes:
  wry defaults 67 MB → 44.8 MB (no background networking/sync, `--disable-gpu`, `--in-process-gpu`,
  NetworkServiceInProcess2). Software drawing can't do a transparent page, so no Mica (+15 MB) — solid Win11 colours
  (user OK'd). Everything exits < 1 s after closing. Dock exe unchanged (1.73 MB, no wry). 217 tests.
- 2026-12-01 — 7.1b done (`app/hiding.rs`, `shell/edge_reveal.rs`): `[dock] mode` = reserve / dodge / auto-hide (Kiradock
  menu → Dock mode, and Settings). Floating modes stay an appbar but `reserve_nothing` (zero-height SETPOS), so maximized
  windows fill the screen. Slide = a composition animation on the root visual's Offset.Y (drawing + blur move together,
  no frames from us), then SW_HIDE; a 2 px topmost click-catching strip on the screen's bottom edge brings it back after
  250 ms at the edge. Away again ≈ 1.5 s after the mouse leaves (user: ½ s was too quick) — 250 ms checks of "over any
  window of ours / on the edge / menu / drag"; while counting, window events can't cut it short. Dodge rule (user picked
  it after a restored VS Code 8 px into the bar hid the dock): a window over the dock *and* down to the screen's bottom
  (maximized, snapped). Found: with nothing reserved a maximized window covers the monitor → fullscreen.rs now ignores
  maximized windows with a title bar. Bigger dock = one effective DPI (screen DPI × `overlay_size`) for all drawing,
  mouse and region maths — every part grows together; icons re-fetched when the DPI changes; the lift = window reaches
  the screen's bottom, the dock/island get a surface that much shorter. Settings: Dock mode + Dock size slider. Budget
  (release, same exe, 20 s idle): Reserve 0.052% CPU / 17.4 MB, Dodge away 0.026% / 18.1 MB, Auto-hide away 0.030% /
  18.4 MB (widgets pause while away); 6 reveal/hide cycles in 18 s 0.116%, peak 19.0 MB. Exe 1.76 MB. 219 tests.
- 2026-12-01 — Fix (user): right-clicking the dock turned Keep awake off. Every right-click menu measures a throwaway widget of
  each kind for "Add widget" (`widgets::new_width`), and dropping the throwaway cup ran its "removed from the dock → off"
  code. Now only a cup the dock has updated (`in_dock`) does that. Found with a temporary backtrace in `set_awake`.
- 2026-12-01 — 7.1c done (`app/hiding.rs`): an app starting to flash peeks the away dock ≈ 3 s (1.5 s hold + the usual 1.5 s
  countdown; moving onto it keeps it up), once per window until you bring that window to the front — the 3.10 flash
  detection reads a long-flashing window as stopped/started again, which re-peeked every few seconds in the first test.
  Win+Shift+D (user's pick; Win+J / Win+Y / Win+` were also free on this PC) shows / hides the away dock. Neither over a
  fullscreen app. No idle cost (no timers; RegisterHotKey + the existing flash events). Tested with a non-activating
  flashing WinForms window (one peek, up 2.8 s) and by the user (hotkey). 220 tests.
- 2026-12-01 — 7.2 done: Settings → General has two groups. Dock: mode, size in Reserve space (`reserve_size`, user: "in case
  some users want it" — 100–150%, the reserved strip grows with it), size in the floating modes, magnification, hover
  trail. Windows: Start with Windows (settings/src/autostart.rs writes the same HKCU Run value as the menu's Open at boot,
  pointing at kiradock.exe beside it; the registry stays the setting) and Windows' taskbar (`taskbar = hide | auto-hide`,
  switched live: `taskbar::switch` + edge guard made / hidden; `--auto-hide-taskbar` still wins). Edge guard in the floating
  modes covers only the bottom 2 px (not the lifted dock's gap) and forwards the mouse to the edge reveal. Tested on a scratch
  config: work area bottom 1018 → 1001 at 125% and back; hide ↔ auto-hide live (taskbar + guard shown / hidden); after exit
  the user's own setting is back (auto-hide off, work area 1020). Right-click menu ↔ Settings map (user asked): settings move
  into Settings over 7.2–7.4 (Appearance looks → 7.4), per-app actions stay right-click only. 220 tests.

- 2026-12-02 — 7.3 done (`settings/src/sections.rs`, `icons.rs`; page.html). The user saw both layouts as clickable mockups
  (an HTML page filled with their real sections) and picked a mix: the little dock (left island, dock, status island; shrinks
  to fit, ≥ 60%) stays on top, a card per section scrolls below; drag icons / widgets / whole sections on either (cards
  auto-scroll while dragging near an edge); click a section on the little dock → its card. Cards: rename, "Open apps here",
  Fold, delete (items to the neighbour, toast with Undo), + Widget, a picked item's options (CPU/RAM mini graph, disk drive
  from the PC's fixed drives), Unpin / Remove (Undo). **How saving works:** the exe sends a model of the `[[section]]`
  tables + a `rev` fingerprint; the page sends the whole layout back naming each section / item by its place in that model
  (TOML text, so no JSON parser in Rust); the file is rebuilt from its own tables with toml_edit (every key kept — exe,
  args, newer keys; positions reset so the new order is the written order), refused if the `rev` changed meanwhile (the
  page then shows the file as it is). One step of undo kept on the Rust side. While the window is open it looks at the
  file's time every 800 ms and hands the page any change the dock made. App icons: the dock's sources (shortcut → Apps
  folder → exe), sent as RGBA base64 one per window message, only once the page is first opened. Dock: right-click →
  Section ▸ "Edit sections…" opens Settings on this page (`--page sections`; an open window switches to it). Settings
  window 760 → 860 px wide so the little dock fits. Tested by driving the page over DevTools (debug builds only:
  `KIRADOCK_DEBUG_PORT`) on a scratch config: 17 checks (drags on both, fold, rename, open apps, add widget + graph +
  drive, move sections both ways, delete + undo, new section, unpin + undo, outside change followed, pin keys kept).
  RAM (release, all 5 processes, A/B vs 694beae): General 51 vs 48 MB (wider window, bigger page); Sections ~57 MB while
  open (icons ~2 MB of it); nothing left running after close; dock unchanged. 225 tests.
- 2026-12-02 — User tested live on their real config: 7.3 dragging works; 7.2's Start with Windows switch flipped off and on
  in Settings works (the last untested piece of 7.2).
- 2026-12-02 — 7.3b done (`settings/src/apps.rs`; page.html): Settings → Pin apps lists the shell's Apps folder (Start's
  "All apps", Store apps included; 144 on the user's PC), read on first opening: search, "Pin into" (section for new pins),
  "Pinned only", a switch per app, and a section picker on pinned rows to move them. A pin is what the dock makes for a
  running app dragged in: `name` + `app_id` (the entry's parsing name, launched as `shell:AppsFolder\<id>`) and/or `exe`
  (a shortcut's target, or `{known folder}\path` resolved for apps without an ID); no shortcut. Saved through the 7.3
  layout (`{ app = {...} }`), so Undo and live updates come free. Pinned = same app ID when both have one, else the same
  program (folder shortcuts all run explorer.exe: the SDK's folder link showed as pinned before that rule; their target
  isn't kept as the exe). Uninstallers and web links left out. Icons only for rows scrolled into view (IntersectionObserver
  → "appicons"). Tested over DevTools on a scratch config: the user's 4 pins found, pin Calculator into a chosen section,
  move it, unpin + undo, Pinned only, shown on the Sections page. RAM (release, all processes; ±3 MB run to run): Pin apps
  ~64–67 MB while open, Sections ~57–62, General ~48–51. 226 tests.
- 2026-12-02 — User tested 7.3b live: an app pinned from Pin apps launches from the dock and its window lands on that pin.
- 2026-12-02 — 7.4 done (`settings/src/themes.rs`; config.rs, page.html). Settings → Theme: a preview that stays on top
  (a wallpaper with a mini dock drawn in HTML/CSS from the theme's own values: colours, roundness, ink edge, screentone,
  cel band, icon outlines, plates; buttons for the situation — desktop / window open / maximized / Start / Task View /
  energy saver — show that state's look; clicking an icon plays a rough CSS stand-in of the effect level), the themes as
  radio cards (built-in + the themes folder's files, read fresh each time the page opens, `based_on` merged like the
  dock does; a file that doesn't parse says why), "Open themes folder", effect-level cards (Theme's choice = key removed),
  and a row of look buttons per state ("Same as desktop" = key removed, an emptied `[dock.look_when]` goes too; energy
  saver offers no blur, like the menu). A solid theme (surface fill ≥ 0.9: Anime Paper) greys the looks out with a note;
  a note also says looks show best with Default and Anime Night (user). Windows' animation effects off → a note that the
  dock plays none. Tested over DevTools on a scratch config (cdp74.mjs: 15 checks incl. an own theme and a broken
  file). RAM (release, all processes): Theme page 52.0–52.3 MB vs General 51.4–54.2 — no extra cost. 13 settings tests.
- 2026-12-02 — User tested 7.4 live. Phase 7 budget check (numbers in the Phase 7 list). Test-script slip: the
  modes run force-killed the copied test docks *with their watchdog*, so nothing put Windows' taskbar back until the
  user's dock was started again (its taskbar-state file kept the original setting). Test docks are now only ever closed
  with WM_CLOSE; the restore paths themselves were fine.
- 2026-12-02 — 8.0a done (`app/topbar.rs`, `status::Form`): `[dock] top_bar` (+ `top_bar_trail`, `top_bar_effects`,
  `top_bar_look`; Kiradock menu → Top bar, Appearance → Top bar). A second window of ours, an appbar on the top edge
  (only the strip is reserved; the window reaches 56 px lower, click-through by window region, so click effects can
  draw there for their half second). Drawn by a sibling renderer: the dock's GPU device, **Direct2D device** and
  compositor — found live: with its own Direct2D factory every dock frame failed ("objects must be created from the
  same factory": shared caches), the dock's ends showed stale frames and hover died. Its frames come through the same
  loop, waiting on its own swap chain. The status island's code draws and hit-tests it in `Form::Bar`; the bottom-right
  island is gone meanwhile and the dock has its room. Date = "ddd d MMM" or "ddd MMM d" by the user's short-date order
  (locale names). Fullscreen hides it; Explorer restart re-claims it; exit / panic / end of session give the edge back.
  Height: user saw 34 live ("too thick is really ugly") → 28 fixed, no setting. Budget (release, Reserve space, user's
  config, same exe A/B 4 rounds): idle 0.059% → 0.061% CPU (noise), 18.6 → 19.0 MB, threads 30 = 30; sweeps over its
  items 0.69–0.83% (trail off) / 1.43–1.99% (trail on); 6 clicks with effects peak 20.0 MB. 220 tests.
- 2026-12-02 — 8.0b done (`apps/names.rs`, `ui/appname.rs`): the app in front at the bar's left end, semibold, "…"
  past 40% of the bar or 16 px before the status items. Name = the pin's (as on the dock, `Dock::pinned_name`), else
  the Apps folder's (`shell:AppsFolder\<AUMID>`: Store apps — Calculator showed "Calculator"), else the exe's file
  description, else its file name; cached per app ID. Updated from `resync` (focus changes come through there);
  Progman / WorkerW in front = "Desktop", other untracked windows keep the last name. Clock in the center (user's ask,
  `top_bar_clock = "center"`, Kiradock menu → Top bar): `Form::Bar { centre }` — the clock gets its own rect, hit and
  squash in the middle, drawn outside the cached picture; the right group ends at the battery. 223 tests.
- 2026-12-02 — Fix (user): in Dodge windows a maximized white page under the revealed dock flipped its ink to dark
  while the "Maximized" look, Mica, showed the dark *wallpaper* — dark on dark. The 6.2b measurement read the screen
  next to the bar, which only matched Mica while windows stopped above the strip (Reserve space). Now Mica is judged
  by the wallpaper itself: shell/behind.rs asks the shell for a 64 px thumbnail of the wallpaper file
  (`IShellItemImageFactory`, no image decoder of ours, no new `windows` features), averages its bottom 15 % (top 10 %
  for the top bar), cached per file until a setting changes; solid colour = `COLOR_BACKGROUND`. Log: 0.1 ms per
  measurement after the first. The **top bar** no longer follows the dock's flip (user: it never floats over windows)
  — it decides from the wallpaper's top band (`ink::with_dark` around its drawing; user's white wallpaper 0.35 → dark
  ink, readable with Clear). Also: the bar's hover trail now plays over the centred clock too.
- 2026-12-02 — 8.0c done (`ui/barwidgets.rs`, `Widget::compact`): `[[top_bar.item]]` widgets (same item format as a
  section's; the dock's sections and the Settings model untouched until 8.0d). Each widget describes its one-line
  form as pieces (label / icon + value, own colour, fixed widths — `widgets::Piece`), drawn with bar-sized fonts
  (`Fonts::bar`); CPU "CPU 7%", net "↓ / ↑", disk "C: 45 GB", Bluetooth sign + %, volume / brightness icon + %, mic /
  keep awake icon, media ▷ + title (180 px, play/pause anywhere, user's pick). The row ends left of the status items;
  it never passes the centred clock and the app name keeps 150 px. Its own copies of the widgets (duplicates fine),
  updated on the one widget timer — they keep going while the dock is away, pause for fullscreen. Hover highlight +
  label under the bar, click / scroll like the dock tile. Right-click: Remove from top bar / Add widget to top bar ▸
  (greyed out when it wouldn't fit — user: adding past the room pushed the oldest out) + the Kiradock menu
  (`kiradock_menu_with`, `run_kiradock_menu`). Drag to reorder (user): Windows' drag threshold, the widget rides on a
  bar-coloured plate, neighbours swap as its middle passes theirs, saved on drop. User also asked: the hover trail
  over the whole bar, click effects on widgets (both behind the bar's switches). Budget (release, user's config,
  Dodge with the dock away, A/B 4 rounds): bar without widgets 0.022% CPU / 19.3 MB vs the user's 6 (media, mic, CPU,
  Bluetooth, volume, keep awake) 0.057% / 19.7 MB, +1 thread, GPU ~0.1% — the CPU widget's 2 s redraw. 227 tests.
- 2026-12-02 — 8.0d done: Settings for the top bar (user's picks: a group on General, a simple card on Sections, adding
  allowed with a "no room" mark). General: Top bar switch + clock place / trail / click effects (dimmed while off).
  Theme: Top bar look (Same as dock + the five). Sections: a Top bar card above the left island, in the same model /
  undo / "changed meanwhile" as the sections (`[top]` in the layout, `from = [-1, n]`); widgets drag between it and
  sections, apps are refused. The settings exe asks the bar (`TOP_FIT_MSG`, SendMessageTimeout 300 ms) how many
  widgets it had no room for; the card marks the leftmost ones. Tested on a scratch config via DevTools (add past the
  room → 7 of 12 marked, screenshot showed exactly the other 5; drags; refusals; undo; switches live). 229 tests.
- 2026-12-02 — 8.0e done: budget check of the whole top bar; the user skipped a polish pass (used it all day, nothing
  obvious — polish later). Release, user's config (Dodge, bar on, clock centre, trail + effects, 6 widgets), same exe
  A/B on config copies, 4 alternating rounds × 30 s: bar off 0.028% CPU / 18.6 MB / 29 threads / GPU ~0% vs bar on
  0.064% / 19.5 MB / 32 threads / GPU 0.05% ✅. Hover sweeps along the bar (one pass a second, 3 × 8 s) 1.70–1.78%
  (< 3% ✅); 4 clicks on the clock with effects peak 23.0 MB ✅. Settings with the 8.0d additions, per page: General
  53 / Sections 59 / Pin apps 67 / Theme 54 MB (Phase 7: 52 / 58 / 66 / 55 — noise), nothing left after closing.
- 2026-12-02 — 8.0f done (`ui/switcher/`): the app switcher, the user's pick "C" from three clickable mockups (A list,
  B cards with live previews, C list + a preview of the hovered row). Click the top bar's app name (now a button: a
  plate + ⌄ under the mouse or while open) → apps in Windows' stacking order (read on open — close to most recently
  used, nothing tracked while closed), each app's windows listed under it when it has several (they collapse to "3
  windows" if the list wouldn't fit the screen), the window in front marked with an accent bar. The row under the
  mouse / the keys gets ONE DWM thumbnail on the right (minimized: its icon + "Minimized"). Click / Enter switches
  (restores minimized), Esc goes back, ↑↓ Tab Home End move; it takes the focus while open and closes when it loses
  it, on a click on the bar or dock, a fullscreen app, or the name again. Built like the previews: layered window
  drawn on the CPU (`preview::Surface` shared), bitmap freed on close. Idle unchanged (release, user's config:
  0.054% CPU / 19.3 MB vs 8.0e's 0.064% / 19.5 MB); exe 2.0 MB. 231 tests.
- 2026-12-02 — Two follow-ups to 8.0f (user): the ⌄ after the app name always shows (the plate only on hover / while
  open). Fix: back on their dark wallpaper the top bar kept dark text. Windows 11's Settings sends one announcement
  ("WindowsThemeElement") before the new picture is in place, so measuring at once found the old wallpaper (log:
  0.35 at once, 0.05 a second later) and nothing came after. Now the wallpaper is read again 1 s and 3 s after any
  setting change (top bar ink and the dock's Mica); no idle cost. Tested both ways live.
- 2026-12-02 — 8.1 multi-monitor moved after v1.0 (user: v1 ships for the main monitor only) → A.6.
- 2026-12-02 — 8.2 done (user: "most monitors are 125%, no?" — no: 100% on most desktop 1080p screens, so we
  checked). Scale switched live (the Settings → Scale call, `DisplayConfigSetDeviceInfo`) to 100 / 150 / 175% and the
  resolution to 1366×768. Found: the top bar and the corner followed, the **dock didn't** — Windows never sent its
  window WM_DPICHANGED (only WM_DISPLAYCHANGE) and `GetDpiForWindow` kept 120, so it stayed at the old size and
  reserved the old strip. Fix: `app::screen_dpi` reads the monitor's own DPI (`GetDpiForMonitor`) for the dock, and a
  scale change (`SPI_SETLOGICALDPIOVERRIDE`) lays it out at once. After: dock reserves 50 / 62 / 76 / 88 px at
  100 / 125 / 150 / 175% (50 logical), top bar 28 / 35 / 42 / 49; screenshots of the bar, a hover label, the switcher
  and the revealed Dodge dock all right at each scale; 1366×768 (Windows picked 100%) and back fine. Not tested: a
  second monitor plugged in / the main monitor changing (no second screen).
- 2026-12-02 — 8.3 top-edge dock dropped (user: we already have the top bar).
- 2026-12-02 — Two user asks before 8.4. (1) Dodge / Auto-hide: resting on the top bar brings the away dock up too,
  like the bottom edge (same 250 ms; it stays while the mouse is on the bar or the dock — `mouse_near` already
  counted every window of ours — and goes ~1.5 s after it left both; a quick pass to browser tabs doesn't summon
  it). Scripted check: rest → up, leave → away after 1.8 s, 100 ms pass → stays away. (2) Volume / brightness by
  two-finger touchpad scroll went the wrong way (swipe down raised it; Windows' own 4-finger gesture lowers it).
  Windows' default touchpad setting ("down motion scrolls up", `PrecisionTouchPad\ScrollDirection` 0) sends a
  swipe down as wheel-up. `GetCurrentInputMessageSource` called every two-finger scroll "not a touchpad" (295 of
  295 in the log), so a gesture is a touchpad when any of its pieces isn't a whole notch (mouse wheels move in 120s;
  the touchpad in 3, 4, 39...), sticky until a 300 ms pause; then, with that setting, its direction is flipped.
  A free-spinning high-resolution mouse wheel would count as a touchpad (accepted). User: "works perfectly".
- 2026-12-03 — "Keep dock up" (user ask before 8.4): in Dodge windows / Auto-hide the dock never slides away, it
  floats over maximized windows with the existing "Maximized window" look (user picked reusing it over a forced
  Tinted). Config `keep_up`, a check item under Kiradock menu → Dock mode and a General card in Settings (dimmed in
  Reserve space; user picked these over a top-bar widget or a hotkey). A fullscreen app still hides it; Win+Shift+D
  does nothing while it's on; Dodge with it on drops the window-move hook. Idle 20.2 MB. User: "works".
- 2026-12-03 — Pin widget (user ask): `widget = "pin"` in a section or the top bar flips "Keep dock up" with one
  click (filled + accent = on, outline = off, faint in Reserve space). The app owns the setting: it tells the pins
  (`pin::show`, a wake) and a click posts `TOGGLE_MSG`; no timers. Settings lists it too. Found while testing: open
  apps dragged to a spot remember their section by number, so moving a section to the front in Settings pulled them
  into it. Now a config change matches spots to sections by name (`follow_sections`; renamed / deleted = forgotten,
  the app goes back to the running section); a test reproduces the bug. Idle 21.4 MB. User: "works".
- 2026-12-03 — 8.4 part 1 (user away; debug dock on a config copy, real keys). Virtual desktops: dock and top bar
  stay on every desktop, each shows only that desktop's windows (Windows' default), Calculator opened on desktop 2
  left / came back with the switches, no open / close effects for windows changing desktops, closing desktop 2
  fine. **Found:** every Store app closed without its smoke puff — Windows cloaks a closing Store app's frame
  ("by the shell", the same value as another desktop) ~20 ms before hiding it, so it looked parked. Now a cloaked
  window still on the current desktop (`IVirtualDesktopManager`, documented COM) isn't parked: Calculator and
  Settings puff, desktop switches still don't. Store apps' icons and names (Calculator, Settings) right. Task View
  vs Alt+Tab: same class, only the English title tells them apart; size does only while something reserves the
  screen (Task View = whole monitor, Alt+Tab = work area) — left as is: on other languages the Task View look
  just doesn't apply (cosmetic). Not done yet: Explorer restart (waits for the user's OK), admin windows (needs the
  user: test input can't reach an elevated window, so it couldn't be closed; minimizing them is 8.8).
- 2026-12-03 — 8.4 part 2, Explorer restart (user OK'd; no File Explorer windows open): Explorer killed, Windows
  restarted the shell (new PID). After 10 s: Windows' taskbar hidden again, the work area still keeps the top bar's
  strip, dock / top bar / corner up, watchdog alive, the bottom-edge reveal works, the dock still over maximized VS
  Code (Keep dock up). Not checked: our own tray icon (it lives in the hidden taskbar's tray).
- 2026-12-03 — 8.4 done: admin windows tested by the user (Task Manager, elevated): shows in the dock with its icon
  and hover preview, clicking its icon brings it to the front, the dock magnifies and responds while it's in
  front. Minimizing it is still 8.8.
- 2026-12-03 — P.2 rename: **AniDock** (anime / animated + dock; user's pick after rounds of Japanese and English
  blends; web searches found no app by that name — near-misses anny-dock (Linux Hyprland), AmiDock (AmigaOS)). The
  name lives in one file, `src/brand.rs` (display name, ID for folders / Run value / locks / window classes, exe
  names, debug env prefix, old IDs), also compiled into the settings program; `wide!` builds UTF-16 names from it
  at compile time. Code and comments say "the dock" / "the app menu". Tests: exe names = Cargo package names, no
  old name left in src/ or settings/src, folder move. `shell/migrate.rs` moves `%APPDATA%` / `%LOCALAPPDATA%`
  folders and the startup value (+ Task Manager's switch) from each old ID once, skipped while an old-name dock
  runs. Tried on the user's setup: both folders moved, config byte-identical, Run value → anidock.exe, dock +
  watchdog + top bar up, Settings titled and labelled AniDock reading the moved config; idle 20.6 MB. The repo
  and the project folder keep their old names for now.
- 2026-12-03 — P.1b logo (user: the sparkle "looks exactly like some AI model, like Galaxy's Bixby"). Four original
  marks as a design canvas (Lens, Pow, Neko, Dash: tray at 16-32 px dark / light, Start at rest and magnified);
  user picked **Lens**: a dock bar with its middle icon grown into a bubble, a ring and two small icons cut out.
  Described once as data in `ui/logo.rs` (one pill + circles, layered, holes cut through); the Start button builds
  Direct2D geometries from it once (holes via CombineWithGeometry, so the bar shows through), the tray icon
  rasterizes the same layers (4x4 samples per pixel). Accent on dark, deep blue on a light tray; highlight white.
  Sparkle code removed. User tuned by feel: "a bit more height, a tiny bit more width" → thicker bar and bigger
  bubble (+20% tall), fills the Start button's width (was 92%). Idle 20.5 MB. User: "looks perfect now".
- 2026-12-03 — Three user fixes before 8.5. (1) The top bar's right-click menu opened with its first row under the
  bar: every menu was bottom-aligned at the click (right for the dock), so in the bar Windows pushed it up to the
  screen's top edge. The bar's menu now opens downwards from the strip's bottom (`Menu::show_below`, TPMPARAMS
  keeps it off the strip). (2) "Remove widget" on a dock widget's menu (dragging it off was the only way) — shrinks
  away like a drag-off; tips page for such features = new 8.9. (3) "Task Manager" (as on Windows' taskbar) in the
  dock's menus (icon / widget, empty ends) and the top bar's; not the tray menu. Win+X menu over the dock icons =
  new 8.10, brainstorm first. Idle 20.3 + 1.4 MB, ~0% CPU. 240 tests. User: all three work.
- 2026-12-03 — 8.5 part 1, the exe icon (Explorer, Task Manager and the Settings title bar showed Windows' default).
  Three looks on a design canvas (bare mark / navy plate / blue plate); user: "navy plate is perfect" — the accent
  mark with its highlight on a #1C2541 rounded square. `tools/exe_icon.rs`, shared by both `build.rs`: draws it from
  `ui/logo.rs` at 16–256 px (bitmaps, 256 as PNG via the build-only dep miniz_oxide) and writes a `.res` (icons +
  version info) by hand that the MSVC linker takes as is — no resource compiler. Task Manager now names them
  "AniDock" / "AniDock Settings". Settings sets its title bar / Alt+Tab icons per DPI (WM_SETICON, again on
  WM_DPICHANGED). Checked by extracting the icon from the built exe at every size. +46 KB per exe; idle 20.0 +
  1.4 MB. 240 tests.
- 2026-12-03 — Start button colour follows the new app icon (user). A navy plate on Start too was tried and made the
  mark too small (user: no plate, keep the size, change only the colour). Now the mark is the icon's `#8AB4FF`, or
  the deep blue `#2F55B8` while the dock's ink is dark (light backdrop or light theme) — no longer the theme's
  accent. Both blues live in `ui/logo.rs` (`MARK`, `MARK_LIGHT`), shared with the tray icon and the exe icon.
  User: works.
- 2026-12-04 — Going public (user): MIT license (P.1), README rewritten for visitors (P.4 text part), GitHub repo
  renamed kiradock → AniDock and made public (P.5 part). History checked first: no secrets, images or personal
  paths; the user chose to keep their commit email as is. Before that, a RAM scare (40 MB in Task Manager after
  ~3.7 h): scripted tests of every feature twice + 2 h of logged real use (fullscreen video, a game) found no leak —
  each feature costs a little once (Windows DLLs loaded on demand), steady state ~28–31 MB with the top bar.
- 2026-12-04 — 8.5 done: the installer (`setup/` crate, `anidock-setup.exe`), the user's pick "A" of three clickable
  mockups (one page / wizard / compact card). Per user in `%LOCALAPPDATA%\Programs\AniDock` (no admin; the user
  pays for nothing, so no signing → SmartScreen's "Run anyway", noted in the README). The dock + settings exes are
  packed inside (build.rs, zlib with checksum; `ANIDOCK_PAYLOAD` set by `tools/package.ps1`, so a plain
  `cargo build` / `cargo test` still works — that installer says it's a development build). Window: Direct2D
  drawn, the logo from `ui/logo.rs`, dark title bar, Tab / Space / Enter / Esc, per-monitor DPI; the work runs on a
  thread. Install: closes a running dock the normal way (WM_CLOSE → it restores the taskbar), unpacks via `.new`
  + rename, copies itself as `uninstall.exe`, Start menu shortcut, Apps & features entry (incl.
  QuietUninstallString), Run value if ticked, starts the dock if ticked. Uninstall: steps out to a temp copy,
  closes the dock, runs `--restore-taskbar`, removes only our three files by name, keeps settings unless "Also
  delete my settings and pins". `--silent` for both. Found in testing: the temp uninstaller could outlive its 2 s
  self-delete (letting go of the GPU driver held up its exit) → drawing is released when the window closes and
  the delete retries for a minute. Tested on the user's PC: window and silent round trips, an update over a
  running installed dock (4 s), settings files byte-identical after every uninstall, the user's startup value
  restored afterwards. Installer 1.68 MB, portable zip 1.26 MB. Dock code unchanged (budget unaffected). 275 tests.
- 2026-12-04 — Fix after 8.5 (user: 40 MB in Task Manager again after ~7 h): no leak — paged out, the idle dock
  touched only ~6 MB. The rest was held from busy moments: 13 MB of GPU-driver upload buffers (write-combined),
  Direct2D caches, heap high-water (peak working set 116 MB). Now 10 s after the last animation (dock or top bar)
  `Renderer::trim` calls `ID2D1Device::ClearResources(0)` + `ClearState` + `IDXGIDevice3::Trim` once (never per
  frame). User's 30 min of real use: 19.9 MB fresh, 26–30 MB while used, drops 1–3 MB ~10 s after each spell,
  flat ~26 MB after warm-up (first-use DLLs); driver buffers stay 1.8 MB resident. Release exe; 259 tests.
- 2026-12-04 — 8.6 audit (user away, real input on a scratch copy of their config): all budgets met, numbers in
  the Phase 8 budget check. Method notes: the frame profiler (`ANIDOCK_PROFILE=1`, release) showed 60 fps at
  ~0.75 ms paint during sweeps; cold start timed to the dock window visible (the old method), the taskbar
  hand-over comes ~1.1 s later (Explorer). README screenshots: dock, magnified dock and top bar crops in
  docs/screenshots (not committed — user picks; full-screen shots show their desktop, never used).
- 2026-12-05 — 8.6 done: README gets a hero shot, an "In motion" part with two GIFs (hover / click effects close
  up; Dodge: launch from the dock, maximize → dock slides away, restore → back, close puff) and a 2-column grid of
  six (top bar off with three islands, right-click menu and Anime Paper — both the user's own shots — and three
  Settings pages). Staged on scratch config copies (Calculator pinned, as it opens clean; Notepad would restore
  the user's tabs); recorded with the user's ffmpeg (D:	oolsin, gdigrab + palettegen), stills as JPEG q88:
  7.4 MB in all. Found while shooting: the Settings mini dock ran short sections' names into each other
  ("Systembluetooth") — `fit()` now makes each section at least as wide as its name.
- 2026-12-05 — dodge.gif retaken (user): starry wallpaper + Default theme, 25 fps (was 15), and it now shows the
  edge reveal — with the window maximized the mouse rests on the bottom edge, the dock comes back (hovered over the
  window), the mouse leaves, it slides away again. 16.4 s, 2.6 MB.
- 2026-12-05 — 8.9 done (taken before 8.7, user): Settings → Tips & tricks, layout "B" picked from three clickable
  mockups (grouped list / picture cards / tip of the moment): a tab per group (Dock, Drag & drop, Mouse wheel,
  Widgets, Top bar, Make it yours, Good to know), cards with a picture of the gesture and the keys as chips
  ("Left-click", not "Click" — user). 19 tips, each checked against the code by an inventory pass; static page, no
  messages to the exe. Dock menu: AniDock → "Tips & tricks…" (CMD_TIPS 117) opens Settings with `--page tips`;
  a second start now switches pages for `tips` as well as `sections` (REOPEN_PAGES). README: "Handy tricks" (6),
  and the hero picture replaced by a "Lightweight on purpose" table of the 8.6 numbers (user: the hero took the
  whole page height). Fix (user): Pin apps' "Pin into" started on the first section ("dock settings", widgets) —
  now the "Open apps here" section, else the first holding an app, until the user picks one. Cost: none for the
  dock (one menu item); the page lives in Settings. 275 tests.
- 2026-12-05 — 8.12 done (user, taken before 8.11): the user's laptop drained at 23 W with the charger "plugged in"
  (a worn DC jack: the charger was detected but no current got through) while Windows' tray and our battery both said
  charging. New ui/status/battery.rs (battery parts moved out of quick.rs): besides `GetSystemPowerStatus` it reads
  `CallNtPowerInformation(SystemBatteryState)` (AC, charging / discharging flags, rate in mW; ~0.1 ms, matched WMI's
  BatteryStatus live) and tells apart charging (green + bolt), holding (green + plug: full, or Lenovo stopping at
  95–100%), draining on AC (red fill and % + "!" — picked from three canvas mockups: red "!", crossed-out plug,
  live watts) and on battery. Draining = discharging faster than 3 W on AC; not within 8 s of plugging in (the
  flow settles), and an unknown rate counts as holding. No polling: read on Windows' power events as before, plus
  re-checks 10 s and 60 s after the charger goes in (`RECHECK_TIMER` 16 on the dock window); a fault that starts
  later shows at the next 1% step. Hover label with watts (user): "Charging 20.8 W", "Plugged in, not charging",
  "Plugged in but draining 23.6 W · reseat the charger", on battery "… left · using 12.3 W". Wi-Fi (user, from the
  mockup): a dot + two arcs instead of the filled fan (tuned by feel: 4.2 / 7.6 px over 120°), lit 1 / 2 / 3–4 bars; `fan` removed. Cost: 21.0 MB fresh,
  idle 0.08% (unchanged). The draining look itself is only seen when the fault happens. 241 dock tests.
- 2026-12-09 — 8.11 done (user: "my config as defaults"). New src/config/first_install.toml (compiled in with
  `include_str!`) = the user's config minus their personal apps; read by config/first.rs only in `load_or_create`'s
  NotFound branch, so the serde defaults for a key missing from an existing file are unchanged. Sections: dock settings
  (the Keep dock up pin) | Apps (running; File Explorer first: the user's Windows pin moved to the front, or a new one
  from the Start menu's shortcut / explorer.exe — `pins::file_explorer`) | System (volume, also in the top bar: user
  kept both) | left island (disk, net). Dropped (user): their "coding" and empty "bluetooth" sections, and brightness
  (a desktop monitor can't use it). Top bar: mic, Bluetooth, CPU, RAM, awake, volume; clock centred, tinted.
  Live check on two empty APPDATA folders: with the user's taskbar pins → Explorer, Discord, VS Code, Firefox in
  taskbar order; with nothing → Explorer alone. Runtime unchanged (first run only). 245 dock tests.
- 2026-12-09 — Release prep (user: skip 8.7 / 8.10, release v1 today): 8.7, 8.8, 8.10 moved to After v1.0 as A.7–A.9;
  P.3 closed with the 8.6 numbers (README table), no Seelen side-by-side. Version 1.0.0 in all three crates; README:
  status v1.0 + an Install section (installer / portable zip from Releases; "made and tested on Windows 11, Windows 10
  untested"). Portable zip smoke test on an empty APPDATA: runs, version 1.0.0, first-install defaults written,
  taskbar back after exit.
- 2026-12-09 — **v1.0.0 released.** PR #13 (Phase 8 end) + #14 (README: anime hover and click effects, user) merged;
  release "AniDock 1.0.0" made as a draft first (user's pick), then published at the user's OK: tag v1.0.0 on
  3c63e9e, AniDock-Setup-1.0.0.exe + AniDock-1.0.0-portable.zip (re-zipped with the new README; exes unchanged).
  Installer re-tested before (window install + silent uninstall; settings and the user's Run value kept / restored);
  downloaded assets match the local builds. Next: the After v1.0 list (A.1–A.9), the user picks.
- 2026-12-10 — 8.13 (v1.0.1, user testing the GitHub install): Dodge's `covered` no longer needs a window down to the
  screen's bottom: `reaches_into` = over the dock / an island side-wise and sharing more than `SLIP` (12 logical px)
  of its height (VS Code's 8 px still keeps it up, the 7.x rule; Discord's 42 px hides it). Win+Shift+D in Dodge
  with nothing covering sets `HIDDEN_BY_HAND` (away until it comes back by edge / top bar / hotkey / alert). A second
  start while the dock runs (Start menu, search) opens Settings (`open_settings_and_quit`, started directly: the
  launch thread would die with the quitting copy); not on every start, since autostart runs the same exe. Live on
  the 1.0.1 build with the user's windows minimized (user OK): 42 px away, 8 px up, hotkey away and stays, again up.
- 2026-12-10 — 8.14 (v1.0.2): a friend's desktop (Wi-Fi card) showed the network icon dim with the red × while
  online. Cause: since Windows 11 24H2, `WlanQueryInterface(current_connection)` returns ERROR_ACCESS_DENIED unless
  "Let desktop apps access your location" is on (Microsoft: "Wi-Fi access and location changes"), and we read any
  failure as "not connected". Also `WlanRegisterNotification` with the MSM source fails the same way, so no Wi-Fi
  events at all. Fix (`ui/status/quick.rs`): on a refused query, `wlan_intf_opcode_interface_state` (not connected
  → none, the 3.7a guard) + `wlan_intf_opcode_rssi` → quality (−100..−50 dBm → 0..100); if those fail too, the link
  is up and carries the internet → 4 bars. Registration falls back to ACM only. Tested here (location allowed):
  both queries answer (state connected, −62 dBm); a debug build with `ANIDOCK_WLAN_DENIED=1` takes the fallback and
  shows Wifi(4). Not yet verified with location really off, or on the friend's PC.
  Follow-up, same day: the friend had denied Windows' location prompt during setup — the prompt came from our
  `current_connection` call. User picked "never ask for location": `current_connection` and the MSM source are
  gone; `wifi_signal` = interface state (not connected → none) + RSSI, ACM events only. Cost: the bars no longer
  follow signal drift between connection changes (also fewer wake-ups). Live: Wifi(4) from the RSSI here.
- 2026-12-14 — 8.14 verified with location really off. Writing the ConsentStore registry values (NonPackaged or the
  per-user master) does NOT engage the gate — `current_connection` still answered; only the Settings toggle does. With
  the user switching Location services off: `current_connection` → ACCESS_DENIED, `netsh wlan show interfaces` refused
  ("needs location permission"), interface_state + RSSI still answer (−60 dBm); debug dock on the user's config →
  `Wifi(4)`. AniDock never appears in the location usage list. ✅
- 2026-12-15 — 8.14 follow-up: after a cold boot with Wi-Fi not yet connected, the network icon showed the wired
  (monitor) glyph. Cause: Radmin VPN adds a default route (metric 9256) through its virtual adapter, which is
  always "up"; `GetBestInterface(8.8.8.8)` fell back to it and anything not Wi-Fi read as wired (also fed the
  net speed widget). Fix (`shell/network.rs`): only interfaces with the HardwareInterface flag count; a route
  through a virtual one (VPN, Docker/WSL switches, tunnels) → the real link that's up (Ethernet before Wi-Fi),
  none → not connected. Live: Wi-Fi connected still `Wifi(4)`; Radmin VPN reads as not hardware. The
  disconnected case is covered by tests (cutting the network here would cut the session) — user to confirm.
- 2026-12-15 — A.1 volume mixer (`ui/mixer/`, built like the app switcher: a CPU-drawn layered window that takes
  the focus while open). A click on a Volume widget (dock or top bar) returns `Action::Mixer`; `app::open_mixer`
  places it where the widget's hover label goes (above in the dock, below in the top bar), clicked again =
  close. Contents: the default output device (click → list of active outputs → switch via `IPolicyConfig`,
  undocumented but what Windows' Settings and EarTrumpet use, all three roles), the master row (slider, mute),
  then one row per app with a sound session (playing first, green dot; paused ones say so), slider + mute;
  drag a slider, or the wheel over a row (2 %). Sessions grouped by program file; read from EVERY active
  output (user found: Firefox paused on the speakers had no row with the headphones picked — a session lives
  on the device it opened sound on); a change goes to all of an app's sessions. System sounds left out.
  Look: tried B (inked boxes on screentone, 340 px) → user: too heavy and wide → A's list + B's speed-line
  sliders, 288 px. Volume widget hover now "· click for apps, scroll to change"; Tips + README updated.
  Cost (release, user's config): never opened 0.05% CPU / 20.3 MB (unchanged: no timer, no audio handles
  while closed); open and untouched ~0.1% (one app re-read a second, redraw only on change), 29 MB; ten
  open/close rounds: 25–26 MB after each close, no growth, settled 25.1 MB (+4.5 MB once: the audio-session
  and icon code), handles 747 → 771, threads back to 27. 254 + 19 tests.
