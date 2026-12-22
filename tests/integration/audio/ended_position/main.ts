// onEnded and getPosition (see run.sh). A 0.6 s sound plays at volume 0 with its rate left
// out. getPosition must keep pace with the clock, and onEnded must reach the program by
// itself: no timer is pending then and no perry/audio call follows, so the program stays
// alive only for the voice that will call it.
import { getPosition, loadSoundPcm, onEnded, play } from "perry/audio";

const rate = 48000;
const mono = new Float32Array(rate * 0.6);
const sound = loadSoundPcm(mono, 1, rate, 0);
const t0 = Date.now();
const voice = play(sound, 0);
onEnded(voice, () => {
  const late = Date.now() - t0 - 600;
  console.log(`ended ${late > -50 && late < 300 ? "on time" : `${late} ms off`}`);
});
setTimeout(() => {
  const ms = getPosition(voice) * 1000;
  const clock = Date.now() - t0;
  // The output latency puts the position a little behind the clock.
  console.log(`pace ${ms > clock - 150 && ms <= clock ? "ok" : `${ms.toFixed(0)} ms at ${clock} ms`}`);
}, 300);
