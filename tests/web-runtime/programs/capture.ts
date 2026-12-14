import { App, Button, VStack } from "perry/ui";
import {
    audioGetLevel, audioGetPeak, audioGetWaveform, audioSetOutputFilename, audioStart, audioStartRecording,
    audioStop, audioStopRecording,
} from "perry/system";
import { existsSync, readFileSync } from "node:fs";

console.log("idle", audioGetLevel(), audioGetPeak(), audioGetWaveform(3).join(), audioGetWaveform(999).length);

App({ title: "capture", width: 300, height: 300, body: VStack(4, [
    Button("start", () => console.log("start", audioStart(), audioStart())),
    Button("meter", () => console.log("meter", audioGetLevel() > 60, audioGetPeak() > 0.1, audioGetWaveform(1)[0] > 60)),
    Button("record", () => { audioSetOutputFilename("take.wav"); audioStartRecording(); console.log("recording"); }),
    Button("save", () => {
        audioStopRecording();
        if (!existsSync("take.wav")) return console.log("saved none");
        const wav = readFileSync("take.wav");
        console.log("saved", wav.toString("ascii", 0, 4), wav.readUInt16LE(22), wav.readUInt16LE(34), wav.length > 1000);
    }),
    Button("stop", () => { audioStop(); console.log("stopped", audioGetLevel(), audioGetPeak()); }),
]) });
