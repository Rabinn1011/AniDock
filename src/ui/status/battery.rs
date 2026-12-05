//! The battery (3.3, 5.4; the true charging state, user, 2026-12-05): what the status
//! island's battery icon shows, and its hover label.
//!
//! "Plugged in" isn't "charging". A worn charging port can leave the charger *detected* while
//! next to no power gets through: Windows still says plugged in (its own tray icon shows a
//! charging battery) and the battery drains as if unplugged — seen on the user's laptop at
//! −23 W "on AC". So besides Windows' summary (`GetSystemPowerStatus`: percentage, plugged in,
//! energy saver) we ask the power manager for the battery's real flow
//! (`CallNtPowerInformation(SystemBatteryState)`: charging / discharging and the rate in mW;
//! about 0.1 ms) and tell four states apart — see `Power`.
//!
//! No polling. It's read when Windows reports a change (a percentage step, plugged in or out,
//! energy saver; quick.rs), plus twice after the charger goes in (`RECHECK_MS`): the battery
//! needs a few seconds to report the new flow, and a bad plug-in is just when the fault starts.
//! A fault that starts later shows at the next percentage step (about a minute at 23 W).

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Power::{
    BATTERY_UNKNOWN_RATE, CallNtPowerInformation, GetSystemPowerStatus, SYSTEM_BATTERY_STATE,
    SYSTEM_POWER_STATUS, SystemBatteryState,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Timer ID on the dock window (app/mod.rs's own timers are 1–15): look at the battery again
/// a while after the charger went in, at these delays (ms) one after the other.
pub const RECHECK_TIMER: usize = 16;
const RECHECK_MS: [u32; 2] = [10_000, 50_000];
/// Right after the charger goes in the battery may still report draining for a moment: not a
/// fault yet (the first re-check comes after this).
const SETTLE: Duration = Duration::from_secs(8);
/// Draining faster than this on AC is the fault. A full battery "holding" on AC reads 0 W or
/// close to it; the fault drew 22–24 W.
const DRAIN_MW: i32 = 3000;

/// Where the laptop's power comes from right now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Power {
    OnBattery,
    /// Plugged in and the battery is filling (a bolt).
    Charging,
    /// Plugged in, not charging: full, or held just below full (Lenovo stops at about 95–100%).
    /// Normal (a plug).
    Holding,
    /// Plugged in, yet the battery drains: the charger isn't getting through (a bad contact).
    /// Red, with a "!" (mockup A, user).
    Draining,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    pub percent: u8,
    pub power: Power,
    /// Energy saver is on (user, 5.4: the battery turns amber, as on Windows' own taskbar).
    pub saver: bool,
}

/// One look at the battery: Windows' summary plus the real flow.
struct Reading {
    percent: u8,
    saver: bool,
    /// Windows' estimate of the time left on battery (seconds), if it has one.
    seconds_left: Option<u32>,
    ac: bool,
    charging: bool,
    discharging: bool,
    /// mW: positive = charging, negative = draining. None = the battery doesn't say.
    rate: Option<i32>,
}

impl Reading {
    /// None: no battery (a desktop PC) or Windows doesn't know.
    fn now() -> Option<Self> {
        let mut status = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut status).ok()? };
        // BatteryFlag 128 = "no system battery", 255 = unknown; percent 255 = unknown.
        if status.BatteryFlag & 128 != 0
            || status.BatteryFlag == 255
            || status.BatteryLifePercent > 100
        {
            return None;
        }
        let mut flow = SYSTEM_BATTERY_STATE::default();
        let have_flow = unsafe {
            CallNtPowerInformation(
                SystemBatteryState,
                None,
                0,
                Some(&mut flow as *mut SYSTEM_BATTERY_STATE as *mut _),
                size_of::<SYSTEM_BATTERY_STATE>() as u32,
            )
        }
        .is_ok();
        let plugged = status.ACLineStatus == 1;
        Some(Self {
            percent: status.BatteryLifePercent,
            saver: crate::shell::power::energy_saver_on(),
            seconds_left: (status.BatteryLifeTime != u32::MAX).then_some(status.BatteryLifeTime),
            ac: if have_flow { flow.AcOnLine } else { plugged },
            // Without the flow: "plugged in" = charging, as before.
            charging: if have_flow { flow.Charging } else { plugged },
            discharging: have_flow && flow.Discharging,
            // The rate is a signed number in an unsigned field.
            rate: (have_flow && flow.Rate != BATTERY_UNKNOWN_RATE).then_some(flow.Rate as i32),
        })
    }

    fn battery(&self, settling: bool) -> Battery {
        Battery {
            percent: self.percent,
            power: classify(
                self.ac,
                self.charging,
                self.discharging,
                self.rate,
                settling,
            ),
            saver: self.saver,
        }
    }
}

