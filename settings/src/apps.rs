//! The Pin apps page (7.3b): every app in the Start menu, read from the shell's Apps folder —
//! the list behind Start's "All apps", Store apps included.
//!
//! Each entry's *parsing name* says how to start it: an AppUserModelID (`Microsoft.WindowsCalculator_8wekyb3d8bbwe!App`,
//! `308046B0AF4A39CB` for Firefox) — the dock launches those through `shell:AppsFolder\<id>`
//! and matches their windows by it — or, for desktop apps without one, a known folder and a
//! path (`{6D809377-…}\VideoLAN\VLC\vlc.exe`), which we turn into the exe's full path. A pin
//! made here is what the dock makes when you drag a running app in: `name`, `app_id` and/or
//! `exe`, no shortcut.
//!
//! Read when the page is first opened, then kept (the page asks for icons by the same ids).

use std::cell::RefCell;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{CLSIDFromString, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING, Interface, PWSTR};

use crate::js_string;

/// One app in the Start menu.
pub struct App {
    pub name: String,
    /// Its parsing name in the Apps folder (the page's key; icons are looked up by it).
    pub id: String,
    pub app_id: String,
    pub exe: String,
}

thread_local! {
    static APPS: RefCell<Vec<App>> = const { RefCell::new(Vec::new()) };
}

/// `System.Link.TargetParsingPath`: where a Start-menu shortcut points (its exe).
const LINK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
/// File Explorer's entry points into the shell, not at an exe; its windows are explorer.exe's.
const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// Read the Start menu's apps (once) and return them as JSON for the page, by name.
pub fn list_json() -> String {
    APPS.with(|a| {
        let mut apps = a.borrow_mut();
        if apps.is_empty() {
            *apps = read();
        }
        let rows: Vec<String> = apps
            .iter()
            .map(|app| {
                format!(
                    "{{\"name\":{},\"id\":{},\"app_id\":{},\"exe\":{}}}",
                    js_string(&app.name),
                    js_string(&app.id),
                    js_string(&app.app_id),
                    js_string(&app.exe)
                )
            })
            .collect();
        format!("[{}]", rows.join(","))
    })
}

/// The app with Apps-folder id `id`, for its icon: (id, exe).
pub fn find(id: &str) -> Option<(String, String)> {
    APPS.with(|a| {
        a.borrow()
            .iter()
            .find(|app| app.id == id)
            .map(|app| (app.id.clone(), app.exe.clone()))
    })
}

fn read() -> Vec<App> {
    let mut apps = Vec::new();
    unsafe {
        let Ok(folder) =
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return apps;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return apps;
        };
        loop {
            let mut got = [None];
            let mut fetched = 0;
            if items.Next(&mut got, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = got[0].take() else { break };
            if let Some(app) = app_of(&item) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.id == b.id);
    apps
}

/// What the page needs about one Apps-folder entry; `None` for what isn't an app to pin
/// (web links, read-me files, uninstallers).
fn app_of(item: &IShellItem) -> Option<App> {
    unsafe {
        let name = take(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?);
        let id = take(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?);
        if name.is_empty() || id.contains("://") || name.to_lowercase().contains("uninstall") {
            return None;
        }
        let target = item
            .cast::<IShellItem2>()
            .ok()
            .and_then(|i| i.GetString(&LINK_TARGET).ok())
            .map(|p| take(p))
            .unwrap_or_default();
        let is_exe = |p: &str| p.to_lowercase().ends_with(".exe");
        let (app_id, exe) = if id.starts_with('{') && id.contains('\\') {
            // A known folder + a path: only programs (not documents) are apps.
            let path = resolve(&id)?;
            (String::new(), is_exe(&path).then_some(path)?)
        } else if id == EXPLORER {
            let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            (id.clone(), format!(r"{windir}\explorer.exe"))
        } else {
            // A shortcut to a folder or a document runs explorer.exe: not the app's program.
            let explorer = target.to_lowercase().ends_with(r"\explorer.exe");
            let exe = if is_exe(&target) && !explorer {
                target
            } else {
                String::new()
            };
            (id.clone(), exe)
        };
        Some(App {
            name,
            id,
            app_id,
            exe,
        })
    }
}

/// `{known folder GUID}\rest` → the full path.
fn resolve(id: &str) -> Option<String> {
    let (guid, rest) = id.split_once('\\')?;
    unsafe {
        let guid = CLSIDFromString(&HSTRING::from(guid)).ok()?;
        let folder = take(SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None).ok()?);
        Some(format!(r"{folder}\{rest}"))
    }
}

/// A string the shell allocated for us: copied, then freed.
unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        text
    }
}
