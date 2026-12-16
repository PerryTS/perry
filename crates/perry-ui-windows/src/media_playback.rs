//! Windows streaming media playback (`perry/media`) — `Windows.Media.Playback.MediaPlayer`
//! via the `windows` crate.
//!
//! WinRT MediaPlayer is the modern replacement for the older Media
//! Foundation IMFMediaEngine surface. It handles HTTP/HTTPS streaming
//! URLs, codec dispatch, and SystemMediaTransportControls integration
//! (lock-screen) natively. Same handle-based pattern as the AVPlayer
//! macOS impl. State is polled at 10 Hz (matches macOS / Android /
//! GStreamer). EOS detection uses both `MediaEnded` event AND a
//! `position ≥ duration - 0.25s` fallback (issue #351 acroyear comment).
//!
//! Thread model: WinRT is COM-based. We MUST initialise apartment-
//! threaded COM (`RoInitialize`) on the calling thread, but can call
//! into MediaPlayer from any thread once initialised. The poll thread
//! does its own RoInitialize.

use perry_ui::media::{MediaState, Player, Players};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::HSTRING;
use windows::Foundation::{TimeSpan, Uri};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
use windows::Media::{MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControlsButton};
use windows::Storage::Streams::RandomAccessStreamReference;

struct NativePlayer {
    player: MediaPlayer,
    /// Set by the MediaEnded event handler OR by the position-vs-duration
    /// fallback (belt-and-braces per acroyear's #351 comment).
    ended: Arc<AtomicBool>,
    /// Set by the MediaFailed event handler.
    error: Arc<AtomicBool>,
    /// Last `MediaPlaybackStatus` we pushed to SMTC. Avoids redundant
    /// vtable calls when the derived state hasn't changed buckets.
    smtc_installed: bool,
    last_smtc_status: Option<MediaPlaybackStatus>,
}

thread_local! {
    static PLAYERS: Players<NativePlayer> = const { Players::new() };
    /// Tick counter — `pump_tick()` fires from the message loop after
    /// every `GetMessageW` / `PeekMessageW` round (typically hundreds of
    /// times per second). Throttled to a 100 ms cadence (~10 Hz) so
    /// `onTimeUpdate` doesn't flood the JS callback queue.
    static PUMP_LAST_TICK_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn scan_windows_media_playback_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    PLAYERS.with(|p| p.scan_gc_roots(visitor));
}

// ---------------------------------------------------------------------------
// String helpers
// ---------------------------------------------------------------------------

use perry_ffi::copy_string_from_raw as str_from_header;

// ---------------------------------------------------------------------------
// Public FFI
// ---------------------------------------------------------------------------

pub fn create_player(url_ptr: *const u8) -> i64 {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return 0;
    }

    let uri = match Uri::CreateUri(&HSTRING::from(url)) {
        Ok(u) => u,
        Err(_) => return 0,
    };
    let source = match MediaSource::CreateFromUri(&uri) {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let player = match MediaPlayer::new() {
        Ok(p) => p,
        Err(_) => return 0,
    };
    if player.SetSource(&source).is_err() {
        return 0;
    }

    let ended = Arc::new(AtomicBool::new(false));
    let error = Arc::new(AtomicBool::new(false));
    install_event_handlers(&player, Arc::clone(&ended), Arc::clone(&error));

    let native = NativePlayer {
        player,
        ended,
        error,
        smtc_installed: false,
        last_smtc_status: None,
    };

    let handle = PLAYERS.with(|p| p.insert(native));

    handle
}

pub fn play(handle: f64) {
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let _ = entry.native.player.Play();
            entry.has_started = true;
        })
    });
}

pub fn pause(handle: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| {
            let _ = entry.native.player.Pause();
        })
    });
}

pub fn stop(handle: f64) {
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let _ = entry.native.player.Pause();
            if let Ok(session) = entry.native.player.PlaybackSession() {
                let _ = session.SetPosition(TimeSpan { Duration: 0 });
            }
            entry.has_started = false;
        })
    });
}

pub fn seek(handle: f64, seconds: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| {
            if let Ok(session) = entry.native.player.PlaybackSession() {
                let ticks = (seconds.max(0.0) * 10_000_000.0) as i64;
                let _ = session.SetPosition(TimeSpan { Duration: ticks });
            }
        })
    });
}

pub fn set_volume(handle: f64, volume: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| {
            let _ = entry.native.player.SetVolume(volume.clamp(0.0, 1.0));
        })
    });
}

pub fn set_rate(handle: f64, rate: f64) {
    PLAYERS.with(|p| {
        p.with(handle, |entry| {
            if let Ok(session) = entry.native.player.PlaybackSession() {
                let _ = session.SetPlaybackRate(rate);
            }
        })
    });
}

pub fn get_current_time(handle: f64) -> f64 {
    PLAYERS
        .with(|p| p.with(handle, |entry| position_seconds(&entry.native)))
        .unwrap_or(0.0)
}

