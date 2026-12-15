//! Which network connection carries the internet right now (3.3; shared since 5.3 by the
//! status island's network icon and the network speed widget).
//!
//! Only real network hardware counts (a Wi-Fi card, an Ethernet port, USB tethering), never a
//! virtual adapter. Found 2026-12-15 on the user's PC: Radmin VPN adds a fallback internet route
//! through its virtual adapter, which Windows always reports as "up" — so with Wi-Fi not yet
//! connected after a cold boot, the route led to the VPN and the icon said "wired". A VPN (or
//! Docker's and WSL's virtual switches, tunnels) only ever carries traffic over a real link, so
//! when the route goes through one, the real link under it is what we show.

use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterface, GetIfEntry2, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};

/// Interface types of real links (ipifcons.h): Ethernet, and Wi-Fi.
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_WIFI: u32 = 71;

/// The interface carrying internet traffic: the one Windows would route a packet to a public
/// address through (nothing is sent — it's a routing-table lookup), if it's real hardware with
/// its link up; otherwise the real link that is up (Ethernet before Wi-Fi, as Windows ranks
/// them); `None` = no real link up.
pub fn internet_interface() -> Option<MIB_IF_ROW2> {
    let best = best_route_interface();
    if let Some(row) = &best
        && is_real(row)
        && is_up(row)
    {
        return Some(*row);
    }
    let rows = all_interfaces();
    let links: Vec<Link> = rows.iter().map(Link::of).collect();
    pick(&links).map(|i| rows[i])
}

/// What `pick` needs to know of an interface.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub real: bool,
    pub up: bool,
    pub kind: u32,
}

impl Link {
    fn of(row: &MIB_IF_ROW2) -> Self {
        Self {
            real: is_real(row),
            up: is_up(row),
            kind: row.Type,
        }
    }
}

/// The real link to show when the route doesn't name one: the first Ethernet link that's up,
/// else the first Wi-Fi one.
pub(crate) fn pick(links: &[Link]) -> Option<usize> {
    let usable = |kind| {
        links
            .iter()
            .position(|l| l.real && l.up && l.kind == kind)
    };
    usable(IF_TYPE_ETHERNET).or_else(|| usable(IF_TYPE_WIFI))
}

/// Real network hardware (the HardwareInterface flag, bit 0), not a virtual adapter.
fn is_real(row: &MIB_IF_ROW2) -> bool {
    row.InterfaceAndOperStatusFlags._bitfield & 1 != 0
}

/// A route can outlive its link for a while (Wi-Fi switched off): only a link that's up and
/// connected counts.
fn is_up(row: &MIB_IF_ROW2) -> bool {
    row.OperStatus == IfOperStatusUp && row.MediaConnectState == MediaConnectStateConnected
}

fn best_route_interface() -> Option<MIB_IF_ROW2> {
    let mut index = 0u32;
    let public = u32::from_ne_bytes([8, 8, 8, 8]);
    if unsafe { GetBestInterface(public, &mut index) } != 0 {
        return None;
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    unsafe { GetIfEntry2(&mut row) }.is_ok().then_some(row)
}

/// Every network interface Windows knows (a few dozen at most; read only when the route led to
/// a virtual one or none).
fn all_interfaces() -> Vec<MIB_IF_ROW2> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return Vec::new();
        }
        let n = (*table).NumEntries as usize;
        // The rows follow one another in memory (C's "flexible array"): read them all, copy
        // them out, then let Windows free its table.
        let first = std::ptr::addr_of!((*table).Table) as *const MIB_IF_ROW2;
        let rows = std::slice::from_raw_parts(first, n).to_vec();
        FreeMibTable(table as *const _);
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(real: bool, up: bool, kind: u32) -> Link {
        Link { real, up, kind }
    }

    #[test]
    fn a_vpn_alone_is_no_connection() {
        // Radmin VPN up, Wi-Fi card not connected (the user's cold boot).
        let links = [link(false, true, IF_TYPE_ETHERNET), link(true, false, IF_TYPE_WIFI)];
        assert_eq!(pick(&links), None);
    }

    #[test]
    fn the_real_link_under_a_vpn_is_shown() {
        let links = [link(false, true, IF_TYPE_ETHERNET), link(true, true, IF_TYPE_WIFI)];
        assert_eq!(pick(&links), Some(1));
    }

    #[test]
    fn ethernet_comes_before_wifi() {
        let links = [link(true, true, IF_TYPE_WIFI), link(true, true, IF_TYPE_ETHERNET)];
        assert_eq!(pick(&links), Some(1));
    }
}
