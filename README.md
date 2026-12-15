# AniDock

A featherweight, customizable taskbar replacement for Windows: a magnifying dock, a top bar,
widgets, and original anime-style motion effects. Written in Rust, drawn with Direct2D on the
GPU, no browser engine in the dock.

## Lightweight on purpose

The dock is one native process that draws only when something changes. Measured with Task
Manager on a Windows 11 laptop, with the top bar and six widgets on (CPU is a share of the whole
processor):

| | |
|---|---|
| **RAM, idle** | about 20 MB fresh, about 26 MB after a day of use |
| **CPU, idle** | about 0.05% |
| **CPU while you hover** (icons magnifying) | 1.5–2.3% |
| **RAM while effects play** | about 25 MB at the peak |
| **Settings window** | about 55 MB, and only while it's open |
| **Program size** | 2.1 MB dock + 1 MB settings |

**In motion:** hover and click effects (magnification, hover trail, ink bursts, launch and close
lettering), and *Dodge* mode, where the dock slides away from a maximized window, comes back when
you rest the mouse on the bottom edge, and slides away again when you leave it.

![Hover and click effects on the dock](docs/screenshots/effects.gif)

![Dodge mode: launching an app from the dock, maximizing it, the dock sliding away, brought back from the bottom edge, and back for good when the window is restored](docs/screenshots/dodge.gif)

**Status:** v1.1, used daily on Windows 11. [Download it](#install) from the Releases page.

## What it does

- **Magnifying dock** at the bottom of the screen: pinned and running apps, window previews,
  jump lists, drag to reorder / pin / unpin, folders, a search pill.
- **Anime hover and click effects**: a dust trail follows the mouse across the dock, and every
  click lands a manga impact frame (an aura ring, lightning, speed lines, stars). Launching,
  opening, minimizing and closing windows each get their own twist, and at the Manga level
  katakana sound effects too (バン！ when an app launches, ポン when a window closes). Four
  levels, from none to manga.
- **Sections** you arrange yourself, holding apps and **widgets**: CPU, RAM, network, disk,
  media, volume, mic, brightness, Bluetooth, keep-awake.
- **Volume mixer**: click the volume widget for each app's volume and mute, and to switch
  between speakers and headphones.
- **Top bar** (optional): the app in front with an app switcher, a clock, and one-line widgets.
- **Three dock modes**: *Reserve* (windows stop above the dock), *Dodge* (the dock slides away
  from a window that covers it) and *Auto-hide*.
- **Looks and themes**: Acrylic, Mica, Tinted, Clear, Opaque; themes Default, Anime Night and
  Anime Paper.
- **Settings window** for all of it (or edit `%APPDATA%\AniDock\config.toml` by hand: the dock
  reloads it live).

## Screenshots

Click any picture for the full size.

| | |
|---|---|
| ![Top bar off: the left island with widgets, the dock, and the clock and tray on the right](docs/screenshots/islands.jpg) **Top bar off:** three islands along the bottom | ![The dock's right-click menu with the AniDock and Top bar submenus open](docs/screenshots/menu.jpg) **Right-click menu:** most settings are one click away |
| ![The Anime Paper theme: a cream-coloured dock and top bar](docs/screenshots/paper.jpg) **Anime Paper:** the light theme | ![The app switcher open from the top bar: running apps with their windows, and a live preview of the one under the mouse](docs/screenshots/switcher.jpg) **App switcher:** click the app name in the top bar |
| ![The Settings window on the Sections and widgets page](docs/screenshots/settings-sections.jpg) **Sections & widgets:** drag things around on a little copy of the dock | ![The Settings window on the Theme page with its live preview](docs/screenshots/settings-theme.jpg) **Theme:** a live preview of each look and situation |

## Handy tricks

- **Shift + left-click** an app: open another window of it.
- **Right-click** anywhere on the dock: widgets, sections, appearance, theme, dock mode and more.
- **Drag** a pin or widget **up off the dock** to remove it.
- **Left-click the volume widget**: a volume for each app, and your output device.
- **Scroll** over the volume or brightness widget to change it.
- **Left-click the app name** in the top bar: the app switcher.
- Dock hidden? **Rest the mouse on the bottom edge**, or press **Win + Shift + D** (it hides
  the dock too).
- **Open AniDock again** from Start or search while it runs: the Settings window opens.

The full list is in the app: right-click the dock → AniDock → **Tips & tricks…**

## Install

Get the latest version from [Releases](https://github.com/Rabinn1011/AniDock/releases/latest):

- **AniDock-Setup-x.y.z.exe**, the installer. It installs AniDock for you alone (no admin
  rights needed) in `%LOCALAPPDATA%\Programs\AniDock`, and adds it to the Start menu and to
  Settings → Apps, where you can uninstall it again.
- **AniDock-x.y.z-portable.zip**, the same app to unzip anywhere and run `anidock.exe`.

Made and tested on Windows 11 (Windows 10 should work but is untested). On the first start AniDock
imports your taskbar's pinned apps. Windows may warn about an unrecognized app the first time:
see [below](#windows-protected-your-pc).

## Getting your taskbar back

AniDock hides the Windows taskbar while it runs and always puts it back:

- **Exit** from the dock's right-click menu restores it right away.
- If the dock crashes, a tiny watchdog process restores it.
- If that ever fails too, run `anidock.exe --restore-taskbar`.

## Building

You need Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC toolchain) and the Visual
Studio Build Tools with the Windows SDK. Then:

```
cargo build --release
```

This builds `target\release\anidock.exe` (the dock) and `anidock-settings.exe` (the settings
window, which uses the WebView2 runtime that ships with Windows 11 and recent Windows 10).

To build the installer and the portable zip instead, run
`powershell -ExecutionPolicy Bypass -File tools\package.ps1`: they land in `dist\`. The
installer puts AniDock in `%LOCALAPPDATA%\Programs\AniDock` for you alone (no admin rights) and
adds it to the Start menu and to Settings → Apps, where you can uninstall it again.

## "Windows protected your PC"

AniDock's builds aren't code-signed (signing costs money), so Windows SmartScreen may show
*"Windows protected your PC"* the first time you run a downloaded copy. That means
"unrecognized app", not "harmful". Click **More info → Run anyway**. The full source is here
to check.

## Docs

- [docs/PROJECT_SCOPE.md](docs/PROJECT_SCOPE.md): goals, budgets, architecture, design language
- [docs/ROADMAP.md](docs/ROADMAP.md): what's done and what's next
- [docs/RELEASING.md](docs/RELEASING.md): how a new version is built and released

## License

[MIT](LICENSE)