fn position_seconds(native: &NativePlayer) -> f64 {
    native
        .player
        .PlaybackSession()
        .and_then(|s| s.Position())
        .map(|t| t.Duration as f64 / 10_000_000.0)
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

/// Wires `MediaPlayer.SystemMediaTransportControls` so the metadata shows
/// up on the Windows volume HUD media tile, the Edge / Chromium Now
/// Playing widget, and Bluetooth headphone media keys (#367).
///
/// `artworkUrl` accepts `https://` URLs (the common case — fed straight
/// to `RandomAccessStreamReference::CreateFromUri`). `file://` paths are
/// **not** supported in v1 — `StorageFile::GetFileFromPathAsync` is
/// genuinely asynchronous and the synchronous-blocking-on-`IAsyncOperation`
/// dance has its own gotchas in non-MTA threads. Pass an `https://` URL
/// or `""` (empty string skips artwork). Tracked as a follow-up.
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

    PLAYERS.with(|p| p.with_mut(handle, |entry| {
        let smtc = match entry.native.player.SystemMediaTransportControls() {
            Ok(s) => s,
            Err(_) => return,
        };

        // Enable buttons. Idempotent — Windows ignores repeat sets.
        let _ = smtc.SetIsPlayEnabled(true);
        let _ = smtc.SetIsPauseEnabled(true);
        let _ = smtc.SetIsStopEnabled(true);
        let _ = smtc.SetIsNextEnabled(true);
        let _ = smtc.SetIsPreviousEnabled(true);

        if let Ok(updater) = smtc.DisplayUpdater() {
            let _ = updater.SetType(MediaPlaybackType::Music);
            if let Ok(music) = updater.MusicProperties() {
                if !title.is_empty() {
                    let _ = music.SetTitle(&HSTRING::from(title));
                }
                if !artist.is_empty() {
                    let _ = music.SetArtist(&HSTRING::from(artist));
                }
                if !album.is_empty() {
                    let _ = music.SetAlbumArtist(&HSTRING::from(album));
                }
            }

            if !artwork.is_empty() {
                if artwork.starts_with("https://") || artwork.starts_with("http://") {
                    if let Ok(uri) = Uri::CreateUri(&HSTRING::from(artwork)) {
                        if let Ok(stream) = RandomAccessStreamReference::CreateFromUri(&uri) {
                            let _ = updater.SetThumbnail(&stream);
                        }
                    }
                } else if artwork.starts_with("file://") {
                    // file:// requires StorageFile::GetFileFromPathAsync —
                    // skipped in v1 (see fn doc). Silently ignored.
                    eprintln!(
                        "perry/media: setNowPlaying file:// artwork not supported on Windows yet (#367 follow-up); use https://"
                    );
                }
            }
            let _ = updater.Update();
        }

        // Install ButtonPressed handler once per player. The handler
        // fires on a WinRT thread-pool worker — `play / pause / ...`
        // dispatch via `thread_local!` PLAYERS, which is empty on the
        // worker thread. So the handler enqueues into BUTTON_QUEUE
        // (cross-thread) and the main-thread `pump_tick` drains it.
        if !entry.native.smtc_installed {
            use windows::Foundation::TypedEventHandler;
            let player_handle = handle;
            let _ = smtc.ButtonPressed(&TypedEventHandler::new(
                move |_: windows::core::Ref<windows::Media::SystemMediaTransportControls>,
                      args: windows::core::Ref<
                    windows::Media::SystemMediaTransportControlsButtonPressedEventArgs,
                >| {
                    if let Some(args) = args.as_ref() {
                        if let Ok(button) = args.Button() {
                            enqueue_button(player_handle, button);
                        }
                    }
                    Ok(())
                },
            ));
            entry.native.smtc_installed = true;
        }

        // Initial status push so the system UI doesn't open with stale
        // "Stopped". Mirrors the state poller's mapping.
        let status = state_to_smtc_status(entry.state);
        if entry.native.last_smtc_status != Some(status) {
            let _ = smtc.SetPlaybackStatus(status);
            entry.native.last_smtc_status = Some(status);
        }
    }));
}

fn state_to_smtc_status(state: MediaState) -> MediaPlaybackStatus {
    match state {
        MediaState::Playing => MediaPlaybackStatus::Playing,
        MediaState::Paused | MediaState::Ready => MediaPlaybackStatus::Paused,
        MediaState::Ended => MediaPlaybackStatus::Stopped,
        MediaState::Idle | MediaState::Loading | MediaState::Error => MediaPlaybackStatus::Closed,
    }
}

// SMTC ButtonPressed fires on a WinRT thread-pool worker — drain to the
// main thread via `pump_tick`. `Mutex<Vec>` is fine; queue is tiny and
// only contended on actual button presses.
fn button_queue() -> &'static Mutex<Vec<(f64, SystemMediaTransportControlsButton)>> {
    static Q: OnceLock<Mutex<Vec<(f64, SystemMediaTransportControlsButton)>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}

