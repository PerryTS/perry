//! Microphone capture (`perry/system` audio*): level metering, a waveform ring
//! buffer and WAV recording, fed by an AVAudioEngine input tap.

use crate::log::apple_log;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

// =============================================================================
// Shared atomic state — written by audio thread, read by main thread
// =============================================================================

static CURRENT_DB: AtomicU64 = AtomicU64::new(0);
static CURRENT_PEAK: AtomicU64 = AtomicU64::new(0);

/// The engine's input node has one bus. `AVAudioNodeBus` is an `NSUInteger`.
const INPUT_BUS: usize = 0;

const WAVEFORM_SIZE: usize = 256;
static WAVEFORM_WRITE_INDEX: AtomicU64 = AtomicU64::new(0);
static WAVEFORM_BUFFER: [AtomicU64; WAVEFORM_SIZE] = [const { AtomicU64::new(0) }; WAVEFORM_SIZE];

// =============================================================================
// Recording state
// =============================================================================

static RECORDING: AtomicBool = AtomicBool::new(false);
static RECORDED_SAMPLES: Mutex<Vec<f32>> = Mutex::new(Vec::new());
static OUTPUT_FILENAME: Mutex<String> = Mutex::new(String::new());
/// Sample rate captured live from the input format. Bits of an f64.
/// 0 means "not yet observed"; stop_recording falls back to 48000 in that case.
static RECORDING_SAMPLE_RATE: AtomicU64 = AtomicU64::new(0);

// =============================================================================
// Sound level metering — shared A-weighting + Fast time weighting
// (see perry_ui::sound_level). One meter per capture session; reset on
// start/stop so a restart re-primes instead of decaying from stale energy.
// =============================================================================

static METER: Mutex<Option<perry_ui::sound_level::SoundLevelMeter>> = Mutex::new(None);

