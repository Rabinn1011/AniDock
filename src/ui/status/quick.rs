//! Quick-settings state (3.3): network, volume and battery, for the status island's icons.
//!
//! Event-driven, no polling: Windows tells us when something changes —
//!  - battery: power-setting notifications (percentage, AC/battery) arrive as WM_POWERBROADCAST
//!    (what's read then, and the re-checks after plugging in: battery.rs);
//!  - volume: Core Audio calls our COM callback on volume/mute changes, and another one when the
//!    default output device changes (new headphones);
//!  - network: IP Helper calls us when interfaces or routes change; the WLAN service when the
//!    Wi-Fi signal or connection changes.
//!
//! Those callbacks run on Windows' threads, so they only post `QUICK_MSG` to the dock window
//! (coalesced: a burst of events — dragging the volume slider — costs one re-read on the UI
//! thread). `read` then gathers everything fresh; it takes well under a millisecond.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, IF_TYPE_IEEE80211, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW,
    MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange, NotifyRouteChange2,
};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PostMessageW, WM_APP};
use windows::core::{GUID, PCWSTR, Result, implement};

/// Posted to the dock window: something changed, re-read the state.
pub const QUICK_MSG: u32 = WM_APP + 7;

/// Power settings we ask Windows to tell us about (from WinNT.h; defined here rather than
/// pulling in the very large SystemServices module).
const GUID_BATTERY_PERCENTAGE_REMAINING: GUID =
    GUID::from_u128(0xa7ad8041_b45a_4cae_87a3_eecbb468a9e1);
const GUID_ACDC_POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);

/// The dock window, for posting from Windows' threads (a raw number: window handles aren't
/// thread-safe types in Rust).
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// A QUICK_MSG is already on its way (any number of events before it's handled = one re-read).
static PENDING: AtomicBool = AtomicBool::new(false);
/// The default output device changed: re-attach the volume watch on the next read. A flag of
/// its own, so it isn't lost when it coalesces with volume events.
static DEVICE_CHANGED: AtomicBool = AtomicBool::new(false);

