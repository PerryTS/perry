//! Audio capture for Windows using WASAPI (Windows Audio Session API).
//!
//! Uses the default capture device in shared mode with event-driven buffering.

use std::sync::atomic::{AtomicBool, Ordering};

static RUNNING: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
}

#[cfg(target_os = "windows")]
pub fn start() -> i64 {
    use windows::core::*;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;

    if RUNNING.load(Ordering::Relaxed) {
        return 1;
    }

    RUNNING.store(true, Ordering::Relaxed);

    std::thread::spawn(|| {
        unsafe {
            // Initialize COM on this thread
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_err() {
                eprintln!("[audio] COM init failed");
                RUNNING.store(false, Ordering::Relaxed);
                return;
            }

            // Get default capture device
            let enumerator: IMMDeviceEnumerator =
                match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                    Ok(e) => e,
                    Err(_) => {
                        eprintln!("[audio] Failed to create device enumerator");
                        RUNNING.store(false, Ordering::Relaxed);
                        CoUninitialize();
                        return;
                    }
                };

            let device = match enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
                Ok(d) => d,
                Err(_) => {
                    eprintln!("[audio] No capture device found");
                    RUNNING.store(false, Ordering::Relaxed);
                    CoUninitialize();
                    return;
                }
            };

            // Activate audio client
            let audio_client: IAudioClient = match device.Activate(CLSCTX_ALL, None) {
                Ok(c) => c,
                Err(_) => {
                    eprintln!("[audio] Failed to activate audio client");
                    RUNNING.store(false, Ordering::Relaxed);
                    CoUninitialize();
                    return;
                }
            };

            // Get mix format
            let mix_format_ptr = match audio_client.GetMixFormat() {
                Ok(f) => f,
                Err(_) => {
                    eprintln!("[audio] Failed to get mix format");
                    RUNNING.store(false, Ordering::Relaxed);
                    CoUninitialize();
                    return;
                }
            };
            let mix_format = &*mix_format_ptr;
            let sample_rate = mix_format.nSamplesPerSec;
            let channels = mix_format.nChannels as usize;
            let bits_per_sample = mix_format.wBitsPerSample;

            eprintln!(
                "[audio] WASAPI format: {}Hz, {} ch, {} bit",
                sample_rate, channels, bits_per_sample
            );

            // Initialize in shared mode
            // Buffer duration: 100ms in 100-nanosecond units
            let buffer_duration: i64 = 1_000_000; // 100ms
            if audio_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    0,
                    buffer_duration,
                    0,
                    mix_format_ptr,
                    None,
                )
                .is_err()
            {
                eprintln!("[audio] Failed to initialize audio client");
                RUNNING.store(false, Ordering::Relaxed);
                CoUninitialize();
                return;
            }

            // Get capture client
            let capture_client: IAudioCaptureClient = match audio_client.GetService() {
                Ok(c) => c,
                Err(_) => {
                    eprintln!("[audio] Failed to get capture client");
                    RUNNING.store(false, Ordering::Relaxed);
                    CoUninitialize();
                    return;
                }
            };

            // Start capture
            if audio_client.Start().is_err() {
                eprintln!("[audio] Failed to start capture");
                RUNNING.store(false, Ordering::Relaxed);
                CoUninitialize();
                return;
            }

            eprintln!("[audio] WASAPI capture started");

            perry_ui::capture::reset();
            let is_float = bits_per_sample == 32;

            // Capture loop
            while RUNNING.load(Ordering::Relaxed) {
                // Sleep briefly to let buffer accumulate
                std::thread::sleep(std::time::Duration::from_millis(20));

                // Read all available packets
                loop {
                    let packet_length = match capture_client.GetNextPacketSize() {
                        Ok(len) => len,
                        Err(_) => break,
                    };
                    if packet_length == 0 {
                        break;
                    }

                    let mut data_ptr: *mut u8 = std::ptr::null_mut();
                    let mut frames_available: u32 = 0;
                    let mut flags: u32 = 0;

                    if capture_client
                        .GetBuffer(&mut data_ptr, &mut frames_available, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }

                    let n = frames_available as usize;
                    if n > 0 && !data_ptr.is_null() {
                        // The first channel only.
                        let samples: Vec<f32> = (0..n)
                            .map(|i| {
                                if is_float {
                                    *(data_ptr as *const f32).add(i * channels)
                                } else {
                                    // 16-bit PCM
                                    f32::from(*(data_ptr as *const i16).add(i * channels)) / 32768.0
                                }
                            })
                            .collect();
                        perry_ui::capture::process(&samples, f64::from(sample_rate));
                    }

                    let _ = capture_client.ReleaseBuffer(frames_available);
                }
            }

            let _ = audio_client.Stop();
            CoUninitialize();
            eprintln!("[audio] WASAPI capture stopped");
        }
    });

    1
}

#[cfg(not(target_os = "windows"))]
pub fn start() -> i64 {
    0
}

pub fn stop() {
    RUNNING.store(false, Ordering::Relaxed);
}

pub fn get_device_model() -> i64 {
    #[cfg(target_os = "windows")]
    {
        // Get computer name via environment variable (avoids Windows API versioning issues)
        let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".to_string());
        unsafe { js_string_from_bytes(name.as_ptr(), name.len() as i32) }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let model = b"Unknown";
        unsafe { js_string_from_bytes(model.as_ptr(), model.len() as i32) }
    }
}