fn reset_meter() {
    *METER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Feed one buffer through the shared meter. Returns `(level_db, peak)`.
fn meter_process(samples: &[f32], sample_rate: f64) -> (f64, f32) {
    let mut guard = METER.lock().unwrap_or_else(|e| e.into_inner());
    let meter =
        guard.get_or_insert_with(|| perry_ui::sound_level::SoundLevelMeter::new(sample_rate));
    meter.ensure_sample_rate(sample_rate);
    meter.process(samples)
}

// =============================================================================
// Thread-local state
// =============================================================================

thread_local! {
    static ENGINE: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

// =============================================================================
// Public API
// =============================================================================

/// Watch programs play sounds while the microphone is open.
#[cfg(target_os = "watchos")]
const SESSION_CATEGORY: &str = "AVAudioSessionCategoryPlayAndRecord";
#[cfg(not(any(target_os = "macos", target_os = "watchos")))]
const SESSION_CATEGORY: &str = "AVAudioSessionCategoryRecord";

/// Configure and activate the audio session and check the microphone
/// permission. Returns whether capture may start; while the permission prompt
/// is showing it may not, and the caller retries.
#[cfg(not(target_os = "macos"))]
unsafe fn prepare_session() -> bool {
    let Some(session_cls) = AnyClass::get(c"AVAudioSession") else {
        apple_log!("[audio] AVAudioSession not found");
        return false;
    };
    let session: *mut AnyObject = msg_send![session_cls, sharedInstance];
    if session.is_null() {
        apple_log!("[audio] sharedInstance is null");
        return false;
    }

    // Measurement mode turns off the voice processing (automatic gain, noise
    // reduction) that would make every level reading meaningless.
    let category = objc2_foundation::NSString::from_str(SESSION_CATEGORY);
    let mode = objc2_foundation::NSString::from_str("AVAudioSessionModeMeasurement");
    let options: usize = 0;
    let mut error: *mut AnyObject = std::ptr::null_mut();
    let category_set: bool = msg_send![
        session,
        setCategory: &*category,
        mode: &*mode,
        options: options,
        error: &mut error,
    ];
    if !category_set {
        apple_log!("[audio] failed to set audio session category/mode");
        // A watch can refuse the category and still capture.
        if !cfg!(target_os = "watchos") {
            return false;
        }
    }
    error = std::ptr::null_mut();
    let _: bool = msg_send![session, setActive: true, error: &mut error];

    // The permission is a four-character code, not 0, 1 or 2.
    const GRANTED: usize = 0x6772_6E74; // 'grnt'
    const DENIED: usize = 0x6465_6E79; // 'deny'

    let permission: usize;
    if let Some(app_cls) = AnyClass::get(c"AVAudioApplication") {
        let app: *mut AnyObject = msg_send![app_cls, sharedInstance];
        permission = msg_send![app, recordPermission];
        if permission != GRANTED && permission != DENIED {
            let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
            let _: () = msg_send![app_cls, requestRecordPermissionWithCompletionHandler: &*block];
        }
    } else if cfg!(target_os = "tvos") {
        // tvOS has no recording before AVAudioApplication, and its
        // AVAudioSession lacks the selectors used below.
        return false;
    } else {
        permission = msg_send![session, recordPermission];
        if permission != GRANTED && permission != DENIED {
            let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
            let _: () = msg_send![session, requestRecordPermission: &*block];
        }
    }
    match permission {
        GRANTED => true,
        DENIED => {
            apple_log!("[audio] microphone permission denied");
            false
        }
        _ => {
            apple_log!("[audio] requesting microphone permission");
            false
        }
    }
}

pub fn start() -> i64 {
    let already_running = ENGINE.with(|e| e.borrow().is_some());
    if already_running {
        return 1;
    }
    reset_meter();

    unsafe {
        #[cfg(not(target_os = "macos"))]
        if !prepare_session() {
            return 0;
        }

        // Create AVAudioEngine
        let engine_cls = match AnyClass::get(c"AVAudioEngine") {
            Some(cls) => cls,
            None => {
                apple_log!("[audio] AVAudioEngine not found");
                return 0;
            }
        };
        let engine: Retained<AnyObject> = msg_send![engine_cls, new];

        // Get input node
        let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
        if input_node.is_null() {
            apple_log!("[audio] inputNode is null");
            return 0;
        }

        // Get format
        let format: *mut AnyObject = msg_send![input_node, outputFormatForBus: INPUT_BUS];
        if format.is_null() {
            apple_log!("[audio] could not get input format");
            return 0;
        }

        let sample_rate: f64 = msg_send![format, sampleRate];
        // Installing a tap with a 0 Hz format raises an Objective-C exception.
        if sample_rate <= 0.0 {
            apple_log!("[audio] no input device");
            return 0;
        }
        apple_log!("[audio] input format: {}Hz", sample_rate);

        // Create tap block
        let tap_block =
            block2::RcBlock::new(move |buffer: *mut AnyObject, _when: *mut AnyObject| {
                process_audio_buffer(buffer, sample_rate);
            });

        // Install tap
        let buffer_size: u32 = 1024;
        let _: () = msg_send![
            input_node,
            installTapOnBus: INPUT_BUS,
            bufferSize: buffer_size,
            format: format,
            block: &*tap_block,
        ];

        // Start engine
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let started: bool = msg_send![&*engine, startAndReturnError: &mut error];
        if !started {
            apple_log!("[audio] failed to start engine: {}", describe(error));
            let _: () = msg_send![input_node, removeTapOnBus: INPUT_BUS];
            return 0;
        }

        apple_log!("[audio] engine started successfully");
        ENGINE.with(|e| {
            *e.borrow_mut() = Some(engine);
        });
        1
    }
}

unsafe fn describe(error: *mut AnyObject) -> String {
    if error.is_null() {
        return "no error object".to_string();
    }
    let text: Option<Retained<objc2_foundation::NSString>> = msg_send![error, localizedDescription];
    text.map_or_else(String::new, |text| text.to_string())
}

pub fn stop() {
    reset_meter();
    ENGINE.with(|e| {
        if let Some(engine) = e.borrow_mut().take() {
            unsafe {
                let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
                if !input_node.is_null() {
                    let _: () = msg_send![input_node, removeTapOnBus: INPUT_BUS];
                }
                let _: () = msg_send![&*engine, stop];
            }
            apple_log!("[audio] engine stopped");
        }
    });
}

pub fn get_level() -> f64 {
    f64::from_bits(CURRENT_DB.load(Ordering::Relaxed))
}

pub fn get_peak() -> f64 {
    f64::from_bits(CURRENT_PEAK.load(Ordering::Relaxed))
}

pub fn get_waveform(count: f64) -> f64 {
    let n = (count as usize).min(WAVEFORM_SIZE);
    let write_idx = WAVEFORM_WRITE_INDEX.load(Ordering::Relaxed) as usize;
    unsafe {
        let mut array = perry_ffi::js_array_alloc(n as u32);
        for i in 0..n {
            let idx = (write_idx + WAVEFORM_SIZE - n + i) % WAVEFORM_SIZE;
            let reading = perry_ffi::JsValue::from_number(f64::from_bits(
                WAVEFORM_BUFFER[idx].load(Ordering::Relaxed),
            ));
            array = perry_ffi::js_array_push(array, reading);
        }
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(array).bits())
    }
}

/// Set the output filename a subsequent `start_recording()` will write to.
pub fn set_output_filename(filename: &str) {
    let mut slot = OUTPUT_FILENAME.lock().unwrap();
    slot.clear();
    slot.push_str(filename);
}

/// Begin accumulating microphone samples into the recording buffer. The
/// AVAudioEngine tap installed by `start()` must already be running.
pub fn start_recording() {
    RECORDED_SAMPLES.lock().unwrap().clear();
    RECORDING.store(true, Ordering::Relaxed);
}

/// Stop recording and flush samples as a 16-bit mono PCM WAV.
pub fn stop_recording() {
    RECORDING.store(false, Ordering::Relaxed);

    let filename = {
        let mut slot = OUTPUT_FILENAME.lock().unwrap();
        if slot.is_empty() {
            return;
        }
        std::mem::take(&mut *slot)
    };

    let samples = std::mem::take(&mut *RECORDED_SAMPLES.lock().unwrap());
    if samples.is_empty() {
        return;
    }

    let observed = f64::from_bits(RECORDING_SAMPLE_RATE.load(Ordering::Relaxed));
    let sample_rate = if observed > 0.0 {
        observed as u32
    } else {
        48_000
    };

    if let Ok(mut file) = File::create(&filename) {
        let _ = write_wav_header(&mut file, samples.len() as u32, sample_rate);
        let _ = write_wav_samples(&mut file, &samples);
    }
}

// =============================================================================
// WAV file utilities — 16-bit mono PCM
// =============================================================================

fn write_u32_le(writer: &mut File, value: u32) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

fn write_u16_le(writer: &mut File, value: u16) -> std::io::Result<()> {
    writer.write_all(&value.to_le_bytes())
}

fn write_wav_header(writer: &mut File, num_samples: u32, sample_rate: u32) -> std::io::Result<()> {
    let bits_per_sample: u16 = 16;
    let channels: u16 = 1;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample) / 8;
    let block_align = u32::from(channels) * u32::from(bits_per_sample) / 8;
    let data_size = num_samples * u32::from(channels) * u32::from(bits_per_sample) / 8;
    let chunk_size = 36 + data_size;

    writer.write_all(b"RIFF")?;
    write_u32_le(writer, chunk_size)?;
    writer.write_all(b"WAVE")?;
    writer.write_all(b"fmt ")?;
    write_u32_le(writer, 16)?;
    write_u16_le(writer, 1)?;
    write_u16_le(writer, channels)?;
    write_u32_le(writer, sample_rate)?;
    write_u32_le(writer, byte_rate)?;
    write_u16_le(writer, block_align as u16)?;
    write_u16_le(writer, bits_per_sample)?;
    writer.write_all(b"data")?;
    write_u32_le(writer, data_size)?;
    Ok(())
}

