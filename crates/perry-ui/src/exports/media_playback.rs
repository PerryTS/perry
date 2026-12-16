//! Media playback.

#[macro_export]
macro_rules! export_media_playback {
    ($($player:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_create_player(url_ptr: i64) -> i64 {
            $($player)::+::create_player(url_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_destroy(handle: f64) {
            $($player)::+::destroy(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_play(handle: f64) {
            $($player)::+::play(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_pause(handle: f64) {
            $($player)::+::pause(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_stop(handle: f64) {
            $($player)::+::stop(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_seek(handle: f64, seconds: f64) {
            $($player)::+::seek(handle, seconds);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_set_volume(handle: f64, volume: f64) {
            $($player)::+::set_volume(handle, volume);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_set_rate(handle: f64, rate: f64) {
            $($player)::+::set_rate(handle, rate);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_get_current_time(handle: f64) -> f64 {
            $($player)::+::get_current_time(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_get_duration(handle: f64) -> f64 {
            $($player)::+::get_duration(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_get_state(handle: f64) -> i64 {
            $($player)::+::get_state(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_is_playing(handle: f64) -> f64 {
            $($player)::+::is_playing(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_on_state_change(handle: f64, closure: f64) {
            $($player)::+::on_state_change(handle, closure);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_on_time_update(handle: f64, closure: f64) {
            $($player)::+::on_time_update(handle, closure);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_media_set_now_playing(
            handle: f64,
            title_ptr: i64,
            artist_ptr: i64,
            album_ptr: i64,
            artwork_ptr: i64,
        ) {
            $($player)::+::set_now_playing(
                handle,
                title_ptr as *const u8,
                artist_ptr as *const u8,
                album_ptr as *const u8,
                artwork_ptr as *const u8,
            );
        }
    };
}
