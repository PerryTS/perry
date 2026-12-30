//! iOS 27 `NowPlaying` bridge, implemented in Swift by `PerryNowPlaying.swift`.
//!
//! The Swift symbols are looked up at run time because only iOS programs built
//! with a new enough SDK contain them. Everywhere else `publish` returns
//! `false` and the player uses `MPNowPlayingInfoCenter`.

#[cfg(target_os = "ios")]
use super::player;
use perry_ui::media::MediaState;
use std::ffi::CStr;
use std::sync::OnceLock;

/// State numbering shared with `PerryNowPlaying.swift`.
fn state_code(state: MediaState) -> i32 {
    match state {
        MediaState::Idle => 0,
        MediaState::Loading => 1,
        MediaState::Ready => 2,
        MediaState::Playing => 3,
        MediaState::Paused => 4,
        MediaState::Ended => 5,
        MediaState::Error => 6,
    }
}

type NowPlayingIsAvailable = unsafe extern "C" fn() -> i32;
type NowPlayingPublish = unsafe extern "C" fn(
    i64,
    *const u8,
    i32,
    *const u8,
    i32,
    *const u8,
    i32,
    *const u8,
    i32,
    i32,
    f64,
    f64,
);
type NowPlayingUpdate = unsafe extern "C" fn(i64, i32, f64, f64);
type NowPlayingRemove = unsafe extern "C" fn(i64);

static NOW_PLAYING_IS_AVAILABLE: OnceLock<Option<NowPlayingIsAvailable>> = OnceLock::new();
static NOW_PLAYING_PUBLISH: OnceLock<Option<NowPlayingPublish>> = OnceLock::new();
static NOW_PLAYING_UPDATE: OnceLock<Option<NowPlayingUpdate>> = OnceLock::new();
static NOW_PLAYING_REMOVE: OnceLock<Option<NowPlayingRemove>> = OnceLock::new();

fn dynamic_symbol<T: Copy>(cell: &OnceLock<Option<T>>, name: &CStr) -> Option<T> {
    *cell.get_or_init(|| unsafe {
        let raw = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        if raw.is_null() {
            None
        } else {
            // Mach-O function pointers have pointer width. `T` is one of the
            // concrete C function-pointer aliases above.
            Some(std::mem::transmute_copy::<*mut libc::c_void, T>(&raw))
        }
    })
}

fn now_playing_bridge_available() -> bool {
    dynamic_symbol(
        &NOW_PLAYING_IS_AVAILABLE,
        c"perry_swift_now_playing_is_available",
    )
    .is_some_and(|function| unsafe { function() != 0 })
}

/// What the lock screen shows of one player.
pub(super) struct NowPlaying<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub artwork: &'a str,
    pub state: MediaState,
    pub elapsed_time: f64,
    pub duration: f64,
}

pub(super) fn publish(handle: i64, now: &NowPlaying) -> bool {
    if !now_playing_bridge_available() {
        return false;
    }
    let Some(function) = dynamic_symbol(&NOW_PLAYING_PUBLISH, c"perry_swift_now_playing_publish")
    else {
        return false;
    };
    unsafe {
        function(
            handle,
            now.title.as_ptr(),
            now.title.len() as i32,
            now.artist.as_ptr(),
            now.artist.len() as i32,
            now.album.as_ptr(),
            now.album.len() as i32,
            now.artwork.as_ptr(),
            now.artwork.len() as i32,
            state_code(now.state),
            now.elapsed_time,
            now.duration,
        );
    }
    true
}

pub(super) fn update(handle: i64, state: MediaState, elapsed_time: f64, duration: f64) {
    if !now_playing_bridge_available() {
        return;
    }
    if let Some(function) = dynamic_symbol(&NOW_PLAYING_UPDATE, c"perry_swift_now_playing_update") {
        unsafe { function(handle, state_code(state), elapsed_time, duration) };
    }
}

pub(super) fn remove(handle: i64) {
    if !now_playing_bridge_available() {
        return;
    }
    if let Some(function) = dynamic_symbol(&NOW_PLAYING_REMOVE, c"perry_swift_now_playing_remove") {
        unsafe { function(handle) };
    }
}

/// Command callback used by the iOS 27 Swift `MediaSession` bridge.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_ios_now_playing_command(handle: i64, command: i32, value: f64) {
    match command {
        1 => player::play(handle as f64),
        2 => player::pause(handle as f64),
        3 => player::stop(handle as f64),
        4 => player::seek(handle as f64, value),
        _ => {}
    }
}
