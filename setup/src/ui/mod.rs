//! The installer's window: one screen whose middle changes — options, then a progress bar, then
//! "done" (or what went wrong). Install and uninstall share it (`Mode`).
//!
//! The work runs on a separate thread (closing a running dock can take a few seconds; the window
//! must keep answering). That thread reports back with posted messages: `WM_PROGRESS` with how
//! far it is, `WM_FINISHED` when it's over (the result waits in `RESULT`).
//!
//! Rust notes: the window's state lives in a `thread_local!` `RefCell` — owned by the UI thread,
//! borrowed for each message. Anything that makes Windows call the window procedure again
//! (closing the window) happens after the borrow ends, or `RefCell` would refuse the second
//! borrow.

mod layout;
mod paint;

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, EndPaint, GetMonitorInfoW, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR};

use crate::{brand, steps, system};
use layout::{Btn, Element};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Stage {
    /// The options, waiting for Install / Uninstall.
    Start,
    /// Working: how far (0.0–1.0).
    Busy(f32),
    /// Finished. `launched`: the dock was started (install only).
    Done { launched: bool },
    /// It went wrong: why, in words.
    Failed(String),
}

/// What the paint code reads.
pub struct Ui {
    hwnd: HWND,
    mode: Mode,
    stage: Stage,
    /// The checkboxes, in layout order (install: start with Windows, open when done;
    /// uninstall: also delete settings).
    checks: Vec<bool>,
    hover: Option<Element>,
    pressed: Option<Element>,
    focus: Option<Element>,
    /// Draw the focus ring only once the keyboard is used (as Windows does).
    keyboard: bool,
    tracking: bool,
    dpi: u32,
    install_path: String,
    painter: paint::Painter,
    target: Option<ID2D1HwndRenderTarget>,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}
/// The worker's result: `Ok(launched)` or why it failed.
static RESULT: Mutex<Option<Result<bool, String>>> = Mutex::new(None);
/// Did the job finish? (`run`'s answer, for the exit code.)
static SUCCEEDED: AtomicBool = AtomicBool::new(false);

const WM_PROGRESS: u32 = WM_APP + 1;
const WM_FINISHED: u32 = WM_APP + 2;
/// The progress bar stays up at least this long: a sub-second flash reads as a glitch.
const MIN_BUSY: Duration = Duration::from_millis(900);

/// Show the window until it's closed. `true` if installing / uninstalling finished.
pub fn run(mode: Mode) -> bool {
    match open(mode) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("setup: no window ({e})");
            return false;
        }
    }
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    SUCCEEDED.load(Ordering::SeqCst)
}

fn open(mode: Mode) -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = wide!(brand::ID, "Setup");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            // The exe's icon (build.rs puts it in as resource 1).
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(COLORREF(0x202020)),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let title = match mode {
            Mode::Install => format!("{} Setup", brand::NAME),
            Mode::Uninstall => format!("Uninstall {}", brand::NAME),
        };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            &HSTRING::from(title),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            100,
            100,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as _,
            size_of::<BOOL>() as u32,
        );
        let dpi = GetDpiForWindow(hwnd).max(96);
        place(hwnd, mode, dpi, style);
        let install_path = system::install_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let checks = match mode {
            Mode::Install => vec![true, true],
            Mode::Uninstall => vec![false],
        };
        let ui = Ui {
            hwnd,
            mode,
            stage: Stage::Start,
            checks,
            hover: None,
            pressed: None,
            focus: None,
            keyboard: false,
            tracking: false,
            dpi,
            install_path,
            painter: paint::Painter::new()?,
            target: None,
        };
        UI.with(|cell| *cell.borrow_mut() = Some(ui));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Size the window for `mode` at `dpi` and centre it on its screen's free area.
