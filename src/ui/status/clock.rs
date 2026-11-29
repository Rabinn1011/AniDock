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

pub(super) fn clock_font(dwrite: &IDWriteFactory) -> Result<IDWriteTextFormat> {
    unsafe {
        let font = dwrite.CreateTextFormat(
            &crate::theme::font(), // the theme's text font (6.1)
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            FONT_SIZE,
            w!(""),
        )?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(font)
    }
}
