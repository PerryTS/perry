//! Audio capture for Linux using PulseAudio simple API.
//!
//! Uses raw C FFI to libpulse-simple. Link with: -lpulse-simple -lpulse

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

static RUNNING: AtomicBool = AtomicBool::new(false);

static AUDIO_CALLBACK: Mutex<Option<f64>> = Mutex::new(None);

pub(crate) fn scan_gtk4_audio_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    if let Ok(mut callback) = AUDIO_CALLBACK.lock() {
        if let Some(callback) = callback.as_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    }
}

#[repr(C)]
struct PaSampleSpec {
    format: i32, // pa_sample_format_t
    rate: u32,
    channels: u8,
}

// pa_sample_format_t values
const PA_SAMPLE_FLOAT32LE: i32 = 5;

// pa_stream_direction_t
const PA_STREAM_RECORD: i32 = 2;

type PaSimple = *mut std::ffi::c_void;

unsafe extern "C" {
    fn pa_simple_new(
        server: *const std::ffi::c_char, // NULL for default
        name: *const std::ffi::c_char,   // application name
        dir: i32,                        // PA_STREAM_RECORD
        dev: *const std::ffi::c_char,    // NULL for default device
        stream_name: *const std::ffi::c_char,
        ss: *const PaSampleSpec,
        map: *const std::ffi::c_void,  // NULL for default channel map
        attr: *const std::ffi::c_void, // NULL for default buffering
        error: *mut i32,
    ) -> PaSimple;

    fn pa_simple_read(
        s: PaSimple,
        data: *mut std::ffi::c_void,
        bytes: usize,
        error: *mut i32,
    ) -> i32;

    fn pa_simple_free(s: PaSimple);
}

unsafe extern "C" {
    fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    fn js_closure_call2(closure: *const u8, this: perry_ffi::JsThis, arg1: f64, arg2: f64);
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_nanbox_pointer(ptr: i64) -> f64;
}

pub fn start() -> i64 {
    if RUNNING.load(Ordering::Relaxed) {
        return 1;
    }

    RUNNING.store(true, Ordering::Relaxed);

    std::thread::spawn(|| {
        let sample_rate: u32 = 48000;
        let buffer_frames: usize = 1024;

        let ss = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32LE,
            rate: sample_rate,
            channels: 1,
        };

        let app_name = c"perry-dbmeter";
        let stream_name = c"capture";

        let mut error: i32 = 0;
        let pa = unsafe {
            pa_simple_new(
                std::ptr::null(),
                app_name.as_ptr(),
                PA_STREAM_RECORD,
                std::ptr::null(),
                stream_name.as_ptr(),
                &ss,
                std::ptr::null(),
                std::ptr::null(),
                &mut error,
            )
        };

        if pa.is_null() {
            eprintln!("[audio] Failed to open PulseAudio stream (error {})", error);
            RUNNING.store(false, Ordering::Relaxed);
            return;
        }

        eprintln!(
            "[audio] PulseAudio capture started ({}Hz mono)",
            sample_rate
        );

        perry_ui::capture::reset();
        let mut buf = vec![0.0f32; buffer_frames];

        while RUNNING.load(Ordering::Relaxed) {
            let mut err: i32 = 0;
            let ret = unsafe {
                pa_simple_read(
                    pa,
                    buf.as_mut_ptr() as *mut std::ffi::c_void,
                    buffer_frames * std::mem::size_of::<f32>(),
                    &mut err,
                )
            };

            if ret < 0 {
                eprintln!("[audio] PulseAudio read error: {}", err);
                break;
            }

            perry_ui::capture::process(&buf, f64::from(sample_rate));
            invoke_audio_callback(buf.as_ptr(), buffer_frames);
        }

        unsafe {
            pa_simple_free(pa);
        }
        eprintln!("[audio] PulseAudio capture stopped");
    });

    1
}

pub fn stop() {
    RUNNING.store(false, Ordering::Relaxed);
}

pub fn get_device_model() -> i64 {
    // On Linux, use hostname as device identifier
    let mut hostname = [0u8; 256];
    let model = unsafe {
        if libc::gethostname(
            hostname.as_mut_ptr() as *mut std::ffi::c_char,
            hostname.len(),
        ) == 0
        {
            let len = hostname
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(hostname.len());
            std::str::from_utf8_unchecked(&hostname[..len]).to_string()
        } else {
            "Linux".to_string()
        }
    };
    unsafe { js_string_from_bytes(model.as_ptr(), model.len() as i32) }
}

pub fn register_audio_callback(callback: f64) {
    *AUDIO_CALLBACK.lock().unwrap() = Some(callback);
}

pub fn unregister_audio_callback() {
    *AUDIO_CALLBACK.lock().unwrap() = None;
}

/// Buffers posted to the main thread whose callback has not run yet. Capture
/// drops a buffer rather than queue past `MAX_PENDING_CALLBACKS` (about 170 ms
/// of audio), so a slow callback cannot grow delay and memory without bound.
static PENDING_CALLBACKS: AtomicUsize = AtomicUsize::new(0);
const MAX_PENDING_CALLBACKS: usize = 8;

/// Called on the capture thread. The callback runs on the GTK main thread,
/// the program's JS thread: run here, it would execute JS concurrently with
/// that thread and allocate what it schedules in the capture thread's arena,
/// which is freed when capture stops (#12145). `idle_add_once`, not
/// `MainContext::invoke`: `invoke` runs inline on this thread while no thread
/// owns the default context, as before the GTK loop starts. The samples are
/// copied, since `samples_ptr` is reused by the next read; the pointer the
/// callback receives is valid for the duration of the call.
pub fn invoke_audio_callback(samples_ptr: *const f32, num_samples: usize) {
    if AUDIO_CALLBACK.lock().unwrap().is_none() {
        return;
    }
    if PENDING_CALLBACKS.fetch_add(1, Ordering::AcqRel) >= MAX_PENDING_CALLBACKS {
        PENDING_CALLBACKS.fetch_sub(1, Ordering::AcqRel);
        return;
    }
    let samples = unsafe { std::slice::from_raw_parts(samples_ptr, num_samples) }.to_vec();
    gtk4::glib::idle_add_once(move || {
        PENDING_CALLBACKS.fetch_sub(1, Ordering::AcqRel);
        let Some(callback) = *AUDIO_CALLBACK.lock().unwrap() else {
            return;
        };
        let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
        let samples_val = unsafe { js_nanbox_pointer(samples.as_ptr() as i64) };
        unsafe {
            js_closure_call2(
                callback_ptr,
                perry_ffi::JsThis::UNDEFINED,
                samples_val,
                samples.len() as f64,
            );
        }
    });
}
