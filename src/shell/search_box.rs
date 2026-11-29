//! What's typed into Windows' Search box, so the dock's Search pill can show it (6.2, user:
//! a friend clicked our pill, typed, and looked at *our* pill for the letters).
//!
//! Our pill opens Windows' own Search (the keys Win+S / Win); the typing goes into its box,
//! which sits at the top of the Search panel, away from the dock. UI Automation (Windows'
//! accessibility API, already used for the tray in tray.rs) reads that box's text: in Search
//! (SearchHost.exe) the focused element is a `RichEditBox` with AutomationId `SearchTextBox`,
//! and its Value is the text, updated per keystroke (spike 2026-11-29, build 26300).
//!
//! **Privacy:** only that one element is ever read — the focused element of the Search window
//! while it's in front, and only if it *is* the search box. No keyboard watching (a keystroke
//! hook would be fragile and look like a keylogger to antivirus software).
//!
//! **Cost:** a thread exists only while Search is open. It asks for the box's value every
//! `POLL` (one call into SearchHost) and posts a message to the dock when it changed; it ends
//! by itself once Search is no longer in front. Nothing at all runs while Search is closed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationValuePattern, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW,
};

use crate::apps::tracker;

/// How often the box is read while Search is open: under a keystroke's time apart, so the
/// pill keeps up with typing.
const POLL: Duration = Duration::from_millis(80);
/// Search must be out of front this many polls in a row before the thread ends (focus can
/// flicker while Search opens).
const GONE_AFTER: u32 = 3;
/// The search box's AutomationId in SearchHost.
const BOX_ID: &str = "SearchTextBox";

/// A watcher thread is running.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// The box's text as last read ("" = empty, or Search closed).
static TEXT: Mutex<String> = Mutex::new(String::new());

/// The text to show in the pill.
pub fn text() -> String {
    TEXT.lock().map(|t| t.clone()).unwrap_or_default()
}

/// Search is open: start watching its box (if not already). `notify` (a window handle as a
/// number) gets `msg` whenever the text changes.
pub fn watch(notify: isize, msg: u32) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("search box".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Ok(uia) =
                    CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    follow(&uia, notify, msg);
                }
                if com.is_ok() {
                    CoUninitialize();
                }
            }
            set_text(String::new(), notify, msg);
            RUNNING.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Search closed (the dock noticed first): the thread ends at its next poll.
pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
}

/// The watcher's loop: read the box every `POLL` until Search leaves the front.
fn follow(uia: &IUIAutomation, notify: isize, msg: u32) {
    // The box, once found, and SearchHost's process id (to tell cheaply that it's in front).
    let mut found: Option<(IUIAutomationValuePattern, u32)> = None;
    let mut away = 0;
    // Debug builds: what the reads cost (logged when the thread ends).
    let (mut polls, mut busy) = (0u32, Duration::ZERO);
    while RUNNING.load(Ordering::SeqCst) {
        let started = std::time::Instant::now();
        let front = unsafe { GetForegroundWindow() };
        let in_front = match &found {
            Some((_, pid)) => process_of(front) == *pid,
            None => tracker::is_start_menu(front),
        };
        away = if in_front { 0 } else { away + 1 };
        if away >= GONE_AFTER {
            break;
        }
        if in_front {
            if found.is_none() {
                found = search_box(uia, process_of(front));
            }
            let value = found
                .as_ref()
                .and_then(|(pattern, _)| unsafe { pattern.CurrentValue() }.ok());
            match value {
                Some(value) => set_text(value.to_string(), notify, msg),
                // Gone (Search rebuilt its box): look for it again next time.
                None => found = None,
            }
        }
        polls += 1;
        busy += started.elapsed();
        std::thread::sleep(POLL);
    }
    if cfg!(debug_assertions) {
        eprintln!(
            "search box: {polls} reads, {} µs each on average, box found: {}",
            busy.as_micros() / polls.max(1) as u128,
            found.is_some()
        );
    }
}

/// The search box, if it's the focused element and belongs to process `pid` (Search's).
fn search_box(uia: &IUIAutomation, pid: u32) -> Option<(IUIAutomationValuePattern, u32)> {
    unsafe {
        let focused = uia.GetFocusedElement().ok()?;
        if focused.CurrentProcessId().ok()? as u32 != pid
            || focused.CurrentAutomationId().ok()? != BOX_ID
        {
            return None;
        }
        let pattern = focused
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()?;
        Some((pattern, pid))
    }
}

fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Store the text and tell the dock — only when it changed.
fn set_text(text: String, notify: isize, msg: u32) {
    let Ok(mut current) = TEXT.lock() else {
        return;
    };
    if *current == text {
        return;
    }
    *current = text;
    drop(current); // unlock before posting
    unsafe {
        let _ = PostMessageW(Some(HWND(notify as *mut _)), msg, WPARAM(0), LPARAM(0));
    }
}
