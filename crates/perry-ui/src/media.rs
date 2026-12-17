//! The player registry behind `perry/media`, shared by every native backend.
//!
//! A backend keeps one [`Players`] on its UI thread, holding its [`Engine`], and calls
//! [`Players::poll`] about ten times a second.

mod engine;

pub use engine::{Activity, Engine, Sample};

use std::cell::RefCell;

use perry_ffi::{GcRootVisitor, JsThis};

use crate::slots::Slots;
use engine::Player;

unsafe extern "C" {
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_closure_call1(closure: *const u8, this: JsThis, arg: f64) -> f64;
    fn js_closure_call2(closure: *const u8, this: JsThis, a: f64, b: f64) -> f64;
    fn js_string_new_sso(data: *const u8, len: u32) -> f64;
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

/// Every method releases the registry before it runs JS, so a callback may
/// call any `perry/media` function and a collection may visit the callbacks.
pub struct Players<N>(RefCell<Slots<Player<N>>>);

impl<N: Engine> Default for Players<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<N: Engine> Players<N> {
    pub const fn new() -> Self {
        Self(RefCell::new(Slots::new()))
    }

    pub fn insert(&self, native: N) -> i64 {
        self.0.borrow_mut().insert(Player::new(native))
    }

    pub fn remove(&self, handle: f64) -> Option<N> {
        Some(self.0.borrow_mut().remove(handle as i64)?.native)
    }

    pub fn with<R>(&self, handle: f64, f: impl FnOnce(&mut N) -> R) -> Option<R> {
        self.with_mut(handle, |player| f(&mut player.native))
    }

    fn read<R>(&self, handle: f64, f: impl FnOnce(&Player<N>) -> R) -> Option<R> {
        self.0.borrow().get(handle as i64).map(f)
    }

    fn with_mut<R>(&self, handle: f64, f: impl FnOnce(&mut Player<N>) -> R) -> Option<R> {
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

    pub fn state(&self, handle: f64) -> MediaState {
        self.read(handle, |p| p.state).unwrap_or(MediaState::Idle)
    }

    /// The state's name as a raw runtime string.
    pub fn state_string(&self, handle: f64) -> i64 {
        perry_ffi::alloc_string(self.state(handle).as_str()).as_raw() as i64
    }

    pub fn is_playing(&self, handle: f64) -> f64 {
        f64::from(self.state(handle) == MediaState::Playing)
    }

    pub fn duration(&self, handle: f64) -> f64 {
        self.read(handle, |p| p.duration).unwrap_or(0.0)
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

    /// Read each player, show it to `observe`, and report the changes to its callbacks. `observe`
    /// runs with the registry borrowed.
    pub fn poll(&self, mut observe: impl FnMut(i64, &mut N, &Sample)) {
        let handles: Vec<i64> = self.0.borrow().iter().map(|(handle, _)| handle).collect();
        for handle in handles {
            let key = handle as f64;
            let Some(sample) = self.with_mut(key, |player| {
                let sample = player.sample();
                observe(handle, &mut player.native, &sample);
                sample
            }) else {
                continue;
            };
            let Sample {
                state,
                changed,
                position,
                duration,
            } = sample;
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
                    unsafe { js_closure_call2(closure, JsThis::UNDEFINED, position, duration) };
                }
            }
        }
    }

    /// Run the work already queued for JS if the player has the callback.
    fn pump_for(&self, handle: f64, callback: impl FnOnce(&Player<N>) -> Option<f64>) -> bool {
        let wanted = self.read(handle, callback).flatten().is_some();
        if wanted {
            crate::js::pump();
        }
        wanted
    }

    /// The callback's address, valid until the next allocation: read it last.
    fn closure(
        &self,
        handle: f64,
        callback: impl FnOnce(&Player<N>) -> Option<f64>,
    ) -> Option<*const u8> {
        let callback = self.read(handle, callback).flatten()?;
        Some(unsafe { js_nanbox_get_pointer(callback) } as *const u8)
    }
}

#[cfg(test)]
mod tests;
