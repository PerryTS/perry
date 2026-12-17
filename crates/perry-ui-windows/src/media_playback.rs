//! Windows streaming media playback (`perry/media`) — `Windows.Media.Playback.MediaPlayer`
//! via the `windows` crate.
//!
//! WinRT MediaPlayer is the modern replacement for the older Media
//! Foundation IMFMediaEngine surface. It handles HTTP/HTTPS streaming
//! URLs, codec dispatch, and SystemMediaTransportControls integration
//! (lock-screen) natively. Same handle-based pattern as the AVPlayer
//! macOS impl. State is polled at 10 Hz (matches macOS / Android /
//! GStreamer).
//!
//! Thread model: WinRT is COM-based. We MUST initialise apartment-
//! threaded COM (`RoInitialize`) on the calling thread, but can call
//! into MediaPlayer from any thread once initialised. The poll thread
//! does its own RoInitialize.

use perry_ui::media::{Activity, Engine, MediaState, Players};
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
    signals: Arc<Signals>,
    /// Last `MediaPlaybackStatus` we pushed to SMTC. Avoids redundant
    /// vtable calls when the derived state hasn't changed buckets.
    smtc_installed: bool,
    last_smtc_status: Option<MediaPlaybackStatus>,
}

/// What the events of the player said, on threads of the system.
#[derive(Default)]
struct Signals {
    ended: AtomicBool,
    failed: AtomicBool,
}

thread_local! {
    static PLAYERS: Players<NativePlayer> = const { Players::new() };
    /// Tick counter — `pump_tick()` fires from the message loop after
    /// every `GetMessageW` / `PeekMessageW` round (typically hundreds of
    /// times per second). Throttled to a 100 ms cadence (~10 Hz) so
    /// `onTimeUpdate` doesn't flood the JS callback queue.
    static PUMP_LAST_TICK_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

perry_ui::media_player!(PLAYERS);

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

    let signals = Arc::default();
    install_event_handlers(&player, Arc::clone(&signals));

    let native = NativePlayer {
        player,
        signals,
        smtc_installed: false,
        last_smtc_status: None,
    };

    PLAYERS.with(|p| p.insert(native))
}

/// A `TimeSpan` counts tenths of a microsecond.
const TICKS_PER_SECOND: f64 = 1e7;

impl Engine for NativePlayer {
    fn play(&self) {
        let _ = self.player.Play();
    }

    fn pause(&self) {
        let _ = self.player.Pause();
    }

    fn seek(&self, seconds: f64) {
        if let Ok(session) = self.player.PlaybackSession() {
            let _ = session.SetPosition(TimeSpan {
                Duration: (seconds * TICKS_PER_SECOND) as i64,
            });
        }
    }

    fn set_volume(&self, volume: f64) {
        let _ = self.player.SetVolume(volume);
    }

    fn set_rate(&self, rate: f64) {
        if let Ok(session) = self.player.PlaybackSession() {
            let _ = session.SetPlaybackRate(rate);
        }
    }

    fn position(&self) -> f64 {
        let session = self.player.PlaybackSession();
        let position = session.and_then(|session| session.Position());
        position.map_or(0.0, |time| time.Duration as f64 / TICKS_PER_SECOND)
    }

    fn duration(&self) -> f64 {
        let session = self.player.PlaybackSession();
        let duration = session.and_then(|session| session.NaturalDuration());
        duration.map_or(0.0, |time| time.Duration as f64 / TICKS_PER_SECOND)
    }

    fn activity(&self) -> Activity {
        if self.signals.failed.load(Ordering::Relaxed) {
            return Activity::Failed;
        }
        let session = self.player.PlaybackSession();
        match session.and_then(|session| session.PlaybackState()) {
            Ok(MediaPlaybackState::Playing) => Activity::Playing,
            Ok(MediaPlaybackState::Paused) => Activity::Still,
            _ => Activity::Loading,
        }
    }

    fn take_ended(&self) -> bool {
        self.signals.ended.swap(false, Ordering::Relaxed)
    }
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

    PLAYERS.with(|p| {
        let state = p.state(handle);
        p.with(handle, |native| {
        let smtc = match native.player.SystemMediaTransportControls() {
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
        if !native.smtc_installed {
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
            native.smtc_installed = true;
        }

        // Initial status push so the system UI doesn't open with stale
        // "Stopped". Mirrors the state poller's mapping.
        let status = state_to_smtc_status(state);
        if native.last_smtc_status != Some(status) {
            let _ = smtc.SetPlaybackStatus(status);
            native.last_smtc_status = Some(status);
        }
        })
    });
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
// Event handlers (MediaEnded / MediaFailed)
// ---------------------------------------------------------------------------

fn install_event_handlers(player: &MediaPlayer, signals: Arc<Signals>) {
    use windows::Foundation::TypedEventHandler;

    let ended = Arc::clone(&signals);
    let _ = player.MediaEnded(&TypedEventHandler::new(move |_, _| {
        ended.ended.store(true, Ordering::Relaxed);
        Ok(())
    }));
    let _ = player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        signals.failed.store(true, Ordering::Relaxed);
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
        p.poll(|_, native, sample| {
            let status = state_to_smtc_status(sample.state);
            // The system controls show only once `set_now_playing` installed them.
            if native.smtc_installed && native.last_smtc_status != Some(status) {
                if let Ok(smtc) = native.player.SystemMediaTransportControls() {
                    let _ = smtc.SetPlaybackStatus(status);
                }
                native.last_smtc_status = Some(status);
            }
        });
    });
}
