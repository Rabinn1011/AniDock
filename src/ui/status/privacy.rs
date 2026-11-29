//! Privacy indicators (user request after 6.5, like Windows' own taskbar): while an app records
//! from a microphone or streams from a camera, a green icon for it sits in the island, between
//! the `^` and the Wi-Fi.
//!
//! Where it comes from (both event-driven, no polling):
//!  - Microphone: Windows' audio system. Every app recording has an audio session on a capture
//!    device; the session says when it starts and stops capturing (`OnStateChanged`), and the
//!    session manager says when a new one appears. Active session = recording now.
//!  - Camera: Media Foundation's sensor activity monitor, which Windows offers for exactly this
//!    ("which processes are streaming from which camera"); it reports each change.
//!
//! (Tried first: the registry's capability "consent store", which Windows' own indicator used
//! to keep. On the user's Windows 11 26H2 it stopped being written in October 2026 — the data
//! moved into a database only Windows can read — so it never showed anything. Location had no
//! other public source, so it has no icon.)
//!
//! All of it lives on one small thread of its own (`Watch`): the audio session notifications
//! only arrive on a multithreaded COM apartment, which the UI thread isn't. The thread sleeps
//! on an event; Windows' callbacks wake it, it re-checks the sessions (a handful, microseconds),
//! publishes the result and posts the island's usual QUICK_MSG (quick.rs).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSensorActivitiesReport, IMFSensorActivitiesReportCallback,
    IMFSensorActivitiesReportCallback_Impl, IMFSensorActivityMonitor, MF_VERSION,
    MFCreateSensorActivityMonitor, MFSTARTUP_LITE, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, INFINITE, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects,
};
use windows::core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// What an app can be using.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sensor {
    Mic,
    Camera,
}

impl Sensor {
    /// In the island's order, left to right.
    pub const ALL: [Sensor; 2] = [Sensor::Mic, Sensor::Camera];

    pub fn name(self) -> &'static str {
        match self {
            Sensor::Mic => "Microphone",
            Sensor::Camera => "Camera",
        }
    }

    /// Its privacy page in Settings (a click on the icon opens it).
    pub fn settings(self) -> &'static str {
        match self {
            Sensor::Mic => "ms-settings:privacy-microphone",
            Sensor::Camera => "ms-settings:privacy-webcam",
        }
    }
}

/// Which sensors are in use right now, in `Sensor::ALL` order.
pub type InUse = [bool; 2];

/// What the watch thread found: the processes using each sensor (in `Sensor::ALL` order), and
/// whether that changed since the UI thread last looked.
struct Found {
    users: [Vec<u32>; 2],
    changed: bool,
}

static FOUND: Mutex<Found> = Mutex::new(Found {
    users: [Vec::new(), Vec::new()],
    changed: true,
});

/// The watch thread's wake-up event (a raw handle: Windows' callbacks set it from any thread).
static WAKE: AtomicIsize = AtomicIsize::new(0);

fn wake() {
    let event = WAKE.load(Ordering::SeqCst);
    if event != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(event as *mut _));
        }
    }
}

/// Record what's using `sensor` now; tell the UI thread if that changed.
fn publish(sensor: Sensor, mut pids: Vec<u32>) {
    pids.sort_unstable();
    pids.dedup();
    let i = sensor as usize;
    let changed = {
        let Ok(mut found) = FOUND.lock() else { return };
        if found.users[i] == pids {
            false
        } else {
            found.users[i] = pids;
            found.changed = true;
            true
        }
    };
    if changed {
        super::quick::post_change();
    }
}

/// The apps using `sensor` right now, by name ("Discord", "WindowsCamera"), for its hover
/// label.
pub fn apps_using(sensor: Sensor) -> Vec<String> {
    let pids = FOUND
        .lock()
        .map(|f| f.users[sensor as usize].clone())
        .unwrap_or_default();
    let mut names: Vec<String> = pids.into_iter().filter_map(process_name).collect();
    names.sort();
    names.dedup();
    names
}

/// The label over a sensor's icon: "Microphone: Discord, Firefox".
pub fn label(sensor: Sensor) -> String {
    let apps = apps_using(sensor);
    if apps.is_empty() {
        return format!("{} in use", sensor.name());
    }
    format!("{}: {}", sensor.name(), apps.join(", "))
}

/// A process's exe name without ".exe" ("Discord").
fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 512];
        let mut len = path.len() as u32;
        let named = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        named.ok()?;
        Some(exe_stem(&String::from_utf16_lossy(&path[..len as usize])))
    }
}

/// `C:\...\Discord.exe` → "Discord".
pub(super) fn exe_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match file.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem.to_owned(),
        _ => file.to_owned(),
    }
}

