//! Listening to Windows' media sessions (5.6) — the same source as the media card in Windows'
//! volume flyout. Apps that play media (Spotify, browsers, the Media Player) report to it what
//! they play; Windows picks the "current" one.
//!
//! Event-driven: Windows calls our handlers (on its thread pool, not the UI thread) when the
//! current session changes, when its track changes, or when it plays / pauses. A handler reads
//! the new facts there and stores them in `Watch::state`; then `widgets::wake()` asks the dock
//! to update the widget, which only copies them. So the UI thread never waits on another app,
//! and nothing runs while nothing changes.
//!
//! Rust notes:
//!  - `Arc<Watch>` = shared ownership across threads (the widget and Windows' threads); the
//!    handlers only keep a `Weak` — a pointer that doesn't keep the watch alive — so removing
//!    the widget really frees it (no cycle: watch → handler → watch).
//!  - `Mutex<State>`: one thread at a time. It's never held while calling into another app
//!    (we clone the session out first), only for quick reads and writes.

use std::sync::{Arc, Mutex, MutexGuard, Weak};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use super::{Command, Play, Playing};
use crate::widgets::wake;

pub struct Watch {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Windows' session manager, and our CurrentSessionChanged registration on it.
    manager: Option<(Manager, i64)>,
    /// The current session, and our (track changed, playback changed) registrations on it.
    session: Option<(Session, i64, i64)>,
    /// Counts session switches, so a slow read of the previous session (track info arrives
    /// asynchronously) can't overwrite the new one's.
    generation: u64,
    /// What's playing, as last read.
    playing: Playing,
}

/// The watch all media widgets share (most people will have one, but two cost nothing extra).
static SHARED: Mutex<Weak<Watch>> = Mutex::new(Weak::new());

impl Watch {
    /// The running watch, or a new one. Starting is asynchronous: Windows hands us its session
    /// manager a moment later, and the first facts follow.
    pub fn shared() -> Arc<Watch> {
        let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(watch) = shared.upgrade() {
            return watch;
        }
        let watch = Arc::new(Watch {
            state: Mutex::default(),
        });
        *shared = Arc::downgrade(&watch);
        let weak = Arc::downgrade(&watch);
        let started = Manager::RequestAsync().and_then(|op| {
            op.when(move |manager| match (weak.upgrade(), manager) {
                (Some(watch), Ok(manager)) => watch.attach(manager),
                (_, Err(e)) => eprintln!("media: no session manager ({e})"),
                _ => {} // the widget was removed meanwhile
            })
        });
        if let Err(e) = started {
            eprintln!("media: can't ask for the session manager ({e})");
        }
        watch
    }

    /// What's playing (a copy, for the widget).
    pub fn playing(&self) -> Playing {
        self.lock().playing.clone()
    }

