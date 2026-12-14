// Maps and Sets the runtime builds keep their methods and iterators.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

const root = workspace();
const run = file => execFileSync(process.execPath, [file], { encoding: "utf8", timeout: 30000 });

for (const name of ["runtime-collections", "group-by"]) {
    const dir = compile(root, program(`${name}.ts`));
    test(`${name} prints what Node prints`, () => {
        assert.equal(run(join(dir, "perry-host.js")), run(program(`${name}.ts`)));
    });
}
