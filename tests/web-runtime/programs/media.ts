import { App, Button, VStack } from "perry/ui";
import {
    createPlayer, destroy, getCurrentTime, getDuration, getState, isPlaying, onStateChange, onTimeUpdate,
    pause, play, seek, setNowPlaying, setRate, setVolume, stop,
} from "perry/media";

const player = createPlayer("tone.wav");
console.log("create", player, createPlayer(""), getState(99), getDuration(99), isPlaying(99));
onStateChange(player, state => console.log("change", state));
let ticks = 0;
onTimeUpdate(player, (current, duration) => {
    if (current > 0 && ++ticks === 1) console.log("tick", duration.toFixed(2));
});
const report = () => console.log("now", getState(player), isPlaying(player), getCurrentTime(player).toFixed(1), getDuration(player).toFixed(2));

App({ title: "media", width: 300, height: 300, body: VStack(4, [
    Button("play", () => play(player)),
    Button("pause", () => pause(player)),
    Button("seek", () => { seek(player, 1); }),
    Button("set", () => { setVolume(player, 0.5); setRate(player, 1.5); setNowPlaying(player, "Song", "Artist", "Album", ""); }),
    Button("stop", () => stop(player)),
    Button("report", report),
    Button("destroy", () => { destroy(player); report(); }),
]) });
