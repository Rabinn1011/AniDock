//! Disk space (5.5): free space on one drive — "C:" over "112 GB", amber under 10 % free, red
//! under 5 %. One widget per drive (user); right-click → Drive to pick it. Hover: the drive's
//! name and "112 GB free of 476 GB". Click → the drive in Explorer.
//!
//! Cheap: `GetDiskFreeSpaceExW` once a minute (free space changes slowly), and again soon
//! after Windows says devices changed (a USB drive plugged in or out). A frame only when the
//! text changes.

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::core::HSTRING;

use super::{Canvas, Text, Widget, label_over_value};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};

/// Fits "112 GB" / "1.2 TB".
const WIDTH: f32 = 44.0;
/// `GetDriveTypeW` answers worth a widget: removable (USB sticks) and fixed (internal disks).
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
/// Low space colours (theme tokens in 6.1), like the battery's.
const AMBER: Tone = (Role::Warn, 1.0);
const RED: Tone = (Role::Bad, 1.0);

#[derive(Default)]
pub struct Disk {
    /// The drive letter, e.g. 'C' (set at creation; `set_drive`).
    letter: char,
    /// (free, total) bytes; `None` = not connected (or not read yet).
    space: Option<(u64, u64)>,
    /// The volume's name ("Windows", "Data"; may be empty).
    name: String,
}

/// The Windows drive's letter (%SystemDrive%), C if Windows won't say.
fn system_drive() -> char {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|d| d.chars().next())
        .filter(char::is_ascii_alphabetic)
        .map_or('C', |c| c.to_ascii_uppercase())
}

/// Drives a disk widget can show, A–Z: internal disks and USB drives that are there now.
pub fn available_drives() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| char::from(b'A' + i))
        .filter(|&c| {
            let kind = unsafe { GetDriveTypeW(&HSTRING::from(root(c))) };
            kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE
        })
        .collect()
}

fn root(letter: char) -> String {
    format!("{letter}:\\")
}

/// Bytes as short text: "512 MB", "8.4 GB", "112 GB", "1.2 TB".
fn size(bytes: u64) -> String {
    const G: f64 = (1u64 << 30) as f64;
    let gb = bytes as f64 / G;
    if gb < 1.0 {
        format!("{:.0} MB", gb * 1024.0)
    } else if gb < 10.0 {
        format!("{gb:.1} GB")
    } else if gb < 1000.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{:.1} TB", gb / 1024.0)
    }
}

/// The free share as a colour: red under 5 %, amber under 10 %, else none.
fn warning(free: u64, total: u64) -> Option<Tone> {
    let share = free as f64 / total.max(1) as f64;
    if share < 0.05 {
        Some(RED)
    } else if share < 0.10 {
        Some(AMBER)
    } else {
        None
    }
}

impl Disk {
    fn letter(&self) -> char {
        if self.letter.is_ascii_alphabetic() {
            self.letter
        } else {
            system_drive()
        }
    }
}

impl Widget for Disk {
    fn every(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn update(&mut self) -> bool {
        let path = HSTRING::from(root(self.letter()));
        let (mut free, mut total) = (0u64, 0u64);
        // Free space *for us* (respects quotas), as Explorer shows it.
        let read = unsafe { GetDiskFreeSpaceExW(&path, Some(&mut free), Some(&mut total), None) };
        let space = (read.is_ok() && total > 0).then_some((free, total));
        let mut label = [0u16; 64];
        let name = if space.is_some()
            && unsafe { GetVolumeInformationW(&path, Some(&mut label), None, None, None, None) }
                .is_ok()
        {
            let len = label.iter().position(|&c| c == 0).unwrap_or(label.len());
            String::from_utf16_lossy(&label[..len])
        } else {
            String::new()
        };
        // Only what's drawn counts as a change (the hover reads the numbers when it opens).
        let shown = |s: Option<(u64, u64)>| s.map(|(f, t)| (size(f), warning(f, t)));
        let changed = shown(space) != shown(self.space);
        self.space = space;
        self.name = name;
        changed
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let (label, value) = label_over_value(rect);
        canvas.text(&format!("{}:", self.letter()), Text::Label, label);
        match self.space {
            Some((free, total)) => {
                let text = size(free);
                match warning(free, total) {
                    Some(colour) => canvas.text_tinted(&text, Text::Value, colour, value),
                    None => canvas.text(&text, Text::Value, value),
                }
            }
            None => canvas.text("–", Text::Label, value),
        }
    }

    fn compact(&self) -> Vec<super::Piece> {
        let label = super::Piece::new(format!("{}:", self.letter()), Text::Label, 16.0);
        let value = match self.space {
            Some((free, total)) => {
                let piece = super::Piece::new(size(free), Text::Value, 50.0);
                match warning(free, total) {
                    Some(colour) => piece.tinted(colour),
                    None => piece,
                }
            }
            None => super::Piece::new("–", Text::Label, 12.0),
        };
        vec![label, value]
    }

    fn hover(&self) -> Option<String> {
        let letter = self.letter();
        let drive = match self.name.as_str() {
            "" => format!("{letter}:"),
            name => format!("{name} ({letter}:)"),
        };
        Some(match self.space {
            Some((free, total)) => format!("{drive}   {} free of {}", size(free), size(total)),
            None => format!("{drive} isn't connected"),
        })
    }

    fn on_device_change(&self) -> bool {
        true
    }

    fn drive(&self) -> Option<String> {
        Some(self.letter().to_string())
    }

    fn set_drive(&mut self, letter: &str) {
        self.letter = letter
            .chars()
            .next()
            .filter(char::is_ascii_alphabetic)
            .map_or('\0', |c| c.to_ascii_uppercase());
        self.space = None; // read the new one at the next update
        self.name.clear();
    }

    fn click(&self, _x: f32) -> Option<Action> {
        Some(Action::Launch {
            target: root(self.letter()),
            args: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        const G: u64 = 1 << 30;
        assert_eq!(size(512 << 20), "512 MB");
        assert_eq!(size(8 * G + G / 2), "8.5 GB");
        assert_eq!(size(112 * G), "112 GB");
        assert_eq!(size(1229 * G), "1.2 TB");
    }

    #[test]
    fn little_free_space_warns() {
        assert_eq!(warning(50, 100), None);
        assert_eq!(warning(9, 100), Some(AMBER));
        assert_eq!(warning(4, 100), Some(RED));
    }

    #[test]
    fn the_windows_drive_is_read_and_others_can_be_picked() {
        let mut disk = Disk::default();
        assert_eq!(disk.drive(), Some(system_drive().to_string()));
        assert!(disk.update(), "first reading changes what's drawn");
        let (free, total) = disk.space.expect("the Windows drive has space");
        assert!(free <= total);
        assert!(available_drives().contains(&system_drive()));
        disk.set_drive("d");
        assert_eq!(disk.drive().as_deref(), Some("D"));
        disk.set_drive("");
        assert_eq!(disk.drive(), Some(system_drive().to_string()));
    }
}
