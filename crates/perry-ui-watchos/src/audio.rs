use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

static CURRENT_DB: AtomicU64 = AtomicU64::new(0);
static CURRENT_PEAK: AtomicU64 = AtomicU64::new(0);

// =============================================================================
// Recording state
// =============================================================================

static RECORDING: AtomicBool = AtomicBool::new(false);
static RECORDED_SAMPLES: Mutex<Vec<f32>> = Mutex::new(Vec::new());
static OUTPUT_FILENAME: Mutex<String> = Mutex::new(String::new());
/// Sample rate captured live from the input format. Bits of an f64.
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

thread_local! {
    static ENGINE: RefCell<Option<Retained<AnyObject>>> = RefCell::new(None);
}

pub fn start() -> i64 {
    let already_running = ENGINE.with(|e| e.borrow().is_some());
    if already_running {
        return 1;
    }
    reset_meter();

    unsafe {
        let session_cls = match AnyClass::get(c"AVAudioSession") {
            Some(cls) => cls,
            // AVFAudio not linked / class not registered.
            None => return 0,
        };
        let session: *mut AnyObject = msg_send![session_cls, sharedInstance];
        if session.is_null() {
            return 0;
        }

        // Use setCategory:mode:options:error: for watchOS compatibility
        let category = objc2_foundation::NSString::from_str("AVAudioSessionCategoryPlayAndRecord");
        let mode = objc2_foundation::NSString::from_str("AVAudioSessionModeMeasurement");
        let options: usize = 0; // NSUInteger
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let _set_cat: bool = msg_send![session, setCategory: &*category
                                         mode: &*mode
                                         options: options
                                         error: &mut error];

        error = std::ptr::null_mut();
        let _set_active: bool = msg_send![session, setActive: true error: &mut error];

        // AVAudio{Session,Application}RecordPermission is a FourCC-coded
        // NSInteger, NOT 0/1/2:
        //   undetermined = 'undt' (0x756E_6474 = 1970168948)
        //   denied       = 'deny' (0x6465_6E79 = 1684369017)
        //   granted      = 'grnt' (0x6772_6E74 = 1735552628)
        // The old `== 1`/`== 0` checks never matched these FourCC values, so the
        // request was never issued (no system prompt) and the engine started
        // without mic access → the meter sat at silence. Use the correct
        // constants, and prefer the modern `AVAudioApplication` API which is
        // what actually drives the permission prompt on watchOS 10+/26
        // (AVAudioSession.requestRecordPermission is deprecated there).
        const PERM_GRANTED: usize = 0x6772_6E74; // 'grnt' — bytes g,r,n,t
        const PERM_DENIED: usize = 0x6465_6E79; // 'deny'

        let record_permission: usize;
        if let Some(app_cls) = AnyClass::get(c"AVAudioApplication") {
            let app: *mut AnyObject = msg_send![app_cls, sharedInstance];
            record_permission = msg_send![app, recordPermission];
            if record_permission != PERM_GRANTED && record_permission != PERM_DENIED {
                let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
                let _: () =
                    msg_send![app_cls, requestRecordPermissionWithCompletionHandler: &*block];
            }
        } else {
            record_permission = msg_send![session, recordPermission];
            if record_permission != PERM_GRANTED && record_permission != PERM_DENIED {
                let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
                let _: () = msg_send![session, requestRecordPermission: &*block];
            }
        }
        // Not yet granted: bail so the caller retries. Undetermined means the
        // system prompt is being shown; the next tick will pick up the grant.
        if record_permission != PERM_GRANTED {
            return 0;
        }

        let engine_cls = match AnyClass::get(c"AVAudioEngine") {
            Some(cls) => cls,
            None => return 0,
        };
        let engine: Retained<AnyObject> = msg_send![engine_cls, new];

        let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
        if input_node.is_null() {
            return 0;
        }

        // outputFormatForBus: takes NSUInteger (usize)
        let bus: usize = 0;
        let format: *mut AnyObject = msg_send![input_node, outputFormatForBus: bus];
        if format.is_null() {
            return 0;
        }

        let sample_rate: f64 = msg_send![format, sampleRate];
        if sample_rate <= 0.0 {
            return 0;
        }

        let tap_block =
            block2::RcBlock::new(move |buffer: *mut AnyObject, _when: *mut AnyObject| {
                process_audio_buffer(buffer, sample_rate);
            });

        let buffer_size: u32 = 1024;
        let tap_bus: u32 = 0; // AVAudioNodeBus is UInt32
        let _: () = msg_send![
            input_node,
            installTapOnBus: tap_bus
            bufferSize: buffer_size
            format: format
            block: &*tap_block
        ];

        let mut start_error: *mut AnyObject = std::ptr::null_mut();
        let started: bool = msg_send![&*engine, startAndReturnError: &mut start_error];
        if !started {
            let _: () = msg_send![input_node, removeTapOnBus: tap_bus];
            return 0;
        }

        ENGINE.with(|e| {
            *e.borrow_mut() = Some(engine);
        });
        1
    }
}

pub fn stop() {
    reset_meter();
    ENGINE.with(|e| {
        if let Some(engine) = e.borrow_mut().take() {
            unsafe {
                let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
                if !input_node.is_null() {
                    let bus: u32 = 0;
                    let _: () = msg_send![input_node, removeTapOnBus: bus];
                }
                let _: () = msg_send![&*engine, stop];
            }
        }
    });
}

pub fn get_level() -> f64 {
    f64::from_bits(CURRENT_DB.load(Ordering::Relaxed))
}

pub fn get_peak() -> f64 {
    f64::from_bits(CURRENT_PEAK.load(Ordering::Relaxed))
}

/// Device identifier (e.g. "Watch7,5") as a JS string handle, from
/// sysctl hw.machine — same source as the iOS/tvOS implementations.
pub fn get_device_model() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    let model = get_sysctl_model();
    unsafe { js_string_from_bytes(model.as_ptr(), model.len() as i32) }
}

fn get_sysctl_model() -> String {
    use std::ffi::CStr;
    let mut size: libc::size_t = 0;
    let name = c"hw.machine";
    unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        );
        if size == 0 {
            return "Unknown".to_string();
        }
        let mut buf = vec![0u8; size];
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
            std::ptr::null_mut(),
            0,
        );
        CStr::from_ptr(buf.as_ptr() as *const i8)
            .to_string_lossy()
            .into_owned()
    }
}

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
}

/// Set the output filename a subsequent `start_recording()` will write to.
pub fn set_output_filename(filename: &str) {
    let mut slot = OUTPUT_FILENAME.lock().unwrap();
    slot.clear();
    slot.push_str(filename);
}

/// Begin accumulating microphone samples into the recording buffer.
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
