//! Right-click menus (2.6): Windows' own popup menus.
//!
//! Native on purpose: next to no code or memory, keyboard navigation and screen-reader
//! support for free, rounded corners on Windows 11. A themed, custom-drawn menu can replace
//! it later (Phase 6/7) without changing what the menus contain.
//!
//! Dark mode: classic Win32 menus are always light unless the app opts in through an
//! *undocumented* uxtheme.dll function (`SetPreferredAppMode`, exported only by number). It's
//! been stable since Windows 10 1903 and widely used (Notepad++, Firefox, ...). If it ever
//! disappears, `GetProcAddress` finds nothing and menus are simply light — nothing breaks.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCSTR, PCWSTR, Result, w};

use crate::apps::icons::Pixels;

/// A popup menu being built. Freed (with its submenus and item icons) when dropped.
pub struct Menu(HMENU, Vec<HBITMAP>);

impl Menu {
    pub fn new() -> Result<Self> {
        Ok(Self(unsafe { CreatePopupMenu()? }, Vec::new()))
    }

    /// A clickable item with a small icon in front (jump lists, 3.9). The icon should be the
    /// menu's small-icon size (`icon_size`); no icon = plain item.
    pub fn icon_item(&mut self, id: u32, text: &str, icon: Option<&Pixels>) {
        // `&` in menu text marks a keyboard shortcut letter; a title's own `&` must be `&&`.
        self.item(id, &text.replace('&', "&&"));
        let Some(bitmap) = icon.and_then(bitmap) else {
            return;
        };
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bitmap,
            ..Default::default()
        };
        unsafe {
            let _ = SetMenuItemInfoW(self.0, id, false, &info);
        }
        // Menus don't own item bitmaps: we free them with the menu.
        self.1.push(bitmap);
    }

    /// A greyed, unclickable line: a section heading ("Recent", "Tasks").
    pub fn heading(&self, text: &str) {
        unsafe {
            let _ = AppendMenuW(
                self.0,
                MF_STRING | MF_GRAYED,
                0,
                &HSTRING::from(text.replace('&', "&&")),
            );
        }
    }

    /// A clickable item; `id` is what `show` returns when it's picked (must not be 0).
    pub fn item(&self, id: u32, text: &str) {
        unsafe {
            let _ = AppendMenuW(self.0, MF_STRING, id as usize, &HSTRING::from(text));
        }
    }

    /// An item that's greyed out (shown, but can't be picked) unless `enabled` — e.g. "Move
    /// left" on the first section.
    pub fn item_if(&self, id: u32, text: &str, enabled: bool) {
        let flags = if enabled {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };
        unsafe {
            let _ = AppendMenuW(self.0, flags, id as usize, &HSTRING::from(text));
        }
    }

    /// An item with a checkmark when `checked` (an on/off setting).
    pub fn check_item(&self, id: u32, text: &str, checked: bool) {
        let flags = if checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        unsafe {
            let _ = AppendMenuW(self.0, flags, id as usize, &HSTRING::from(text));
        }
    }

    pub fn separator(&self) {
        unsafe {
            let _ = AppendMenuW(self.0, MF_SEPARATOR, 0, None);
        }
    }

    /// A "Text ›" entry that opens `sub`. The parent takes ownership: Windows destroys
    /// submenus together with their parent menu.
    pub fn submenu(&mut self, text: &str, mut sub: Menu) {
        unsafe {
            let _ = AppendMenuW(self.0, MF_POPUP, sub.0.0 as usize, &HSTRING::from(text));
        }
        self.1.append(&mut sub.1); // its icons are ours to free now
        std::mem::forget(sub); // don't let `Drop` free it a second time
    }

    /// Show the menu with its bottom edge centred on `at` (screen px) — it opens upwards from
    /// the dock. Waits until the user picks something or dismisses it; returns the picked
    /// item's id, or `None`.
    ///
    /// While it's open, Windows runs its own message loop: our window procedure keeps getting
    /// messages, so never call this while borrowing the dock.
    pub fn show(&self, hwnd: HWND, at: POINT) -> Option<u32> {
        self.track(hwnd, at, TPM_BOTTOMALIGN | TPM_CENTERALIGN, None)
    }

    /// Show the menu opening *downwards* from `at` (its top-left corner there, as most
    /// right-click menus), never over `keep_clear` (screen px) — the top bar's strip. Opened
    /// with `show` from the bar, it had no room above the click, so Windows pushed it up to
    /// the screen's top edge, where the bar (topmost too) covered its first row (user, after
    /// 8.4). Same waiting and result as `show`.
    pub fn show_below(&self, hwnd: HWND, at: POINT, keep_clear: RECT) -> Option<u32> {
        // TPM_VERTICAL: if it must move to fit, it moves up or down, staying off `keep_clear`.
        let avoid = TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: keep_clear,
        };
        let flags = TPM_TOPALIGN | TPM_LEFTALIGN | TPM_VERTICAL;
        self.track(hwnd, at, flags, Some(&avoid))
    }

    fn track(
        &self,
        hwnd: HWND,
        at: POINT,
        place: TRACK_POPUP_MENU_FLAGS,
        avoid: Option<&TPMPARAMS>,
    ) -> Option<u32> {
        unsafe {
            // A menu only closes when you click elsewhere if its owner is the foreground
            // window (documented quirk). We got the right-click, so we're allowed to take it.
            let _ = SetForegroundWindow(hwnd);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | place;
            let avoid = avoid.map(|a| a as *const TPMPARAMS);
            let picked = TrackPopupMenuEx(self.0, flags.0, at.x, at.y, hwnd, avoid);
            // The other half of the quirk: make the window process one more message, or the
            // next menu may open and close at once.
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            // With TPM_RETURNCMD the "BOOL" result is the id (0 = nothing picked).
            (picked.0 > 0).then_some(picked.0 as u32)
        }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
            for bitmap in self.1.drain(..) {
                let _ = DeleteObject(bitmap.into());
            }
        }
    }
}

