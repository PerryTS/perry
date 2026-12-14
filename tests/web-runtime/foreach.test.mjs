// ForEach over a numeric State: the first paint and every later write.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, workspace } from "./harness.mjs";

describe("foreach", () => {
    const dir = compile(workspace(), program("foreach.ts"));

    eachEngine(({ open }) => {
        test("renders the rows and follows the count", async t => {
            const { page } = await open(t, dir);
            const rows = page.locator("#perry-root span");
            const expect = async texts => {
                await page.getByText(texts.at(-1) ?? "More", { exact: true }).waitFor();
                assert.deepEqual(await rows.allInnerTexts(), texts);
            };
            await expect(["1. Apple", "2. Banana", "again 0", "again 1"]);
            await page.getByRole("button", { name: "More" }).click();
            await expect(["1. Apple", "2. Banana", "3. Cherry", "again 0", "again 1", "again 2"]);
            await page.getByRole("button", { name: "Reset" }).click();
            await rows.first().waitFor({ state: "detached" });
            assert.deepEqual(await rows.allInnerTexts(), []);
        });
    });
});
