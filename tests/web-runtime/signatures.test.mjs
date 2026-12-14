// Programs that only link when codegen's wasm32 signatures match their callees'.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

describe("wasm32 signatures", () => {
    const root = workspace();

    test("accessor literals, imported namespace closures and perry/updater link and run", () => {
        copyFileSync(program("signatures-lib.ts"), join(root, "signatures-lib.ts"));
        const dir = compile(root, program("signatures.ts"));
        const result = spawnSync(process.execPath, [join(dir, "perry-host.js")], { encoding: "utf8", timeout: 30000 });
        assert.deepEqual([result.status, result.stdout, result.stderr], [0, "42\nARROW [x]\n-1 string\n", ""]);
    });
});
