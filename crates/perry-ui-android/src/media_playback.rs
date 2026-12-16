//! Android streaming media playback (`perry/media`) — `android.media.MediaPlayer`
//! via JNI.
//!
//! Each handle wraps a MediaPlayer GlobalRef. We use the synchronous
//! `prepare()` call from a worker thread so the main UI thread doesn't
//! block on network buffering, and we don't need to register a Java-side
//! `OnPreparedListener` (which would need either a Java helper class or
//! `java.lang.reflect.Proxy.newProxyInstance` — both add complexity).
//!
//! State derivation mirrors the macOS `AVPlayer` impl:
//! - `Loading` until the worker thread sets `prepared = true`
//! - `Ready` once prepared, before `play()` is ever called
//! - `Playing` / `Paused` from `isPlaying()` after `start()` was called
//! - `Ended` when `currentPosition >= duration - 0.25s` (belt-and-braces
//!   per acroyear's #351 comment — same robustness as Apple)
//! - `Error` on any JNI exception caught during a control call
//!
//! A 10 Hz polling thread fires the JS state-change + time-update
//! callbacks, matching the cross-platform contract.

use crate::jni_bridge::GlobalRef;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::media::{MediaState, Player, Players};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::jni_bridge;

/// Process-wide MediaSessionCompat — lazily constructed on first
/// `set_now_playing` call. The session is shared across all players
/// because MediaSessionCompat surfaces a single Now Playing slot to the
/// system (lock-screen / Bluetooth / Wear OS), matching the Apple
/// MPNowPlayingInfoCenter semantics: most recent `setNowPlaying` wins.
static MEDIA_SESSION: OnceLock<Mutex<Option<GlobalRef>>> = OnceLock::new();

struct NativePlayer {
    /// Java MediaPlayer object — `Arc<Mutex<>>` because the prepare worker
    /// thread reads it after the main thread stored it.
    player: Arc<Mutex<Option<GlobalRef>>>,
    /// Set by the prepare worker thread once `prepare()` returns.
    prepared: Arc<AtomicBool>,
    /// Set by an attempted control call that threw a JNI exception.
    error: Arc<AtomicBool>,
}

thread_local! {
    static PLAYERS: Players<NativePlayer> = const { Players::new() };
    /// Tick counter for throttling the polling — `nativePumpTick` fires
    /// every 8ms from the UI thread; we only need ~10 Hz state/time
    /// updates so we run the actual poll every 12 ticks (~96 ms).
    static PUMP_COUNTER: RefCell<u32> = const { RefCell::new(0) };
}

pub(crate) fn scan_android_media_playback_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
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

    let player_arc: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
    let prepared = Arc::new(AtomicBool::new(false));
    let error = Arc::new(AtomicBool::new(false));

    // Spawn a worker thread that constructs the MediaPlayer, sets the
    // data source, and calls the synchronous `prepare()` (blocks on
    // network buffering for HTTP URLs). When done, stores a GlobalRef
    // back into the shared slot so the main thread can issue control
    // calls.
    let url_owned = url.to_string();
    let player_arc_w = Arc::clone(&player_arc);
    let prepared_w = Arc::clone(&prepared);
    let error_w = Arc::clone(&error);
    std::thread::spawn(move || {
        if jni_bridge::try_with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);

            // new MediaPlayer()
            let mp = match env.new_object(
                jni::jni_str!("android/media/MediaPlayer"),
                jni::jni_sig!("()V"),
                &[],
            ) {
                Ok(o) => o,
                Err(_) => {
                    error_w.store(true, Ordering::Relaxed);
                    unsafe {
                        let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                    }
                    return;
                }
            };

            // setDataSource(String url)
            let url_jstr = match env.new_string(&url_owned) {
                Ok(s) => s,
                Err(_) => {
                    error_w.store(true, Ordering::Relaxed);
                    unsafe {
                        let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                    }
                    return;
                }
            };
            if env
                .call_method(
                    &mp,
                    jni::jni_str!("setDataSource"),
                    jni::jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&url_jstr.into())],
                )
                .is_err()
            {
                let _ = env.exception_clear();
                error_w.store(true, Ordering::Relaxed);
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return;
            }

            // setAudioStreamType(STREAM_MUSIC=3) — deprecated since API 26 but
            // still works; the modern AudioAttributes setter is more verbose
            // and the deprecated path is a single call.
            let _ = env.call_method(
                &mp,
                jni::jni_str!("setAudioStreamType"),
                jni::jni_sig!("(I)V"),
                &[JValue::Int(3)],
            );
            let _ = env.exception_clear();

            // prepare() — synchronous. Blocks until the source is ready.
            if env
                .call_method(&mp, jni::jni_str!("prepare"), jni::jni_sig!("()V"), &[])
                .is_err()
            {
                let _ = env.exception_clear();
                error_w.store(true, Ordering::Relaxed);
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return;
            }

            let global = match jni_bridge::new_global_ref(env, &mp) {
                Ok(g) => g,
                Err(_) => {
                    error_w.store(true, Ordering::Relaxed);
                    unsafe {
                        let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                    }
                    return;
                }
            };
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }

            if let Ok(mut slot) = player_arc_w.lock() {
                *slot = Some(global);
            }
            prepared_w.store(true, Ordering::Relaxed);
        })
        .is_err()
        {
            error_w.store(true, Ordering::Relaxed);
        }
    });

    let native = NativePlayer {
        player: player_arc,
        prepared,
        error,
    };

    let handle = PLAYERS.with(|p| p.insert(native));

    // No standalone poll thread — Java callbacks need the JVM main UI
    // thread for JNI access, and PLAYERS is `thread_local` to that thread.
    // `pump_tick()` is called from `app.rs::nativePumpTick` every 8ms
    // (~125 Hz), throttled internally to 10 Hz.
    handle
}

