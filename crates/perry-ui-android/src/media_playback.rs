//! Android streaming media playback (`perry/media`): `android.media.MediaPlayer` via JNI.
//!
//! `prepare()` waits for the network, so a worker thread runs it. It is the synchronous call
//! because an `OnPreparedListener` would need a Java helper class.

use crate::jni_bridge::GlobalRef;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::media::{Activity, Engine, MediaState, Players};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, OnceLock};

use crate::jni_bridge;

/// Process-wide MediaSessionCompat — lazily constructed on first
/// `set_now_playing` call. The session is shared across all players
/// because MediaSessionCompat surfaces a single Now Playing slot to the
/// system (lock-screen / Bluetooth / Wear OS), matching the Apple
/// MPNowPlayingInfoCenter semantics: most recent `setNowPlaying` wins.
static MEDIA_SESSION: OnceLock<Mutex<Option<GlobalRef>>> = OnceLock::new();

struct NativePlayer {
    /// Empty until the worker ends, and then `None` if the source could not be prepared.
    prepared: Arc<OnceLock<Option<GlobalRef>>>,
    /// The orders given before that, because a `MediaPlayer` takes none until it is prepared.
    early: RefCell<Vec<Order>>,
    /// What the program asked for. `setPlaybackParams` starts a paused player, so the speed waits
    /// for `start`.
    rate: Cell<Option<f64>>,
    /// The session has a position or a state that no longer holds.
    session_is_stale: Cell<bool>,
}

enum Order {
    Play,
    Pause,
    Seek(f64),
    Volume(f64),
    Rate(f64),
}

thread_local! {
    static PLAYERS: Players<NativePlayer> = const { Players::new() };
    /// Tick counter for throttling the polling — `nativePumpTick` fires
    /// every 8ms from the UI thread; we only need ~10 Hz state/time
    /// updates so we run the actual poll every 12 ticks (~96 ms).
    static PUMP_COUNTER: RefCell<u32> = const { RefCell::new(0) };
    /// The one of the last `setNowPlaying`: the session shows the state of no other.
    static NOW_PLAYING: Cell<i64> = const { Cell::new(0) };
}

perry_ui::media_player!(PLAYERS);

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn create_player(url_ptr: *const u8) -> i64 {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return 0;
    }
    let prepared = Arc::new(OnceLock::new());
    let result = Arc::clone(&prepared);
    let url = url.to_string();
    std::thread::spawn(move || {
        let _ = result.set(prepare(&url));
    });
    PLAYERS.with(|players| {
        players.insert(NativePlayer {
            prepared,
            early: RefCell::default(),
            rate: Cell::new(None),
            session_is_stale: Cell::new(false),
        })
    })
}

fn prepare(url: &str) -> Option<GlobalRef> {
    jni_bridge::in_frame(8, |env| {
        let player = env.new_object(
            jni::jni_str!("android/media/MediaPlayer"),
            jni::jni_sig!("()V"),
            &[],
        )?;
        let url = env.new_string(url)?;
        env.call_method(
            &player,
            jni::jni_str!("setDataSource"),
            jni::jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&url.into())],
        )?;
        const STREAM_MUSIC: i32 = 3;
        env.call_method(
            &player,
            jni::jni_str!("setAudioStreamType"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(STREAM_MUSIC)],
        )?;
        env.call_method(&player, jni::jni_str!("prepare"), jni::jni_sig!("()V"), &[])?;
        jni_bridge::new_global_ref(env, &player)
    })
}

impl NativePlayer {
    /// The player once it is prepared, with the early orders carried out.
    fn player(&self) -> Option<&GlobalRef> {
        let player = self.prepared.get()?.as_ref()?;
        for order in self.early.take() {
            self.carry_out(player, order);
        }
        Some(player)
    }

    fn order(&self, order: Order) {
        // Asked once: the worker can end at any time, and the next poll carries out what waits.
        if self.prepared.get().is_none() {
            self.early.borrow_mut().push(order);
        } else if let Some(player) = self.player() {
            self.carry_out(player, order);
        }
    }

    fn carry_out(&self, player: &GlobalRef, order: Order) {
        jni_bridge::in_frame(8, |env| {
            let player = player.as_obj();
            match order {
                Order::Play => {
                    env.call_method(player, jni::jni_str!("start"), jni::jni_sig!("()V"), &[])?;
                    if let Some(rate) = self.rate.get() {
                        apply_rate(env, player, rate)?;
                    }
                }
                Order::Pause => {
                    env.call_method(player, jni::jni_str!("pause"), jni::jni_sig!("()V"), &[])?;
                }
                Order::Seek(seconds) => {
                    env.call_method(
                        player,
                        jni::jni_str!("seekTo"),
                        jni::jni_sig!("(I)V"),
                        &[JValue::Int((seconds * 1000.0) as i32)],
                    )?;
                }
                Order::Volume(volume) => {
                    let volume = JValue::Float(volume as f32);
                    env.call_method(
                        player,
                        jni::jni_str!("setVolume"),
                        jni::jni_sig!("(FF)V"),
                        &[volume, volume],
                    )?;
                }
                Order::Rate(rate) => {
                    self.rate.set(Some(rate));
                    if is_playing_now(env, player)? {
                        apply_rate(env, player, rate)?;
                    }
                }
            }
            Ok(())
        });
    }
}

