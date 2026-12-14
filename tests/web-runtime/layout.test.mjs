// Nested stacks and spacers through the real Wasm imports and a guest callback.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, workspace } from "./harness.mjs";

async function measure(page, width) {
    await page.setViewportSize({ width, height: 500 });
    const layout = await page.locator("#perry-root > div").evaluate(stack => {
        const [, row, zero] = stack.children;
        const texts = el => Array.from(el.children, child => child.textContent);
        const boxes = el => Array.from(el.children, child => child.getBoundingClientRect());
        const vertical = boxes(stack);
        const horizontal = boxes(row);
        const [left, right] = boxes(zero);
        return {
            column: texts(stack),
            row: texts(row),
            zero: texts(zero),
            columnGaps: vertical.slice(1).map((box, i) => box.top - vertical[i].bottom),
            rowGaps: horizontal.slice(1).map((box, i) => box.left - horizontal[i].right),
            zeroGap: right.left - left.right,
            spacers: [horizontal[1].width, horizontal[3].width],
        };
    });
    assert.deepEqual(layout.column, ["Start", "ATotal: 4Add", "ZeroGap", "End"]);
    assert.deepEqual(layout.row, ["A", "", "Total: 4", "", "Add"]);
    assert.deepEqual(layout.zero, ["Zero", "Gap"]);
    assert.deepEqual(layout.columnGaps.map(Math.round), [7, 7, 7]);
    assert.deepEqual(layout.rowGaps.map(Math.round), [5, 5, 5, 5]);
    assert.ok(Math.abs(layout.zeroGap) < 1);
    const [first, second] = layout.spacers;
    assert.ok(first > 0 && second > 0 && Math.abs(first - second) <= 1);
    return layout.spacers;
}

describe("nested layout", () => {
    const dir = compile(workspace(), program("layout.ts"));

    eachEngine(({ open }) => {
        test("keeps order and gaps, grows spacers equally and runs the callback", async t => {
            const { page } = await open(t, dir);
            const button = page.getByRole("button", { name: "Add" });
            await button.waitFor();
            const narrow = await measure(page, 440);
            const wide = await measure(page, 880);
            assert.deepEqual(wide.map((width, i) => Math.round(width - narrow[i])), [220, 220]);
            await button.click();
            await page.getByText("Total: 7", { exact: true }).waitFor();
        });
    });
});