/// Debug builds: how many callbacks arrived (to see what wakes us).
static CALLBACKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(super) fn post_change() {
    CALLBACKS.fetch_add(1, Ordering::SeqCst);
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let hwnd = HWND(TARGET.load(Ordering::SeqCst) as *mut _);
    unsafe {
        if PostMessageW(Some(hwnd), QUICK_MSG, WPARAM(0), LPARAM(0)).is_err() {
            PENDING.store(false, Ordering::SeqCst);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Net {
    #[default]
    None,
    Ethernet,
    /// Signal bars, 1..=4 (see `wifi_bars`).
    Wifi(u8),
}

pub use super::battery::Battery;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct State {
    /// Sensors in use (privacy.rs): microphone, camera.
    pub privacy: super::privacy::InUse,
    pub net: Net,
    /// Master volume 0..1 and mute, of the default output device (None: no output device).
    pub volume: Option<(f32, bool)>,
    /// None: no battery (a desktop PC).
    pub battery: Option<Battery>,
}

/// Everything we registered with Windows. Dropping it unregisters (on exit).
pub struct Watchers {
    /// The dock window (gets the battery's re-check timer).
    hwnd: HWND,
    power: Vec<HPOWERNOTIFY>,
    /// The battery's plug-in state, for the re-checks after plugging in.
    battery: super::battery::Tracker,
    audio: Option<Audio>,
    net: Vec<HANDLE>,
    wlan: Option<HANDLE>,
    /// Wi-Fi bars shown last (0 = none yet), for `wifi_bars`' hysteresis.
    bars: u8,
    /// Microphone / camera in use (privacy.rs), and what was read last.
    privacy: Option<super::privacy::Watch>,
    in_use: super::privacy::InUse,
}

struct Audio {
    devices: IMMDeviceEnumerator,
    device_client: IMMNotificationClient,
    /// The default output device's volume control, with our callback registered on it.
    volume: Option<(IAudioEndpointVolume, IAudioEndpointVolumeCallback)>,
}

impl Watchers {
    /// Start watching; changes post QUICK_MSG to `hwnd`. Each part is optional: whatever
    /// fails (no audio service, no Wi-Fi) just isn't shown/updated.
    pub fn start(hwnd: HWND) -> Self {
        TARGET.store(hwnd.0 as isize, Ordering::SeqCst);
        let mut power = Vec::new();
        for guid in [
            GUID_BATTERY_PERCENTAGE_REMAINING,
            GUID_ACDC_POWER_SOURCE,
            crate::shell::power::GUID_ENERGY_SAVER_STATUS,
        ] {
            if let Ok(h) = unsafe {
                RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE)
            } {
                power.push(h);
            }
        }
        let mut net = Vec::new();
        unsafe {
            let mut h = HANDLE::default();
            if NotifyIpInterfaceChange(AF_UNSPEC, Some(on_interface_change), None, false, &mut h)
                .is_ok()
            {
                net.push(h);
            }
            let mut h = HANDLE::default();
            if NotifyRouteChange2(
                AF_UNSPEC,
                Some(on_route_change),
                std::ptr::null(),
                false,
                &mut h,
            )
            .is_ok()
            {
                net.push(h);
            }
        }
        let wlan = open_wlan().inspect(|&h| unsafe {
            // Since Windows 11 24H2 the MSM source (signal + connection events) needs location
            // access: with "Let desktop apps access your location" off the whole call fails.
            // Then take the ACM source alone (connect / disconnect), which needs no consent —
            // the IP Helper watches above still catch most changes.
            let sources = WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM;
            if WlanRegisterNotification(h, sources, true, Some(on_wlan), None, None, None) != 0 {
                let acm = WLAN_NOTIFICATION_SOURCE_ACM;
                WlanRegisterNotification(h, acm, true, Some(on_wlan), None, None, None);
            }
        });
        let mut watchers = Self {
            hwnd,
            power,
            battery: Default::default(),
            audio: Audio::start().ok(),
            net,
            wlan,
            bars: 0,
            privacy: super::privacy::Watch::start(),
            in_use: [false; 2],
        };
        watchers.audio_device_changed();
        // Widgets got their first reading before we found the speaker: the volume widget
        // re-reads now.
        crate::widgets::wake();
        watchers
    }

    /// The default output device may have changed: watch the new one's volume.
    pub fn audio_device_changed(&mut self) {
        if let Some(audio) = &mut self.audio {
            audio.watch_default();
        }
    }

    /// Read everything now. Call on QUICK_MSG (and WM_POWERBROADCAST).
    pub fn read(&mut self) -> State {
        PENDING.store(false, Ordering::SeqCst);
        if DEVICE_CHANGED.swap(false, Ordering::SeqCst) {
            self.audio_device_changed();
            crate::widgets::wake(); // the volume widget shows the new device's volume
        }
        if cfg!(debug_assertions) {
            eprintln!(
                "quick: {} callbacks since last read",
                CALLBACKS.swap(0, Ordering::SeqCst)
            );
        }
        let net = match read_net(self.wlan) {
            Link::Wifi(quality) => {
                self.bars = wifi_bars(quality, self.bars);
                Net::Wifi(self.bars)
            }
            Link::Wired => {
                self.bars = 0;
                Net::Ethernet
            }
            Link::None => {
                self.bars = 0;
                Net::None
            }
        };
        // Only re-read when the consent store said it changed (most reads are for volume).
        if let Some(in_use) = self.privacy.as_ref().and_then(|p| p.read_if_changed()) {
            self.in_use = in_use;
        }
        State {
            privacy: self.in_use,
            net,
            volume: self.audio.as_ref().and_then(Audio::read),
            battery: self.battery.read(self.hwnd),
        }
    }

    /// The battery's re-check timer fired (`battery::RECHECK_TIMER`): arm the next one. Then
    /// call `read`.
    pub fn battery_recheck(&mut self) {
        self.battery.recheck_fired(self.hwnd);
    }
}

impl Drop for Watchers {
    fn drop(&mut self) {
        unsafe {
            for h in self.power.drain(..) {
                let _ = UnregisterPowerSettingNotification(h);
            }
            for h in self.net.drain(..) {
                let _ = CancelMibChangeNotify2(h);
            }
            if let Some(h) = self.wlan.take() {
                WlanCloseHandle(h, None);
            }
            if let Some(audio) = &mut self.audio {
                audio.stop_volume();
                let _ = audio
                    .devices
                    .UnregisterEndpointNotificationCallback(&audio.device_client);
            }
        }
    }
}

impl Audio {
    fn start() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device_client: IMMNotificationClient = DeviceWatch.into();
            devices.RegisterEndpointNotificationCallback(&device_client)?;
            Ok(Self {
                devices,
                device_client,
                volume: None,
            })
        }
    }

    fn stop_volume(&mut self) {
        ENDPOINT.with(|e| e.borrow_mut().take());
        if let Some((volume, callback)) = self.volume.take() {
            unsafe {
                let _ = volume.UnregisterControlChangeNotify(&callback);
            }
        }
    }

    fn watch_default(&mut self) {
        self.stop_volume();
        let found = unsafe {
            self.devices
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .and_then(|device| device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
        };
        if let Ok(volume) = found {
            let callback: IAudioEndpointVolumeCallback = VolumeWatch.into();
            if unsafe { volume.RegisterControlChangeNotify(&callback) }.is_ok() {
                ENDPOINT.with(|e| *e.borrow_mut() = Some(volume.clone()));
                self.volume = Some((volume, callback));
            }
        }
    }

    fn read(&self) -> Option<(f32, bool)> {
        read_volume(&self.volume.as_ref()?.0)
    }
}

/// Volume 0..1 and mute of an output device.
fn read_volume(volume: &IAudioEndpointVolume) -> Option<(f32, bool)> {
    unsafe {
        let level = volume.GetMasterVolumeLevelScalar().ok()?;
        let muted = volume.GetMute().ok()?.as_bool();
        Some((level, muted))
    }
}

// Volume control (5.7): the island's speaker and the volume widget change the volume through
// these. They act on the device `Watchers` watches (a second handle to it, kept here so a
// widget can reach it without the app's state); Windows then calls VolumeWatch, which
// redraws both — so they show what Windows says, never a guess.

thread_local! {
    /// The default output device's volume control (UI thread only, like `Watchers`).
    static ENDPOINT: std::cell::RefCell<Option<IAudioEndpointVolume>> =
        const { std::cell::RefCell::new(None) };
}

/// One scroll-wheel notch: 2 %, like Windows' volume keys.
const VOLUME_STEP: f32 = 0.02;

/// The default output device's volume 0..1 and mute (`None`: no output device).
pub fn volume() -> Option<(f32, bool)> {
    ENDPOINT.with(|e| read_volume(e.borrow().as_ref()?))
}

/// Volume `notches` steps up (negative: down). Like the volume keys, it unmutes.
pub fn step_volume(notches: i32) {
    ENDPOINT.with(|e| {
        let Some(endpoint) = e.borrow().clone() else {
            return;
        };
        let Some((level, muted)) = read_volume(&endpoint) else {
            return;
        };
        unsafe {
            let _ = endpoint.SetMasterVolumeLevelScalar(stepped(level, notches), std::ptr::null());
            if muted {
                let _ = endpoint.SetMute(false, std::ptr::null());
            }
        }
    });
}

/// `level` moved by `notches` steps, rounded to a whole percent (so 37 % + one notch = 39 %,
/// like the volume keys) and staying in 0..1.
pub(super) fn stepped(level: f32, notches: i32) -> f32 {
    let percent = ((level + notches as f32 * VOLUME_STEP) * 100.0).round();
    (percent / 100.0).clamp(0.0, 1.0)
}

/// Mute, or unmute.
pub fn toggle_mute() {
    ENDPOINT.with(|e| {
        let Some(endpoint) = e.borrow().clone() else {
            return;
        };
        if let Some((_, muted)) = read_volume(&endpoint) {
            unsafe {
                let _ = endpoint.SetMute(!muted, std::ptr::null());
            }
        }
    });
}

/// The hover label: "Volume 45%", "Muted (45%)" or "No audio device".
pub fn volume_label(volume: Option<(f32, bool)>) -> String {
    match volume {
        None => "No audio device".into(),
        Some((level, false)) => format!("Volume {}%", percent(level)),
        Some((level, true)) => format!("Muted ({}%)", percent(level)),
    }
}

/// 0..1 → 0..100, as Windows rounds it.
pub fn percent(level: f32) -> u32 {
    (level * 100.0).round() as u32
}

// COM callbacks: `#[implement]` writes the COM plumbing (reference counting, interface
// tables) for a plain Rust struct. Windows calls these on its own threads; they hold no data,
// so that's safe, and they only post a message.

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch;

impl IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        post_change();
        crate::widgets::wake(); // the volume widget (5.7)
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch;

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, _role: ERole, _id: &PCWSTR) -> Result<()> {
        if flow == eRender {
            DEVICE_CHANGED.store(true, Ordering::SeqCst);
            post_change();
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &windows::Win32::Foundation::PROPERTYKEY,
    ) -> Result<()> {
        Ok(())
    }
}

