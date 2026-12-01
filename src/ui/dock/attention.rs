//! Attention (3.10): windows that flash for attention light up their icon.

use super::*;

impl Dock {
    /// A window flashed for attention (shell hook `HSHELL_FLASH`, 3.10). Call after the
    /// window list is up to date. Returns true if the dock needs frames.
    ///
    /// Windows sends this on every blink ("on"), and `HSHELL_REDRAW` in between ("off"; spike
    /// in 3.10): a counted flash ends on "on" and the icon stays lit. Each "on" cancels a
    /// pending "off". Only the *first* "on" pulses: apps that flash until they're looked at
    /// (Electron's `flashFrame`: Discord, Teams...) blink about once a second forever, and
    /// re-pulsing on each would keep the dock drawing all that time. Windows' own taskbar
    /// does the same — it blinks a few times, then just stays lit.
    pub fn flash(&mut self, hwnd: HWND) -> bool {
        self.flash_off.retain(|&h| h != hwnd);
        // The window in front needs no nudge (apps usually don't flash it anyway).
        if self.foreground == Some(hwnd) {
            return false;
        }
        let Some(owner) = self
            .tiles
            .iter()
            .position(|g| !g.leaving && g.windows.contains(&hwnd))
        else {
            return false; // not one of ours (a tool window, a window we don't show)
        };
        if self.attention.contains(&hwnd) {
            return false; // still blinking: already lit (and maybe still pulsing)
        }
        // Folded into a collapsed section (4.3): its folder tile pulses instead.
        let section = self.tiles[owner].section;
        let pulsing = if self.tiles[owner].folded {
            self.tiles
                .iter()
                .position(|g| g.folder.is_some() && !g.leaving && g.section == section)
        } else {
            Some(owner)
        };
        let Some(g) = pulsing.map(|i| &mut self.tiles[i]) else {
            return false;
        };
        if g.pulse.is_none() {
            g.pulse = Some(0.0);
        }
        // "!" over it (6.7, anime level): once per flashing spell, like the pulse.
        let anchor = super::effects::anchor_of(&g.app_id);
        self.fx_events.push((anchor, DockFx::Attention));
        self.attention.push(hwnd);
        self.set_targets();
        true
    }

    /// The shell said "redraw" (`HSHELL_REDRAW`) for `hwnd`, whose title is now `title`. Call
    /// *before* the window list is refreshed. Returns true if this may be a flash stopping —
    /// the caller then calls `settle_flash_off` a little later (a blinking window flashes
    /// "on" again within ~0.53 s, which cancels it).
    ///
    /// The same message also means "the title changed" (a chat app showing "(2) Discord"):
    /// that must not end the attention, so only a redraw with an unchanged title counts.
    pub fn flash_maybe_off(&mut self, hwnd: HWND, title: &str) -> bool {
        if !self.attention.contains(&hwnd) || self.flash_off.contains(&hwnd) {
            return false;
        }
        let same_title = self
            .windows
            .iter()
            .any(|w| w.hwnd == hwnd && w.title == title);
        if same_title {
            self.flash_off.push(hwnd);
        }
        same_title
    }

    /// Windows that went "off" and didn't flash again stopped flashing (`FLASHW_STOP`, e.g.
    /// the chat was read on the phone): drop their attention. Returns true if anything changed.
    pub fn settle_flash_off(&mut self) -> bool {
        if self.flash_off.is_empty() {
            return false;
        }
        let off = std::mem::take(&mut self.flash_off);
        self.attention.retain(|h| !off.contains(h));
        self.set_targets();
        true
    }
}