fn is_playing_now(env: &mut jni::Env, player: &JObject) -> jni::errors::Result<bool> {
    env.call_method(
        player,
        jni::jni_str!("isPlaying"),
        jni::jni_sig!("()Z"),
        &[],
    )?
    .z()
}

/// Some codecs refuse a speed, and then the player keeps the one it has.
fn apply_rate(env: &mut jni::Env, player: &JObject, rate: f64) -> jni::errors::Result<()> {
    let params = env.new_object(
        jni::jni_str!("android/media/PlaybackParams"),
        jni::jni_sig!("()V"),
        &[],
    )?;
    env.call_method(
        &params,
        jni::jni_str!("setSpeed"),
        jni::jni_sig!("(F)Landroid/media/PlaybackParams;"),
        &[JValue::Float(rate as f32)],
    )?;
    env.call_method(
        player,
        jni::jni_str!("setPlaybackParams"),
        jni::jni_sig!("(Landroid/media/PlaybackParams;)V"),
        &[JValue::Object(&params)],
    )?;
    Ok(())
}

/// `None` and a negative number, which a live stream gives as its duration, are 0.
fn seconds(milliseconds: Option<i32>) -> f64 {
    f64::from(milliseconds.unwrap_or(0).max(0)) / 1000.0
}

impl Engine for NativePlayer {
    fn play(&self) {
        self.order(Order::Play);
    }

    fn pause(&self) {
        self.order(Order::Pause);
    }

    fn seek(&self, seconds: f64) {
        self.order(Order::Seek(seconds));
        self.session_is_stale.set(true);
    }

    fn set_volume(&self, volume: f64) {
        self.order(Order::Volume(volume));
    }

    fn set_rate(&self, rate: f64) {
        self.order(Order::Rate(rate));
    }

    fn position(&self) -> f64 {
        seconds(self.player().and_then(|player| {
            jni_bridge::in_frame(2, |env| {
                env.call_method(
                    player.as_obj(),
                    jni::jni_str!("getCurrentPosition"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()
            })
        }))
    }

    fn duration(&self) -> f64 {
        seconds(self.player().and_then(|player| {
            jni_bridge::in_frame(2, |env| {
                env.call_method(
                    player.as_obj(),
                    jni::jni_str!("getDuration"),
                    jni::jni_sig!("()I"),
                    &[],
                )?
                .i()
            })
        }))
    }

    fn activity(&self) -> Activity {
        match (self.prepared.get(), self.player()) {
            (None, _) => Activity::Loading,
            (Some(_), None) => Activity::Failed,
            (Some(_), Some(player)) => {
                match jni_bridge::in_frame(2, |env| is_playing_now(env, player.as_obj())) {
                    Some(true) => Activity::Playing,
                    _ => Activity::Still,
                }
            }
        }
    }

    /// There is no listener for the end: the position tells it.
    fn take_ended(&self) -> bool {
        false
    }
}

pub fn set_now_playing(
    handle: f64,
    title_ptr: *const u8,
    artist_ptr: *const u8,
    album_ptr: *const u8,
    artwork_ptr: *const u8,
) {
    let title = unsafe { str_from_header(title_ptr) }.to_string();
    let artist = unsafe { str_from_header(artist_ptr) }.to_string();
    let album = unsafe { str_from_header(album_ptr) }.to_string();
    let artwork = unsafe { str_from_header(artwork_ptr) }.to_string();

    let session = match ensure_session() {
        Some(s) => s,
        None => return,
    };
    // A session starts without a state, and the last change may be long past.
    PLAYERS.with(|players| {
        players.with(handle, |native| {
            native.session_is_stale.set(true);
            NOW_PLAYING.set(handle as i64);
        })
    });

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
    if let Some(native) = PLAYERS.with(|players| players.remove(handle)) {
        if NOW_PLAYING.get() == handle as i64 {
            push_playback_state(MediaState::Idle, 0.0);
        }
        if let Some(Some(player)) = native.prepared.get() {
            jni_bridge::in_frame(2, |env| {
                env.call_method(
                    player.as_obj(),
                    jni::jni_str!("release"),
                    jni::jni_sig!("()V"),
                    &[],
                )
                .map(|_| ())
            });
        }
    }
}

fn with_env<F: FnOnce(&mut jni::Env)>(f: F) {
    jni_bridge::with_env(|env| {
        f(env);
    })
}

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
        PLAYERS.with(|players| {
            let now_playing = NOW_PLAYING.get();
            players.poll(|handle, native, sample| {
                if handle != now_playing {
                    return;
                }
                if native.session_is_stale.take() || sample.changed {
                    push_playback_state(sample.state, sample.position);
                }
            });
        });
    }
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
