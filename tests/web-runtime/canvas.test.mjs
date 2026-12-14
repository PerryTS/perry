// perry/ui Canvas over the browser's 2D context.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, example, program, until, workspace } from "./harness.mjs";

/** RGBA of the canvas pixel at CSS coordinates. */
const pixel = (page, x, y) => page.locator("canvas").evaluate((canvas, [x, y]) => {
    const scale = canvas.width / canvas.clientWidth;
    return [...canvas.getContext("2d").getImageData(x * scale, y * scale, 1, 1).data];
}, [x, y]);
const red = [255, 0, 0, 255], green = [0, 255, 0, 255], blue = [0, 0, 255, 255], clear = [0, 0, 0, 0];

describe("canvas", () => {
    const dir = compile(workspace(), program("canvas.ts"));
    const documented = compile(workspace(), example("canvas/snippets.ts"));

    eachEngine(({ open }) => {
        for (const deviceScaleFactor of [1, 2]) {
            test(`draws as HTML canvas at scale ${deviceScaleFactor}`, async t => {
                const { page } = await open(t, dir, { context: { deviceScaleFactor } });
                await until(() => page.printed().includes("image rejected"), true);
                assert.match(page.printed(), /^image 4x4 true$/m);
                assert.deepEqual(await page.locator("canvas").evaluate(c => [c.width, c.clientWidth, c.clientHeight]),
                    [200 * deviceScaleFactor, 200, 100]);

                const [left, right] = [await pixel(page, 60, 95), await pixel(page, 180, 95)];
                assert.ok(left[0] > 150 && left[2] < 110, `left of the horizontal gradient ${left}`);
                assert.ok(right[2] > 180 && right[0] < 80, `right of the horizontal gradient ${right}`);

                assert.deepEqual(await pixel(page, 10, 10), red);
                assert.deepEqual(await pixel(page, 30, 14), blue, "stroked edge");
                assert.deepEqual(await pixel(page, 40, 14), clear, "stroked interior");
                assert.deepEqual(await pixel(page, 62, 2), red);
                assert.deepEqual(await pixel(page, 70, 10), clear, "cleared");
                assert.deepEqual(await pixel(page, 100, 20), green, "arc");
                // A gradient may round a channel by a step.
                const shaded = (await pixel(page, 25, 80)).map((c, i) => Math.abs(c - blue[i]) <= 1);
                assert.deepEqual(shaded, [true, true, true, true], "gradient below the line");
                assert.deepEqual(await pixel(page, 25, 40), clear, "gradient above the line");
                assert.deepEqual(await pixel(page, 50, 55), blue, "the path survives the gradient");
                assert.deepEqual(await pixel(page, 125, 5), green, "and so does the fill color");
                for (const [x, y] of [[152, 42], [170, 50], [188, 44]]) {
                    assert.deepEqual(await pixel(page, x, y), green, `image at ${x},${y}`);
                }
                const inked = await page.locator("canvas").evaluate((canvas, scale) =>
                    canvas.getContext("2d").getImageData(140 * scale, 0, 20 * scale, 24 * scale).data
                        .some((channel, i) => i % 4 === 3 && channel > 0), deviceScaleFactor);
                assert.ok(inked, "text");

                await page.getByRole("button", { name: "more" }).click();
                await until(() => pixel(page, 5, 85), [255, 0, 255, 255]);
                assert.deepEqual(await pixel(page, 10, 10), red, "earlier drawing stays");
            });
        }

        test("runs the documented snippets", async t => {
            const { page } = await open(t, documented);
            // The last fill of the snippets' text is black; the first rectangle is red.
            await page.locator("canvas").waitFor();
            await until(() => pixel(page, 20, 20), red);
            assert.deepEqual(await pixel(page, 200, 150), green);
        });
    });
});
