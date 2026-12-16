//! Streaming media playback (`perry/media`) — AVPlayer-backed.
//!
//! Implements the receiver-less FFI surface declared in
//! `crates/perry-dispatch/src/lib.rs::PERRY_MEDIA_TABLE` and called from
//! TypeScript via `import { createPlayer, play, … } from "perry/media"`.
//!
//! Architecture:
//!
//! - Each `createPlayer(url)` returns a handle into `PLAYERS`.
//! - Playback uses `AVPlayer` + `AVPlayerItem(URL:)`. AVPlayer handles
//!   network buffering, codec dispatch, and seek/rate control natively.
//! - State changes are surfaced by polling `timeControlStatus` +
//!   `currentItem.status` + an "ended" flag set from
//!   `AVPlayerItemDidPlayToEndTimeNotification`. A 10 Hz `NSTimer` drives
//!   both the state-change callback (on transition) and the time-update
//!   callback (every tick while playing/loading).
//! - Now Playing metadata uses the Swift `MediaSession` bridge where it exists
//!   (`now_playing.rs`), and otherwise `MPNowPlayingInfoCenter` with
//!   `MPRemoteCommandCenter` for the lock-screen, Touch Bar and Siri Remote
//!   controls.
//! - On watchOS, audio continues while the screen sleeps only when Info.plist
//!   declares the `audio` mode under `WKBackgroundModes`, which
//!   `[watchos] background_audio = true` in `perry.toml` does.

use super::now_playing;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use perry_ui::media::{MediaState, Player, Players};
use std::cell::RefCell;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ffi::{
    class_addMethod, objc_allocateClassPair, objc_getClass, objc_registerClassPair,
    sel_registerName,
};

struct AvPlayer {
    player: Retained<AnyObject>,
    /// Identifies the player in the end-of-playback notification.
    item: Retained<AnyObject>,
    /// Set by the AVPlayerItemDidPlayToEndTimeNotification observer.
    ended: AtomicBool,
}

thread_local! {
    static PLAYERS: Players<AvPlayer> = const { Players::new() };
    static POLL_TIMER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static POLL_TIMER_TARGET: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static POLL_CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
    static REMOTE_COMMAND_CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
    /// Single delegate target shared across all players for AVPlayerItem
    /// end-of-playback notifications.
    static END_OBSERVER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static END_OBSERVER_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
}

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    PLAYERS.with(|p| p.scan_gc_roots(visitor));
}

// ---------------------------------------------------------------------------
// String helpers
// ---------------------------------------------------------------------------

use perry_ffi::copy_string_from_raw as str_from_header;

fn nsstring(s: &str) -> Retained<objc2_foundation::NSString> {
    objc2_foundation::NSString::from_str(s)
}

// ---------------------------------------------------------------------------
// Public FFI — called from `crates/perry-ui-macos/src/lib.rs` thunks
// ---------------------------------------------------------------------------

/// Everywhere but macOS, which has no AVAudioSession, AVPlayer stays silent
/// until a session with category Playback is active. Activates once per process.
#[cfg(not(target_os = "macos"))]
unsafe fn ensure_audio_session_active() {
    static mut DONE: bool = false;
    if DONE {
        return;
    }
    DONE = true;
    let session_cls = match AnyClass::get(c"AVAudioSession") {
        Some(c) => c,
        None => return,
    };
    let session: *mut AnyObject = msg_send![session_cls, sharedInstance];
    if session.is_null() {
        return;
    }
    let category = nsstring("AVAudioSessionCategoryPlayback");
    let mut error: *mut AnyObject = std::ptr::null_mut();
    let _: bool = msg_send![session, setCategory: &*category, error: &mut error];
    error = std::ptr::null_mut();
    let _: bool = msg_send![session, setActive: true, error: &mut error];
}

