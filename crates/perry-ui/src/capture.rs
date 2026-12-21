//! What `perry/system` does with microphone samples, shared by every native
//! backend: level metering, the recent levels and WAV recording.
//!
//! A backend opens the microphone, calls [`reset`] and then [`process`] with
//! each buffer, on whatever thread the system delivers it.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Mutex, MutexGuard};

use crate::sound_level::SoundLevelMeter;

/// How many levels [`waveform`] can look back.
const HISTORY: usize = 256;

struct Capture {
    meter: Option<SoundLevelMeter>,
    level: f64,
    peak: f64,
    /// The level after each buffer, a ring whose oldest entry is at `next`.
    levels: [f64; HISTORY],
    next: usize,
    recording: Option<Recording>,
    output: String,
}

struct Recording {
    samples: Vec<f32>,
    /// Of the last buffer.
    sample_rate: u32,
}

static CAPTURE: Mutex<Capture> = Mutex::new(Capture {
    meter: None,
    level: 0.0,
    peak: 0.0,
    levels: [0.0; HISTORY],
    next: 0,
    recording: None,
    output: String::new(),
});

fn capture() -> MutexGuard<'static, Capture> {
    CAPTURE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start a capture session: the meter must not decay from the last one's level.
pub fn reset() {
    capture().meter = None;
}

/// Meter one buffer of mono samples, and keep it if a recording is running.
pub fn process(samples: &[f32], sample_rate: f64) {
    if samples.is_empty() {
        return;
    }
    let mut capture = capture();
    let meter = capture
        .meter
        .get_or_insert_with(|| SoundLevelMeter::new(sample_rate));
    meter.ensure_sample_rate(sample_rate);
    let (level, peak) = meter.process(samples);
    capture.level = level;
    capture.peak = f64::from(peak);
    let next = capture.next;
    capture.levels[next] = level;
    capture.next = (next + 1) % HISTORY;
    if let Some(recording) = &mut capture.recording {
        recording.samples.extend_from_slice(samples);
        recording.sample_rate = sample_rate as u32;
    }
}

pub fn level() -> f64 {
    capture().level
}

pub fn peak() -> f64 {
    capture().peak
}

/// The last `count` levels, oldest first, as a JS array.
pub fn waveform(count: f64) -> f64 {
    let levels = recent_levels((count as usize).min(HISTORY));
    unsafe {
        let mut array = perry_ffi::js_array_alloc(levels.len() as u32);
        for level in levels {
            array = perry_ffi::js_array_push(array, perry_ffi::JsValue::from_number(level));
        }
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(array).bits())
    }
}

fn recent_levels(count: usize) -> Vec<f64> {
    let capture = capture();
    (HISTORY - count..HISTORY)
        .map(|i| capture.levels[(capture.next + i) % HISTORY])
        .collect()
}

/// The file the next [`stop_recording`] writes.
pub fn set_output_filename(filename: &str) {
    capture().output = filename.to_string();
}

pub fn start_recording() {
    capture().recording = Some(Recording {
        samples: Vec::new(),
        sample_rate: 0,
    });
}

/// Write what was recorded as a WAV file. Without a file name, or without
/// samples, nothing is written. Uses up the file name.
pub fn stop_recording() {
    let (recording, output) = {
        let mut capture = capture();
        (
            capture.recording.take(),
            std::mem::take(&mut capture.output),
        )
    };
    let Some(recording) = recording else { return };
    if output.is_empty() || recording.samples.is_empty() {
        return;
    }
    if let Err(error) = write_wav(&output, &recording) {
        eprintln!("[audio] could not write {output}: {error}");
    }
}

/// A 16-bit mono PCM WAV file, converted as it is written: a long recording is too large to
/// hold twice.
fn write_wav(path: &str, recording: &Recording) -> std::io::Result<()> {
    const BYTES_PER_SAMPLE: u32 = 2;
    let rate = recording.sample_rate;
    let data_size = recording.samples.len() as u32 * BYTES_PER_SAMPLE;

    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_size).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?; // PCM
    file.write_all(&1u16.to_le_bytes())?; // channels
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * BYTES_PER_SAMPLE).to_le_bytes())?;
    file.write_all(&(BYTES_PER_SAMPLE as u16).to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?; // bits per sample
    file.write_all(b"data")?;
    file.write_all(&data_size.to_le_bytes())?;
    for sample in &recording.samples {
        let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        file.write_all(&sample.to_le_bytes())?;
    }
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: the capture state is the process's.
    #[test]
    fn a_session_is_metered_and_recorded() {
        let path = std::env::temp_dir().join(format!("perry-capture-{}.wav", std::process::id()));
        let tone: Vec<f32> = (0..480)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();

        reset();
        process(&tone, 48_000.0);
        assert_eq!(peak(), 0.5);
        // A 1 kHz tone passes A-weighting unchanged: -9 dBFS plus the offset.
        assert!((level() - 101.0).abs() < 1.0, "{}", level());
        assert_eq!(recent_levels(2), [0.0, level()]);
        assert_eq!(recent_levels(HISTORY).len(), HISTORY);

        set_output_filename(path.to_str().unwrap());
        start_recording();
        process(&[0.0, 2.0, -2.0], 44_100.0);
        stop_recording();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file[4..8], 42u32.to_le_bytes());
        assert_eq!(&file[8..16], b"WAVEfmt ");
        assert_eq!(file[24..28], 44_100u32.to_le_bytes());
        assert_eq!(file[28..32], 88_200u32.to_le_bytes());
        assert_eq!(&file[36..40], b"data");
        assert_eq!(file[40..44], 6u32.to_le_bytes());
        assert_eq!(file[44..], [0, 0, 0xff, 0x7f, 0x01, 0x80]);

        start_recording();
        process(&tone, 48_000.0);
        stop_recording();
        assert!(!path.exists(), "the file name is used once");
    }
}
