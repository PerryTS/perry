// perry/ui CameraView over getUserMedia, fed by a painted stream instead of a device.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, example, program, until, workspace } from "./harness.mjs";

const button = (page, name) => page.getByRole("button", { name, exact: true });

function fakeCamera() {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 64;
    const context = canvas.getContext("2d");
    globalThis.paint = color => globalThis.color = color;
    globalThis.paint("#ff8000");
    setInterval(() => {
        context.fillStyle = globalThis.color;
        context.fillRect(0, 0, 64, 64);
        // A 3x3 black speck under the sample point.
        context.fillStyle = "#000000";
        if (globalThis.speck) context.fillRect(31, 31, 3, 3);
    }, 30);
    globalThis.tracks = [];
    Object.defineProperty(navigator, "mediaDevices", { value: { async getUserMedia() {
        const stream = canvas.captureStream(30);
        globalThis.tracks.push(...stream.getTracks());
        return stream;
    } } });
}

describe("camera", () => {
    const dir = compile(workspace(), program("camera.ts"));
    const documented = compile(workspace(), example("camera/snippets.ts"));

    eachEngine(({ open }) => {
        test("starts, samples, taps, freezes and stops", async t => {
            const { page } = await open(t, dir, { init: fakeCamera });
            const last = () => page.printed().trimEnd().split("\n").at(-1);
            const sample = async () => {
                const count = page.printed().split("\n").length;
                await button(page, "sample").click();
                await until(() => page.printed().split("\n").length > count, true);
                return last();
            };
            const playing = () => page.locator("video").evaluate(v => v.videoWidth > 0 && !v.paused);
            // Video decoding may shift a channel by a step or two.
            const near = (line, rgb) => [16, 8, 0].every(shift =>
                Math.abs((parseInt(line.split(" ").at(-1), 16) >> shift & 255) - (rgb >> shift & 255)) <= 8);

            await button(page, "start").waitFor();
            assert.match(page.printed(), /^before -1$/m);
            assert.equal(await sample(), "sample none");
            await button(page, "start").click();
            await until(playing, true);
            const live = await sample();
            assert.ok(near(live, 0xff8000), live);
            await page.locator("video").click({ position: { x: 1, y: 1 } });
            await until(() => /^tap 0\.0 0\.0 /.test(last()), true);
            assert.ok(near(last(), 0xff8000), last());

            // The documented 5x5 average: 16 orange pixels of 25.
            await page.evaluate(() => globalThis.speck = true);
            await until(async () => near(await sample(), 0xa35100), true);
            await page.evaluate(() => globalThis.speck = false);
            await until(async () => near(await sample(), 0xff8000), true);

            // Metadata alone is not a frame.
            await page.locator("video").evaluate(v => Object.defineProperty(v, "readyState", { get: () => 1, configurable: true }));
            assert.equal(await sample(), "sample none");
            await page.locator("video").evaluate(v => delete v.readyState);

            // Replacing the handler keeps one click listener.
            await button(page, "retap").click();
            await page.waitForTimeout(100);
            const taps = () => page.printed().match(/^tap /gm).length;
            const before = taps();
            await page.locator("video").click({ position: { x: 1, y: 1 } });
            await until(() => taps() > before, true);
            await page.waitForTimeout(200);
            assert.equal(taps(), before + 1);

            await button(page, "freeze").click();
            await until(() => page.locator("video").evaluate(v => v.paused), true);
            await page.evaluate(() => paint("#0000ff"));
            await page.waitForTimeout(200);
            const frozen = await sample();
            assert.ok(near(frozen, 0xff8000), frozen);
            await button(page, "unfreeze").click();
            await until(async () => near(await sample(), 0x0000ff), true);

            await button(page, "stop").click();
            await until(() => page.evaluate(() => tracks.every(track => track.readyState === "ended")), true);
            assert.equal(await sample(), "sample none");
        });

        test("delivers RGB frames until unregistered", async t => {
            const { page } = await open(t, dir, { init: fakeCamera });
            const frames = () => page.printed().split("\n").filter(line => line.startsWith("frame "));
            await button(page, "frames").click();
            await button(page, "start").click();
            const orange = "frame 64x64 12288 110 true";
            await until(frames, [orange]);
            await page.evaluate(() => paint("#0000ff"));
            const blue = "frame 64x64 12288 001 true";
            await until(frames, [orange, blue]);
            await button(page, "no frames").click();
            await page.evaluate(() => paint("#ff8000"));
            await page.waitForTimeout(300);
            assert.deepEqual(frames(), [orange, blue]);
            await button(page, "frames").click();
            await until(frames, [orange, blue, orange]);
        });

        test("stops the stream it could not play", async t => {
            const { page } = await open(t, dir, { init: fakeCamera });
            await button(page, "start").waitFor();
            await page.evaluate(() => HTMLMediaElement.prototype.play = () => Promise.reject(new Error("blocked")));
            await button(page, "start").click();
            await until(() => page.evaluate(() => tracks.length > 0 && tracks.every(track => track.readyState === "ended")), true);
            assert.equal(await page.locator("video").evaluate(v => v.srcObject), null);
        });

        test("runs the documented snippets", async t => {
            const { page } = await open(t, documented, { init: fakeCamera });
            await page.locator("#perry-root video").waitFor();
            await page.getByText("Color: #000000").waitFor();
            await until(() => page.locator("#perry-root video").evaluate(v => v.videoWidth > 0), true);
            await page.locator("#perry-root video").click();
            await page.getByText("Color: #ff", { exact: false }).waitFor();
        });
    });
});