pub fn create_player(url_ptr: *const u8) -> i64 {
    let url_str = unsafe { str_from_header(url_ptr) };
    if url_str.is_empty() {
        return 0;
    }

    unsafe {
        #[cfg(not(target_os = "macos"))]
        ensure_audio_session_active();

        // NSURL.URLWithString: — accepts http(s), file://, etc.
        let nsurl_cls = match AnyClass::get(c"NSURL") {
            Some(c) => c,
            None => return 0,
        };
        let url_ns = nsstring(&url_str);
        let url: *mut AnyObject = msg_send![nsurl_cls, URLWithString: &*url_ns];
        if url.is_null() {
            return 0;
        }

        let item_cls = match AnyClass::get(c"AVPlayerItem") {
            Some(c) => c,
            None => return 0,
        };
        let item: Retained<AnyObject> = msg_send![item_cls, playerItemWithURL: url];

        let player_cls = match AnyClass::get(c"AVPlayer") {
            Some(c) => c,
            None => return 0,
        };
        let player: Retained<AnyObject> = msg_send![player_cls, playerWithPlayerItem: &*item];

        // Subscribe this item to the end-of-playback notification stream
        // (the observer is shared across all players — it dispatches to the
        // right entry by AVPlayerItem identity).
        register_end_observer(&item);

        let native = AvPlayer {
            player,
            item,
            ended: AtomicBool::new(false),
        };

        let handle = PLAYERS.with(|p| p.insert(native));

        // Spin up the global poll timer if it isn't already running.
        ensure_poll_timer();

        handle
    }
}

pub fn play(handle: f64) {
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            unsafe {
                let _: () = msg_send![&*entry.native.player, play];
            }
            entry.has_started = true;
        })
    });
}

pub fn pause(handle: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| unsafe {
            let _: () = msg_send![&*entry.native.player, pause];
        })
    });
}

pub fn stop(handle: f64) {
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            unsafe {
                let _: () = msg_send![&*entry.native.player, pause];
                seek_to(&entry.native.player, 0.0);
            }
            entry.has_started = false;
        })
    });
}

pub fn seek(handle: f64, seconds: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| unsafe {
            seek_to(&entry.native.player, seconds)
        })
    });
}

pub fn set_volume(handle: f64, volume: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| unsafe {
            let _: () = msg_send![&*entry.native.player, setVolume: volume.clamp(0.0, 1.0) as f32];
        })
    });
}

pub fn set_rate(handle: f64, rate: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| unsafe {
            let _: () = msg_send![&*entry.native.player, setRate: rate as f32];
        })
    });
}

pub fn get_current_time(handle: f64) -> f64 {
    PLAYERS
        .with(|p| {
            p.with(handle, |entry| unsafe {
                current_time_seconds(&entry.native.player)
            })
        })
        .unwrap_or(0.0)
}

pub fn get_duration(handle: f64) -> f64 {
    PLAYERS.with(|p| p.duration(handle))
}

pub fn get_state(handle: f64) -> i64 {
    PLAYERS.with(|p| p.state_string(handle))
}

pub fn is_playing(handle: f64) -> f64 {
    PLAYERS.with(|p| p.is_playing(handle))
}

pub fn on_state_change(handle: f64, closure: f64) {
    PLAYERS.with(|p| p.on_state_change(handle, closure));
}

pub fn on_time_update(handle: f64, closure: f64) {
    PLAYERS.with(|p| p.on_time_update(handle, closure));
}

