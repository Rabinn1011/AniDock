//! Doing things to other apps' windows: focus, restore, minimize.
//!
//! Windows limits who may change the foreground window (so apps can't steal focus). A process
//! may do it when it received the last input event — which we just did: the click on our
//! icon. That's why these are only called straight from a click.
//!
//! `ShowWindowAsync` instead of `ShowWindow`: the plain version waits for the other app to
//! respond, so a frozen app would freeze the dock. The async one just posts the request.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GW_HWNDNEXT, GetForegroundWindow, GetShellWindow,
    GetTopWindow, GetWindow, GetWindowThreadProcessId, IsIconic, PostMessageW,
    RegisterWindowMessageW, SC_CLOSE, SW_RESTORE, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindowAsync, SwitchToThisWindow, WM_SYSCOMMAND,
};
use windows::core::{HSTRING, PCWSTR};

use crate::apps::tracker::is_app_window;

/// Something a click asks us to do. The dock decides *what* while it looks at its state;
/// `perform` does it afterwards. Keeping the two apart matters: some of these calls (launching)
/// run a message loop inside, which can deliver new messages to the dock mid-call — so they
/// must never run while the dock's state is borrowed.
#[derive(Debug)]
pub enum Action {
    Activate(HWND),
    Minimize(HWND),
    Launch { target: String, args: String },
    /// Open the volume mixer (A.1) next to the widget clicked — the caller knows where that is,
    /// so it opens it itself (app::open_mixer); `perform` does nothing with it.
    Mixer,
}

pub fn perform(action: Action) {
    match action {
        Action::Activate(hwnd) => activate(hwnd),
        Action::Minimize(hwnd) => minimize(hwnd),
        Action::Launch { target, args } => launch(&target, &args),
        Action::Mixer => {}
    }
}

/// Bring `hwnd` to the front, restoring it first if it's minimized.
pub fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() && !ShowWindowAsync(hwnd, SW_RESTORE).as_bool() {
            // Refused: the window belongs to an app running as administrator (Task Manager,
            // an admin Terminal) and Windows won't let a normal app post it messages (UIPI).
            // Bringing it forward anyway left it minimized *and* focused: the dock showed it
            // active, nothing on screen (found 2026-11-30). SwitchToThisWindow is done by
            // Windows itself (what window switchers use): restores + activates, and gets through.
            SwitchToThisWindow(hwnd, true);
            return;
        }
        if !SetForegroundWindow(hwnd).as_bool() {
            eprintln!(
                "{} SetForegroundWindow refused for {:?}",
                crate::app::log_time(),
                hwnd.0
            );
        }
    }
}

/// Minimize `hwnd` (with the normal minimize animation).
///
/// Who gets focus next: left to itself, Windows activates "the next window" — and when no
/// other app window is open, that's the taskbar. An auto-hidden taskbar that gets activated
/// slides up over the dock (found in the 1.9 tests: the next click hit its Search button).
/// So when minimizing the focused window we pick the successor ourselves — the next app
/// window down the stack, else the desktop — and minimize without changing activation.
pub fn minimize(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() == hwnd {
            let next = next_app_window(hwnd).unwrap_or_else(|| GetShellWindow());
            let _ = SetForegroundWindow(next);
        }
        let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
    }
}

/// Ask `hwnd` to close, exactly like its title bar's X button would (WM_SYSCOMMAND +
/// SC_CLOSE): the app can still ask "save changes?" or refuse. Posted, so a frozen app can't
/// freeze us. (Windows of apps running as administrator ignore us — Windows won't let a
/// normal app send them messages.)
pub fn close(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        );
    }
}

/// The first app window below `hwnd` in the z-order (front-to-back stacking) that isn't
/// minimized.
fn next_app_window(hwnd: HWND) -> Option<HWND> {
    let mut h = hwnd;
    loop {
        // GW_HWNDNEXT = the window just below in the z-order; Err once we reach the bottom.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok()?;
        if is_app_window(h) && !unsafe { IsIconic(h) }.as_bool() {
            return Some(h);
        }
    }
}