pub fn play(handle: f64) {
    let acted = PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let Some(global) = lock_player(&entry.native.player) else {
                return false;
            };
            with_env(|env| {
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("start"),
                    jni::jni_sig!("()V"),
                    &[],
                );
                let _ = env.exception_clear();
            });
            entry.has_started = true;
            true
        })
    });
    if acted == Some(true) && MEDIA_SESSION.get().is_some() {
        push_playback_state(MediaState::Playing, get_current_time(handle));
    }
}

pub fn pause(handle: f64) {
    let acted = PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let Some(global) = lock_player(&entry.native.player) else {
                return false;
            };
            with_env(|env| {
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("pause"),
                    jni::jni_sig!("()V"),
                    &[],
                );
                let _ = env.exception_clear();
            });
            true
        })
    });
    if acted == Some(true) && MEDIA_SESSION.get().is_some() {
        push_playback_state(MediaState::Paused, get_current_time(handle));
    }
}

pub fn stop(handle: f64) {
    let acted = PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let Some(global) = lock_player(&entry.native.player) else {
                return false;
            };
            with_env(|env| {
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("pause"),
                    jni::jni_sig!("()V"),
                    &[],
                );
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("seekTo"),
                    jni::jni_sig!("(I)V"),
                    &[JValue::Int(0)],
                );
                let _ = env.exception_clear();
            });
            entry.has_started = false;
            true
        })
    });
    if acted == Some(true) && MEDIA_SESSION.get().is_some() {
        push_playback_state(MediaState::Idle, 0.0);
    }
}

pub fn seek(handle: f64, seconds: f64) {
    let acted = PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            let Some(global) = lock_player(&entry.native.player) else {
                return false;
            };
            let ms = (seconds * 1000.0).max(0.0) as i32;
            with_env(|env| {
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("seekTo"),
                    jni::jni_sig!("(I)V"),
                    &[JValue::Int(ms)],
                );
                let _ = env.exception_clear();
            });
            true
        })
    });
    if acted == Some(true) && MEDIA_SESSION.get().is_some() {
        let state = PLAYERS
            .with(|p| p.with(handle, |e| e.state))
            .unwrap_or(MediaState::Idle);
        push_playback_state(state, seconds);
    }
}

pub fn set_volume(handle: f64, volume: f64) {
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            if let Some(global) = lock_player(&entry.native.player) {
                let v = volume.clamp(0.0, 1.0) as f32;
                with_env(|env| {
                    let _ = env.call_method(
                        global.as_obj(),
                        jni::jni_str!("setVolume"),
                        jni::jni_sig!("(FF)V"),
                        &[JValue::Float(v), JValue::Float(v)],
                    );
                    let _ = env.exception_clear();
                });
            }
        })
    });
}

