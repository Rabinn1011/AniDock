//! The mixer's sound facts (A.1): the output devices, the apps with sound, and changing them.
//!
//! Everything here is read only while the panel is open (`read`, again once a second), so a
//! closed panel costs nothing — no callbacks, no handles kept.
//!
//! **Apps** are Windows' audio sessions (what Windows' own Volume mixer lists): each app that
//! has opened sound on any output device, playing now or paused. One app can have
//! several sessions (a browser's tabs, a game's music and voice); like the mixer, we show it
//! once, keyed by its program file, and a change goes to all of its sessions. Windows' own
//! "System sounds" session is left out (user, 2026-12-14).
//!
//! **Switching the output device** has no documented API: Windows' Settings and every
//! third-party switcher (EarTrumpet, SoundSwitch) use the `IPolicyConfig` COM interface that
//! Windows has shipped unchanged since Windows 7. Declared below; if it ever goes away the
//! picker just does nothing.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{GUID, HRESULT, Interface, PCWSTR, PWSTR};

/// An output device ("Speakers (Realtek Audio)").
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// One app with sound: all its sessions on the default device.
#[derive(Clone)]
pub struct App {
    /// Its program file, lowercased: what tells apps apart (and finds its icon and name).
    pub key: String,
    pub exe: String,
    pub name: String,
    /// 0..1, as its first session has it (Windows keeps an app's sessions together anyway).
    pub level: f32,
    /// Every session muted.
    pub muted: bool,
    /// Any session playing sound right now (not just open).
    pub playing: bool,
    /// Each session's volume control, to change them.
    pub volumes: Vec<ISimpleAudioVolume>,
}

/// What the panel shows: devices (the default one marked) and apps (playing first).
#[derive(Clone, Default)]
pub struct Snapshot {
    pub devices: Vec<Device>,
    /// Index into `devices` of the default output device.
    pub default: Option<usize>,
    pub apps: Vec<App>,
}

impl Snapshot {
    /// What's drawn, without the COM handles: two equal summaries = nothing to redraw.
    pub fn summary(&self) -> Vec<(String, u32, bool, bool)> {
        let mut s: Vec<_> = self
            .apps
            .iter()
            .map(|a| (a.key.clone(), super::percent(a.level), a.muted, a.playing))
            .collect();
        s.extend(self.devices.iter().enumerate().map(|(i, d)| {
            let marked = self.default == Some(i);
            (d.id.clone(), 0, marked, false)
        }));
        s
    }
}

/// Windows' "Name" property of a device (PKEY_Device_FriendlyName, from functiondiscoverykeys).
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// Read everything now (a few milliseconds at most).
pub fn read() -> Snapshot {
    let Ok(devices) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return Snapshot::default();
    };
    let list = output_devices(&devices);
    let default = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) }.ok();
    let default_id = default.as_ref().and_then(device_id);
    let default = list.iter().position(|(d, _)| Some(&d.id) == default_id.as_ref());
    let mut apps: Vec<App> = Vec::new();
    for (i, (_, device)) in list.iter().enumerate() {
        add_apps_on(device, default == Some(i), &mut apps);
    }
    sort(&mut apps);
    Snapshot {
        default,
        devices: list.into_iter().map(|(d, _)| d).collect(),
        apps,
    }
}

/// The output devices that are plugged in and enabled, in Windows' order.
fn output_devices(devices: &IMMDeviceEnumerator) -> Vec<(Device, IMMDevice)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(all) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        for i in 0..all.GetCount().unwrap_or(0) {
            let Ok(device) = all.Item(i) else { continue };
            let Some(id) = device_id(&device) else {
                continue;
            };
            let name = device_name(&device).unwrap_or_else(|| "Output device".into());
            out.push((Device { id, name }, device));
        }
    }
    out
}

fn device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let id = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const c_void));
        text
    }
}

fn device_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&FRIENDLY_NAME).ok()?;
        // PROPVARIANT has no automatic cleanup: copy the text out, free both.
        let name = PropVariantToStringAlloc(&value).ok().map(|text| {
            let name = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as *const c_void));
            name
        });
        let _ = PropVariantClear(&mut value);
        name.filter(|n| !n.is_empty())
    }
}