/// Small-icon size for menus at `dpi` (16 px at 100 %).
pub fn icon_size(dpi: u32) -> i32 {
    unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }
}

/// Icon pixels (premultiplied BGRA, what icons.rs makes) as a 32-bit bitmap a menu can draw
/// with its transparency.
fn bitmap(px: &Pixels) -> Option<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: px.width as i32,
            biHeight: -(px.height as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        std::ptr::copy_nonoverlapping(px.bgra.as_ptr(), bits as *mut u8, px.bgra.len());
        Some(bitmap)
    }
}

/// Make menus dark when Windows' app mode is dark (Settings → Personalization → Colors).
/// Call at startup and when settings change.
pub fn follow_dark_mode() {
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        // Exported by number only: a number below 65536 in place of a name pointer.
        let by_number = |n: usize| GetProcAddress(uxtheme, PCSTR(n as *const u8));
        // 135 = SetPreferredAppMode(mode): 2 = force dark, 0 = default (light).
        if let Some(set) = by_number(135) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(if apps_use_dark_mode() { 2 } else { 0 });
        }
        // 136 = FlushMenuThemes: apply it to menus right away.
        if let Some(flush) = by_number(136) {
            let flush: extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

/// The "Choose your app mode" setting: dark?
fn apps_use_dark_mode() -> bool {
    personalize_is_dark(w!("AppsUseLightTheme"))
}

/// The "Choose your Windows mode" setting: dark? That's what the taskbar and its flyouts
/// (where our tray icon shows) follow — separate from the app mode above.
pub fn system_uses_dark_mode() -> bool {
    personalize_is_dark(w!("SystemUsesLightTheme"))
}

/// Read one of the Personalize "...UseLightTheme" switches (missing = light, Windows' default).
fn personalize_is_dark(name: PCWSTR) -> bool {
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as *mut _),
            Some(&mut size),
        );
    }
    light == 0
}