/// Which `Power` state a reading is. `settling`: the charger went in moments ago.
pub(super) fn classify(
    ac: bool,
    charging: bool,
    discharging: bool,
    rate: Option<i32>,
    settling: bool,
) -> Power {
    if !ac {
        return Power::OnBattery;
    }
    if charging {
        return Power::Charging;
    }
    // An unknown rate isn't evidence of a fault: call it holding.
    let draining = discharging && rate.is_some_and(|mw| mw <= -DRAIN_MW);
    if draining && !settling {
        Power::Draining
    } else {
        Power::Holding
    }
}

/// Remembers when the charger went in, for the settle time and the re-checks. Lives in
/// quick.rs's `Watchers`.
#[derive(Default)]
pub(super) struct Tracker {
    /// Plugged in at the last read (None before the first).
    ac: Option<bool>,
    plugged_at: Option<Instant>,
    /// Re-checks done since the charger went in.
    rechecks: usize,
}

impl Tracker {
    /// Read the battery now. `hwnd`: the dock window, which gets the re-check timer.
    pub(super) fn read(&mut self, hwnd: HWND) -> Option<Battery> {
        let reading = Reading::now()?;
        if reading.ac && self.ac == Some(false) {
            // The charger just went in: look again in a moment, once the flow has settled.
            self.plugged_at = Some(Instant::now());
            self.rechecks = 0;
            unsafe { SetTimer(Some(hwnd), RECHECK_TIMER, RECHECK_MS[0], None) };
        }
        self.ac = Some(reading.ac);
        let settling = reading.ac && self.plugged_at.is_some_and(|t| t.elapsed() < SETTLE);
        let battery = reading.battery(settling);
        if cfg!(debug_assertions) {
            eprintln!(
                "battery: {}% {:?} (ac {} charging {} discharging {} rate {:?} mW{})",
                reading.percent,
                battery.power,
                reading.ac,
                reading.charging,
                reading.discharging,
                reading.rate,
                if settling { ", settling" } else { "" }
            );
        }
        Some(battery)
    }

    /// `RECHECK_TIMER` fired: arm the next re-check, or stop. (The caller re-reads.)
    pub(super) fn recheck_fired(&mut self, hwnd: HWND) {
        self.rechecks += 1;
        unsafe {
            match RECHECK_MS.get(self.rechecks) {
                Some(&ms) => {
                    SetTimer(Some(hwnd), RECHECK_TIMER, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(hwnd), RECHECK_TIMER);
                }
            }
        }
    }
}

/// The battery's hover label (user, 5.4: instead of a battery widget), read fresh: e.g.
/// "Battery 76% · 3 h 12 min left · using 12.3 W", "Battery 87% · Charging 20.8 W". `None`
/// without a battery.
pub fn details() -> Option<String> {
    let reading = Reading::now()?;
    Some(label(
        reading.battery(false),
        reading.seconds_left,
        reading.rate,
    ))
}

pub(super) fn label(battery: Battery, seconds_left: Option<u32>, rate: Option<i32>) -> String {
    let watts = |mw: i32| format!(" {:.1} W", mw.unsigned_abs() as f32 / 1000.0);
    let mut label = format!("Battery {}%", battery.percent);
    match battery.power {
        Power::Charging => {
            label += " · Charging";
            label += &rate.filter(|&mw| mw > 0).map(watts).unwrap_or_default();
        }
        Power::Holding if battery.percent >= 100 => label += " · Fully charged",
        Power::Holding => label += " · Plugged in, not charging",
        Power::Draining => {
            label += " · Plugged in but draining";
            label += &rate.filter(|&mw| mw < 0).map(watts).unwrap_or_default();
            label += " · reseat the charger";
        }
        Power::OnBattery => {
            if let Some(secs) = seconds_left {
                let minutes = secs / 60;
                let (h, m) = (minutes / 60, minutes % 60);
                label += &match h {
                    0 => format!(" · {m} min left"),
                    h => format!(" · {h} h {m} min left"),
                };
            }
            // What the laptop draws (user: like the charging watts).
            if let Some(mw) = rate.filter(|&mw| mw < 0) {
                label += " · using";
                label += &watts(mw);
            }
        }
    }
    if battery.saver {
        label += " · Energy saver on";
    }
    label
}
