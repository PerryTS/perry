//! What a player does whatever the system below: an [`Engine`] only carries out orders and says
//! how it is.

use super::{MediaState, Players};

/// The player of a system.
pub trait Engine {
    fn play(&self);

    /// Keep the position. Only for an engine that has been told to play.
    fn pause(&self);

    /// `seconds` is not negative.
    fn seek(&self, seconds: f64);

    /// From 0 to 1.
    fn set_volume(&self, volume: f64);

    /// Change the speed, now and for the next `play`. It does not start a paused player.
    fn set_rate(&self, rate: f64);

    /// In seconds.
    fn position(&self) -> f64;

    /// In seconds, and 0 while unknown or for a live stream.
    fn duration(&self) -> f64;

    fn activity(&self) -> Activity;

    /// Whether the system has said that playback ended since the last time it was asked.
    fn take_ended(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Loading,
    Playing,
    /// It has data and does not play.
    Still,
    Failed,
}

/// A player as of one poll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub state: MediaState,
    /// Whether `state` is another than in the poll before.
    pub changed: bool,
    pub position: f64,
    pub duration: f64,
}

pub(super) struct Player<N> {
    pub(super) native: N,
    /// As of the last poll.
    pub(super) state: MediaState,
    pub(super) duration: f64,
    /// Tells a player that is ready from one the program paused.
    has_started: bool,
    /// The system said so, and the program has not moved the player since.
    ended: bool,
    /// The next `play` starts again, because the last poll found the player at its end.
    replays: bool,
    pub(super) on_state_change: Option<f64>,
    pub(super) on_time_update: Option<f64>,
}

impl<N: Engine> Player<N> {
    pub(super) fn new(native: N) -> Self {
        Self {
            native,
            state: MediaState::Loading,
            duration: 0.0,
            has_started: false,
            ended: false,
            replays: false,
            on_state_change: None,
            on_time_update: None,
        }
    }

    fn play(&mut self) {
        if self.replays {
            self.seek(0.0);
        }
        self.native.play();
        self.has_started = true;
    }

    fn pause(&mut self) {
        if self.has_started {
            self.native.pause();
        }
    }

    fn stop(&mut self) {
        self.pause();
        self.seek(0.0);
        self.has_started = false;
    }

    fn seek(&mut self, seconds: f64) {
        self.native.seek(seconds.max(0.0));
        self.native.take_ended();
        self.ended = false;
        self.replays = false;
    }

    pub(super) fn sample(&mut self) -> Sample {
        if self.duration == 0.0 {
            self.duration = self.native.duration().max(0.0);
        }
        self.ended |= self.native.take_ended();
        let position = self.native.position();
        // The notification of the system does not always arrive.
        let at_end = self.has_started && self.duration > 0.25 && position >= self.duration - 0.25;
        let state = match self.native.activity() {
            Activity::Failed => MediaState::Error,
            _ if self.ended || at_end => MediaState::Ended,
            Activity::Loading => MediaState::Loading,
            Activity::Playing => MediaState::Playing,
            Activity::Still if self.has_started => MediaState::Paused,
            Activity::Still => MediaState::Ready,
        };
        self.replays = state == MediaState::Ended;
        Sample {
            state,
            changed: std::mem::replace(&mut self.state, state) != state,
            position,
            duration: self.duration,
        }
    }
}

impl<N: Engine> Players<N> {
    /// After the end, play again from the start.
    pub fn play(&self, handle: f64) {
        self.with_mut(handle, Player::play);
    }

    pub fn pause(&self, handle: f64) {
        self.with_mut(handle, Player::pause);
    }

    pub fn toggle(&self, handle: f64) {
        match self.state(handle) {
            MediaState::Playing => self.pause(handle),
            _ => self.play(handle),
        }
    }

    /// Pause at the start.
    pub fn stop(&self, handle: f64) {
        self.with_mut(handle, Player::stop);
    }

    pub fn seek(&self, handle: f64, seconds: f64) {
        self.with_mut(handle, |player| player.seek(seconds));
    }

    pub fn set_volume(&self, handle: f64, volume: f64) {
        self.with(handle, |native| native.set_volume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_rate(&self, handle: f64, rate: f64) {
        self.with(handle, |native| native.set_rate(rate));
    }

    pub fn position(&self, handle: f64) -> f64 {
        self.with(handle, |native| native.position()).unwrap_or(0.0)
    }
}

/// The functions of a `perry/media` backend that only forward to its [`Players`]. The backend
/// writes `create_player`, `destroy` and `set_now_playing`.
#[macro_export]
macro_rules! media_player {
    ($players:ident) => {
        pub fn play(handle: f64) {
            $players.with(|players| players.play(handle));
        }

        pub fn pause(handle: f64) {
            $players.with(|players| players.pause(handle));
        }

        pub fn stop(handle: f64) {
            $players.with(|players| players.stop(handle));
        }

        pub fn seek(handle: f64, seconds: f64) {
            $players.with(|players| players.seek(handle, seconds));
        }

        pub fn set_volume(handle: f64, volume: f64) {
            $players.with(|players| players.set_volume(handle, volume));
        }

        pub fn set_rate(handle: f64, rate: f64) {
            $players.with(|players| players.set_rate(handle, rate));
        }

        pub fn get_current_time(handle: f64) -> f64 {
            $players.with(|players| players.position(handle))
        }

        pub fn get_duration(handle: f64) -> f64 {
            $players.with(|players| players.duration(handle))
        }

        pub fn get_state(handle: f64) -> i64 {
            $players.with(|players| players.state_string(handle))
        }

        pub fn is_playing(handle: f64) -> f64 {
            $players.with(|players| players.is_playing(handle))
        }

        pub fn on_state_change(handle: f64, closure: f64) {
            $players.with(|players| players.on_state_change(handle, closure));
        }

        pub fn on_time_update(handle: f64, closure: f64) {
            $players.with(|players| players.on_time_update(handle, closure));
        }

        pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
            $players.with(|players| players.scan_gc_roots(visitor));
        }
    };
}
