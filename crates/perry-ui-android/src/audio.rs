//! Audio capture for Android using AudioRecord via JNI.
//!
//! Architecture: We create an AudioRecord via JNI, spawn a Rust thread that
//! reads PCM data via JNI calls and feeds `perry_ui::capture`.

use jni::JValue;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::jni_bridge;

static RUNNING: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
}

pub fn start() -> i64 {
    if RUNNING.load(Ordering::Relaxed) {
        return 1;
    }

    // Check RECORD_AUDIO permission. PerryActivity requests all dangerous
    // permissions declared in the manifest at startup (before native code runs),
    // so this should already be granted by the time we get here.
    let granted = jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let activity = crate::widgets::get_activity(env);
        let perm_str = env.new_string("android.permission.RECORD_AUDIO").unwrap();
        let result = env.call_static_method(
            jni::jni_str!("androidx/core/content/ContextCompat"),
            jni::jni_str!("checkSelfPermission"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)I"),
            &[JValue::Object(&activity), JValue::Object(&perm_str.into())],
        );
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }

        result.map(|v| v.i().unwrap_or(-1)).unwrap_or(-1) == 0
    });
    if !granted {
        return 0;
    }

    // Spawn a background thread that creates AudioRecord via JNI and reads data.
    // JNI calls must happen on a thread attached to the JVM.
    RUNNING.store(true, Ordering::Relaxed);

    std::thread::spawn(move || {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 32);

            // Constants for AudioRecord
            // AudioFormat.CHANNEL_IN_MONO = 16
            // AudioFormat.ENCODING_PCM_FLOAT = 4
            let sample_rate: i32 = 48000;
            let channel_config: i32 = 16; // CHANNEL_IN_MONO
            let audio_format: i32 = 4; // ENCODING_PCM_FLOAT
            let buffer_size_frames: i32 = 1024;

            // Get minimum buffer size
            let audio_record_cls = match env.find_class(jni::jni_str!("android/media/AudioRecord"))
            {
                Ok(cls) => cls,
                Err(_) => {
                    RUNNING.store(false, Ordering::Relaxed);
                    return;
                }
            };

            let min_buf = env.call_static_method(
                &audio_record_cls,
                jni::jni_str!("getMinBufferSize"),
                jni::jni_sig!("(III)I"),
                &[
                    JValue::Int(sample_rate),
                    JValue::Int(channel_config),
                    JValue::Int(audio_format),
                ],
            );
            let min_buffer_size = match min_buf {
                Ok(v) => v.i().unwrap_or(4096).max(buffer_size_frames * 4), // float = 4 bytes
                Err(_) => {
                    RUNNING.store(false, Ordering::Relaxed);
                    return;
                }
            };

            // Create AudioRecord. Audio source matters for level metering:
            // MIC (1) runs the vendor capture chain (AGC, noise suppression,
            // speech EQ) on many phones, compressing loud sounds and
            // suppressing steady noise. VOICE_RECOGNITION (6) is the source
            // the CDD (5.4) pins down for measurement: AGC and noise
            // reduction off, flat ±3 dB from 100 Hz to 4 kHz, and a defined
            // gain (90 dB SPL @ 1 kHz → RMS 2500 for 16-bit, ≈ −22.4 dBFS),
            // so apps can map dBFS to SPL. UNPROCESSED (9) is deliberately not
            // used: its CDD gain differs by ~10 dB, so readings would shift
            // depending on which source a device happened to accept.
            // MIC stays as the fallback for devices that reject source 6.
            let sources: [i32; 2] = [6, 1];

            let mut record_opt = None;
            for &audio_source in &sources {
                let created = env.new_object(
                    jni::jni_str!("android/media/AudioRecord"),
                    jni::jni_sig!("(IIIII)V"),
                    &[
                        JValue::Int(audio_source),
                        JValue::Int(sample_rate),
                        JValue::Int(channel_config),
                        JValue::Int(audio_format),
                        JValue::Int(min_buffer_size),
                    ],
                );
                let rec = match created {
                    Ok(r) => r,
                    Err(_) => {
                        let _ = env.exception_clear();
                        continue;
                    }
                };
                // Check state (1 = STATE_INITIALIZED)
                let state =
                    env.call_method(&rec, jni::jni_str!("getState"), jni::jni_sig!("()I"), &[]);
                if state.map(|v| v.i().unwrap_or(0)).unwrap_or(0) == 1 {
                    record_opt = Some(rec);
                    break;
                }
                let _ = env.exception_clear();
                let _ = env.call_method(&rec, jni::jni_str!("release"), jni::jni_sig!("()V"), &[]);
                let _ = env.exception_clear();
            }
            let record = match record_opt {
                Some(r) => r,
                None => {
                    RUNNING.store(false, Ordering::Relaxed);
                    return;
                }
            };

            // Start recording
            let _ = env.call_method(
                &record,
                jni::jni_str!("startRecording"),
                jni::jni_sig!("()V"),
                &[],
            );

            // Create a float array for reading samples
            let float_array = env
                .new_float_array(buffer_size_frames as usize)
                .expect("Failed to create float array");

            perry_ui::capture::reset();

            // Read loop
            while RUNNING.load(Ordering::Relaxed) {
                // AudioRecord.read(float[], int, int, int) — READ_BLOCKING = 0
                let read_result = env.call_method(
                    &record,
                    jni::jni_str!("read"),
                    jni::jni_sig!("([FIII)I"),
                    &[
                        JValue::Object(float_array.as_ref()),
                        JValue::Int(0),
                        JValue::Int(buffer_size_frames),
                        JValue::Int(0), // READ_BLOCKING
                    ],
                );

                let frames_read = match read_result {
                    Ok(v) => v.i().unwrap_or(0),
                    Err(_) => break,
                };

                if frames_read <= 0 {
                    continue;
                }

                // Copy float data from Java array to Rust
                let n = frames_read as usize;
                let mut samples = vec![0.0f32; n];
                let _ = float_array.get_region(env, 0, &mut samples);

                perry_ui::capture::process(&samples, f64::from(sample_rate));
            }

            // Stop and release
            let _ = env.call_method(&record, jni::jni_str!("stop"), jni::jni_sig!("()V"), &[]);
            let _ = env.call_method(&record, jni::jni_str!("release"), jni::jni_sig!("()V"), &[]);
        })
    });

    1
}

pub fn stop() {
    RUNNING.store(false, Ordering::Relaxed);
}

pub fn get_device_model() -> i64 {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);

        // android.os.Build.MODEL
        let build_cls = env.find_class(jni::jni_str!("android/os/Build")).ok();
        let model = build_cls
            .and_then(|cls| {
                env.get_static_field(
                    &cls,
                    jni::jni_str!("MODEL"),
                    jni::jni_sig!("Ljava/lang/String;"),
                )
                .ok()
                .and_then(|v| v.l().ok())
                .and_then(|obj| {
                    if obj.is_null() {
                        return None;
                    }
                    let jstr: jni::objects::JString =
                        unsafe { jni::objects::JString::from_raw(env, obj.into_raw()) };
                    jstr.try_to_string(env).ok().map(|s| String::from(s))
                })
            })
            .unwrap_or_else(|| "Unknown".to_string());

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }

        let bytes = model.as_bytes();
        unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as i32) }
    })
}
