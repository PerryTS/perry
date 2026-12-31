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
//!   `currentItem.status`, and by `AVPlayerItemDidPlayToEndTimeNotification`.
//! - Now Playing metadata uses the Swift `MediaSession` bridge where it exists
//!   (`now_playing.rs`), and otherwise `MPNowPlayingInfoCenter` with
//!   `MPRemoteCommandCenter` for the lock-screen, Touch Bar and Siri Remote
//!   controls.
//! - On watchOS, audio continues while the screen sleeps only when Info.plist
//!   declares the `audio` mode under `WKBackgroundModes`, which
//!   `[watchos] background_audio = true` in `perry.toml` does.

use super::now_playing;
use crate::callbacks::action::{every, on_notification};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use perry_ui::media::{Activity, Engine, Players};
use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

struct AvPlayer {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    /// The system can post the notification of the end on another thread.
    ended: Arc<AtomicBool>,
}

thread_local! {
    static PLAYERS: Players<AvPlayer> = const { Players::new() };
    static POLLS: Cell<bool> = const { Cell::new(false) };
    static TAKES_COMMANDS: Cell<bool> = const { Cell::new(false) };
}

perry_ui::media_player!(PLAYERS, crate::gc::ensure_gc_scanner_registered);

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

        let ended = Arc::new(AtomicBool::new(false));
        on_notification(&item, "AVPlayerItemDidPlayToEndTimeNotification", {
            let ended = ended.clone();
            move |_| ended.store(true, Ordering::Relaxed)
        });
        let handle = PLAYERS.with(|p| {
            p.insert(AvPlayer {
                player,
                item,
                ended,
            })
        });
        if !POLLS.replace(true) {
            every(0.1, poll);
        }
        handle
    }
}

impl AvPlayer {
    /// 0 is paused, 1 waits for data and 2 plays.
    fn time_control_status(&self) -> isize {
        unsafe { msg_send![&*self.player, timeControlStatus] }
    }
}

impl Engine for AvPlayer {
    fn play(&self) {
        let _: () = unsafe { msg_send![&*self.player, play] };
    }

    fn pause(&self) {
        let _: () = unsafe { msg_send![&*self.player, pause] };
    }

    fn seek(&self, seconds: f64) {
        unsafe extern "C" {
            fn CMTimeMakeWithSeconds(seconds: f64, preferred_timescale: i32) -> CMTime;
        }
        unsafe {
            let target = CMTimeMakeWithSeconds(seconds, 600);
            let _: () = msg_send![&*self.player, seekToTime: target];
        }
    }

    fn set_volume(&self, volume: f64) {
        let _: () = unsafe { msg_send![&*self.player, setVolume: volume as f32] };
    }

    /// `play` takes the default rate, and the other one plays at once.
    fn set_rate(&self, rate: f64) {
        let rate = rate as f32;
        unsafe {
            if msg_send![&*self.player, respondsToSelector: sel!(setDefaultRate:)] {
                let _: () = msg_send![&*self.player, setDefaultRate: rate];
            }
            if self.time_control_status() != 0 {
                let _: () = msg_send![&*self.player, setRate: rate];
            }
        }
    }

    fn position(&self) -> f64 {
        seconds(unsafe { msg_send![&*self.player, currentTime] })
    }

    fn duration(&self) -> f64 {
        seconds(unsafe { msg_send![&*self.item, duration] })
    }

    fn activity(&self) -> Activity {
        // Both statuses: 0 is unknown, 1 is ready and 2 failed.
        let item: isize = unsafe { msg_send![&*self.item, status] };
        let player: isize = unsafe { msg_send![&*self.player, status] };
        match self.time_control_status() {
            _ if item == 2 || player == 2 => Activity::Failed,
            2 => Activity::Playing,
            0 if player == 1 => Activity::Still,
            _ => Activity::Loading,
        }
    }

    fn take_ended(&self) -> bool {
        self.ended.swap(false, Ordering::Relaxed)
    }
}

pub fn set_now_playing(
    handle: f64,
    title_ptr: *const u8,
    artist_ptr: *const u8,
    album_ptr: *const u8,
    artwork_ptr: *const u8,
) {
    if PLAYERS.with(|p| p.with(handle, |_| ())).is_none() {
        return;
    }
    let title = unsafe { str_from_header(title_ptr) };
    let artist = unsafe { str_from_header(artist_ptr) };
    let album = unsafe { str_from_header(album_ptr) };
    let artwork = unsafe { str_from_header(artwork_ptr) };

    let (state, elapsed_time, duration) =
        PLAYERS.with(|p| (p.state(handle), p.position(handle), p.duration(handle)));
    if now_playing::publish(
        handle as i64,
        &now_playing::NowPlaying {
            title: &title,
            artist: &artist,
            album: &album,
            artwork: &artwork,
            state,
            elapsed_time,
            duration,
        },
    ) {
        // Apple explicitly forbids mixing NowPlaying with the legacy
        // MediaPlayer now-playing APIs in one local session.
        return;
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

        if !artwork.is_empty()
            && let Some(image) = load_artwork(&artwork)
            && let Some(art) = make_artwork(&image)
        {
            let _: () = msg_send![&*dict, setObject: &*art, forKey: &*nsstring("artwork")];
        }

        let _: () = msg_send![center, setNowPlayingInfo: &*dict];

        take_remote_commands();
    }
}

pub fn destroy(handle: f64) {
    if let Some(native) = PLAYERS.with(|p| p.remove(handle)) {
        native.pause();
        now_playing::remove(handle as i64);
    }
}

/// 0 for a time that is not a number of seconds, as the duration of a live stream.
fn seconds(time: CMTime) -> f64 {
    unsafe extern "C" {
        fn CMTimeGetSeconds(time: CMTime) -> f64;
    }
    let seconds = unsafe { CMTimeGetSeconds(time) };
    if seconds.is_finite() { seconds } else { 0.0 }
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
        msg_send![image, initWithContentsOfFile: &*nsstring(&crate::assets::resolve(path))]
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

fn poll() {
    PLAYERS.with(|p| {
        p.poll(|handle, _, sample| {
            now_playing::update(handle, sample.state, sample.position, sample.duration);
        });
    });
}

/// Let the lock screen, the Touch Bar and headphones control the first player.
fn take_remote_commands() {
    if TAKES_COMMANDS.replace(true) {
        return;
    }
    type Command = fn(&Players<AvPlayer>, f64);
    let commands: [(Sel, Command); 3] = [
        (sel!(playCommand), Players::play),
        (sel!(pauseCommand), Players::pause),
        (sel!(togglePlayPauseCommand), Players::toggle),
    ];
    let Some(center) = AnyClass::get(c"MPRemoteCommandCenter") else {
        return;
    };
    unsafe {
        let center: Retained<AnyObject> = msg_send![center, sharedCommandCenter];
        for (command, run) in commands {
            let command: Retained<AnyObject> = msg_send![&*center, performSelector: command];
            let _: () = msg_send![&*command, setEnabled: true];
            let handler = RcBlock::new(move |_event: NonNull<AnyObject>| -> isize {
                PLAYERS.with(|p| p.first_handle().inspect(|&handle| run(p, handle)));
                0 // MPRemoteCommandHandlerStatusSuccess
            });
            let _: Retained<AnyObject> = msg_send![&*command, addTargetWithHandler: &*handler];
        }
    }
}