/// Press `keys` together and release them, like a person would: e.g. `[VK_LWIN]` opens or
/// closes Start, `[VK_LWIN, VK_D]` shows the desktop (3.1). Windows has no official API to
/// open Start; the Windows key *is* the interface, and it also closes Start again (toggle).
pub fn press_keys(keys: &[VIRTUAL_KEY]) {
    let key = |vk: VIRTUAL_KEY, up: bool| {
        let mut flags = if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        // The Windows keys are "extended" keys (like the arrow keys).
        if vk == VK_LWIN || vk == VK_RWIN {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    };
    // All down in order, then up in reverse: Win↓ D↓ D↑ Win↑.
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&k| key(k, false))
        .chain(keys.iter().rev().map(|&k| key(k, true)))
        .collect();
    unsafe {
        // While an app running as administrator has the focus (Task Manager, an admin
        // Terminal), Windows silently drops input a normal app types for you (UIPI) — none of
        // the island's buttons, Start or Win+X opened (found 2026-11-30). Posting them a
        // message of our own is refused for exactly those windows, so it tells us (not WM_NULL:
        // Windows lets a few harmless messages through, that one included — tried first). Then
        // hand the focus to the desktop (the shell, a normal app — like clicking the real
        // taskbar takes it). Apps ignore a registered message they don't know.
        let fg = GetForegroundWindow();
        let probe = RegisterWindowMessageW(wide!(crate::brand::ID, ".InputProbe"));
        if !fg.is_invalid() && PostMessageW(Some(fg), probe, WPARAM(0), LPARAM(0)).is_err() {
            let _ = SetForegroundWindow(GetShellWindow());
        }
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Give the keyboard focus to the frontmost app window that isn't minimized or in `except`
/// (windows about to close), else to the desktop. The dock must never keep the focus: it
/// takes no typing, so your keystrokes would go nowhere (found in 2.6: closing the focused
/// app from the menu left the dock focused).
pub fn hand_focus_away(except: &[HWND]) {
    unsafe {
        let mut next = GetTopWindow(None).ok();
        while let Some(h) = next {
            if is_app_window(h) && !IsIconic(h).as_bool() && !except.contains(&h) {
                break;
            }
            next = GetWindow(h, GW_HWNDNEXT).ok();
        }
        let target = next.unwrap_or_else(|| GetShellWindow());
        if !SetForegroundWindow(target).as_bool() {
            // Refused: Windows only lets the app that got the last input move the focus
            // (found in 3.4 — the user's Esc went to Explorer, not us). Briefly sharing input
            // state with the thread that has the focus lifts that, the usual workaround.
            let fg = GetForegroundWindow();
            let fg_thread = GetWindowThreadProcessId(fg, None);
            let me = GetCurrentThreadId();
            if fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, true).as_bool()
            {
                let _ = SetForegroundWindow(target);
                let _ = AttachThreadInput(me, fg_thread, false);
            }
        }
    }
}

/// Start a program, shortcut, or `shell:AppsFolder\<AppUserModelID>` — whatever Explorer's
/// "open" would do with it.
///
/// On a separate thread: ShellExecute takes 0.2 s or more (resolving the shortcut, starting the
/// process) and doesn't return until then. On the UI thread that froze the dock — the launch
/// bounce only started once the app was already booting (found in 2.4). A thread also keeps
/// ShellExecute's internal message loop from re-entering our window procedure (the 1.8 bug).
pub fn launch(target: &str, args: &str) {
    launch_in(target, args, "");
}

/// `launch`, starting in folder `dir` (empty = wherever the target decides). Jump-list
/// entries carry one (3.9).
pub fn launch_in(target: &str, args: &str, dir: &str) {
    // We just got the click, so we may hand focus on: let the new app's window come to the
    // front instead of opening behind the current one. (Must happen here, on the thread
    // that received the click.)
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    // The thread needs its own copies: `move` hands these Strings over to it.
    let (target, args, dir) = (target.to_owned(), args.to_owned(), dir.to_owned());
    let spawned = std::thread::Builder::new()
        .name("launch".into())
        .spawn(move || unsafe {
            // The shell uses COM, which every thread must set up for itself.
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let args = (!args.is_empty()).then(|| HSTRING::from(args.as_str()));
            let dir = (!dir.is_empty()).then(|| HSTRING::from(dir.as_str()));
            // No verb (null) = the target's default action, which for programs and shortcuts
            // is "open" anyway. Naming "open" explicitly made Windows take ~0.8 s longer
            // before it even started the app (measured with Firefox: ~1 s vs ~0.2 s), which
            // made launching from the dock a second slower than from the taskbar.
            let result = ShellExecuteW(
                None,
                PCWSTR::null(),
                &HSTRING::from(target.as_str()),
                args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
                dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                SW_SHOWNORMAL,
            );
            // ShellExecute's odd convention: values above 32 mean success. A failed launch:
            // the icon stops bouncing, with a sweat drop (6.7).
            if result.0 as usize <= 32 {
                eprintln!("launch failed ({}) for {target}", result.0 as usize);
                crate::app::launch_failed();
            }
            if com.is_ok() {
                CoUninitialize();
            }
        });
    if let Err(e) = spawned {
        eprintln!("couldn't start a launch thread: {e}");
    }
}
