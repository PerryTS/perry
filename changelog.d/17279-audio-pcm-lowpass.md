- **perry/audio: `loadSoundPcm` and `setLowpass`.** `loadSoundPcm(samples, channels, sampleRate, bus?)`
  makes a sound from interleaved `Float32Array` frames in memory; `setLowpass(playback, cutoffHz)`
  puts a 12 dB/octave low-pass on a live voice (`0` turns it off). macOS, iOS, Linux, Windows and
  Android; not on the web targets yet. Dispatch rows gain `ArgKind::Bytes`, a read-only byte span
  (any typed array, `DataView`, `Buffer` or `ArrayBuffer`; anything else throws a `TypeError`).
