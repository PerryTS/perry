//! The player registry behind `perry/media`, shared by every native backend.
//!
//! A backend keeps one [`Players`] on its UI thread, holding its native player
//! type, and calls [`Players::poll`] about ten times a second.

use std::cell::RefCell;

use perry_ffi::{GcRootVisitor, JsThis};

use crate::slots::Slots;

unsafe extern "C" {
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_closure_call1(closure: *const u8, this: JsThis, arg: f64) -> f64;
    fn js_closure_call2(closure: *const u8, this: JsThis, a: f64, b: f64) -> f64;
    fn js_string_new_sso(data: *const u8, len: u32) -> f64;
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MediaState {
    Idle,
    Loading,
    Ready,
    Playing,
    Paused,
    Ended,
    Error,
}

impl MediaState {
    fn as_str(self) -> &'static str {
        match self {
            MediaState::Idle => "idle",
            MediaState::Loading => "loading",
            MediaState::Ready => "ready",
            MediaState::Playing => "playing",
            MediaState::Paused => "paused",
            MediaState::Ended => "ended",
            MediaState::Error => "error",
        }
    }
}

pub struct Player<N> {
    pub native: N,
    /// As of the last poll.
    pub state: MediaState,
    /// Tells a player that is ready from one the program paused.
    pub has_started: bool,
    /// 0 while unknown, and always for a live stream.
    pub duration_seconds: f64,
    on_state_change: Option<f64>,
    on_time_update: Option<f64>,
}

impl<N> Player<N> {
    /// Whether playback is within the last quarter second, for when the
    /// system's own end notification does not arrive.
    pub fn at_end(&self, current_seconds: f64) -> bool {
        self.has_started
            && self.duration_seconds > 0.25
            && current_seconds >= self.duration_seconds - 0.25
    }
}

/// Every method releases the registry before it runs JS, so a callback may
/// call any `perry/media` function and a collection may visit the callbacks.
pub struct Players<N>(RefCell<Slots<Player<N>>>);

impl<N> Default for Players<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<N> Players<N> {
    pub const fn new() -> Self {
        Self(RefCell::new(Slots::new()))
    }

    pub fn insert(&self, native: N) -> i64 {
        self.0.borrow_mut().insert(Player {
            native,
            state: MediaState::Loading,
            has_started: false,
            duration_seconds: 0.0,
            on_state_change: None,
            on_time_update: None,
        })
    }

    pub fn remove(&self, handle: f64) -> Option<N> {
        Some(self.0.borrow_mut().remove(handle as i64)?.native)
    }

    pub fn with<R>(&self, handle: f64, f: impl FnOnce(&Player<N>) -> R) -> Option<R> {
        self.0.borrow().get(handle as i64).map(f)
    }

    pub fn with_mut<R>(&self, handle: f64, f: impl FnOnce(&mut Player<N>) -> R) -> Option<R> {
        self.0.borrow_mut().get_mut(handle as i64).map(f)
    }

    /// The player that system media controls act on.
    pub fn first_handle(&self) -> Option<f64> {
        self.0
            .borrow()
            .iter()
            .next()
            .map(|(handle, _)| handle as f64)
    }

    pub fn for_each(&self, mut f: impl FnMut(&Player<N>)) {
        for (_, player) in self.0.borrow().iter() {
            f(player);
        }
    }

    pub fn state(&self, handle: f64) -> MediaState {
        self.with(handle, |p| p.state).unwrap_or(MediaState::Idle)
    }

    /// The state's name as a raw runtime string.
    pub fn state_string(&self, handle: f64) -> i64 {
        perry_ffi::alloc_string(self.state(handle).as_str()).as_raw() as i64
    }

    pub fn is_playing(&self, handle: f64) -> f64 {
        f64::from(self.state(handle) == MediaState::Playing)
    }

    pub fn duration(&self, handle: f64) -> f64 {
        self.with(handle, |p| p.duration_seconds.max(0.0))
            .unwrap_or(0.0)
    }

    pub fn on_state_change(&self, handle: f64, closure: f64) {
        self.with_mut(handle, |p| p.on_state_change = Some(closure));
    }

    pub fn on_time_update(&self, handle: f64, closure: f64) {
        self.with_mut(handle, |p| p.on_time_update = Some(closure));
    }

    pub fn scan_gc_roots(&self, visitor: &mut GcRootVisitor<'_>) {
        let mut players = self.0.borrow_mut();
        for player in players.iter_mut() {
            for callback in [&mut player.on_state_change, &mut player.on_time_update] {
                if let Some(callback) = callback {
                    visitor.visit_nanbox_f64_slot(callback);
                }
            }
        }
    }

    /// Read each player through `sample`, which returns its state and position
    /// in seconds, and report the changes to its callbacks. `sample` runs with
    /// the registry borrowed and `player.state` still holding the old state.
    pub fn poll(&self, mut sample: impl FnMut(i64, &mut Player<N>) -> (MediaState, f64)) {
        let handles: Vec<i64> = self.0.borrow().iter().map(|(handle, _)| handle).collect();
        for handle in handles {
            let key = handle as f64;
            let Some((state, changed, current, duration)) = self.with_mut(key, |player| {
                let (state, current) = sample(handle, player);
                let changed = std::mem::replace(&mut player.state, state) != state;
                (state, changed, current, player.duration_seconds)
            }) else {
                continue;
            };
            if changed && self.pump_for(key, |p| p.on_state_change) {
                let name = state.as_str();
                let name = unsafe { js_string_new_sso(name.as_ptr(), name.len() as u32) };
                if let Some(closure) = self.closure(key, |p| p.on_state_change) {
                    unsafe { js_closure_call1(closure, JsThis::UNDEFINED, name) };
                }
            }
            if matches!(state, MediaState::Playing | MediaState::Loading)
                && self.pump_for(key, |p| p.on_time_update)
            {
                if let Some(closure) = self.closure(key, |p| p.on_time_update) {
                    unsafe { js_closure_call2(closure, JsThis::UNDEFINED, current, duration) };
                }
            }
        }
    }

    /// Run the work already queued for JS if the player has the callback.
    fn pump_for(&self, handle: f64, callback: impl FnOnce(&Player<N>) -> Option<f64>) -> bool {
        let wanted = self.with(handle, callback).flatten().is_some();
        if wanted {
            unsafe {
                js_run_stdlib_pump();
                js_promise_run_microtasks();
            }
        }
        wanted
    }

    /// The callback's address, valid until the next allocation: read it last.
    fn closure(
        &self,
        handle: f64,
        callback: impl FnOnce(&Player<N>) -> Option<f64>,
    ) -> Option<*const u8> {
        let callback = self.with(handle, callback).flatten()?;
        Some(unsafe { js_nanbox_get_pointer(callback) } as *const u8)
    }
}

#[cfg(test)]
mod tests;