unsafe extern "system" fn on_interface_change(
    _ctx: *const core::ffi::c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    post_change();
}

unsafe extern "system" fn on_route_change(
    _ctx: *const core::ffi::c_void,
    _row: *const MIB_IPFORWARD_ROW2,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    post_change();
}

/// Wi-Fi events. Only the ones that change our icon: the WLAN service also reports its
/// background scans every ~10 s (seen in 3.4 as a re-read every 10 s with nothing changed).
unsafe extern "system" fn on_wlan(data: *mut L2_NOTIFICATION_DATA, _ctx: *mut core::ffi::c_void) {
    let Some(data) = (unsafe { data.as_ref() }) else {
        return;
    };
    let code = data.NotificationCode as i32;
    let relevant = if data.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM {
        [
            wlan_notification_acm_connection_complete.0,
            wlan_notification_acm_disconnected.0,
            wlan_notification_acm_interface_arrival.0,
            wlan_notification_acm_interface_removal.0,
        ]
        .contains(&code)
    } else if data.NotificationSource == WLAN_NOTIFICATION_SOURCE_MSM {
        [
            wlan_notification_msm_connected.0,
            wlan_notification_msm_disconnected.0,
            wlan_notification_msm_signal_quality_change.0,
        ]
        .contains(&code)
    } else {
        false
    };
    if relevant {
        post_change();
    }
}

