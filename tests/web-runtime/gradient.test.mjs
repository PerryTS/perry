// `gradient: { angle }` is the CSS angle on a page: 0 runs bottom to top, 90 left to right.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, workspace } from "./harness.mjs";

describe("gradient angle", () => {
    const dir = compile(workspace(), program("gradient.ts"));
    eachEngine(({ open }) => {
        test("draws the exact angle", async t => {
            const { page } = await open(t, dir);
            for (const angle of [0, 45, 90, 180, 270, -90, 450]) {
                const image = await page.getByText(String(angle), { exact: true })
                    .evaluate(element => getComputedStyle(element).backgroundImage);
                // 180deg is CSS's default line, which a browser serializes without it.
                const line = angle === 180 ? "" : `${angle}deg, `;
                assert.equal(image, `linear-gradient(${line}rgb(255, 0, 0), rgb(0, 0, 255))`, String(angle));
            }
        });
    });
});
