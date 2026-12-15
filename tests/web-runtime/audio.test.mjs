// perry/audio, perry/media and the perry/system microphone over the page's audio APIs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compile, eachEngine, program, repo, until, workspace } from "./harness.mjs";

// Some engines, such as WebKit on Linux, have no MediaRecorder: nothing is recorded there.
const records = page => page.evaluate(() => !!globalThis.MediaRecorder);
const button = (page, name) => page.getByRole("button", { name, exact: true });

// Two seconds of a 440 Hz mono tone.
const tone = (() => {
    const rate = 8000, samples = rate * 2, wav = Buffer.alloc(44 + samples * 2);
    wav.write("RIFF");
    wav.writeUInt32LE(36 + samples * 2, 4);
    wav.write("WAVEfmt ", 8);
    for (const [at, value] of [[16, 16], [24, rate], [28, rate * 2], [40, samples * 2]]) wav.writeUInt32LE(value, at);
    for (const [at, value] of [[20, 1], [22, 1], [32, 2], [34, 16]]) wav.writeUInt16LE(value, at);
    wav.write("data", 36);
    for (let i = 0; i < samples; i++) wav.writeInt16LE(Math.sin(i * 2 * Math.PI * 440 / rate) * 16000 | 0, 44 + i * 2);
    return wav;
})();
// Chromium seeks only in a response that serves ranges.
function serveTone(route) {
    const range = route.request().headers().range?.match(/bytes=(\d+)-(\d*)/);
    if (!range) return route.fulfill({ contentType: "audio/wav", headers: { "Accept-Ranges": "bytes" }, body: tone });
    const from = +range[1], to = range[2] ? +range[2] : tone.length - 1;
    return route.fulfill({ status: 206, contentType: "audio/wav", body: tone.subarray(from, to + 1),
        headers: { "Accept-Ranges": "bytes", "Content-Range": `bytes ${from}-${to}/${tone.length}` } });
}
const routes = {
    "**/tone.wav": serveTone,
    "**/missing.wav": route => route.fulfill({ status: 404 }),
};

// Records the graph the program builds, which it cannot read back itself.
function spy() {
    const Context = globalThis.AudioContext;
    globalThis.nodes = { gain: [], source: [], pan: [] };
    for (const [kind, method] of [["gain", "createGain"], ["source", "createBufferSource"], ["pan", "createStereoPanner"]]) {
        const create = Context.prototype[method];
        Context.prototype[method] = function () {
            const node = create.call(this);
            globalThis.context = this;
            globalThis.nodes[kind].push(node);
            return node;
        };
    }
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (target, ...rest) {
        this.target = target;
        return connect.call(this, target, ...rest);
    };
}

function fakeMicrophone() {
    Object.defineProperty(navigator, "mediaDevices", { value: { async getUserMedia() {
        const context = new AudioContext(), source = context.createOscillator(), out = context.createMediaStreamDestination();
        source.frequency.value = 1000;
        source.connect(out);
        source.start();
        await context.resume();
        globalThis.tracks = out.stream.getTracks();
        return out.stream;
    } } });
}

function refusedMicrophone() {
    Object.defineProperty(navigator, "mediaDevices", { value: { async getUserMedia() {
        throw new DOMException("denied", "NotAllowedError");
    } } });
}

test("drops an audio event that arrives after the session is disposed", () => {
    const page = {};
    const source = readFileSync(join(repo, "crates/perry/src/commands/compile/run_pipeline/dom-session.js"), "utf8");
    const { stop } = new Function("page", "createWebDomImports", "addEventListener", "removeEventListener",
        "MessageChannel", source)(page, () => ({}), () => {}, () => {}, class { port1 = {}; });
    // The queue is private to the script, so watch what reaches it.
    const push = Array.prototype.push, queued = [];
    const emitted = () => {
        Array.prototype.push = function (...items) {
            if (items[0]?.value === "time 1") push.call(queued, items[0]);
            return push.apply(this, items);
        };
        try { page.emit(1, "time 1"); } finally { Array.prototype.push = push; }
        return queued.length;
    };
    assert.equal(emitted(), 1);
    stop();
    assert.equal(emitted(), 1);
});

