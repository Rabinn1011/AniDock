//! Unit tests for the media widget's buttons and hover text (no Windows calls: `Media`'s watch
//! only starts on the first update).

use super::*;

fn showing(play: Play, buttons: [bool; 3]) -> Media {
    Media {
        watch: None,
        shown: Playing {
            title: "Blue Hour".into(),
            artist: "Lumen".into(),
            play,
            buttons,
        },
    }
}

#[test]
fn clicks_find_their_button() {
    let m = showing(Play::Playing, [true; 3]);
    assert_eq!(m.command_at(5.0), Some(Command::Previous));
    assert_eq!(m.command_at(BUTTON + 5.0), Some(Command::PlayPause));
    assert_eq!(m.command_at(2.0 * BUTTON + 5.0), Some(Command::Next));
    assert_eq!(
        m.command_at(WIDTH - 10.0),
        Some(Command::PlayPause),
        "the title plays / pauses"
    );
}

#[test]
fn buttons_the_app_doesnt_allow_do_nothing() {
    let m = showing(Play::Paused, [false, true, true]);
    assert_eq!(m.command_at(5.0), None, "no previous track");
    let nothing = showing(Play::Nothing, [true; 3]);
    assert_eq!(nothing.command_at(BUTTON + 5.0), None, "nothing playing");
}

#[test]
fn hover_names_the_track() {
    assert_eq!(
        showing(Play::Playing, [true; 3]).hover().as_deref(),
        Some("Blue Hour — Lumen")
    );
    assert_eq!(
        showing(Play::Paused, [true; 3]).hover().as_deref(),
        Some("Blue Hour — Lumen   (paused)")
    );
    assert_eq!(Media::default().hover().as_deref(), Some("Nothing playing"));
}
