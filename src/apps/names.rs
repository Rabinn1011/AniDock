//! Friendly app names (8.0b: the top bar shows the app in front), e.g. "Visual Studio Code"
//! rather than "Code" or "code.exe". Where they come from, first that answers:
//!
//!   1. (the caller) the pin's name, if the app is pinned — the same name as on the dock
//!   2. an app with a real AppUserModelID: its name in Windows' Apps folder (what Start shows;
//!      covers Store apps, whose windows all belong to ApplicationFrameHost.exe)
//!   3. a program without one: its file's description ("Visual Studio Code", "Firefox")
//!   4. the program's file name without ".exe"
//!
//! Asking the shell takes a few milliseconds the first time, so each answer is kept for the
//! rest of the session (a few dozen apps at most).

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Storage::EnhancedStorage::PKEY_FileDescription;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
};
use windows::core::{HSTRING, PWSTR};

use crate::apps::tracker::is_path_id;

thread_local! {
    /// app ID → name, as found.
    static NAMES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The name for the app `app_id` (an AppUserModelID, or a lowercased exe path), running
/// `exe_path`. Never empty.
pub fn of(app_id: &str, exe_path: &str) -> String {
    if let Some(known) = NAMES.with(|n| n.borrow().get(app_id).cloned()) {
        return known;
    }
    let found = if is_path_id(app_id) {
        file_description(exe_path)
    } else {
        apps_folder_name(app_id).or_else(|| file_description(exe_path))
    };
    let name = found
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| file_stem(exe_path, app_id));
    NAMES.with(|n| n.borrow_mut().insert(app_id.to_owned(), name.clone()));
    name
}

/// "C:\…\Code.exe" → "Code" (the app ID if there's no path).
fn file_stem(exe_path: &str, app_id: &str) -> String {
    let path = if exe_path.is_empty() {
        app_id
    } else {
        exe_path
    };
    let file = path.rsplit('\\').next().unwrap_or(path);
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"));
    stem.unwrap_or(file).to_owned()
}

/// The app's name in the shell's Apps folder (`shell:AppsFolder\<AUMID>`).
fn apps_folder_name(aumid: &str) -> Option<String> {
    unsafe {
        let path = HSTRING::from(format!(r"shell:AppsFolder\{aumid}"));
        let item: IShellItem = SHCreateItemFromParsingName(&path, None).ok()?;
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        take_string(name)
    }
}

/// The "File description" of a program file (Properties → Details).
fn file_description(exe_path: &str) -> Option<String> {
    if exe_path.is_empty() {
        return None;
    }
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(exe_path), None).ok()?;
        let text = item.GetString(&PKEY_FileDescription).ok()?;
        take_string(text)
    }
}

/// A string the shell allocated for us: copy it, then free it.
unsafe fn take_string(text: PWSTR) -> Option<String> {
    let s = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stem_drops_the_folder_and_exe() {
        assert_eq!(file_stem(r"C:\Program Files\App\Code.exe", "x"), "Code");
        assert_eq!(file_stem("", r"c:\a\b.exe"), "b");
        assert_eq!(file_stem("", "Some.App!Id"), "Some.App!Id");
    }
}