describe("audio", () => {
    const playback = compile(workspace(), program("audio-play.ts"));
    const mix = compile(workspace(), program("audio-mix.ts"));
    const media = compile(workspace(), program("media.ts"));
    const capture = compile(workspace(), program("capture.ts"));
    const stopping = compile(workspace(), program("capture-stop.ts"));

    eachEngine(({ open }) => {
        const lines = page => () => page.printed().trimEnd().split("\n");
        const said = (page, line) => until(() => lines(page)().includes(line), true);
        // `line` must be printed by this click, not an earlier one.
        const press = async (page, name, line) => {
            const from = page.printed().length;
            await button(page, name).click();
            if (line) await until(() => page.printed().slice(from).split("\n").includes(line), true);
        };

        test("plays, pauses, stops and reports the end of a voice", async t => {
            const { page } = await open(t, playback, { routes });
            await said(page, "loaded");
            assert.equal(lines(page)()[0], "load 1 0 0 2.00");
            await press(page, "play", "voice 268435457");
            await said(page, "state 1 1");
            await press(page, "pause", "state 0 0");
            await press(page, "resume");
            await until(async () => (await button(page, "position").click(), lines(page)().at(-1)), "position true");
            await said(page, "ended 0 0");
            await press(page, "loop", "voice 268435457");
            await press(page, "stop", "state 0 0");
            await press(page, "unload", "unloaded 0 0");
        });

        for (const release of ["stop", "fade", "unload", "replace"]) {
            test(`releases an onEnded callback on ${release}`, async t => {
                const { page } = await open(t, playback, { routes });
                await said(page, "loaded");
                await press(page, "listen", "listening");
                await press(page, "collect", "held true");
                await button(page, release).click();
                await until(async () => (await button(page, "collect").click(), lines(page)().at(-1)), "held false");
            });
        }

        test("releases an onEnded callback once the voice ends", async t => {
            const { page } = await open(t, playback, { routes });
            await said(page, "loaded");
            await press(page, "brief", "heard 268435457");
            await until(async () => (await button(page, "collect").click(), lines(page)().at(-1)), "held false");
        });

        test("keeps a looping voice's position inside the sound", async t => {
            const { page } = await open(t, playback, { routes });
            await said(page, "loaded");
            await press(page, "spin");
            // Four times the rate: the two-second tone has wrapped twice.
            await page.waitForTimeout(1200);
            await press(page, "wrapped", "wrapped true");
        });

        test("routes voices through buses, fades and suspends", async t => {
            const { page } = await open(t, mix, { routes, init: spy });
            await said(page, "bus 536870913 536870914 0");
            await said(page, "orphan 0");
            // Voice gain, then each bus up to the master.
            const gains = voice => page.evaluate(voice => {
                const out = [];
                for (let node = globalThis.nodes.source[voice].target; node !== globalThis.context.destination; node = node.target) {
                    if (node.gain) out.push(Math.round(node.gain.value * 100) / 100);
                }
                return out;
            }, voice);
            await press(page, "play");
            await until(() => page.evaluate(() => globalThis.nodes.source.length), 2);
            await until(() => gains(0), [0.5, 1, 1, 1]);
            await until(() => gains(1), [0, 1, 1, 1]);
            await press(page, "set");
            await until(() => gains(0), [0.25, 1, 0.5, 0.75]);
            // WebKit reports a new value once the context has rendered it.
            await until(() => page.evaluate(() => [globalThis.nodes.source[0].playbackRate.value,
                globalThis.nodes.pan[0].pan.value]), [2, -1]);
            await press(page, "mute");
            await until(() => gains(0), [0.25, 0, 0.5, 0.75]);
            await press(page, "unmute");
            await until(() => gains(0), [0.25, 1, 0.5, 0.75]);
            await press(page, "solo");
            await until(() => gains(0), [0.25, 0, 0, 0.75]);
            await press(page, "set");
            // A volume written to a soloed-out bus stays silent.
            await page.waitForTimeout(200);
            assert.deepEqual(await gains(0), [0.25, 0, 0, 0.75]);
            await press(page, "fade");
            await until(async () => [(await gains(0))[0], (await gains(1))[0]], [1, 0]);
            await press(page, "out");
            await until(async () => (await button(page, "playing").click(), lines(page)().at(-1)), "playing 0 0");
            const context = () => page.evaluate(() => globalThis.context.state);
            await press(page, "suspend");
            await until(context, "suspended");
            await press(page, "resume");
            await until(context, "running");
            await press(page, "destroy");
        });

        test("drives a media player and reports its state", async t => {
            const init = () => {
                const Original = Audio;
                globalThis.players = [];
                globalThis.Audio = function (url) {
                    const element = new Original(url);
                    globalThis.players.push(element);
                    return element;
                };
            };
            const { page } = await open(t, media, { routes, init });
            await said(page, "create 1 0 idle 0 0");
            await said(page, "change ready");
            await press(page, "play", "change playing");
            await said(page, "tick 2.00");
            await press(page, "pause", "change paused");
            await press(page, "seek");
            await until(async () => (await button(page, "report").click(), lines(page)().at(-1)), "now paused 0 1.0 2.00");
            await press(page, "set");
            await until(() => page.evaluate(() => [globalThis.players[0].volume, globalThis.players[0].playbackRate]),
                [0.5, 1.5]);
            await until(() => page.evaluate(() => [navigator.mediaSession.metadata?.title,
                navigator.mediaSession.metadata?.artist]), ["Song", "Artist"]);
            await press(page, "stop", "change ready");
            await press(page, "destroy", "now idle 0 0.0 0.00");
        });

        test("meters and records the microphone", async t => {
            const { page } = await open(t, capture, { init: fakeMicrophone });
            await said(page, "idle 0 0 0,0,0 256");
            await press(page, "start", "start 1 1");
            await until(async () => (await button(page, "meter").click(), lines(page)().at(-1)), "meter true true true");
            await press(page, "record", "recording");
            await page.waitForTimeout(500);
            await press(page, "save", await records(page) ? "saved RIFF 1 16 true" : "saved none");
            await press(page, "stop", "stopped 0 0");
            assert.deepEqual(await page.evaluate(() => globalThis.tracks.map(track => track.readyState)), ["ended"]);
        });

        test("records nothing without MediaRecorder, and says why", async t => {
            const { page } = await open(t, capture, { init: fakeMicrophone });
            await page.evaluate(() => { delete globalThis.MediaRecorder; });
            await press(page, "start", "start 1 1");
            await press(page, "record", "recording");
            await said(page, "web-runtime: recording: MediaRecorder is unavailable");
            await press(page, "save", "saved none");
            await press(page, "stop", "stopped 0 0");
        });

        test("stopRecording returns with nothing started or no file name", async t => {
            const { page } = await open(t, stopping, { init: fakeMicrophone });
            await page.evaluate(() => {
                if (!globalThis.MediaRecorder) return;
                const start = MediaRecorder.prototype.start;
                MediaRecorder.prototype.start = function () { (globalThis.recorder = this); start.call(this); };
            });
            await press(page, "unstarted", "unstarted false");
            await press(page, "unnamed", "unnamed false");
            if (await records(page)) assert.equal(await page.evaluate(() => globalThis.recorder.state), "inactive");
        });

        for (const [failure, init] of [
            ["the recorder refuses to stop", () => { if (globalThis.MediaRecorder) MediaRecorder.prototype.stop = () => { throw new Error("refused"); }; }],
            ["the take cannot be decoded", () => { AudioContext.prototype.decodeAudioData = () => Promise.reject(new Error("bad")); }],
        ]) {
            test(`stopRecording returns when ${failure}`, async t => {
                const { page } = await open(t, stopping, { init: fakeMicrophone });
                await page.evaluate(init);
                await press(page, "named", "named false");
            });
        }

        test("stopRecording consumes the output file name", async t => {
            const { page } = await open(t, stopping, { init: fakeMicrophone });
            await press(page, "record", "recording");
            await page.waitForTimeout(500);
            if (!await records(page)) return press(page, "save", "saved false");
            await press(page, "save", "saved true");
            // No new name was set, so the second take has nowhere to go.
            await press(page, "again", "recording");
            await page.waitForTimeout(500);
            await press(page, "save", "saved false");
        });

        test("releases the microphone when the capture cannot be set up", async t => {
            const { page } = await open(t, capture, { init: fakeMicrophone });
            await page.evaluate(() => {
                AudioContext.prototype.createAnalyser = function () {
                    globalThis.input = this;
                    throw new Error("no analyser");
                };
            });
            await press(page, "start", "start 0 0");
            await until(() => page.evaluate(() => [globalThis.tracks[0].readyState, globalThis.input.state]),
                ["ended", "closed"]);
        });

        test("returns 0 when the microphone is refused", async t => {
            const { page } = await open(t, capture, { init: refusedMicrophone });
            await press(page, "start", "start 0 0");
        });
    });
});