/// Add the apps with sound on `device` to `apps`, grouped by program. Every output device is
/// read, not just the default one (found by the user, 2026-12-15): an app's session lives on the
/// device it opened sound on — Firefox paused on the speakers had none on the headphones just
/// picked, so the list came up empty, while Windows' mixer lists it. A change goes to all its
/// sessions, so its volume holds whichever device it plays on; the level shown is the one on
/// the default device when it has a session there.
fn add_apps_on(device: &IMMDevice, is_default: bool, apps: &mut Vec<App>) {
    unsafe {
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return;
        };
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return;
        };
        for i in 0..sessions.GetCount().unwrap_or(0) {
            let Ok(session) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(session) = session.cast::<IAudioSessionControl2>() else {
                continue;
            };
            // S_OK = it is the system sounds session (S_FALSE = it isn't).
            if session.IsSystemSoundsSession() == HRESULT(0) {
                continue;
            }
            let state = session.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue; // its app closed it; Windows drops it soon
            }
            let pid = session.GetProcessId().unwrap_or(0);
            let Some(exe) = (pid != 0).then(|| exe_of(pid)).flatten() else {
                continue;
            };
            let Ok(volume) = session.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let level = volume.GetMasterVolume().unwrap_or(1.0);
            let muted = volume.GetMute().map(|m| m.as_bool()).unwrap_or(false);
            let playing = state == AudioSessionStateActive;
            let key = exe.to_lowercase();
            match apps.iter_mut().find(|a| a.key == key) {
                Some(app) => {
                    app.muted &= muted;
                    app.playing |= playing;
                    if is_default {
                        app.level = level;
                    }
                    app.volumes.push(volume);
                }
                None => apps.push(App {
                    name: crate::apps::names::of(&key, &exe),
                    key,
                    exe,
                    level,
                    muted,
                    playing,
                    volumes: vec![volume],
                }),
            }
        }
    }
}

/// Playing first, then by name — so a row only moves when its app starts or stops.
pub(super) fn sort(apps: &mut [App]) {
    apps.sort_by(|a, b| {
        b.playing
            .cmp(&a.playing)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// The program file a process runs (empty if Windows won't say: a protected process).
fn exe_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Set an app's volume (0..1) on all its sessions. Moving the slider unmutes, as in Windows.
pub fn set_level(app: &App, level: f32) {
    for v in &app.volumes {
        unsafe {
            let _ = v.SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null());
            if app.muted {
                let _ = v.SetMute(false, std::ptr::null());
            }
        }
    }
}

/// Mute or unmute an app (all its sessions).
pub fn set_mute(app: &App, muted: bool) {
    for v in &app.volumes {
        unsafe {
            let _ = v.SetMute(muted, std::ptr::null());
        }
    }
}

/// Make `id` the default output device, for all three of Windows' roles (games and music,
/// system sounds, calls) — what picking it in Windows' Settings does.
pub fn set_default(id: &str) {
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let Ok(policy) =
            CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            eprintln!("mixer: no IPolicyConfig, can't switch the output device");
            return;
        };
        for role in [eConsole, eMultimedia, eCommunications] {
            let hr = policy::set_default_endpoint(&policy, PCWSTR(wide.as_ptr()), role);
            if hr.is_err() {
                eprintln!("mixer: SetDefaultEndpoint failed: {hr:?}");
            }
        }
    }
}

/// Windows' own class for its sound policy (CLSID_PolicyConfigClient).
const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

mod policy {
    // The method names are Windows', hence not Rust's snake_case.
    #![allow(non_snake_case)]

    use std::ffi::c_void;

    use windows::Win32::Media::Audio::ERole;
    use windows::core::{HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, interface};

    // `IPolicyConfig` (Windows 7 and later). `#[interface]` lays out the COM method table in
    // declaration order, so every method before the one we call must be listed, in order, even
    // though we never call them (their arguments don't matter to us: plain pointers here).
    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        fn GetMixFormat(&self, id: PCWSTR, format: *mut *mut c_void) -> HRESULT;
        fn GetDeviceFormat(&self, id: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
        fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        fn SetDeviceFormat(&self, id: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        fn GetProcessingPeriod(
            &self,
            id: PCWSTR,
            default: i32,
            period: *mut i64,
            minimum: *mut i64,
        ) -> HRESULT;
        fn SetProcessingPeriod(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
        fn GetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn SetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn GetPropertyValue(
            &self,
            id: PCWSTR,
            fx_store: i32,
            key: *const c_void,
            value: *mut c_void,
        ) -> HRESULT;
        fn SetPropertyValue(
            &self,
            id: PCWSTR,
            fx_store: i32,
            key: *const c_void,
            value: *mut c_void,
        ) -> HRESULT;
        fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
        fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }

    /// The one method we call (the macro keeps them private to this module).
    pub unsafe fn set_default_endpoint(p: &IPolicyConfig, id: PCWSTR, role: ERole) -> HRESULT {
        unsafe { p.SetDefaultEndpoint(id, role) }
    }
}
use policy::IPolicyConfig;