pub fn set_now_playing(
    handle: f64,
    title_ptr: *const u8,
    artist_ptr: *const u8,
    album_ptr: *const u8,
    artwork_ptr: *const u8,
) {
    let title = unsafe { str_from_header(title_ptr) };
    let artist = unsafe { str_from_header(artist_ptr) };
    let album = unsafe { str_from_header(album_ptr) };
    let artwork = unsafe { str_from_header(artwork_ptr) };

    let snapshot = PLAYERS.with(|p| {
        p.with(handle, |entry| {
            let elapsed_time = unsafe { current_time_seconds(&entry.native.player) };
            (entry.state, elapsed_time, entry.duration_seconds)
        })
    });
    if let Some((state, elapsed_time, duration)) = snapshot {
        if now_playing::publish(
            handle as i64,
            &title,
            &artist,
            &album,
            &artwork,
            state,
            elapsed_time,
            duration,
        ) {
            // Apple explicitly forbids mixing NowPlaying with the legacy
            // MediaPlayer now-playing APIs in one local session.
            return;
        }
    }

    // MPNowPlayingInfoCenter is process-wide, so the most recent call wins
    // here; the bridge above is handle-scoped.
    unsafe {
        let center_cls = match AnyClass::get(c"MPNowPlayingInfoCenter") {
            Some(c) => c,
            None => return,
        };
        let center: *mut AnyObject = msg_send![center_cls, defaultCenter];
        if center.is_null() {
            return;
        }

        let dict_cls = AnyClass::get(c"NSMutableDictionary").unwrap();
        let dict: Retained<AnyObject> = msg_send![dict_cls, new];

        if !title.is_empty() {
            // MPMediaItemPropertyTitle = "title"
            let _: () =
                msg_send![&*dict, setObject: &*nsstring(&title), forKey: &*nsstring("title")];
        }
        if !artist.is_empty() {
            let _: () =
                msg_send![&*dict, setObject: &*nsstring(&artist), forKey: &*nsstring("artist")];
        }
        if !album.is_empty() {
            let _: () =
                msg_send![&*dict, setObject: &*nsstring(&album), forKey: &*nsstring("albumTitle")];
        }

        if !artwork.is_empty() {
            if let Some(image) = load_artwork(&artwork) {
                if let Some(art) = make_artwork(&image) {
                    let _: () = msg_send![&*dict, setObject: &*art, forKey: &*nsstring("artwork")];
                }
            }
        }

        let _: () = msg_send![center, setNowPlayingInfo: &*dict];

        register_remote_commands(handle);
    }
}

pub fn destroy(handle: f64) {
    let Some(native) = PLAYERS.with(|p| p.remove(handle)) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*native.player, pause];
        if let Some(observer) = END_OBSERVER.with(|o| o.borrow().clone()) {
            let nc: *const AnyObject = msg_send![
                AnyClass::get(c"NSNotificationCenter").unwrap(),
                defaultCenter
            ];
            let _: () = msg_send![
                nc,
                removeObserver: &*observer,
                name: &*nsstring("AVPlayerItemDidPlayToEndTimeNotification"),
                object: &*native.item
            ];
        }
    }
    now_playing::remove(handle as i64);
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

unsafe fn current_time_seconds(player: &AnyObject) -> f64 {
    // CMTime currentTime = [player currentTime];
    // CMTime is a {value: i64, timescale: i32, flags: u32, epoch: i64}.
    // CMTimeGetSeconds(time) handles the floating-point conversion;
    // calling it directly is cleaner than re-deriving the math here.
    unsafe extern "C" {
        fn CMTimeGetSeconds(time: CMTime) -> f64;
    }
    let time: CMTime = msg_send![player, currentTime];
    let secs = CMTimeGetSeconds(time);
    if secs.is_nan() || secs.is_infinite() {
        0.0
    } else {
        secs
    }
}

unsafe fn item_duration_seconds(item: &AnyObject) -> f64 {
    unsafe extern "C" {
        fn CMTimeGetSeconds(time: CMTime) -> f64;
    }
    let time: CMTime = msg_send![item, duration];
    let secs = CMTimeGetSeconds(time);
    if secs.is_nan() || secs.is_infinite() {
        0.0
    } else {
        secs
    }
}

unsafe fn seek_to(player: &AnyObject, seconds: f64) {
    unsafe extern "C" {
        fn CMTimeMakeWithSeconds(seconds: f64, preferred_timescale: i32) -> CMTime;
    }
    let target = CMTimeMakeWithSeconds(seconds, 600);
    let _: () = msg_send![player, seekToTime: target];
}

#[repr(C)]
#[derive(Copy, Clone)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

// objc2's `msg_send!` requires the return / arg type to implement `Encode`
// so it can synthesize the right ObjC type signature. CMTime is Apple's
// canonical "time as a rational number" struct — the stable encoding
// `{?=qiIq}` (struct, value=i64, timescale=i32, flags=u32, epoch=i64)
// matches `<CoreMedia/CMTime.h>`'s layout exactly.
unsafe impl objc2::Encode for CMTime {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct(
        "?",
        &[
            objc2::Encoding::LongLong, // value: i64
            objc2::Encoding::Int,      // timescale: i32
            objc2::Encoding::UInt,     // flags: u32
            objc2::Encoding::LongLong, // epoch: i64
        ],
    );
}