pub fn set_rate(handle: f64, rate: f64) {
    // MediaPlayer.setPlaybackParams requires API 23+. Errors are
    // swallowed — best-effort because some codecs don't support
    // arbitrary rate changes.
    PLAYERS.with(|p| {
        p.with_mut(handle, |entry| {
            if let Some(global) = lock_player(&entry.native.player) {
                with_env(|env| {
                    let pp_cls = match env.find_class(jni::jni_str!("android/media/PlaybackParams"))
                    {
                        Ok(c) => c,
                        Err(_) => {
                            let _ = env.exception_clear();
                            return;
                        }
                    };
                    let pp = match env.new_object(pp_cls, jni::jni_sig!("()V"), &[]) {
                        Ok(o) => o,
                        Err(_) => {
                            let _ = env.exception_clear();
                            return;
                        }
                    };
                    if env
                        .call_method(
                            &pp,
                            jni::jni_str!("setSpeed"),
                            jni::jni_sig!("(F)Landroid/media/PlaybackParams;"),
                            &[JValue::Float(rate as f32)],
                        )
                        .is_err()
                    {
                        let _ = env.exception_clear();
                        return;
                    }
                    let _ = env.call_method(
                        global.as_obj(),
                        jni::jni_str!("setPlaybackParams"),
                        jni::jni_sig!("(Landroid/media/PlaybackParams;)V"),
                        &[JValue::Object(&pp)],
                    );
                    let _ = env.exception_clear();
                });
            }
        })
    });
}

pub fn get_current_time(handle: f64) -> f64 {
    PLAYERS
        .with(|p| p.with(handle, |entry| current_time_seconds(&entry.native)))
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
    // The handle is currently advisory — MediaSessionCompat is a
    // process-wide singleton, so the most recent setNowPlaying wins.
    // Mirrors the Apple semantics; multi-player apps that need an
    // explicit active player should manage that themselves.
    let _ = handle;

    let title = unsafe { str_from_header(title_ptr) }.to_string();
    let artist = unsafe { str_from_header(artist_ptr) }.to_string();
    let album = unsafe { str_from_header(album_ptr) }.to_string();
    let artwork = unsafe { str_from_header(artwork_ptr) }.to_string();

    let session = match ensure_session() {
        Some(s) => s,
        None => return,
    };

    with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);

        // MediaMetadataCompat.Builder — putString returns the builder,
        // build() returns the metadata.
        let builder = match env.new_object(
            jni::jni_str!("android/support/v4/media/MediaMetadataCompat$Builder"),
            jni::jni_sig!("()V"),
            &[],
        ) {
            Ok(b) => b,
            Err(_) => {
                let _ = env.exception_clear();
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return;
            }
        };

        let put_string = |env: &mut jni::Env, key: &str, val: &str| {
            if val.is_empty() {
                return;
            }
            let k = match env.new_string(key) {
                Ok(s) => s,
                Err(_) => {
                    let _ = env.exception_clear();
                    return;
                }
            };
            let v = match env.new_string(val) {
                Ok(s) => s,
                Err(_) => {
                    let _ = env.exception_clear();
                    return;
                }
            };
            let _ = env.call_method(
                &builder,
                jni::jni_str!("putString"),
                jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/support/v4/media/MediaMetadataCompat$Builder;"),
                &[JValue::Object(&k.into()), JValue::Object(&v.into())],
            );
            let _ = env.exception_clear();
        };

        put_string(env, "android.media.metadata.TITLE", &title);
        put_string(env, "android.media.metadata.ARTIST", &artist);
        put_string(env, "android.media.metadata.ALBUM", &album);

        if !artwork.is_empty() {
            if let Some(bitmap) = decode_artwork(env, &artwork) {
                if let Ok(key) = env.new_string("android.media.metadata.ART") {
                    let _ = env.call_method(
                        &builder,
                        jni::jni_str!("putBitmap"),
                        jni::jni_sig!("(Ljava/lang/String;Landroid/graphics/Bitmap;)Landroid/support/v4/media/MediaMetadataCompat$Builder;"),
                        &[JValue::Object(&key.into()), JValue::Object(&bitmap)],
                    );
                    let _ = env.exception_clear();
                }
            }
        }

        let metadata = match env.call_method(
            &builder,
            jni::jni_str!("build"),
            jni::jni_sig!("()Landroid/support/v4/media/MediaMetadataCompat;"),
            &[],
        ) {
            Ok(v) => match v.l() {
                Ok(o) => o,
                Err(_) => {
                    unsafe {
                        let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                    }
                    return;
                }
            },
            Err(_) => {
                let _ = env.exception_clear();
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return;
            }
        };

        let _ = env.call_method(
            session.as_obj(),
            jni::jni_str!("setMetadata"),
            jni::jni_sig!("(Landroid/support/v4/media/MediaMetadataCompat;)V"),
            &[JValue::Object(&metadata)],
        );
        let _ = env.exception_clear();

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    });
}

