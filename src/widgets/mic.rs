//! Microphone mute (5.12): a mic icon — crossed out and red while muted (user's pick). Click =
//! mute / unmute the default microphone; hover = "Microphone on · <device>".
//!
//! Event-driven, like the island's speaker (ui/status/quick.rs): Core Audio calls our callback
//! when the mic is muted or unmuted (from here, Windows' settings or an app like Discord), and
//! when the default microphone changes (a headset plugged in); both just `wake()` the widget.
//!
//! Privacy: this only touches the mic's volume control, never its sound — Windows' "microphone
//! in use" indicator stays off.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, PCWSTR, Result, implement};

use super::{Canvas, Text, Widget, wake};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};

const WIDTH: f32 = 28.0;
/// Windows' icon font: a microphone, and one crossed out.
const MIC: &str = "\u{E720}";
const MIC_OFF: &str = "\u{F781}";
const ON: Tone = (Role::Ink, 0.9);
const MUTED: Tone = (Role::Bad, 1.0);
const NONE: Tone = (Role::Ink, 0.3);

/// A device's display name ("Microphone (Realtek Audio)"): PKEY_Device_FriendlyName.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

#[derive(Default)]
pub struct Mic {
    /// Started on the first update (making one — or a test — doesn't touch Windows).
    watch: Option<Watch>,
    /// What's drawn: (muted, device name); `None` = no microphone.
    shown: Option<(bool, String)>,
}

/// The default microphone and our callbacks on it.
struct Watch {
    devices: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    /// Set by `DeviceWatch` when the default microphone changed: re-attach on the next read.
    changed: Arc<AtomicBool>,
    /// The microphone's volume control (mute lives there), our callback on it, and its name.
    mic: Option<(IAudioEndpointVolume, IAudioEndpointVolumeCallback, String)>,
}

impl Watch {
    fn start() -> Result<Self> {
        let changed = Arc::new(AtomicBool::new(false));
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = DeviceWatch(changed.clone()).into();
            devices.RegisterEndpointNotificationCallback(&client)?;
            let mut watch = Self {
                devices,
                client,
                changed,
                mic: None,
            };
            watch.attach();
            Ok(watch)
        }
    }

    /// Watch the current default microphone (none: `mic` stays `None`).
    fn attach(&mut self) {
        self.detach();
        let found = unsafe {
            self.devices
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .and_then(|device| {
                    let volume = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?;
                    Ok((volume, device_name(&device).unwrap_or_default()))
                })
        };
        if let Ok((volume, name)) = found {
            let callback: IAudioEndpointVolumeCallback = MuteWatch.into();
            if unsafe { volume.RegisterControlChangeNotify(&callback) }.is_ok() {
                self.mic = Some((volume, callback, name));
            }
        }
    }

    fn detach(&mut self) {
        if let Some((volume, callback, _)) = self.mic.take() {
            unsafe {
                let _ = volume.UnregisterControlChangeNotify(&callback);
            }
        }
    }

    /// (muted, name) of the default microphone, `None` if there's none.
    fn read(&mut self) -> Option<(bool, String)> {
        if self.changed.swap(false, Ordering::SeqCst) {
            self.attach();
        }
        let (volume, _, name) = self.mic.as_ref()?;
        let muted = unsafe { volume.GetMute() }.ok()?.as_bool();
        Some((muted, name.clone()))
    }

    fn toggle_mute(&self) {
        if let Some((volume, ..)) = &self.mic {
            unsafe {
                if let Ok(muted) = volume.GetMute() {
                    let _ = volume.SetMute(!muted.as_bool(), std::ptr::null());
                }
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.detach();
        unsafe {
            let _ = self
                .devices
                .UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

fn device_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&FRIENDLY_NAME).ok()?;
        let text = PropVariantToStringAlloc(&value).ok();
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        name
    }
}

impl Widget for Mic {
    fn every(&self) -> Duration {
        // Windows tells us about changes (`on_wake`); this is only a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        if self.watch.is_none() {
            self.watch = Watch::start()
                .inspect_err(|e| eprintln!("mic: can't watch microphones ({e})"))
                .ok();
        }
        let now = self.watch.as_mut().and_then(Watch::read);
        let changed = now != self.shown;
        self.shown = now;
        changed
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let (icon, colour) = match &self.shown {
            None => (MIC, NONE),
            Some((true, _)) => (MIC_OFF, MUTED),
            Some((false, _)) => (MIC, ON),
        };
        canvas.text_tinted(icon, Text::Button, colour, rect);
    }

    fn compact(&self) -> Vec<super::Piece> {
        let (icon, colour) = match &self.shown {
            None => (MIC, NONE),
            Some((true, _)) => (MIC_OFF, MUTED),
            Some((false, _)) => (MIC, ON),
        };
        vec![super::Piece::new(icon, Text::Button, 18.0).tinted(colour)]
    }

    /// Mutes itself (a call into Windows that returns at once); Windows then reports the change
    /// and the widget redraws.
    fn click(&self, _x: f32) -> Option<Action> {
        if let Some(watch) = &self.watch {
            watch.toggle_mute();
        }
        None
    }

    fn hover(&self) -> Option<String> {
        Some(label(self.shown.as_ref()))
    }
}

fn label(shown: Option<&(bool, String)>) -> String {
    match shown {
        None => "No microphone".into(),
        Some((muted, name)) => {
            let state = if *muted {
                "Microphone muted"
            } else {
                "Microphone on"
            };
            if name.is_empty() {
                state.into()
            } else {
                format!("{state} · {name}")
            }
        }
    }
}

// COM callbacks, on Windows' threads: they only flag and wake (see quick.rs for the pattern).

#[implement(IAudioEndpointVolumeCallback)]
struct MuteWatch;

impl IAudioEndpointVolumeCallback_Impl for MuteWatch_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        wake();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch(Arc<AtomicBool>);

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        if flow == eCapture && role == eConsole {
            self.0.store(true, Ordering::SeqCst);
            wake();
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
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_says_on_or_muted_and_which_mic() {
        let shown = |muted: bool| Some((muted, "Headset".to_owned()));
        assert_eq!(label(shown(false).as_ref()), "Microphone on · Headset");
        assert_eq!(label(shown(true).as_ref()), "Microphone muted · Headset");
        assert_eq!(label(Some(&(false, String::new()))), "Microphone on");
        assert_eq!(label(None), "No microphone");
    }
}
