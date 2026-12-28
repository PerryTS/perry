// A State read from a field, an array, a Map or an outer `let` is the same cell as the original.
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

describe("state read through other values", () => {
    const dir = compile(workspace(), program("state-fields.ts"));

    eachEngine(({ open }) => {
        test("reads, writes and reports a missing method", async t => {
            const { page } = await open(t, dir);
            await page.getByRole("button", { name: "Run" }).click();
            await until(() => page.printed(), [
                '[5,7,2,3,9,"x"]',
                '[6,8,22,33,10,"y"] [6] 1',
                "function undefined",
                "TypeError: untyped.state.fly is not a function",
                "",
            ].join("\n"));
        });
    });
});