fn place(hwnd: HWND, mode: Mode, dpi: u32, style: WINDOW_STYLE) {
    let scale = dpi as f32 / 96.0;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: (layout::WIDTH * scale).round() as i32,
        bottom: (layout::height(mode) * scale).round() as i32,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE::default(), dpi);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Borrow the state for one message (`None` before the window is set up / after it's gone).
fn with<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// What a click or key asks for, carried out once the state is no longer borrowed.
enum Action {
    Nothing,
    Close,
    Start,
    OpenDock,
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let action = match msg {
        WM_PAINT => {
            with(paint_now);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1), // we paint everything
        WM_SIZE => {
            with(|ui| {
                if let Some(t) = &ui.target {
                    let size = D2D_SIZE_U {
                        width: (lparam.0 & 0xFFFF) as u32,
                        height: ((lparam.0 >> 16) & 0xFFFF) as u32,
                    };
                    unsafe {
                        let _ = t.Resize(&size);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            with(|ui| {
                ui.dpi = (wparam.0 & 0xFFFF) as u32;
                ui.target = None; // remade at the new DPI on the next paint
            });
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            with(|ui| {
                let (x, y) = ui.logical(lparam);
                let hit = layout::layout(ui.mode, &ui.stage).hit(x, y);
                if hit != ui.hover {
                    ui.hover = hit;
                    ui.redraw();
                }
                if !ui.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    ui.tracking = unsafe { TrackMouseEvent(&mut tme) }.is_ok();
                }
            });
            return LRESULT(0);
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            with(|ui| {
                ui.tracking = false;
                if ui.hover.take().is_some() {
                    ui.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            with(|ui| {
                let (x, y) = ui.logical(lparam);
                ui.pressed = layout::layout(ui.mode, &ui.stage).hit(x, y);
                ui.keyboard = false;
                if ui.pressed.is_some() {
                    unsafe { SetCapture(hwnd) };
                }
                ui.redraw();
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            with(|ui| {
                let (x, y) = ui.logical(lparam);
                let pressed = ui.pressed.take();
                let hit = layout::layout(ui.mode, &ui.stage).hit(x, y);
                ui.redraw();
                match pressed {
                    Some(p) if Some(p) == hit => ui.activate(p),
                    _ => Action::Nothing,
                }
            })
            .unwrap_or(Action::Nothing)
        }
        WM_KEYDOWN => with(|ui| ui.key(wparam.0 as u16)).unwrap_or(Action::Nothing),
        WM_PROGRESS => {
            with(|ui| {
                if let Stage::Busy(_) = ui.stage {
                    ui.stage = Stage::Busy(wparam.0 as f32 / 1000.0);
                    ui.redraw();
                }
            });
            return LRESULT(0);
        }
        WM_FINISHED => {
            let result = RESULT.lock().ok().and_then(|mut r| r.take());
            with(|ui| {
                ui.stage = match result {
                    Some(Ok(launched)) => {
                        SUCCEEDED.store(true, Ordering::SeqCst);
                        Stage::Done { launched }
                    }
                    Some(Err(why)) => Stage::Failed(why),
                    None => Stage::Failed("something went wrong".into()),
                };
                ui.hover = None;
                ui.focus = None;
                ui.redraw();
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            // Not while working: half an install is worse than either.
            let busy = with(|ui| matches!(ui.stage, Stage::Busy(_))).unwrap_or(false);
            if !busy {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            // Let go of the drawing (the graphics device) now, while the window goes, rather
            // than in the process's exit. Dropped after the borrow ends.
            let state = UI.with(|cell| cell.borrow_mut().take());
            drop(state);
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };
    match action {
        Action::Nothing => {}
        Action::Close => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        Action::Start => start(hwnd),
        Action::OpenDock => {
            if let Ok(dir) = system::install_dir() {
                let _ = system::launch(&dir.join(format!("{}.exe", brand::EXE)));
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
    LRESULT(0)
}

fn paint_now(ui: &mut Ui) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(ui.hwnd, &mut ps);
        if ui.target.is_none() {
            let mut r = RECT::default();
            let _ = GetClientRect(ui.hwnd, &mut r);
            ui.target = ui
                .painter
                .target(ui.hwnd, r.right as u32, r.bottom as u32, ui.dpi)
                .ok();
        }
        if let Some(target) = ui.target.clone()
            && ui.painter.paint(&target, ui).is_err()
        {
            // The graphics device went away (driver update, sleep): make a new one next time.
            ui.target = None;
        }
        let _ = EndPaint(ui.hwnd, &ps);
    }
}

impl Ui {
    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// The mouse position in a message, in logical pixels.
    fn logical(&self, lparam: LPARAM) -> (f32, f32) {
        let x = (lparam.0 & 0xFFFF) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        let scale = self.dpi as f32 / 96.0;
        (x / scale, y / scale)
    }

    fn activate(&mut self, element: Element) -> Action {
        match element {
            Element::Check(i) => {
                if let Some(c) = self.checks.get_mut(i) {
                    *c = !*c;
                }
                self.redraw();
                Action::Nothing
            }
            Element::Button(Btn::Cancel | Btn::Close) => Action::Close,
            Element::Button(Btn::Install | Btn::Uninstall) => {
                self.stage = Stage::Busy(0.0);
                self.hover = None;
                self.focus = None;
                self.redraw();
                Action::Start
            }
            Element::Button(Btn::Open) => Action::OpenDock,
        }
    }

    fn key(&mut self, vk: u16) -> Action {
        let layout = layout::layout(self.mode, &self.stage);
        match vk {
            v if v == VK_TAB.0 => {
                let order = layout.focus_order();
                if !order.is_empty() {
                    let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let now = self.focus.and_then(|f| order.iter().position(|&e| e == f));
                    let next = match (now, back) {
                        (None, false) => 0,
                        (None, true) => order.len() - 1,
                        (Some(i), false) => (i + 1) % order.len(),
                        (Some(i), true) => (i + order.len() - 1) % order.len(),
                    };
                    self.focus = Some(order[next]);
                    self.keyboard = true;
                    self.redraw();
                }
                Action::Nothing
            }
            v if v == VK_SPACE.0 => match self.focus {
                Some(f) if layout.focus_order().contains(&f) => self.activate(f),
                _ => Action::Nothing,
            },
            v if v == VK_RETURN.0 => {
                let target = match self.focus {
                    Some(f @ Element::Button(_)) if layout.focus_order().contains(&f) => Some(f),
                    _ => layout.primary().map(Element::Button),
                };
                target.map_or(Action::Nothing, |t| self.activate(t))
            }
            v if v == VK_ESCAPE.0 => Action::Close, // ignored while busy (WM_CLOSE)
            _ => Action::Nothing,
        }
    }
}

/// Run the install / uninstall on a worker thread.
fn start(hwnd: HWND) {
    let Some((mode, checks)) = with(|ui| (ui.mode, ui.checks.clone())) else {
        return;
    };
    // A window handle is a pointer, which Rust won't send to another thread as is: send the
    // number and make it a handle again there.
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        let hwnd = HWND(h as *mut _);
        let began = Instant::now();
        let progress = |done: f32| unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_PROGRESS,
                WPARAM((done.clamp(0.0, 1.0) * 1000.0) as usize),
                LPARAM(0),
            );
        };
        let result = match mode {
            Mode::Install => {
                let options = steps::InstallOptions {
                    start_with_windows: checks[0],
                    open_when_done: checks[1],
                };
                steps::install(&options, &progress)
            }
            Mode::Uninstall => steps::uninstall(checks[0], &progress).map(|()| false),
        };
        if let Some(rest) = MIN_BUSY.checked_sub(began.elapsed()) {
            std::thread::sleep(rest);
        }
        if let Ok(mut slot) = RESULT.lock() {
            *slot = Some(result);
        }
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_FINISHED, WPARAM(0), LPARAM(0));
        }
    });
}