#[cfg(target_os = "macos")]
const IMAGE_CLASS: &std::ffi::CStr = c"NSImage";
#[cfg(not(target_os = "macos"))]
const IMAGE_CLASS: &std::ffi::CStr = c"UIImage";

/// Load a local path or an http(s) URL. A URL is downloaded synchronously:
/// the now-playing dictionary is read as soon as it is set.
unsafe fn load_artwork(path_or_url: &str) -> Option<Retained<AnyObject>> {
    let image_cls = AnyClass::get(IMAGE_CLASS)?;
    let image: *mut AnyObject = if path_or_url.starts_with("http://")
        || path_or_url.starts_with("https://")
    {
        let url: *mut AnyObject =
            msg_send![AnyClass::get(c"NSURL")?, URLWithString: &*nsstring(path_or_url)];
        if url.is_null() {
            return None;
        }
        let data: *mut AnyObject = msg_send![AnyClass::get(c"NSData")?, dataWithContentsOfURL: url];
        if data.is_null() {
            return None;
        }
        let image: *mut AnyObject = msg_send![image_cls, alloc];
        msg_send![image, initWithData: data]
    } else {
        let path = path_or_url.strip_prefix("file://").unwrap_or(path_or_url);
        let image: *mut AnyObject = msg_send![image_cls, alloc];
        msg_send![image, initWithContentsOfFile: &*nsstring(path)]
    };
    Retained::from_raw(image)
}

unsafe fn make_artwork(image: &AnyObject) -> Option<Retained<AnyObject>> {
    // MPMediaItemArtwork — initWithBoundsSize:requestHandler: is the modern
    // initializer (iOS 10+/macOS 10.12.2+). The handler is called with the
    // requested size; we just return our pre-loaded NSImage scaled by AppKit
    // automatically.
    let cls = AnyClass::get(c"MPMediaItemArtwork")?;
    let alloc: *mut AnyObject = msg_send![cls, alloc];
    // Image-only convenience initializer (deprecated but still works on
    // macOS): fall back to it when the block-based init is awkward from
    // Rust without a stable block-binding crate.
    let art: *mut AnyObject = msg_send![alloc, initWithImage: image];
    if art.is_null() {
        None
    } else {
        Retained::from_raw(art)
    }
}

// ---------------------------------------------------------------------------
// Poll timer (10 Hz state + time-update tick)
// ---------------------------------------------------------------------------

unsafe extern "C" fn poll_tick(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _timer: *mut AnyObject,
) {
    PLAYERS.with(|p| {
        p.poll(|handle, entry| {
            // Can become known some ticks after `create_player`.
            if entry.duration_seconds == 0.0 {
                entry.duration_seconds = item_duration_seconds(&entry.native.item).max(0.0);
            }
            let state = derive_state(entry);
            let current = current_time_seconds(&entry.native.player);
            now_playing::update(handle, state, current, entry.duration_seconds);
            (state, current)
        });
    });
}

fn derive_state(entry: &Player<AvPlayer>) -> MediaState {
    if entry.native.ended.load(Ordering::Relaxed) {
        return MediaState::Ended;
    }
    unsafe {
        let item_status: i64 = msg_send![&*entry.native.item, status];
        // AVPlayerItemStatusFailed = 2
        if item_status == 2 {
            return MediaState::Error;
        }
        // AVPlayerStatus.unknown = 0, .readyToPlay = 1, .failed = 2
        let player_status: i64 = msg_send![&*entry.native.player, status];
        if player_status == 2 {
            return MediaState::Error;
        }

        if entry.at_end(current_time_seconds(&entry.native.player)) {
            entry.native.ended.store(true, Ordering::Relaxed);
            return MediaState::Ended;
        }

        // timeControlStatus is the canonical source of truth for play/pause/buffering
        // (iOS 10+/macOS 10.12+).
        // .paused = 0, .waitingToPlayAtSpecifiedRate = 1, .playing = 2
        let tcs: i64 = msg_send![&*entry.native.player, timeControlStatus];
        match tcs {
            1 => MediaState::Loading,
            2 => MediaState::Playing,
            _ => {
                if !entry.has_started {
                    if player_status == 1 {
                        MediaState::Ready
                    } else {
                        MediaState::Loading
                    }
                } else {
                    MediaState::Paused
                }
            }
        }
    }
}

