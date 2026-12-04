# AniDock

A featherweight, customizable taskbar replacement for Windows: a magnifying dock, a top bar,
widgets, and original anime-style motion effects. Written in Rust, drawn with Direct2D on the
GPU, no browser engine in the dock.

**Status:** in active development, heading for v1.0. It's used daily on Windows 11, but there is
no download yet: build it from source (below) until the first release.

## What it does

- **Magnifying dock** at the bottom of the screen: pinned and running apps, window previews,
  jump lists, drag to reorder / pin / unpin, folders, a search pill.
- **Sections** you arrange yourself, holding apps and **widgets**: CPU, RAM, network, disk,
  media, volume, mic, brightness, Bluetooth, keep-awake.
- **Top bar** (optional): the app in front with an app switcher, a clock, and one-line widgets.
- **Three dock modes**: *Reserve* (windows stop above the dock), *Dodge* (the dock slides away
  from a window that covers it) and *Auto-hide*.
- **Looks and themes**: Acrylic, Mica, Tinted, Clear, Opaque; themes Default, Anime Night and
  Anime Paper; motion effects from none to full manga.
- **Settings window** for all of it (or edit `%APPDATA%\AniDock\config.toml` by hand: the dock
  reloads it live).

## Lightweight on purpose

The dock is one native process that draws only when something changes. Measured on a
Windows 11 laptop with the top bar and six widgets on: about **20–30 MB of RAM** (Task
Manager's Memory column) and **~0.05% CPU** while idle. The settings window is a separate
program that runs only while it's open.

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

## License

[MIT](LICENSE)