/// What carries the internet right now.
#[derive(Debug, PartialEq)]
enum Link {
    /// Wi-Fi, with its signal quality (0..=100).
    Wifi(u8),
    /// Ethernet, or another wired / virtual link.
    Wired,
    None,
}

fn read_net(wlan: Option<HANDLE>) -> Link {
    let Some(row) = crate::shell::network::internet_interface() else {
        return Link::None;
    };
    if row.Type != IF_TYPE_IEEE80211 {
        return Link::Wired;
    }
    match wlan.map(|h| wifi_signal(h, &row.InterfaceGuid)) {
        Some(Signal::Connected(quality)) => Link::Wifi(quality),
        // The Wi-Fi service says it isn't connected: no network. (Until 3.7 this fell back to
        // "full signal" — switching Wi-Fi off kept showing 4 bars; found by the user.)
        Some(Signal::NotConnected) => Link::None,
        // No Wi-Fi service to ask (it's stopped), or it won't tell us: the link is up and
        // carries the internet (checked above), so it's connected — assume a good signal.
        Some(Signal::Unknown) | None => Link::Wifi(100),
    }
}

/// What the Wi-Fi service says about one Wi-Fi interface.
#[derive(Debug, PartialEq)]
enum Signal {
    /// Connected, signal quality 0..=100.
    Connected(u8),
    NotConnected,
    /// It refused to say (see `wifi_signal`).
    Unknown,
}

/// Signal quality → 1..=4 bars, with some stickiness: the quality Windows reports jumps around
/// a lot (55 ↔ 84 every few seconds, measured in 3.3), and every change of bars costs a
/// redraw. Thresholds are generous (Windows itself showed full bars at those readings), and
/// a reading must clear an edge by `MARGIN` before the bars change.
fn wifi_bars(quality: u8, shown: u8) -> u8 {
    const EDGES: [u8; 3] = [20, 35, 50]; // ≥ 20 → 2 bars, ≥ 35 → 3, ≥ 50 → 4
    const MARGIN: u8 = 5;
    let plain = 1 + EDGES.iter().filter(|&&e| quality >= e).count() as u8;
    if shown == 0 || plain == shown {
        return plain;
    }
    // Leaving the current step: only once clearly past its edge.
    let edge = |bars: u8| EDGES[bars as usize - 2]; // where `bars` begins (bars ≥ 2)
    let clearly_up = plain > shown && quality >= edge(shown + 1) + MARGIN;
    let clearly_down = plain < shown && quality + MARGIN < edge(shown);
    if clearly_up || clearly_down {
        plain
    } else {
        shown
    }
}