fn write_wav_samples(writer: &mut File, samples: &[f32]) -> std::io::Result<()> {
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let int_sample = (clamped * i16::MAX as f32) as i16;
        writer.write_all(&int_sample.to_le_bytes())?;
    }
    Ok(())
}

// =============================================================================
// Internal: Audio processing
// =============================================================================

unsafe fn process_audio_buffer(buffer: *mut AnyObject, sample_rate: f64) {
    if buffer.is_null() {
        return;
    }

    let float_channel_data: *const *const f32 = msg_send![buffer, floatChannelData];
    if float_channel_data.is_null() {
        return;
    }

    let frame_length: u32 = msg_send![buffer, frameLength];
    if frame_length == 0 {
        return;
    }

    let samples: *const f32 = *float_channel_data;
    if samples.is_null() {
        return;
    }

    let n = frame_length as usize;

    if RECORDING.load(Ordering::Relaxed) {
        RECORDING_SAMPLE_RATE.store(sample_rate.to_bits(), Ordering::Relaxed);
        let slice = std::slice::from_raw_parts(samples, n);
        RECORDED_SAMPLES.lock().unwrap().extend_from_slice(slice);
    }

    // A-weighted, Fast (125 ms) energy-domain level — see perry_ui::sound_level.
    let (smoothed, peak) = meter_process(std::slice::from_raw_parts(samples, n), sample_rate);

    CURRENT_DB.store(smoothed.to_bits(), Ordering::Relaxed);
    CURRENT_PEAK.store((peak as f64).to_bits(), Ordering::Relaxed);

    let idx = WAVEFORM_WRITE_INDEX.load(Ordering::Relaxed) as usize % WAVEFORM_SIZE;
    WAVEFORM_BUFFER[idx].store(smoothed.to_bits(), Ordering::Relaxed);
    WAVEFORM_WRITE_INDEX.store((idx + 1) as u64, Ordering::Relaxed);
}