fn enqueue_button(handle: f64, button: SystemMediaTransportControlsButton) {
    if let Ok(mut q) = button_queue().lock() {
        q.push((handle, button));
    }
}

fn drain_buttons() {
    let drained: Vec<(f64, SystemMediaTransportControlsButton)> = match button_queue().lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => return,
    };
    for (handle, button) in drained {
        match button {
            SystemMediaTransportControlsButton::Play => play(handle),
            SystemMediaTransportControlsButton::Pause => pause(handle),
            SystemMediaTransportControlsButton::Stop => stop(handle),
            SystemMediaTransportControlsButton::FastForward => {
                let cur = get_current_time(handle);
                seek(handle, cur + 5.0);
            }
            SystemMediaTransportControlsButton::Rewind => {
                let cur = get_current_time(handle);
                seek(handle, (cur - 5.0).max(0.0));
            }
            // Next / Previous are queue-level concerns; v1 leaves them
            // as no-ops. Multi-track apps can wire their own queue logic
            // on top of `onStateChange`.
            _ => {}
        }
    }
}

pub fn destroy(handle: f64) {
    if let Some(entry) = PLAYERS.with(|p| p.remove(handle)) {
        let _ = entry.player.Close();
    }
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Event handlers (MediaEnded / MediaFailed)
// ---------------------------------------------------------------------------

fn install_event_handlers(player: &MediaPlayer, ended: Arc<AtomicBool>, error: Arc<AtomicBool>) {
    use windows::Foundation::TypedEventHandler;

    let ended_clone = Arc::clone(&ended);
    let _ = player.MediaEnded(&TypedEventHandler::new(move |_, _| {
        ended_clone.store(true, Ordering::Relaxed);
        Ok(())
    }));
    let error_clone = Arc::clone(&error);
    let _ = player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        error_clone.store(true, Ordering::Relaxed);
        Ok(())
    }));
}

// ---------------------------------------------------------------------------
// Pump tick — driven from `app.rs`'s `GetMessageW` / `PeekMessageW` loop
// (after each message dispatch). Internally throttled to ~10 Hz so
// `onTimeUpdate` doesn't flood the JS callback queue.
// ---------------------------------------------------------------------------

/// Wall-clock milliseconds since process start. Cheap and monotonic.
fn now_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    start.elapsed().as_millis() as u64
}

/// Called from the main message loop. Cheap when there are no players
/// or when less than 100 ms has passed since the last actual tick.
pub fn pump_tick() {
    let now = now_ms();
    let should_run = PUMP_LAST_TICK_MS.with(|c| {
        let last = c.get();
        if now.saturating_sub(last) >= 100 {
            c.set(now);
            true
        } else {
            false
        }
    });
    if should_run {
        // Drain button presses queued from the WinRT worker thread first,
        // so a press that arrived since the last tick observes the right
        // player state when it dispatches.
        drain_buttons();
        poll_tick();
    }
}

fn poll_tick() {
    PLAYERS.with(|p| {
        p.poll(|_, entry| {
            if entry.duration_seconds == 0.0 {
                if let Ok(dur) = entry
                    .native
                    .player
                    .PlaybackSession()
                    .and_then(|s| s.NaturalDuration())
                {
                    entry.duration_seconds = (dur.Duration as f64 / 10_000_000.0).max(0.0);
                }
            }
            let state = derive_state(entry);
            // The system controls show only once `set_now_playing` installed them.
            if state != entry.state && entry.native.smtc_installed {
                let status = state_to_smtc_status(state);
                if entry.native.last_smtc_status != Some(status) {
                    if let Ok(smtc) = entry.native.player.SystemMediaTransportControls() {
                        let _ = smtc.SetPlaybackStatus(status);
                    }
                    entry.native.last_smtc_status = Some(status);
                }
            }
            (state, position_seconds(&entry.native))
        });
    });
}

fn derive_state(entry: &Player<NativePlayer>) -> MediaState {
    if entry.native.error.load(Ordering::Relaxed) {
        return MediaState::Error;
    }
    if entry.native.ended.load(Ordering::Relaxed) {
        return MediaState::Ended;
    }
    if entry.at_end(position_seconds(&entry.native)) {
        entry.native.ended.store(true, Ordering::Relaxed);
        return MediaState::Ended;
    }

    let session_state = entry
        .native
        .player
        .PlaybackSession()
        .and_then(|s| s.PlaybackState())
        .unwrap_or(MediaPlaybackState::None);
    match session_state {
        MediaPlaybackState::Playing => MediaState::Playing,
        MediaPlaybackState::Paused => {
            if entry.has_started {
                MediaState::Paused
            } else {
                MediaState::Ready
            }
        }
        MediaPlaybackState::Buffering | MediaPlaybackState::Opening => MediaState::Loading,
        MediaPlaybackState::None => {
            if entry.has_started {
                MediaState::Paused
            } else {
                MediaState::Loading
            }
        }
        _ => MediaState::Loading,
    }
}
