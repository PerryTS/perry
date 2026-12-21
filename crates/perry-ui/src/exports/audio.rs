//! The microphone. A backend opens and closes it; `crate::capture` does the rest.

#[macro_export]
macro_rules! export_audio {
    ($($audio:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_start() -> i64 {
            $($audio)::+::start()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_stop() {
            $($audio)::+::stop();
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_get_level() -> f64 {
            $crate::capture::level()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_get_peak() -> f64 {
            $crate::capture::peak()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_get_waveform(count: f64) -> f64 {
            $crate::capture::waveform(count)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_start_recording() {
            $crate::capture::start_recording();
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_stop_recording() {
            $crate::capture::stop_recording();
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_audio_set_output_filename(filename_ptr: i64) {
            let filename = unsafe { perry_ffi::copy_string_from_raw(filename_ptr as *const u8) };
            $crate::capture::set_output_filename(&filename);
        }
    };
}
