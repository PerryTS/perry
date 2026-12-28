# Play audio streams

`perry/media` plays long audio from an address or a file: music, podcasts, radio. It can also show the track on the
lock screen and react to the media keys. For short sounds use [`perry/audio`](audio.md#play).

```typescript,no-test
import { createPlayer, play, setVolume, setNowPlaying, onStateChange } from "perry/media";

const player = createPlayer("https://example.com/track.mp3");
if (player === 0) {
  console.error("this address cannot be played");
} else {
  setVolume(player, 0.8);
  setNowPlaying(player, "Track", "Artist", "Album", "https://example.com/cover.jpg");
  onStateChange(player, (state) => console.log(state));
  play(player);   // starts when enough is loaded
}
```

| Function | What it does |
|---|---|
| `createPlayer(url)` | `http:`, `https:` or `file:`. Returns a number, `0` if it failed. |
| `play(p)`, `pause(p)` | After the end, `play` starts again. |
| `stop(p)` | Goes back to the start. |
| `seek(p, seconds)` | |
| `setVolume(p, volume)` | From `0` to `1`. |
| `setRate(p, rate)` | `1` is normal. Apple systems accept `0.5` to `2`. |
| `getCurrentTime(p)`, `getDuration(p)` | In seconds. The duration of a live stream is `0`. |
| `getState(p)`, `isPlaying(p)` | |
| `onStateChange(p, cb)` | |
| `onTimeUpdate(p, cb)` | About ten times a second: `cb(current, duration)`. |
| `setNowPlaying(p, title, artist, album, artworkUrl)` | Pass `""` for what you do not know. |
| `destroy(p)` | Frees the player. |

The states are `idle`, `loading`, `ready`, `playing`, `paused`, `ended` and `error`.

## Where it works

Every platform plays audio. What differs is `setNowPlaying`:

| Platform | Track on the lock screen or system panel | Commands from there |
|---|---|---|
| macOS, iOS, tvOS, visionOS, watchOS | yes | yes |
| Android | yes | yes |
| Windows | yes | yes |
| Linux | yes, over MPRIS (GNOME, KDE, `playerctl`) | yes, without next and previous |
| Web | yes | play and pause |
| HarmonyOS | **no** | **no** |

Before iOS 27, and on the other Apple systems, there is one panel for the whole process: the last
`setNowPlaying` wins. A browser plays nothing before the user has clicked or typed.

## Keep playing in the background

- **watchOS:** without the `audio` mode the system stops the app when the screen goes dark. Add it to `Info.plist`:

  ```xml
  <key>WKBackgroundModes</key>
  <array>
    <string>audio</string>
  </array>
  ```

- **Android:** the system stops the sound of an app that is not in front. Perry has no service for this: write a
  foreground service of your own with the type `mediaPlayback`, start it when playback begins, and ask for
  `FOREGROUND_SERVICE` and `FOREGROUND_SERVICE_MEDIA_PLAYBACK`.
