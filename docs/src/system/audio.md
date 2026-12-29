# Microphone and sound

`perry/system` records from the microphone. `perry/audio` plays short sounds that may overlap, such as effects in a
game or clicks in an app. For long tracks, streams and the lock screen use [`perry/media`](media.md).

## Play sounds {#play}

```typescript,no-test
import { loadSound, play, stop, setVolume, createBus } from "perry/audio";

const effects = createBus("effects");
const music = createBus("music");

const click = loadSound("assets/click.wav", effects);
const song = loadSound("assets/song.mp3", music, true);   // true: read from disk while playing

play(click);
play(click, 0.7, false, 0.95);   // volume, loop, rate: a little lower in pitch
const playing = play(song, 1, true);

setVolume(music, 0.3);           // every sound on this bus
stop(playing, 500);              // fade out in half a second
```

- A **sound** is a loaded file. Load it once; it stays in memory until `unload(sound)`.
- Each `play` returns an id for that one **playback**, so the same sound can overlap with itself.
- A **bus** is a group of sounds with one volume.

| Function | What it does |
|---|---|
| `loadSound(path, bus?, stream?)`, `unload(sound)` | Load and free a file. |
| `play(sound, volume?, loop?, rate?, pan?, fadeInMs?)` | Start a playback. |
| `stop(handle, fadeOutMs?)` | Stop one playback, or every playback of a sound. |
| `pause(playback)`, `resume(playback)` | |
| `setVolume(handle, volume, fadeMs?)` | For a sound, a playback or a bus. |
| `setRate(playback, rate)`, `setPan(playback, pan)` | Pitch and stereo position. |
| `fadeIn(playback, ms, volume?)`, `fadeOut(playback, ms)`, `crossfade(a, b, ms)` | |
| `createBus(name, parent?)`, `destroyBus(bus)`, `muteBus(bus, on)`, `soloBus(bus, on)` | |
| `setMasterVolume(volume, fadeMs?)`, `suspend()`, `resumeAll()` | For everything. |
| `isPlaying(handle)`, `getDuration(sound)`, `getPosition(playback)` | |
| `onLoaded(sound, cb)`, `onEnded(playback, cb)` | |

### File formats

WAV and MP3 play everywhere. The others depend on the platform:

| Format | Apple systems | Linux, Windows, Android | Web |
|---|---|---|---|
| WAV, MP3 | yes | yes | yes |
| AAC, M4A | yes | no | yes |
| OGG Vorbis | no | yes | most browsers |
| FLAC | yes | yes | not Safari |
| Opus | yes | yes | yes |

A browser plays nothing before the user has clicked or typed. Call `resumeAll()` in a click handler. On
watchOS, sound in the background needs the audio background mode of the app.

## Record from the microphone {#record}

```typescript,no-test
import {
  audioStart, audioStop, audioSetOutputFilename, audioStartRecording, audioStopRecording,
} from "perry/system";

if (audioStart() === 1) {                 // 0: refused, or no microphone
  audioSetOutputFilename("note.wav");
  audioStartRecording();
  setTimeout(() => {
    audioStopRecording();                 // writes the file
    audioStop();
  }, 5000);
}
```

Call `audioStart` first: `audioStartRecording` does not open the microphone. Set the file name again before
each recording. The file is a mono WAV with 16 bits, at the rate of the device (48 kHz on Android and
Linux).

To show a level while the microphone is open:

| Function | Gives |
|---|---|
| `audioGetLevel()` | The loudness in dB(A), smoothed. A quiet room is about 30, a conversation about 50. |
| `audioGetPeak()` | The highest sample, from `0` to `1`. |
| `audioGetWaveform(n)` | The last `n` levels, at most 256, oldest first. |

iOS, macOS, Android and browsers ask the user for permission. Android needs `RECORD_AUDIO`. A browser without
`MediaRecorder` shows levels but writes no file.
