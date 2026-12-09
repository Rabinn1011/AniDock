//! Config parsing, saving and reloading.

use super::*;

#[test]
fn old_pin_list_moves_into_an_apps_section() {
    let old = r#"
        [dock]
        magnification = 1.5

        [[pinned]]
        name = "a"
        exe = 'c:\a.exe'
    "#;
    let mut config: Config = toml::from_str(old).unwrap();
    assert!(config.migrate());
    assert_eq!(config.sections.len(), 1);
    let apps = &config.sections[0];
    assert!(apps.running);
    assert_eq!(
        apps.pins().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
    assert!(!config.migrate(), "only once");
}

#[test]
fn sections_survive_a_save_and_load() {
    let mut config = Config::default();
    config.migrate();
    config.sections[0].items.push(Item::App(Pin {
        name: "a".into(),
        exe: r"c:\a.exe".into(),
        ..Default::default()
    }));
    config.sections.push(Section {
        name: "Tools".into(),
        running: false,
        collapsed: true,
        items: vec![Item::Widget(WidgetItem::new("cpu"))],
        ..Default::default()
    });
    let text = toml::to_string_pretty(&config).unwrap();
    assert!(text.contains("[[section.item]]") && text.contains("kind = \"app\""));
    assert!(text.contains("kind = \"widget\"") && text.contains("widget = \"cpu\""));
    assert_eq!(
        text.matches("collapsed = true").count(),
        1,
        "only where it's set"
    );
    assert!(!text.contains("pinned"));
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back.sections, config.sections);
}

/// The 2026-11-28 bug: a build that didn't know `kind = "widget"` rejected the whole file
/// and started with no pins. Now an unknown kind is skipped, kept, and written back.
#[test]
fn an_unknown_item_kind_doesnt_lose_the_rest() {
    let text = r#"
        [[section]]
        name = "Apps"

        [[section.item]]
        kind = "app"
        name = "a"
        exe = 'c:\a.exe'

        [[section.item]]
        kind = "sticker"
        image = "cat.png"

        [[section.item]]
        kind = "app"
        exe = 'c:\no-name.exe'
    "#;
    let config: Config = toml::from_str(text).unwrap();
    let items = &config.sections[0].items;
    assert_eq!(
        config.sections[0].pins().count(),
        1,
        "the good pin still loads"
    );
    assert_eq!(items.len(), 3);
    assert!(matches!(&items[1], Item::Other(t) if t["kind"].as_str() == Some("sticker")));
    assert!(matches!(&items[2], Item::Other(_)), "an app without a name");
    assert!(unreadable_items(&config).is_some_and(|p| p.text.starts_with("2 items")));

    let saved = toml::to_string_pretty(&config).unwrap();
    assert!(saved.contains("kind = \"sticker\"") && saved.contains("image = \"cat.png\""));
    let back: Config = toml::from_str(&saved).unwrap();
    assert_eq!(back.sections, config.sections);
}

#[test]
fn an_empty_section_is_just_its_header() {
    let mut config = Config::default();
    config.migrate();
    config.sections[0].items.clear();
    let text = toml::to_string_pretty(&config).unwrap();
    assert!(!text.contains("item"), "{text}");
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back.sections, config.sections);
}

#[test]
fn a_broken_file_says_which_line() {
    let text = "[dock]\nmagnification = 1.5\nlook = \n";
    let e = toml::from_str::<Config>(text).unwrap_err();
    let problem = parse_problem(text, &e, "Then this.");
    assert!(problem.text.contains("(line 3)"), "{}", problem.text);
}

const GOOD: &str = r#"
[[section]]
name = "Apps"
running = true

[[section.item]]
kind = "app"
name = "a"
exe = 'c:\a.exe'
"#;

#[test]
fn reloading_the_text_we_know_changes_nothing() {
    assert!(matches!(
        reload::classify(GOOD, Some(GOOD)),
        Reload::Unchanged
    ));
}

