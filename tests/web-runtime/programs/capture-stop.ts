import { App, Button, VStack } from "perry/ui";
import { audioSetOutputFilename, audioStart, audioStartRecording, audioStopRecording } from "perry/system";
import { existsSync, unlinkSync } from "node:fs";

const stop = (name: string) => {
    audioStopRecording();
    console.log(name, existsSync("take.wav"));
};

App({ title: "stop", width: 300, height: 300, body: VStack(4, [
    Button("unstarted", () => stop("unstarted")),
    Button("unnamed", () => { audioStart(); audioStartRecording(); stop("unnamed"); }),
    Button("named", () => { audioStart(); audioSetOutputFilename("take.wav"); audioStartRecording(); stop("named"); }),
    Button("record", () => {
        audioStart();
        audioSetOutputFilename("take.wav");
        audioStartRecording();
        console.log("recording");
    }),
    Button("save", () => stop("saved")),
    Button("again", () => { unlinkSync("take.wav"); audioStartRecording(); console.log("recording"); }),
]) });