fn register_poll_class() {
    POLL_CLASS_REGISTERED.with(|reg| {
        if *reg.borrow() {
            return;
        }
        *reg.borrow_mut() = true;
        unsafe {
            let superclass = objc_getClass(c"NSObject".as_ptr());
            let cls = objc_allocateClassPair(superclass, c"PerryMediaPollTarget".as_ptr(), 0);
            if cls.is_null() {
                return;
            }
            let sel = sel_registerName(c"pollTick:".as_ptr());
            class_addMethod(
                cls,
                sel,
                poll_tick as *const std::ffi::c_void,
                c"v@:@".as_ptr(),
            );
            objc_registerClassPair(cls);
        }
    });
}

fn ensure_poll_timer() {
    if POLL_TIMER.with(|t| t.borrow().is_some()) {
        return;
    }
    register_poll_class();
    unsafe {
        let target_cls = match AnyClass::get(c"PerryMediaPollTarget") {
            Some(c) => c,
            None => return,
        };
        let target: Retained<AnyObject> = msg_send![target_cls, new];
        let sel = Sel::register(c"pollTick:");
        let timer: Retained<AnyObject> = msg_send![
            objc2::class!(NSTimer),
            scheduledTimerWithTimeInterval: 0.1f64,
            target: &*target,
            selector: sel,
            userInfo: std::ptr::null::<AnyObject>(),
            repeats: true
        ];
        POLL_TIMER.with(|t| *t.borrow_mut() = Some(timer));
        POLL_TIMER_TARGET.with(|t| *t.borrow_mut() = Some(target));
    }
}

// ---------------------------------------------------------------------------
// AVPlayerItem end-of-playback observer
// ---------------------------------------------------------------------------

unsafe extern "C" fn handle_did_play_to_end(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    notification: *mut AnyObject,
) {
    if notification.is_null() {
        return;
    }
    let item: *mut AnyObject = msg_send![notification, object];
    if item.is_null() {
        return;
    }
    PLAYERS.with(|p| {
        p.for_each(|entry| {
            if std::ptr::eq(&*entry.native.item, item) {
                entry.native.ended.store(true, Ordering::Relaxed);
            }
        });
    });
}

fn ensure_end_observer_class() {
    END_OBSERVER_REGISTERED.with(|reg| {
        if *reg.borrow() {
            return;
        }
        *reg.borrow_mut() = true;
        unsafe {
            let superclass = objc_getClass(c"NSObject".as_ptr());
            let cls = objc_allocateClassPair(superclass, c"PerryMediaEndObserver".as_ptr(), 0);
            if cls.is_null() {
                return;
            }
            let sel = sel_registerName(c"didPlayToEnd:".as_ptr());
            class_addMethod(
                cls,
                sel,
                handle_did_play_to_end as *const std::ffi::c_void,
                c"v@:@".as_ptr(),
            );
            objc_registerClassPair(cls);
        }
    });
}

fn register_end_observer(item: &AnyObject) {
    ensure_end_observer_class();
    unsafe {
        let observer = END_OBSERVER.with(|o| {
            let mut borrow = o.borrow_mut();
            if let Some(existing) = borrow.as_ref() {
                Some(existing.clone())
            } else {
                let cls = AnyClass::get(c"PerryMediaEndObserver")?;
                let new_obs: Retained<AnyObject> = msg_send![cls, new];
                *borrow = Some(new_obs.clone());
                Some(new_obs)
            }
        });
        let observer = match observer {
            Some(o) => o,
            None => return,
        };

        let nc: *const AnyObject = msg_send![
            AnyClass::get(c"NSNotificationCenter").unwrap(),
            defaultCenter
        ];
        let sel = Sel::register(c"didPlayToEnd:");
        let _: () = msg_send![
            nc,
            addObserver: &*observer,
            selector: sel,
            name: &*nsstring("AVPlayerItemDidPlayToEndTimeNotification"),
            object: item
        ];
    }
}

// ---------------------------------------------------------------------------
// Remote command center (lock screen / Touch Bar / Now Playing controls)
// ---------------------------------------------------------------------------

fn first_active_player_mut(f: impl FnOnce(&mut Player<AvPlayer>)) {
    PLAYERS.with(|p| {
        if let Some(handle) = p.first_handle() {
            p.with_mut(handle, f);
        }
    });
}

