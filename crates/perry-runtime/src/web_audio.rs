//! `perry/audio`, `perry/media` and the `perry/system` microphone on
//! `--target web-runtime`. The page (`page-audio.js`) owns every handle; the
//! guest keeps only the closures, and a host without a page answers zeros.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;

use crate::web_host::{self, AUDIO, AUDIO_DATA};
use crate::web_state::{self, Callback, Control};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Event {
    /// By the voice's serial: a voice handle is reused.
    Ended(i64),
    State(i64),
    Time(i64),
}

crate::perry_thread_local! {
    static CALLBACKS: RefCell<HashMap<Event, Callback>> = RefCell::new(HashMap::new());
    static LISTENER: Cell<i32> = const { Cell::new(0) };
}

fn ask(fields: &[&str]) -> String {
    let reply = web_host::call(AUDIO, fields.join("\0").as_bytes()).unwrap_or_default();
    String::from_utf8_lossy(&reply).into_owned()
}

fn send(method: &str, args: &[f64]) -> String {
    let mut fields = vec![method.to_owned()];
    fields.extend(args.iter().map(f64::to_string));
    ask(&fields.iter().map(String::as_str).collect::<Vec<_>>())
}

fn number(method: &str, args: &[f64]) -> f64 {
    send(method, args).parse().unwrap_or(0.0)
}

/// Blocks, running the page, until the reply to the last asynchronous request.
/// An empty reply is still pending; a settled one starts with `=`.
fn wait() -> String {
    loop {
        match web_host::call(AUDIO, b"wait") {
            Some(reply) if reply.is_empty() => std::thread::sleep(Duration::from_millis(5)),
            Some(reply) => return String::from_utf8_lossy(&reply[1..]).into_owned(),
            None => return String::new(),
        }
    }
}

fn read(string: i64) -> String {
    // SAFETY: codegen passes a live string header or null.
    unsafe { crate::string::header_str_checked(string as *const crate::StringHeader) }
        .map(str::to_owned)
        .unwrap_or_default()
}

fn new_string(value: &str) -> i64 {
    crate::string::js_string_from_str(value) as i64
}

fn boxed(value: &str) -> f64 {
    crate::value::js_nanbox_string(new_string(value))
}

/// The one listener ID every audio and media event of this program arrives on.
fn listener() -> i32 {
    LISTENER.with(|id| {
        if id.get() == 0 {
            id.set(web_state::listener(Control::Audio));
        }
        id.get()
    })
}

fn keep(event: Event, callback: f64) {
    if let Some(slot) = web_state::slot(callback) {
        CALLBACKS.with(|c| c.borrow_mut().insert(event, slot));
        web_state::prune();
    }
}

fn kept(event: Event) -> Option<Callback> {
    CALLBACKS.with(|c| c.borrow().get(&event).cloned())
}

fn forget(event: Event) {
    CALLBACKS.with(|c| c.borrow_mut().remove(&event));
    web_state::prune();
}

/// `"ended <serial>"`, `"drop <serial>"`, `"state <player> <state>"` or `"time <player> <at> <of>"`.
pub(crate) fn on_event(event: &str) {
    let mut words = event.split(' ');
    let kind = words.next().unwrap_or_default();
    let Some(handle) = words.next().and_then(|h| h.parse().ok()) else {
        return;
    };
    match kind {
        "ended" => {
            if let Some(slot) = kept(Event::Ended(handle)) {
                web_state::invoke(slot.get(), None);
            }
            // After `slot` is dropped, or the prune would keep the closure.
            forget(Event::Ended(handle));
        }
        "drop" => forget(Event::Ended(handle)),
        "state" => {
            if let Some(slot) = kept(Event::State(handle)) {
                let state = boxed(words.next().unwrap_or_default());
                web_state::invoke(slot.get(), Some(state));
            }
        }
        _ => {
            if let Some(slot) = kept(Event::Time(handle)) {
                let mut next = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
                let (at, of) = (next(), next());
                web_state::invoke2(slot.get(), at, of);
            }
        }
    }
}

// perry/audio

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_load_sound(path: i64, bus: f64, _stream: f64) -> i64 {
    let path = read(path);
    if path.is_empty() {
        return 0;
    }
    ask(&["load", &path, &bus.to_string()]);
    wait().parse().unwrap_or(0)
}

macro_rules! commands {
    ($($symbol:ident($($arg:ident),*) => $method:literal;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol($($arg: f64),*) {
            send($method, &[$($arg),*]);
        }
    )*};
}

macro_rules! queries {
    ($($symbol:ident($($arg:ident),*) => $method:literal;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol($($arg: f64),*) -> f64 {
            number($method, &[$($arg),*])
        }
    )*};
}

commands! {
    perry_audio_unload(sound) => "unload";
    perry_audio_stop(handle, fade_ms) => "stop";
    perry_audio_pause(voice) => "pause";
    perry_audio_resume(voice) => "resume";
    perry_audio_set_volume(handle, volume, fade_ms) => "volume";
    perry_audio_set_rate(voice, rate) => "rate";
    perry_audio_set_pan(voice, pan) => "pan";
    perry_audio_fade_in(voice, ms, volume) => "fadeIn";
    perry_audio_fade_out(voice, ms) => "fadeOut";
    perry_audio_destroy_bus(bus) => "destroyBus";
    perry_audio_suspend() => "suspend";
    perry_audio_resume_all() => "resumeAll";
}