#[test]
fn a_changed_file_is_applied() {
    let edited = GOOD.replace("Apps", "Mine");
    let Reload::Changed(config, problem) = reload::classify(&edited, Some(GOOD)) else {
        panic!("not applied");
    };
    assert_eq!(config.sections[0].name, "Mine");
    assert!(problem.is_none());
}

#[test]
fn a_broken_edit_is_reported_not_applied() {
    let broken = GOOD.replace("running = true", "running = tru");
    let Reload::Broken(problem) = reload::classify(&broken, Some(GOOD)) else {
        panic!("a broken file must not be applied");
    };
    assert!(problem.text.contains("(line 4)"), "{}", problem.text);
    assert!(
        problem.text.ends_with("until it's fixed."),
        "{}",
        problem.text
    );
}

#[test]
fn a_reloaded_file_always_has_a_section() {
    let Reload::Changed(config, _) = reload::classify("[dock]\n", None) else {
        panic!("not applied");
    };
    assert_eq!(config.sections.len(), 1);
}

// ---- First-install defaults (8.11) ----

fn pin(name: &str, exe: &str) -> Pin {
    Pin {
        name: name.into(),
        exe: exe.into(),
        ..Default::default()
    }
}

fn widget_names(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .map(|item| match item {
            Item::Widget(w) => w.widget.as_str(),
            other => panic!("only widgets expected, got {other:?}"),
        })
        .collect()
}

#[test]
fn first_install_defaults_parse() {
    // `first_install` falls back to the bare defaults if this fails: it never may.
    let config: Config = toml::from_str(first::DEFAULTS).unwrap();
    let dock = &config.dock;
    assert_eq!(dock.mode, DockMode::Dodge);
    assert!(dock.top_bar && !dock.keep_up);
    assert_eq!(dock.theme, "anime-night");
    assert_eq!(dock.effects, Some(crate::theme::Preset::Manga));

    let known = |name: &str| crate::widgets::KNOWN.iter().any(|(n, _)| *n == name);
    let top = widget_names(&config.top_bar.items);
    assert_eq!(top, ["mic", "bluetooth", "cpu", "ram", "awake", "volume"]);
    for section in &config.sections {
        for name in widget_names(&section.items) {
            assert!(known(name), "unknown widget {name}");
            assert_ne!(
                name, "brightness",
                "user: not a default (desktops can't use it)"
            );
        }
    }
    let names: Vec<_> = config.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["dock settings", "Apps", "System", "Left"]);
    assert_eq!(config.sections.iter().filter(|s| s.running).count(), 1);
    assert!(config.sections[3].left);
}

#[test]
fn file_explorer_moves_to_the_front() {
    let explorer = Pin {
        app_id: "Microsoft.Windows.Explorer".into(),
        ..pin("File Explorer", "")
    };
    let pins = vec![pin("Edge", r"c:\edge.exe"), explorer];
    let out = first::explorer_first(pins, || panic!("already pinned: nothing to make"));
    let names: Vec<_> = out.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["File Explorer", "Edge"]);
}

#[test]
fn file_explorer_is_added_when_missing() {
    let pins = vec![pin("Edge", r"c:\edge.exe")];
    let out = first::explorer_first(pins, || pin("File Explorer", r"C:\WINDOWS\explorer.exe"));
    let names: Vec<_> = out.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["File Explorer", "Edge"]);
}

#[test]
fn first_install_puts_the_pins_in_apps() {
    // Explorer is in the list, so nothing touches the real Start menu / pins folder.
    let pins = vec![
        pin("Edge", r"c:\edge.exe"),
        pin("Explorer", r"C:\Windows\explorer.exe"),
    ];
    let config = first::first_install(pins);
    let apps = config.sections.iter().find(|s| s.running).unwrap();
    assert_eq!(apps.name, "Apps");
    let names: Vec<_> = apps.pins().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Explorer", "Edge"]);
    // And it survives a save / load as it'll be written.
    let text = toml::to_string_pretty(&config).unwrap();
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back.sections, config.sections);
    assert_eq!(back.top_bar, config.top_bar);
}
