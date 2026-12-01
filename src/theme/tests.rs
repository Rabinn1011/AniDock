use super::*;

#[test]
fn default_theme_is_todays_look() {
    let t = default_theme();
    assert_eq!(t.colours.ink, Hex(0xFFFFFF));
    assert_eq!(t.colours.bar, Hex(0x1E1E2A));
    assert_eq!(t.shape.bar_radius, 18.0);
    assert_eq!(t.text.font, "Segoe UI");
    assert_eq!(t.effects.preset, Preset::Subtle);
}

#[test]
fn a_file_lists_only_what_it_changes() {
    let t = file::merged_for_test("[colours]\naccent = \"#FF00AA\"\n[shape]\nbar_radius = 4\n")
        .unwrap();
    assert_eq!(t.colours.accent, Hex(0xFF00AA));
    assert_eq!(t.shape.bar_radius, 4.0);
    // The rest is the default's.
    assert_eq!(t.colours.ink, default_theme().colours.ink);
    assert_eq!(t.text, default_theme().text);
}

#[test]
fn typos_and_bad_colours_are_errors_that_say_so() {
    let e = file::merged_for_test("[colours]\naccnet = \"#FF00AA\"\n").unwrap_err();
    assert!(e.contains("accnet"), "{e}");
    let e = file::merged_for_test("[colours]\naccent = \"red\"\n").unwrap_err();
    assert!(e.contains("#FFB02E"), "{e}");
    let e = file::merged_for_test("[effects]\npreset = \"loud\"\n").unwrap_err();
    assert!(e.contains("loud"), "{e}");
}

#[test]
fn light_backdrop_colours_given_or_darker() {
    let mut t = default_theme();
    t.colours.good_on_light = Some(Hex(0x008800));
    let p = Palette::of(&t);
    assert_eq!(p.light[Role::Ink as usize], 0x16161E);
    assert_eq!(p.light[Role::Good as usize], 0x008800);
    // Not given: 72 % of the colour.
    assert_eq!(p.light[Role::Accent as usize], darken(0x8AB4FF));
    assert_eq!(darken(0xFFFFFF), 0xB8B8B8);
}

#[test]
fn radii_stay_drawable() {
    let mut t = default_theme();
    t.shape.bar_radius = 100.0;
    t.shape.tile_radius = -3.0;
    let p = Palette::of(&t);
    assert_eq!(p.bar_radius, MAX_BAR_RADIUS);
    assert_eq!(p.tile_radius, 0.0);
}

#[test]
fn setting_a_theme_moves_the_stamp_once() {
    let before = stamp();
    let mut t = default_theme();
    t.colours.accent = Hex(0x123456);
    assert!(set(t.clone()));
    assert_ne!(stamp(), before);
    assert_eq!(rgb(Role::Accent), 0x123456);
    let after = stamp();
    assert!(!set(t)); // the same theme again: nothing to redraw
    assert_eq!(stamp(), after);
}

#[test]
fn the_built_in_anime_themes_load() {
    for name in ["anime-night", "anime-paper"] {
        let t = file::load(name).unwrap_or_else(|p| panic!("{name}: {}", p.text));
        assert_eq!(t.effects.preset, Preset::Anime, "{name}");
        assert!(
            t.surface.edge_width > 0.0 && t.surface.tone > 0.0,
            "{name}: manga surface"
        );
        // What they don't set is the default's.
        assert_eq!(t.effects.aura, default_theme().effects.aura, "{name}");
    }
    let names = file::names();
    assert_eq!(&names[..3], ["default", "anime-night", "anime-paper"]);
}

#[test]
fn the_default_surface_is_plain() {
    let s = Palette::of(&default_theme()).surface;
    assert_eq!(
        (s.fill, s.edge_width, s.tone, s.shade),
        (0.0, 0.0, 0.0, 0.0)
    );
}
