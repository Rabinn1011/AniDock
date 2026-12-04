//! Standing in for Windows' taskbar: claiming the screen edge (appbar), hiding and restoring the
//! real taskbar (taskbar, edge_guard, watchdog), stepping aside for fullscreen apps, starting
//! with Windows, reading what the desktop is doing (scene) and how bright it is behind the bar
//! (behind), the notification area (tray = opening Windows' tray flyout, trayicon = the app's
//! own icon in it), and finding the internet connection (network) and whether energy saver is
//! on (power).

pub mod appbar;
pub mod autostart;
pub mod behind;
pub mod edge_guard;
pub mod edge_reveal;
pub mod fullscreen;
pub mod migrate;
pub mod network;
pub mod power;
pub mod scene;
pub mod search_box;
pub mod taskbar;
pub mod tray;
pub mod trayicon;
pub mod watchdog;
