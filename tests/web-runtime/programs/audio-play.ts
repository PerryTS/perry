import { App, Button, VStack } from "perry/ui";
import {
    fadeOut, getDuration, getPosition, isPlaying, loadSound, onEnded, onLoaded, pause, play, resume, stop, unload,
} from "perry/audio";

const sound = loadSound("tone.wav");
console.log("load", sound, loadSound("missing.wav"), loadSound(""), getDuration(sound).toFixed(2));
onLoaded(sound, () => console.log("loaded"));
let voice = 0;
// Held only by the `onEnded` callback, so it dies once that callback is released.
let held: WeakRef<object>;
function listen(voice: number) {
    const token = { voice };
    held = new WeakRef(token);
    onEnded(voice, () => console.log("heard", token.voice));
}
const state = () => console.log("state", isPlaying(voice), isPlaying(sound));

App({ title: "audio", width: 300, height: 300, body: VStack(4, [
    Button("play", () => {
        voice = play(sound, 1, false, 1, 0);
        onEnded(voice, () => console.log("ended", isPlaying(voice), isPlaying(sound)));
        console.log("voice", voice);
        state();
    }),
    Button("loop", () => { voice = play(sound, 1, true, 1, 0); console.log("voice", voice); }),
    Button("pause", () => { pause(voice); state(); }),
    Button("resume", () => { resume(voice); state(); }),
    Button("position", () => console.log("position", getPosition(voice) > 0.05)),
    Button("stop", () => { stop(voice); state(); }),
    Button("listen", () => { voice = play(sound, 1, true, 1, 0); listen(voice); console.log("listening"); }),
    Button("fade", () => fadeOut(voice, 20)),
    Button("spin", () => { voice = play(sound, 1, true, 4, 0); }),
    Button("wrapped", () => console.log("wrapped", getPosition(voice) < getDuration(sound))),
    Button("replace", () => onEnded(voice, () => {})),
    Button("brief", () => { voice = play(sound, 1, false, 4, 0); listen(voice); }),
    Button("collect", () => { gc(); console.log("held", held.deref() !== undefined); }),
    Button("unload", () => { unload(sound); console.log("unloaded", getDuration(sound), play(sound, 1, false, 1, 0)); }),
]) });