unsafe extern "C" fn remote_play_handler(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _event: *mut AnyObject,
) -> i64 {
    first_active_player_mut(|entry| {
        let _: () = msg_send![&*entry.native.player, play];
        entry.has_started = true;
    });
    0 // MPRemoteCommandHandlerStatusSuccess
}

unsafe extern "C" fn remote_pause_handler(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _event: *mut AnyObject,
) -> i64 {
    first_active_player_mut(|entry| {
        let _: () = msg_send![&*entry.native.player, pause];
    });
    0
}

unsafe extern "C" fn remote_toggle_handler(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _event: *mut AnyObject,
) -> i64 {
    first_active_player_mut(|entry| {
        let tcs: i64 = msg_send![&*entry.native.player, timeControlStatus];
        if tcs == 2 {
            let _: () = msg_send![&*entry.native.player, pause];
        } else {
            let _: () = msg_send![&*entry.native.player, play];
            entry.has_started = true;
        }
    });
    0
}

fn register_remote_commands(_handle: f64) {
    REMOTE_COMMAND_CLASS_REGISTERED.with(|reg| {
        if *reg.borrow() {
            return;
        }
        *reg.borrow_mut() = true;
        unsafe {
            let superclass = objc_getClass(c"NSObject".as_ptr());
            let cls =
                objc_allocateClassPair(superclass, c"PerryMediaRemoteCommandTarget".as_ptr(), 0);
            if cls.is_null() {
                return;
            }
            for (name, imp) in &[
                ("playEvent:", remote_play_handler as *const std::ffi::c_void),
                (
                    "pauseEvent:",
                    remote_pause_handler as *const std::ffi::c_void,
                ),
                (
                    "toggleEvent:",
                    remote_toggle_handler as *const std::ffi::c_void,
                ),
            ] {
                let cs = CString::new(*name).unwrap();
                let sel = sel_registerName(cs.as_ptr());
                // Type encoding: q@:@ — i64 ret, self, _cmd, NSObject (event)
                class_addMethod(cls, sel, *imp, c"q@:@".as_ptr());
            }
            objc_registerClassPair(cls);

            let target_cls = match AnyClass::get(c"PerryMediaRemoteCommandTarget") {
                Some(c) => c,
                None => return,
            };
            let target: Retained<AnyObject> = msg_send![target_cls, new];

            let cmd_center_cls = match AnyClass::get(c"MPRemoteCommandCenter") {
                Some(c) => c,
                None => return,
            };
            let cmd_center: *mut AnyObject = msg_send![cmd_center_cls, sharedCommandCenter];
            if cmd_center.is_null() {
                return;
            }

            // Bind play / pause / togglePlayPause commands. The
            // MPRemoteCommandCenter properties are zero-arg accessors, so
            // a plain `msg_send!` returns the per-command target collection
            // directly. `addTarget:action:` returns an opaque token which
            // we ignore — removeTarget would need it on cleanup, but the
            // command center is process-singleton so we leak by design.
            let play_cmd: *mut AnyObject = msg_send![cmd_center, playCommand];
            if !play_cmd.is_null() {
                let _: () = msg_send![play_cmd, setEnabled: true];
                let action = Sel::register(c"playEvent:");
                let _: *mut AnyObject = msg_send![play_cmd, addTarget: &*target, action: action];
            }
            let pause_cmd: *mut AnyObject = msg_send![cmd_center, pauseCommand];
            if !pause_cmd.is_null() {
                let _: () = msg_send![pause_cmd, setEnabled: true];
                let action = Sel::register(c"pauseEvent:");
                let _: *mut AnyObject = msg_send![pause_cmd, addTarget: &*target, action: action];
            }
            let toggle_cmd: *mut AnyObject = msg_send![cmd_center, togglePlayPauseCommand];
            if !toggle_cmd.is_null() {
                let _: () = msg_send![toggle_cmd, setEnabled: true];
                let action = Sel::register(c"toggleEvent:");
                let _: *mut AnyObject = msg_send![toggle_cmd, addTarget: &*target, action: action];
            }

            // Keep target alive; MPRemoteCommandCenter holds a weak ref.
            std::mem::forget(target);
        }
    });
}
