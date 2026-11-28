//! Reading the Bluetooth entries of the device tree with cfgmgr32 (see mod.rs for why).

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::core::{GUID, PCWSTR, w};

use super::Node;

/// The battery level, 0–100 (a byte). Not in the `windows` crate's list: it's the key
/// Settings uses (`{104EA319-...} 2`).
const BATTERY: DEVPROPKEY = key(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5, 2);
/// Whether the device is connected right now (a bool).
const CONNECTED: DEVPROPKEY = key(0x83DA6326_97A6_4088_9453_A1923F573B29, 15);
/// `DEVPKEY_Device_ContainerId` (a GUID) and `DEVPKEY_Device_FriendlyName` (text).
const CONTAINER: DEVPROPKEY = key(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C, 2);
const NAME: DEVPROPKEY = key(0xA45C254E_DF1C_4EFD_8020_67D146A850E0, 14);
/// `DEVPKEY_Bluetooth_ClassOfDevice` (a number: what kind of device, see kind.rs). Some
/// entries only have it under id 4 of the same set.
const CLASS: DEVPROPKEY = key(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A, 10);
const CLASS_TOO: DEVPROPKEY = key(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A, 4);

const fn key(fmtid: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: GUID::from_u128(fmtid),
        pid,
    }
}

/// Every present Bluetooth entry in the device tree, classic and LE.
pub(super) fn read_nodes() -> Vec<Node> {
    let mut nodes = Vec::new();
    for (enumerator, le) in [(w!("BTHENUM"), false), (w!("BTHLE"), true)] {
        for id in device_ids(enumerator) {
            let mut devinst = 0u32;
            let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
            let found = unsafe {
                CM_Locate_DevNodeW(&mut devinst, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            };
            if found != CR_SUCCESS {
                continue;
            }
            let mut buf = [0u8; 512];
            let container = property(devinst, &CONTAINER, &mut buf)
                .filter(|b| b.len() == 16)
                .map(guid);
            let name = property(devinst, &NAME, &mut buf).map_or_else(String::new, utf16);
            let connected = property(devinst, &CONNECTED, &mut buf).is_some_and(|b| b[0] != 0);
            let battery = property(devinst, &BATTERY, &mut buf).map(|b| b[0].min(100));
            let class = [CLASS, CLASS_TOO].iter().find_map(|k| {
                let b = property(devinst, k, &mut buf).filter(|b| b.len() >= 4)?;
                Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            });
            nodes.push(Node {
                container,
                le,
                name,
                connected,
                battery,
                class,
            });
        }
    }
    nodes
}

/// The IDs of the present devices under `enumerator` ("BTHENUM\{...}_VID&...").
fn device_ids(enumerator: PCWSTR) -> Vec<String> {
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, enumerator, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0u16; len as usize];
    if unsafe { CM_Get_Device_ID_ListW(enumerator, &mut list, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    // A "multi-string": IDs separated by a 0, the list ended by an extra 0.
    list.split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// One property of a device-tree entry, into `buf`. `None` if it doesn't have it (or it's
/// bigger than `buf`; nothing we read is).
fn property<'a>(devinst: u32, key: &DEVPROPKEY, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut kind = DEVPROPTYPE::default();
    let mut size = buf.len() as u32;
    let read = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &mut kind,
            Some(buf.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (read == CR_SUCCESS && size > 0).then(|| &buf[..size as usize])
}

/// A GUID from its 16 bytes as Windows stores it (the first three fields little-endian).
pub(super) fn guid(b: &[u8]) -> GUID {
    let tail: [u8; 8] = b[8..16].try_into().unwrap_or_default();
    GUID::from_values(
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        tail,
    )
}

/// Text property (UTF-16, 0-terminated) → String.
fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&units)
}
