import { App, Button, VStack } from "perry/ui";
import {
    createBus, crossfade, destroyBus, fadeIn, fadeOut, isPlaying, loadSound, muteBus, play, resumeAll,
    setMasterVolume, setPan, setRate, setVolume, soloBus, suspend,
} from "perry/audio";

const music = createBus("music");
const sfx = createBus("sfx", music);
console.log("bus", music, sfx, createBus("bad", 12345));
console.log("orphan", loadSound("tone.wav", 12345));
const sound = loadSound("tone.wav", sfx);
let a = 0, b = 0;

App({ title: "mix", width: 300, height: 300, body: VStack(4, [
    Button("play", () => { a = play(sound, 0.5, true, 1, 0); b = play(sound, 0, true, 1, 0); }),
    Button("set", () => { setVolume(a, 0.25); setVolume(music, 0.5); setMasterVolume(0.75); setRate(a, 2); setPan(a, -1); }),
    Button("mute", () => muteBus(sfx, true)),
    Button("unmute", () => muteBus(sfx, false)),
    Button("solo", () => soloBus(createBus("other"), true)),
    Button("fade", () => { fadeIn(b, 100, 1); crossfade(b, a, 100); }),
    Button("out", () => { fadeOut(a, 50); }),
    Button("playing", () => console.log("playing", isPlaying(a), isPlaying(b))),
    Button("suspend", () => suspend()),
    Button("resume", () => resumeAll()),
    Button("destroy", () => destroyBus(sfx)),
]) });