    /// Press a button on the current session. Doesn't wait: the app answers by changing its
    /// playback state, which comes back to us as an event.
    pub fn send(&self, command: Command) {
        let Some(session) = self.session() else {
            return;
        };
        let sent = match command {
            Command::Previous => session.TrySkipPreviousAsync(),
            Command::PlayPause => session.TryTogglePlayPauseAsync(),
            Command::Next => session.TrySkipNextAsync(),
        };
        // Dropping the pending operation doesn't cancel it; we just don't need its answer.
        if let Err(e) = sent {
            eprintln!("media: {command:?} failed ({e})");
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A handler that panicked mid-update leaves at worst stale facts: carry on.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn session(&self) -> Option<Session> {
        self.lock().session.as_ref().map(|(s, ..)| s.clone())
    }

    /// We got the session manager: follow its current session from now on.
    fn attach(self: &Arc<Self>, manager: Manager) {
        let weak = Arc::downgrade(self);
        let handler = TypedEventHandler::new(move |_, _| {
            if let Some(watch) = weak.upgrade() {
                watch.follow_current();
            }
            Ok(())
        });
        match manager.CurrentSessionChanged(&handler) {
            Ok(token) => self.lock().manager = Some((manager, token)),
            Err(e) => {
                eprintln!("media: can't watch sessions ({e})");
                return;
            }
        }
        self.follow_current();
    }

    /// Windows' current session changed (or we just started): listen to the new one instead.
    fn follow_current(self: &Arc<Self>) {
        {
            let mut state = self.lock();
            let Some((manager, _)) = &state.manager else {
                return;
            };
            // An error here just means "no session" (nothing is playing anywhere).
            let current = manager.GetCurrentSession().ok();
            if current.as_ref() == state.session.as_ref().map(|(s, ..)| s) {
                return; // the same one
            }
            if let Some((old, track, playback)) = state.session.take() {
                let _ = old.RemoveMediaPropertiesChanged(track);
                let _ = old.RemovePlaybackInfoChanged(playback);
            }
            state.generation += 1;
            if let Some(session) = current {
                state.session = self.listen(session);
            }
        }
        self.read_track();
        self.read_playback();
    }

    /// Register for the session's track and playback changes.
    fn listen(self: &Arc<Self>, session: Session) -> Option<(Session, i64, i64)> {
        let weak = Arc::downgrade(self);
        let track = session
            .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                if let Some(watch) = weak.upgrade() {
                    watch.read_track();
                }
                Ok(())
            }))
            .ok()?;
        let weak = Arc::downgrade(self);
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            if let Some(watch) = weak.upgrade() {
                watch.read_playback();
            }
            Ok(())
        }));
        match playback {
            Ok(playback) => Some((session, track, playback)),
            Err(_) => {
                let _ = session.RemoveMediaPropertiesChanged(track);
                None
            }
        }
    }

    /// Re-read the title and artist. Windows answers asynchronously (it asks the app).
    fn read_track(self: &Arc<Self>) {
        let (session, generation) = {
            let state = self.lock();
            (
                state.session.as_ref().map(|(s, ..)| s.clone()),
                state.generation,
            )
        };
        let Some(session) = session else {
            self.store(generation, |p| *p = Playing::default());
            return;
        };
        let weak = Arc::downgrade(self);
        let asked = session.TryGetMediaPropertiesAsync().and_then(|op| {
            op.when(move |props| {
                let Some(watch) = weak.upgrade() else {
                    return;
                };
                let (title, artist) = props.map_or_else(
                    |_| (String::new(), String::new()),
                    |p| {
                        let text = |s: windows::core::Result<windows::core::HSTRING>| {
                            s.map(|s| s.to_string_lossy().trim().to_owned())
                                .unwrap_or_default()
                        };
                        (text(p.Title()), text(p.Artist()))
                    },
                );
                watch.store(generation, |p| {
                    p.title = title;
                    p.artist = artist;
                });
            })
        });
        if let Err(e) = asked {
            eprintln!("media: can't read the track ({e})");
        }
    }

    /// Re-read playing / paused and which buttons the app allows (a quick, direct answer).
    fn read_playback(&self) {
        let (session, generation) = {
            let state = self.lock();
            (
                state.session.as_ref().map(|(s, ..)| s.clone()),
                state.generation,
            )
        };
        let read = session.and_then(|s| {
            let info = s.GetPlaybackInfo().ok()?;
            let play = match info.PlaybackStatus().ok()? {
                Status::Playing => Play::Playing,
                Status::Closed => Play::Nothing,
                _ => Play::Paused, // stopped, opened, changing track: shown like paused
            };
            let controls = info.Controls().ok()?;
            let allowed = |b: windows::core::Result<bool>| b.unwrap_or(false);
            Some((
                play,
                [
                    allowed(controls.IsPreviousEnabled()),
                    allowed(controls.IsPlayPauseToggleEnabled())
                        || allowed(controls.IsPlayEnabled())
                        || allowed(controls.IsPauseEnabled()),
                    allowed(controls.IsNextEnabled()),
                ],
            ))
        });
        self.store(generation, |p| match read {
            Some((play, buttons)) => {
                p.play = play;
                p.buttons = buttons;
            }
            None => *p = Playing::default(),
        });
    }

    /// Change what's playing (if `generation` is still the current session) and wake the
    /// dock if that changed anything.
    fn store(&self, generation: u64, change: impl FnOnce(&mut Playing)) {
        let mut state = self.lock();
        if state.generation != generation {
            return; // read from a session we've since left
        }
        let before = state.playing.clone();
        change(&mut state.playing);
        if state.playing != before {
            drop(state);
            wake();
        }
    }
}

impl Drop for Watch {
    /// The last media widget is gone: stop listening (Windows would otherwise keep calling
    /// handlers that do nothing).
    fn drop(&mut self) {
        let state = self.state.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some((session, track, playback)) = state.session.take() {
            let _ = session.RemoveMediaPropertiesChanged(track);
            let _ = session.RemovePlaybackInfoChanged(playback);
        }
        if let Some((manager, token)) = state.manager.take() {
            let _ = manager.RemoveCurrentSessionChanged(token);
        }
    }
}
