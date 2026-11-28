//! Which network connection carries the internet right now (3.3; shared since 5.3 by the
//! status island's network icon and the network speed widget).

use windows::Win32::NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};

/// The interface carrying internet traffic: the one Windows would route a packet to a public
/// address through (nothing is sent — it's a routing-table lookup) — if its link is really up.
pub fn internet_interface() -> Option<MIB_IF_ROW2> {
    let mut index = 0u32;
    let public = u32::from_ne_bytes([8, 8, 8, 8]);
    if unsafe { GetBestInterface(public, &mut index) } != 0 {
        return None;
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    let ok = unsafe { GetIfEntry2(&mut row) }.is_ok();
    // A route can outlive its link for a while (Wi-Fi switched off): only a link that's up
    // and connected counts.
    let up =
        row.OperStatus == IfOperStatusUp && row.MediaConnectState == MediaConnectStateConnected;
    (ok && up).then_some(row)
}
