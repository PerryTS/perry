//! `perry_media_*` and `perry_system_audio_*`, the symbols compiled programs
//! call. `sounds.rs` exports `perry_audio_*` itself.

use super::{player, recorder};

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_create_player(url_ptr: i64) -> i64 {
    player::create_player(url_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_play(handle: f64) {
    player::play(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_pause(handle: f64) {
    player::pause(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_stop(handle: f64) {
    player::stop(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_seek(handle: f64, seconds: f64) {
    player::seek(handle, seconds);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_volume(handle: f64, volume: f64) {
    player::set_volume(handle, volume);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_rate(handle: f64, rate: f64) {
    player::set_rate(handle, rate);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_current_time(handle: f64) -> f64 {
    player::get_current_time(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_duration(handle: f64) -> f64 {
    player::get_duration(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_get_state(handle: f64) -> i64 {
    player::get_state(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_is_playing(handle: f64) -> f64 {
    player::is_playing(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_on_state_change(handle: f64, closure: f64) {
    player::on_state_change(handle, closure);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_on_time_update(handle: f64, closure: f64) {
    player::on_time_update(handle, closure);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_set_now_playing(
    handle: f64,
    title_ptr: i64,
    artist_ptr: i64,
    album_ptr: i64,
    artwork_ptr: i64,
) {
    player::set_now_playing(
        handle,
        title_ptr as *const u8,
        artist_ptr as *const u8,
        album_ptr as *const u8,
        artwork_ptr as *const u8,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_media_destroy(handle: f64) {
    player::destroy(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_start() -> i64 {
    recorder::start()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_stop() {
    recorder::stop();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_level() -> f64 {
    recorder::get_level()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_peak() -> f64 {
    recorder::get_peak()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_waveform(count: f64) -> f64 {
    recorder::get_waveform(count)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_set_output_filename(filename_ptr: i64) {
    let filename = unsafe { perry_ffi::copy_string_from_raw(filename_ptr as *const u8) };
    recorder::set_output_filename(&filename);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_start_recording() {
    recorder::start_recording();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_stop_recording() {
    recorder::stop_recording();
}