queries! {
    perry_audio_is_playing(handle) => "isPlaying";
    perry_audio_get_duration(sound) => "duration";
    perry_audio_get_position(voice) => "position";
}

/// A boolean argument arrives NaN-boxed.
fn flag(value: f64) -> f64 {
    f64::from(crate::value::js_is_truthy(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_mute_bus(bus: f64, muted: f64) {
    send("muteBus", &[bus, flag(muted)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_solo_bus(bus: f64, soloed: f64) {
    send("soloBus", &[bus, flag(soloed)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_play(
    sound: f64,
    volume: f64,
    looping: f64,
    rate: f64,
    pan: f64,
    fade_ms: f64,
) -> i64 {
    number("play", &[sound, volume, flag(looping), rate, pan, fade_ms]) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_crossfade(from: f64, to: f64, ms: f64) {
    perry_audio_fade_out(from, ms);
    perry_audio_fade_in(to, ms, 1.0);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_create_bus(_name: i64, parent: f64) -> i64 {
    number("createBus", &[parent]) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_set_master_volume(volume: f64, fade_ms: f64) {
    send("volume", &[0.0, volume, fade_ms]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_audio_on_ended(voice: f64, callback: f64) {
    let serial = number("onEnded", &[voice, f64::from(listener())]) as i64;
    if serial != 0 {
        keep(Event::Ended(serial), callback);
    }
}

/// The sound is decoded when `loadSound` returns, so the callback runs now.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn perry_audio_on_loaded(sound: f64, callback: f64) {
    if number("loaded", &[sound]) != 0.0 && web_state::is_callback(callback) {
        web_state::invoke(callback, None);
    }
}

// perry/media

fn media(method: &str, player: f64, args: &[&str]) -> String {
    let player = player.to_string();
    let mut fields = vec!["media", method, &player];
    fields.extend_from_slice(args);
    ask(&fields)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_create_player(url: i64) -> i64 {
    let url = read(url);
    if url.is_empty() {
        return 0;
    }
    ask(&["createPlayer", &url]).parse().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_play(player: f64) {
    media("play", player, &[]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_pause(player: f64) {
    media("pause", player, &[]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_stop(player: f64) {
    media("stop", player, &[]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_seek(player: f64, seconds: f64) {
    media("seek", player, &[&seconds.to_string()]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_volume(player: f64, volume: f64) {
    media("volume", player, &[&volume.to_string()]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_rate(player: f64, rate: f64) {
    media("rate", player, &[&rate.to_string()]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_current_time(player: f64) -> f64 {
    media("time", player, &[]).parse().unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_duration(player: f64) -> f64 {
    media("duration", player, &[]).parse().unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_state(player: f64) -> i64 {
    let state = media("state", player, &[]);
    new_string(if state.is_empty() { "idle" } else { &state })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_is_playing(player: f64) -> f64 {
    f64::from(media("state", player, &[]) == "playing")
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_on_state_change(player: f64, callback: f64) {
    keep(Event::State(player as i64), callback);
    media("onState", player, &[&listener().to_string()]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_on_time_update(player: f64, callback: f64) {
    keep(Event::Time(player as i64), callback);
    media("onTime", player, &[&listener().to_string()]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_now_playing(
    player: f64,
    title: i64,
    artist: i64,
    album: i64,
    artwork: i64,
) {
    let [title, artist, album, artwork] = [title, artist, album, artwork].map(read);
    media("nowPlaying", player, &[&title, &artist, &album, &artwork]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_destroy(player: f64) {
    media("destroy", player, &[]);
    forget(Event::State(player as i64));
    forget(Event::Time(player as i64));
}

// perry/system

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_start() -> i64 {
    ask(&["micStart"]);
    wait().parse().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_stop() {
    ask(&["micStop"]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_level() -> f64 {
    number("level", &[])
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_peak() -> f64 {
    number("peak", &[])
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_waveform(count: f64) -> f64 {
    let samples: Vec<f64> = send("waveform", &[count])
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(samples.len() as u32));
    for sample in samples {
        let next = array.with_mut_ptr(|p| crate::array::js_array_push_f64(p, sample));
        array.set_raw_mut_ptr(next);
    }
    array.with_const_ptr(|p: *const u8| crate::value::js_nanbox_pointer(p as i64))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_set_output_filename(filename: i64) {
    ask(&["outputFile", &read(filename)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_start_recording() {
    ask(&["recordStart"]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_stop_recording() {
    ask(&["recordStop"]);
    let filename = wait();
    if filename.is_empty() {
        return;
    }
    let wav = web_host::call(AUDIO_DATA, &[]).unwrap_or_default();
    if let Err(error) = std::fs::write(&filename, wav) {
        eprintln!("[audio] failed to write {filename}: {error}");
    }
}
