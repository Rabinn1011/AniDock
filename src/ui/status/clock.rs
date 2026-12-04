//! The clock's text and timing.

use super::*;

/// Milliseconds until just after the next minute starts (when the clock text changes).
pub fn ms_to_next_minute() -> u32 {
    let now = unsafe { GetLocalTime() };
    let into_minute = now.wSecond as u32 * 1000 + now.wMilliseconds as u32;
    // +50 ms so we wake *after* the change, never just before it.
    60_000 - into_minute.min(59_999) + 50
}

/// Time without seconds in the user's format, e.g. "1:10 PM" or "13:10".
pub(super) fn format_time(t: &SYSTEMTIME) -> String {
    let mut buf = [0u16; 64];
    // A null locale name = the user's own locale.
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    // `n` counts the terminating zero.
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// Short date in the user's format, e.g. "11/27/2026" or "27.11.2026".
pub(super) fn format_date(t: &SYSTEMTIME) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// The top bar's date (8.0a): weekday, day and short month — "Wed 2 Dec" or "Wed Dec 2",
/// whichever order the user's short date puts day and month in. The names come from Windows
/// in the user's language ("Çar 2 Ara").
pub(super) fn format_bar_date(t: &SYSTEMTIME) -> String {
    let picture = if day_first(&short_date_pattern()) {
        w!("ddd d MMM")
    } else {
        w!("ddd MMM d")
    };
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            Default::default(), // no flags: the picture says it all
            Some(t),
            picture,
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// The user's short-date pattern, e.g. "M/d/yyyy" or "dd.MM.yyyy".
fn short_date_pattern() -> String {
    let mut buf = [0u16; 80];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTDATE, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// Does `pattern` (a Windows date pattern) put the day before the month? Text in quotes
/// ('de') doesn't count. No day or no month → day first.
pub(super) fn day_first(pattern: &str) -> bool {
    let mut quoted = false;
    for c in pattern.chars() {
        match c {
            '\'' => quoted = !quoted,
            'd' if !quoted => return true,
            'M' if !quoted => return false,
            _ => {}
        }
    }
    true
}

pub(super) fn clock_font(dwrite: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    unsafe {
        let font = dwrite.CreateTextFormat(
            &crate::theme::font(), // the theme's text font (6.1)
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(font)
    }
}
