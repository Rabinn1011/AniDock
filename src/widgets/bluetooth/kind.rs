//! What kind of device it is, and its icon (5.14, user). Classic Bluetooth devices announce a
//! "class of device" number (Bluetooth SIG assigned numbers): bits 8–12 = major class (phone,
//! audio/video, peripheral, ...), bits 2–7 = minor class (headphones, mouse, ...). The icons
//! are characters of Windows' own icon font (Segoe Fluent Icons; Segoe MDL2 Assets has the
//! same codes on Windows 10) — drawn like text, no image files. LE-only devices don't say
//! (their entries have no usable type), so they get the Bluetooth sign.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    Gamepad,
    Phone,
    Computer,
    /// Unknown: the Bluetooth sign.
    Other,
}

impl Kind {
    pub(super) fn from_class(class: u32) -> Self {
        let major = (class >> 8) & 0x1F;
        let minor = (class >> 2) & 0x3F;
        match major {
            1 => Kind::Computer,
            2 => Kind::Phone,
            // Audio / video. Speakers often say "headset" too (the user's two do).
            4 => match minor {
                1 | 2 | 6 => Kind::Headphones, // wearable headset, hands-free, headphones
                5 | 7 | 8 | 10 => Kind::Speaker, // loudspeaker, portable, car audio, hi-fi
                _ => Kind::Other,
            },
            // Peripheral: the top two minor bits say keyboard / pointing device, the low four
            // the type (joystick, gamepad, ...).
            5 => match (minor >> 4, minor & 0xF) {
                (_, 1 | 2) => Kind::Gamepad,
                (1 | 3, _) => Kind::Keyboard, // keyboard; keyboard + mouse in one
                (2, _) => Kind::Mouse,
                _ => Kind::Other,
            },
            _ => Kind::Other,
        }
    }

    /// Its icon: a character in the icon font (see `widgets::Text::Icon`).
    pub(super) fn glyph(self) -> &'static str {
        match self {
            Kind::Headphones => "\u{E7F6}",
            Kind::Speaker => "\u{E7F5}",
            Kind::Mouse => "\u{E962}",
            Kind::Keyboard => "\u{E765}",
            Kind::Gamepad => "\u{E7FC}",
            Kind::Phone => "\u{E8EA}",
            Kind::Computer => "\u{E7F8}",
            Kind::Other => "\u{E702}", // the Bluetooth sign
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_of_device_map_to_kinds() {
        assert_eq!(Kind::from_class(0x244404), Kind::Headphones); // the user's buds
        assert_eq!(Kind::from_class(0x240404), Kind::Headphones); // their speakers (sic)
        assert_eq!(Kind::from_class(0x240414), Kind::Speaker);
        assert_eq!(Kind::from_class(0x002580), Kind::Mouse);
        assert_eq!(Kind::from_class(0x002540), Kind::Keyboard);
        assert_eq!(Kind::from_class(0x002508), Kind::Gamepad);
        assert_eq!(Kind::from_class(0x5A020C), Kind::Phone);
        assert_eq!(Kind::from_class(0), Kind::Other);
    }
}