pub fn destroy(handle: f64) {
    if let Some(entry) = PLAYERS.with(|p| p.remove(handle)) {
        if let Some(global) = lock_player(&entry.player) {
            with_env(|env| {
                let _ = env.call_method(
                    global.as_obj(),
                    jni::jni_str!("release"),
                    jni::jni_sig!("()V"),
                    &[],
                );
                let _ = env.exception_clear();
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

fn lock_player(p: &Arc<Mutex<Option<GlobalRef>>>) -> Option<GlobalRef> {
    p.lock().ok()?.clone()
}

fn with_env<F: FnOnce(&mut jni::Env)>(f: F) {
    jni_bridge::with_env(|env| {
        f(env);
    })
}

// ---------------------------------------------------------------------------
// Pump tick — driven from `app.rs::nativePumpTick` (UI thread, 125 Hz).
// Throttled internally to ~10 Hz so `onTimeUpdate` doesn't flood the JS
// callback queue.
// ---------------------------------------------------------------------------

/// Called from `Java_com_perry_app_PerryBridge_nativePumpTick`. Cheap
/// when there are no players; when there are, runs a state + time-update
/// tick every 12th call (~96 ms apart).
pub fn pump_tick() {
    let should_run = PUMP_COUNTER.with(|c| {
        let mut v = c.borrow_mut();
        *v = v.wrapping_add(1);
        *v % 12 == 0
    });
    if should_run {
        poll_tick();
    }
}

fn poll_tick() {
    PLAYERS.with(|p| {
        p.poll(|_, entry| {
            // Milliseconds, or -1 for a live stream.
            if entry.native.prepared.load(Ordering::Relaxed) && entry.duration_seconds == 0.0 {
                if let Some(global) = lock_player(&entry.native.player) {
                    jni_bridge::with_env(|env| {
                        if let Ok(v) = env.call_method(
                            global.as_obj(),
                            jni::jni_str!("getDuration"),
                            jni::jni_sig!("()I"),
                            &[],
                        ) {
                            let ms = v.i().unwrap_or(0);
                            if ms > 0 {
                                entry.duration_seconds = ms as f64 / 1000.0;
                            }
                        }
                        let _ = env.exception_clear();
                    })
                }
            }
            let state = derive_state(entry);
            let current = current_time_seconds(&entry.native);
            if state != entry.state && MEDIA_SESSION.get().is_some() {
                push_playback_state(state, current);
            }
            (state, current)
        });
    });
}

fn current_time_seconds(native: &NativePlayer) -> f64 {
    if let Some(global) = lock_player(&native.player) {
        return jni_bridge::with_env(|env| {
            if let Ok(v) = env.call_method(
                global.as_obj(),
                jni::jni_str!("getCurrentPosition"),
                jni::jni_sig!("()I"),
                &[],
            ) {
                let _ = env.exception_clear();
                return v.i().unwrap_or(0) as f64 / 1000.0;
            }
            let _ = env.exception_clear();
            0.0
        });
    }
    0.0
}

fn derive_state(entry: &Player<NativePlayer>) -> MediaState {
    if entry.native.error.load(Ordering::Relaxed) {
        return MediaState::Error;
    }
    if !entry.native.prepared.load(Ordering::Relaxed) {
        return MediaState::Loading;
    }
    if entry.at_end(current_time_seconds(&entry.native)) {
        return MediaState::Ended;
    }
    if !entry.has_started {
        return MediaState::Ready;
    }
    if let Some(global) = lock_player(&entry.native.player) {
        return jni_bridge::with_env(|env| {
            if let Ok(v) = env.call_method(
                global.as_obj(),
                jni::jni_str!("isPlaying"),
                jni::jni_sig!("()Z"),
                &[],
            ) {
                let _ = env.exception_clear();
                return if v.z().unwrap_or(false) {
                    MediaState::Playing
                } else {
                    MediaState::Paused
                };
            }
            let _ = env.exception_clear();
            MediaState::Paused
        });
    }
    MediaState::Paused
}

// ---------------------------------------------------------------------------
// MediaSessionCompat — lock-screen / Bluetooth / Wear OS integration.
// ---------------------------------------------------------------------------

/// Lazily construct the process-wide MediaSessionCompat. Returns the
/// session GlobalRef on success. Setting active=true is required for
/// the session to receive media-button events and surface metadata to
/// the system UI.
fn ensure_session() -> Option<GlobalRef> {
    let cell = MEDIA_SESSION.get_or_init(|| Mutex::new(None));
    {
        if let Ok(slot) = cell.lock() {
            if let Some(ref s) = *slot {
                return Some(s.clone());
            }
        }
    }

    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);

        let activity = crate::widgets::get_activity(env);
        let tag = match env.new_string("perry-media") {
            Ok(s) => s,
            Err(_) => {
                let _ = env.exception_clear();
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return None;
            }
        };

        let session = match env.new_object(
            jni::jni_str!("android/support/v4/media/session/MediaSessionCompat"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
            &[JValue::Object(&activity), JValue::Object(&tag.into())],
        ) {
            Ok(o) => o,
            Err(_) => {
                let _ = env.exception_clear();
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return None;
            }
        };

        let _ = env.call_method(
            &session,
            jni::jni_str!("setActive"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(true)],
        );
        let _ = env.exception_clear();

        // Wire the headphone/media-button callback. The Java helper class
        // PerryMediaSessionCallback extends MediaSessionCompat.Callback and
        // routes onPlay / onPause / onStop / onSeekTo to the native exports
        // below.
        if let Ok(callback) = env.new_object(
            jni::jni_str!("com/perry/app/PerryMediaSessionCallback"),
            jni::jni_sig!("()V"),
            &[],
        ) {
            let _ = env.call_method(
                &session,
                jni::jni_str!("setCallback"),
                jni::jni_sig!("(Landroid/support/v4/media/session/MediaSessionCompat$Callback;)V"),
                &[JValue::Object(&callback)],
            );
            let _ = env.exception_clear();
        } else {
            // The Java helper class isn't compiled into this APK — the
            // session still works for metadata / state, but headphone keys
            // will fall back to system defaults.
            let _ = env.exception_clear();
        }

        let global = match jni_bridge::new_global_ref(env, &session) {
            Ok(g) => g,
            Err(_) => {
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return None;
            }
        };
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }

        if let Ok(mut slot) = cell.lock() {
            *slot = Some(global.clone());
        }
        Some(global)
    })
}

/// Decode an artwork URL into an Android Bitmap. Returns the local-ref
/// JObject on success; failures (network error, decode failure, missing
/// file) are silently swallowed so set_now_playing still publishes the
/// title/artist/album metadata.
fn decode_artwork<'a>(env: &mut jni::Env<'a>, url: &str) -> Option<JObject<'a>> {
    let factory = "android/graphics/BitmapFactory";

    if url.starts_with("http://") || url.starts_with("https://") {
        let url_jstr = env.new_string(url).ok()?;
        let url_obj = env
            .new_object(
                jni::jni_str!("java/net/URL"),
                jni::jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&url_jstr.into())],
            )
            .ok()?;
        let stream = match env.call_method(
            &url_obj,
            jni::jni_str!("openStream"),
            jni::jni_sig!("()Ljava/io/InputStream;"),
            &[],
        ) {
            Ok(v) => v.l().ok()?,
            Err(_) => {
                let _ = env.exception_clear();
                return None;
            }
        };
        let bitmap = match env.call_static_method(
            jni::strings::JNIString::new(factory),
            jni::jni_str!("decodeStream"),
            jni::jni_sig!("(Ljava/io/InputStream;)Landroid/graphics/Bitmap;"),
            &[JValue::Object(&stream)],
        ) {
            Ok(v) => v.l().ok()?,
            Err(_) => {
                let _ = env.exception_clear();
                return None;
            }
        };
        let _ = env.call_method(&stream, jni::jni_str!("close"), jni::jni_sig!("()V"), &[]);
        let _ = env.exception_clear();
        if bitmap.is_null() {
            None
        } else {
            Some(bitmap)
        }
    } else {
        let path = url.strip_prefix("file://").unwrap_or(url);
        let path_jstr = env.new_string(path).ok()?;
        let bitmap = match env.call_static_method(
            jni::strings::JNIString::new(factory),
            jni::jni_str!("decodeFile"),
            jni::jni_sig!("(Ljava/lang/String;)Landroid/graphics/Bitmap;"),
            &[JValue::Object(&path_jstr.into())],
        ) {
            Ok(v) => v.l().ok()?,
            Err(_) => {
                let _ = env.exception_clear();
                return None;
            }
        };
        if bitmap.is_null() {
            None
        } else {
            Some(bitmap)
        }
    }
}