/// The watch thread. Dropping it stops the thread (on exit).
pub struct Watch {
    stop: HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    pub fn start() -> Option<Self> {
        let stop = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let wake_event = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        WAKE.store(wake_event.0 as isize, Ordering::SeqCst);
        // (Raw numbers across the thread boundary: handles aren't `Send` types in Rust.)
        let (stop_raw, wake_raw) = (stop.0 as isize, wake_event.0 as isize);
        let thread = std::thread::Builder::new()
            .name("privacy".into())
            .spawn(move || run(HANDLE(stop_raw as *mut _), HANDLE(wake_raw as *mut _)))
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// What's in use now, if it changed since the last call (`None`: no change).
    pub fn read_if_changed(&self) -> Option<InUse> {
        let mut found = FOUND.lock().ok()?;
        if !found.changed {
            return None;
        }
        found.changed = false;
        Some([!found.users[0].is_empty(), !found.users[1].is_empty()])
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop);
        }
    }
}

/// The watch thread: set everything up, then sleep until Windows (or `Drop`) wakes it.
fn run(stop: HANDLE, wake_event: HANDLE) {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let mut mics = Mics::start().ok();
        let camera = Camera::start();
        if let Some(mics) = &mut mics {
            mics.check();
        }
        loop {
            let woke = WaitForMultipleObjects(&[stop, wake_event], false, INFINITE);
            if woke.0 != WAIT_OBJECT_0.0 + 1 {
                break; // stop (or the wait failed)
            }
            if let Some(mics) = &mut mics {
                mics.check();
            }
        }
        WAKE.store(0, Ordering::SeqCst);
        drop(mics);
        drop(camera);
        let _ = CloseHandle(wake_event);
        CoUninitialize();
    }
}

// ---- Microphone: capture sessions ----

/// Every microphone's session manager, and the sessions we listen to.
struct Mics {
    devices: IMMDeviceEnumerator,
    device_client: IMMNotificationClient,
    /// Per capture device: its session manager and our "new session" listener.
    managers: Vec<(IAudioSessionManager2, IAudioSessionNotification)>,
    /// Sessions we listen to (state changes), re-made on every check.
    sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)>,
}

/// A microphone was plugged in or out (set from Windows' device callback, any thread): set the
/// session managers up again.
static MIC_DEVICES_CHANGED: AtomicBool = AtomicBool::new(false);

impl Mics {
    fn start() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device_client: IMMNotificationClient = MicDevices.into();
            devices.RegisterEndpointNotificationCallback(&device_client)?;
            let mut mics = Self {
                devices,
                device_client,
                managers: Vec::new(),
                sessions: Vec::new(),
            };
            mics.watch_devices();
            Ok(mics)
        }
    }

    /// (Re)attach to every active microphone's session manager.
    fn watch_devices(&mut self) {
        self.stop_managers();
        unsafe {
            let Ok(list) = self
                .devices
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            else {
                return;
            };
            let count = list.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(device) = list.Item(i) else { continue };
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                // (Windows only reports new sessions to a manager whose session list was
                // asked for once: `check` does that right after.)
                let listener: IAudioSessionNotification = NewSession.into();
                if manager.RegisterSessionNotification(&listener).is_ok() {
                    self.managers.push((manager, listener));
                }
            }
        }
    }

    fn stop_managers(&mut self) {
        self.stop_sessions();
        for (manager, listener) in self.managers.drain(..) {
            unsafe {
                let _ = manager.UnregisterSessionNotification(&listener);
            }
        }
    }

    fn stop_sessions(&mut self) {
        for (session, listener) in self.sessions.drain(..) {
            unsafe {
                let _ = session.UnregisterAudioSessionNotification(&listener);
            }
        }
    }

    /// Look at every session now: which processes are recording. Listens to each one's state
    /// changes (from scratch each time: a handful of sessions, only when something changed).
    fn check(&mut self) {
        if MIC_DEVICES_CHANGED.swap(false, Ordering::SeqCst) {
            self.watch_devices();
        }
        self.stop_sessions();
        let own = unsafe { GetCurrentProcessId() };
        let mut recording = Vec::new();
        for (manager, _) in &self.managers {
            unsafe {
                let Ok(list) = manager.GetSessionEnumerator() else {
                    continue;
                };
                let count = list.GetCount().unwrap_or(0);
                for i in 0..count {
                    let Ok(session) = list.GetSession(i) else {
                        continue;
                    };
                    let listener: IAudioSessionEvents = SessionState.into();
                    if session.RegisterAudioSessionNotification(&listener).is_ok() {
                        self.sessions.push((session.clone(), listener));
                    }
                    let active = session
                        .GetState()
                        .is_ok_and(|s| s == AudioSessionStateActive);
                    let pid = session
                        .cast::<IAudioSessionControl2>()
                        .and_then(|s| s.GetProcessId())
                        .unwrap_or(0);
                    if active && pid != 0 && pid != own {
                        recording.push(pid);
                    }
                }
            }
        }
        publish(Sensor::Mic, recording);
    }
}

