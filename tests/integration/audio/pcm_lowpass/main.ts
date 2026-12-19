// loadSoundPcm and setLowpass (see run.sh). It plays at volume 0, so nothing is heard, and
// prints one line per check.
import {
  getDuration, isPlaying, loadSoundPcm, onEnded, play, setLowpass, unload,
} from "perry/audio";

const rate = 8000;
const frames = 2000; // a quarter of a second
const stereo = new Float32Array(frames * 2);
for (let i = 0; i < frames; i++) {
  const v = Math.sin((2 * Math.PI * 440 * i) / rate) * 0.5;
  stereo[2 * i] = v;
  stereo[2 * i + 1] = -v;
}

const sound = loadSoundPcm(stereo, 2, rate, 0);
console.log(`sound ${sound !== 0}`);
console.log(`duration ${getDuration(sound).toFixed(3)}`);
console.log(`bad channels ${loadSoundPcm(stereo, 0, rate, 0)}`);
console.log(`bad rate ${loadSoundPcm(stereo, 2, 100, 0)}`);
console.log(`bad frames ${loadSoundPcm(new Float32Array(3), 2, rate, 0)}`);
console.log(`empty ${loadSoundPcm(new Float32Array(0), 1, rate, 0)}`);

const voice = play(sound, 0);
console.log(`voice ${voice !== 0}`);
console.log(`playing ${isPlaying(voice)}`);
setLowpass(voice, 800);
setLowpass(voice, 2000);
setLowpass(voice, 0);
setLowpass(voice, 500);
console.log("lowpass set");
onEnded(voice, () => {
  console.log("ended");
  const again = play(sound, 0);
  console.log(`again ${again !== 0}`);
  unload(sound);
  console.log("done");
  process.exit(0);
});
setTimeout(() => {
  console.log("timeout");
  process.exit(1);
}, 5000);