/// Build and push a PlaybackStateCompat reflecting the current player
/// state. Position is in seconds; converted to ms for the Java API.
/// State constants from PlaybackStateCompat: STOPPED=1, PAUSED=2,
/// PLAYING=3, BUFFERING=6, ERROR=7. Idle/Ready/Ended map to STOPPED.
fn push_playback_state(state: MediaState, position_seconds: f64) {
    let session = match MEDIA_SESSION
        .get()
        .and_then(|m| m.lock().ok().and_then(|s| s.clone()))
    {
        Some(s) => s,
        None => return,
    };

    let state_code: i32 = match state {
        MediaState::Playing => 3,
        MediaState::Paused => 2,
        MediaState::Loading => 6,
        MediaState::Error => 7,
        MediaState::Idle | MediaState::Ready | MediaState::Ended => 1,
    };
    let position_ms = (position_seconds * 1000.0).max(0.0) as i64;

    // ACTION_STOP=1, PLAY_PAUSE=512, PLAY=4, PAUSE=2, SEEK_TO=256,
    // SKIP_TO_NEXT=32, SKIP_TO_PREVIOUS=16. Bluetooth / Auto / Wear OS
    // greys out buttons whose action bit isn't set, so advertise the
    // full transport-control set we actually wire on the callback.
    let actions: i64 = 4 | 2 | 512 | 256 | 1 | 32 | 16;

    with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let builder = match env.new_object(
            jni::jni_str!("android/support/v4/media/session/PlaybackStateCompat$Builder"),
            jni::jni_sig!("()V"),
            &[],
        ) {
            Ok(b) => b,
            Err(_) => {
                let _ = env.exception_clear();
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &JObject::null());
                }
                return;
            }
        };
        let _ = env.call_method(
            &builder,
            jni::jni_str!("setState"),
            jni::jni_sig!("(IJF)Landroid/support/v4/media/session/PlaybackStateCompat$Builder;"),
            &[
                JValue::Int(state_code),
                JValue::Long(position_ms),
                JValue::Float(1.0),
            ],
        );
        let _ = env.exception_clear();
        let _ = env.call_method(
            &builder,
            jni::jni_str!("setActions"),
            jni::jni_sig!("(J)Landroid/support/v4/media/session/PlaybackStateCompat$Builder;"),
            &[JValue::Long(actions)],
        );
        let _ = env.exception_clear();
        let built = match env.call_method(
            &builder,
            jni::jni_str!("build"),
            jni::jni_sig!("()Landroid/support/v4/media/session/PlaybackStateCompat;"),
            &[],
        ) {
            Ok(v) => v.l().ok(),
            Err(_) => {
                let _ = env.exception_clear();
                None
            }
        };
        if let Some(ps) = built {
            let _ = env.call_method(
                session.as_obj(),
                jni::jni_str!("setPlaybackState"),
                jni::jni_sig!("(Landroid/support/v4/media/session/PlaybackStateCompat;)V"),
                &[JValue::Object(&ps)],
            );
            let _ = env.exception_clear();
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    });
}

// ---------------------------------------------------------------------------
// JNI exports invoked from PerryMediaSessionCallback.java when the user
// taps headphone / Bluetooth / Wear OS / lock-screen transport controls.
// All four are no-ops if there's no live player.
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryMediaSessionCallback_nativeMediaSessionPlay(
    _env: jni::EnvUnowned,
    _class: JObject,
) {
    if let Some(h) = PLAYERS.with(|p| p.first_handle()) {
        play(h);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryMediaSessionCallback_nativeMediaSessionPause(
    _env: jni::EnvUnowned,
    _class: JObject,
) {
    if let Some(h) = PLAYERS.with(|p| p.first_handle()) {
        pause(h);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryMediaSessionCallback_nativeMediaSessionStop(
    _env: jni::EnvUnowned,
    _class: JObject,
) {
    if let Some(h) = PLAYERS.with(|p| p.first_handle()) {
        stop(h);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryMediaSessionCallback_nativeMediaSessionSeekTo(
    _env: jni::EnvUnowned,
    _class: JObject,
    position_ms: jni::sys::jlong,
) {
    if let Some(h) = PLAYERS.with(|p| p.first_handle()) {
        seek(h, (position_ms as f64) / 1000.0);
    }
}