impl Drop for Mics {
    fn drop(&mut self) {
        self.stop_managers();
        unsafe {
            let _ = self
                .devices
                .UnregisterEndpointNotificationCallback(&self.device_client);
        }
    }
}

/// A new audio session on a microphone (an app opened it): look again.
#[implement(IAudioSessionNotification)]
struct NewSession;

impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _session: Ref<IAudioSessionControl>) -> Result<()> {
        wake();
        Ok(())
    }
}

/// A session started or stopped recording (or went away): look again.
#[implement(IAudioSessionEvents)]
struct SessionState;

impl IAudioSessionEvents_Impl for SessionState_Impl {
    fn OnDisplayNameChanged(&self, _name: &PCWSTR, _context: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _path: &PCWSTR, _context: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(
        &self,
        _volume: f32,
        _mute: BOOL,
        _context: *const GUID,
    ) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _count: u32,
        _volumes: *const f32,
        _changed: u32,
        _context: *const GUID,
    ) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _grouping: *const GUID, _context: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _state: AudioSessionState) -> Result<()> {
        wake();
        Ok(())
    }
    fn OnSessionDisconnected(&self, _reason: AudioSessionDisconnectReason) -> Result<()> {
        wake();
        Ok(())
    }
}

/// Microphones plugged in or out.
#[implement(IMMNotificationClient)]
struct MicDevices;

impl MicDevices_Impl {
    fn changed(&self) -> Result<()> {
        MIC_DEVICES_CHANGED.store(true, Ordering::SeqCst);
        wake();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for MicDevices_Impl {
    fn OnDefaultDeviceChanged(&self, _flow: EDataFlow, _role: ERole, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        self.changed()
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        self.changed()
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        self.changed()
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &windows::Win32::Foundation::PROPERTYKEY,
    ) -> Result<()> {
        Ok(())
    }
}

// ---- Camera: Media Foundation's sensor activity monitor ----

struct Camera {
    monitor: IMFSensorActivityMonitor,
}

impl Camera {
    fn start() -> Option<Self> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            let callback: IMFSensorActivitiesReportCallback = CameraReports::default().into();
            let monitor = MFCreateSensorActivityMonitor(&callback).ok()?;
            monitor.Start().ok()?;
            Some(Self { monitor })
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        unsafe {
            let _ = self.monitor.Stop();
            let _ = MFShutdown();
        }
    }
}

/// Receives the monitor's reports (on Media Foundation's threads). A report may cover only
/// the cameras whose activity changed, so it keeps who streams from which camera.
#[implement(IMFSensorActivitiesReportCallback)]
#[derive(Default)]
struct CameraReports {
    /// Camera (its symbolic link) → the processes streaming from it.
    streaming: Mutex<HashMap<String, Vec<u32>>>,
}

impl IMFSensorActivitiesReportCallback_Impl for CameraReports_Impl {
    fn OnActivitiesReport(&self, report: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let Some(report) = report.as_ref() else {
            return Ok(());
        };
        let Ok(mut streaming) = self.streaming.lock() else {
            return Ok(());
        };
        unsafe {
            let count = report.GetCount()?;
            for i in 0..count {
                let Ok(sensor) = report.GetActivityReport(i) else {
                    continue;
                };
                let mut link = [0u16; 512];
                let mut len = 0u32;
                let name = match sensor.GetSymbolicLink(&mut link, &mut len) {
                    Ok(()) => String::from_utf16_lossy(&link[..(len as usize).min(link.len())]),
                    Err(_) => format!("#{i}"),
                };
                let mut pids = Vec::new();
                for p in 0..sensor.GetProcessCount().unwrap_or(0) {
                    let Ok(process) = sensor.GetProcessActivity(p) else {
                        continue;
                    };
                    let on = process.GetStreamingState().is_ok_and(|s| s.as_bool());
                    if let (true, Ok(pid)) = (on, process.GetProcessId()) {
                        pids.push(pid);
                    }
                }
                streaming.insert(name, pids);
            }
        }
        let all: Vec<u32> = streaming.values().flatten().copied().collect();
        drop(streaming);
        publish(Sensor::Camera, all);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_names_are_readable() {
        let discord = r"C:\Users\me\AppData\Local\Discord\app-1.0\Discord.exe";
        assert_eq!(exe_stem(discord), "Discord");
        let camera = r"C:\Program Files\WindowsApps\x\WindowsCamera.EXE";
        assert_eq!(exe_stem(camera), "WindowsCamera");
        assert_eq!(exe_stem("plain"), "plain");
    }
}