fn open_wlan() -> Option<HANDLE> {
    let (mut version, mut handle) = (0u32, HANDLE::default());
    (unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0).then_some(handle)
}

/// Connection state and signal quality of the Wi-Fi interface `guid`.
///
/// The full connection query (network name, access point, quality) needs location access
/// since Windows 11 24H2: with "Let desktop apps access your location" off it fails with
/// ERROR_ACCESS_DENIED even while connected — that showed "no network" on a friend's PC
/// (1.0.2). The interface state and the RSSI need no consent, so they stand in.
fn wifi_signal(wlan: HANDLE, guid: &GUID) -> Signal {
    let full = if cfg!(debug_assertions) && std::env::var_os("ANIDOCK_WLAN_DENIED").is_some() {
        Err(5) // debug builds: pretend location access is off (ERROR_ACCESS_DENIED)
    } else {
        query_wlan::<WLAN_CONNECTION_ATTRIBUTES>(wlan, guid, wlan_intf_opcode_current_connection)
    };
    match full {
        Ok(attrs) if attrs.isState == wlan_interface_state_connected => {
            let quality = attrs.wlanAssociationAttributes.wlanSignalQuality.min(100) as u8;
            Signal::Connected(quality)
        }
        Ok(_) => Signal::NotConnected,
        Err(err) => {
            if cfg!(debug_assertions) {
                eprintln!("quick: Wi-Fi connection query refused ({err}), using state + RSSI");
            }
            let state =
                query_wlan::<WLAN_INTERFACE_STATE>(wlan, guid, wlan_intf_opcode_interface_state);
            if state.is_ok_and(|s| s != wlan_interface_state_connected) {
                return Signal::NotConnected;
            }
            match query_wlan::<i32>(wlan, guid, wlan_intf_opcode_rssi) {
                Ok(dbm) => Signal::Connected(rssi_quality(dbm)),
                Err(_) => Signal::Unknown,
            }
        }
    }
}

/// One `WlanQueryInterface` answer, copied out (the service's buffer is freed here). Err =
/// the Win32 error code.
fn query_wlan<T>(
    wlan: HANDLE,
    guid: &GUID,
    opcode: WLAN_INTF_OPCODE,
) -> std::result::Result<T, u32> {
    unsafe {
        let mut size = 0u32;
        let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
        let err = WlanQueryInterface(wlan, guid, opcode, None, &mut size, &mut data, None);
        if err != 0 || data.is_null() {
            return Err(if err != 0 { err } else { 13 }); // 13 = ERROR_INVALID_DATA
        }
        let value = (size as usize >= std::mem::size_of::<T>())
            .then(|| std::ptr::read_unaligned(data as *const T));
        WlanFreeMemory(data);
        value.ok_or(13)
    }
}

/// RSSI (dBm) → the 0..=100 quality Windows reports: linear from −100 dBm (0) to −50 dBm (100),
/// the mapping the WLAN service documents for `wlanSignalQuality`.
fn rssi_quality(dbm: i32) -> u8 {
    ((dbm + 100) * 2).clamp(0, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_bars_are_generous_and_sticky() {
        assert_eq!(wifi_bars(84, 0), 4);
        assert_eq!(
            wifi_bars(55, 4),
            4,
            "the measured 55 ↔ 84 swing stays at 4 bars"
        );
        assert_eq!(wifi_bars(10, 0), 1);
        assert_eq!(wifi_bars(36, 0), 3);
        // Near an edge it holds its step...
        assert_eq!(wifi_bars(48, 4), 4);
        assert_eq!(wifi_bars(52, 3), 3);
        // ...until clearly past it.
        assert_eq!(wifi_bars(44, 4), 3);
        assert_eq!(wifi_bars(56, 3), 4);
    }

    #[test]
    fn rssi_maps_like_windows_quality() {
        assert_eq!(rssi_quality(-100), 0);
        assert_eq!(rssi_quality(-120), 0);
        assert_eq!(rssi_quality(-75), 50);
        assert_eq!(rssi_quality(-50), 100);
        assert_eq!(rssi_quality(-30), 100);
    }
}
