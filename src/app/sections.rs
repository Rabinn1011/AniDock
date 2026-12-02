//! The section entries of a tile's right-click menu (4.4c); the settings window's Sections &
//! widgets page (7.3) does all of it too, with drag & drop:
//!
//!   Add widget          ▸  CPU, ...
//!   Move to new section…
//!   Section "Dev"       ▸  Collapse Dev / Rename… / Move left / Move right / Delete section /
//!                          Edit sections… (that page)
//!
//! Building those entries, asking for a name (the name box) and doing what was picked. The
//! edits themselves are the dock's (ui/dock/sections.rs); here they're saved.

use super::*;

/// Collapse / expand the section (4.3).
pub(super) const CMD_SECTION: u32 = 5;
/// "Move to new section…": the tile starts a new section after its own.
pub(super) const CMD_SPLIT: u32 = 6;
pub(super) const CMD_RENAME: u32 = 7;
pub(super) const CMD_MOVE_LEFT: u32 = 8;
pub(super) const CMD_MOVE_RIGHT: u32 = 9;
pub(super) const CMD_DELETE: u32 = 10;
/// Open the settings window's Sections & widgets page (7.3).
pub(super) const CMD_EDIT_SECTIONS: u32 = 12;
/// + i = add widget i of `widgets::KNOWN`.
pub(super) const CMD_ADD_WIDGET: u32 = 400;

/// Add the section entries for the tile `facts` describes to `m`.
pub(super) fn section_entries(m: &mut menu::Menu, facts: &dock::MenuFacts) -> Result<()> {
    let add = menu::Menu::new()?;
    for (i, (_, label)) in widgets::KNOWN.iter().enumerate() {
        // Greyed out when it wouldn't fit next to the status island (6.0).
        let fits = facts.widget_fits.get(i).copied().unwrap_or(true);
        add.item_if(CMD_ADD_WIDGET + i as u32, label, fits);
    }
    let full = !facts.widget_fits.is_empty() && facts.widget_fits.iter().all(|f| !f);
    m.submenu(
        if full {
            "Add widget (dock is full)"
        } else {
            "Add widget"
        },
        add,
    );
    m.item_if(CMD_SPLIT, "Move to new section…", facts.can_split);

    // `&` marks a shortcut letter in menu text; a name's own `&` must be doubled.
    let name = facts.section.trim().replace('&', "&&");
    let section = menu::Menu::new()?;
    let verb = if facts.collapsed {
        "Expand"
    } else {
        "Collapse"
    };
    let what = if name.is_empty() { "section" } else { &name };
    if facts.can_expand {
        section.item(CMD_SECTION, &format!("{verb} {what}"));
    } else {
        section.item_if(CMD_SECTION, &format!("{verb} {what} (no room)"), false);
    }
    section.item(CMD_RENAME, "Rename…");
    // The left island (6.7b) stays where it is, and stays.
    let dock = !facts.left;
    section.item_if(CMD_MOVE_LEFT, "Move left", dock && facts.section_at > 0);
    section.item_if(
        CMD_MOVE_RIGHT,
        "Move right",
        dock && facts.section_at + 1 < facts.sections,
    );
    section.separator();
    // The last section can't go: the dock always has one.
    section.item_if(CMD_DELETE, "Delete section", dock && facts.sections > 1);
    section.separator();
    section.item(CMD_EDIT_SECTIONS, "Edit sections…");
    let title = if name.is_empty() {
        "Section".to_owned()
    } else {
        format!("Section \"{name}\"")
    };
    m.submenu(&title, section);
    Ok(())
}

/// For a picked command that needs a name (new section, rename): ask for it in the name box,
/// above the tile (`at`, screen px). Call right after the menu closed, while the dock still
/// has the focus (the box needs it). `None` = no name needed, or the box was cancelled.
pub(super) fn ask_name(
    hwnd: HWND,
    picked: Option<u32>,
    facts: &dock::MenuFacts,
    at: POINT,
) -> Option<String> {
    let (label, initial) = match picked? {
        CMD_SPLIT => ("New section", format!("Section {}", facts.sections + 1)),
        CMD_RENAME => ("Rename section", facts.section.clone()),
        _ => return None,
    };
    // Like a menu: our frame loop doesn't run inside the box's loop, so the timer draws any
    // animation that's still settling.
    settle_for_menu(hwnd);
    let name = namebox::ask(hwnd, label, &initial, dock::NAME_MAX, at);
    menu_closed(hwnd);
    name
}

/// Do the section command `cmd` for the tile at `index`; `name` from `ask_name`. Returns
/// true if `cmd` was one of ours.
pub(super) fn section_command(hwnd: HWND, cmd: u32, index: usize, name: Option<&str>) -> bool {
    if cmd == CMD_EDIT_SECTIONS {
        open_settings("--page sections");
        return true;
    }
    let known = matches!(
        cmd,
        CMD_SECTION | CMD_SPLIT | CMD_RENAME | CMD_MOVE_LEFT | CMD_MOVE_RIGHT | CMD_DELETE
    ) || (CMD_ADD_WIDGET..CMD_ADD_WIDGET + widgets::KNOWN.len() as u32).contains(&cmd);
    if !known {
        return false;
    }
    let sections = DOCK.with(|d| {
        let mut dock = d.try_borrow_mut().ok()?;
        match cmd {
            CMD_SECTION => dock.toggle_section(index),
            CMD_SPLIT => dock.move_to_new_section(index, name?),
            CMD_RENAME => dock.rename_section(index, name?),
            CMD_MOVE_LEFT => dock.move_section(index, true),
            CMD_MOVE_RIGHT => dock.move_section(index, false),
            CMD_DELETE => dock.delete_section(index),
            _ => {
                let (widget, _) = widgets::KNOWN[(cmd - CMD_ADD_WIDGET) as usize];
                dock.add_widget(index, widget)
            }
        }
    });
    if let Some(sections) = sections {
        config::save_sections(&sections);
        // A widget was added or came out of a folded section: it wants its first reading
        // now, and the widget timer may not be running (no widgets showing until now).
        tick_widgets(hwnd);
    }
    true
}
