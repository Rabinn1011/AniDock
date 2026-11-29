//! Live reload (4.5): edit config.toml in any editor, save, and the dock follows.
//!
//! Windows tells us when something in the config folder changes: `FindFirstChangeNotificationW`
//! gives a *waitable handle* that becomes signalled on a change. The dock's main loop already
//! sleeps in `MsgWaitForMultipleObjectsEx` until a message or the frame signal arrives; this
//! handle simply joins that wait. No thread, no polling — while nothing changes it costs
//! nothing at all.
//!
//! The folder also changes when the dock saves (a drag, a menu pick). To tell those apart we
//! remember the text we last read or wrote (`remember`); a "change" that leaves the file
//! exactly as we know it is ignored. That also means a file that's still broken after another
//! save doesn't nag again.

use std::sync::Mutex;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::core::HSTRING;

use super::*;

/// config.toml as we last read or wrote it.
static KNOWN_TEXT: Mutex<Option<String>> = Mutex::new(None);

/// Note the file's text as we now know it (read at startup, or just written).
pub(super) fn remember(text: &str) {
    if let Ok(mut known) = KNOWN_TEXT.lock() {
        *known = Some(text.to_owned());
    }
}

/// What reading config.toml again found.
pub enum Reload {
    /// Same text as we know (our own save, or an editor touching the file), or no file.
    Unchanged,
    /// Different and fine: apply it. Plus a problem worth telling the user about, if any
    /// (items this build can't read).
    Changed(Config, Option<Problem>),
    /// Different but it doesn't parse: keep what the dock has now, tell the user.
    Broken(Problem),
}

/// Read config.toml again (after the folder changed).
pub fn reload() -> Reload {
    let Some(path) = config_dir().map(|d| d.join("config.toml")) else {
        return Reload::Unchanged;
    };
    // Gone or unreadable (e.g. mid-save by an editor that replaces the file): keep going with
    // what we have. The next change brings it back.
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Reload::Unchanged;
    };
    let mut known = KNOWN_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    let result = classify(&text, known.as_deref());
    *known = Some(text);
    result
}

/// `reload`'s decision for the file's `text`, given the text we knew (`known`).
pub(super) fn classify(text: &str, known: Option<&str>) -> Reload {
    if known == Some(text) {
        return Reload::Unchanged;
    }
    match toml::from_str::<Config>(text) {
        Ok(config) => {
            // An old `[[pinned]]` list moves into the first section, as at startup — but
            // isn't saved back here: we only rewrite the file when the user changes something
            // in the dock.
            let config = with_sections(config);
            let problem = unreadable_items(&config);
            Reload::Changed(config, problem)
        }
        Err(e) => Reload::Broken(parse_problem(
            text,
            &e,
            "The dock keeps showing what it had until it's fixed.",
        )),
    }
}

/// Windows' change notification on the config folder. Closed when dropped.
pub struct Watch(HANDLE);

impl Watch {
    /// Start watching the config folder (`None` if it can't be watched — then there's just
    /// no live reload).
    pub fn start() -> Option<Self> {
        let dir = config_dir()?;
        // Files written or created / renamed in the folder and its subfolders (the themes
        // folder, 6.1 — and pins, rarely touched): editors either write the file in place or
        // write a temporary file and rename it.
        let handle = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir.as_os_str()),
                true,
                FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
            )
        };
        match handle {
            Ok(h) if !h.is_invalid() => Some(Self(h)),
            Ok(_) => None,
            Err(e) => {
                eprintln!("can't watch {} for changes: {e}", dir.display());
                None
            }
        }
    }

    /// The handle to wait on: signalled once something changed.
    pub fn handle(&self) -> HANDLE {
        self.0
    }

    /// We've seen the change: wait for the next one.
    pub fn rearm(&self) {
        unsafe {
            let _ = FindNextChangeNotification(self.0);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}
