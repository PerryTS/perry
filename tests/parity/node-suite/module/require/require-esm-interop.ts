// require() of an ES module adds __esModule next to a default export and honors "module.exports".
import { createRequire } from "node:module";
(globalThis as any).requireEsmLog = (...values: unknown[]) => console.log(...values);
const entry: any = await import("./fixtures/esm-interop/entry.cjs");
const direct: any = await import("./fixtures/esm-interop/lib.mjs");
console.log("import()", "__esModule" in direct, direct === entry.default.lib, direct.default === entry.default.lib.default, direct.count);
const require = createRequire(import.meta.url);
const lib = require("./fixtures/esm-interop/lib.mjs");
console.log("createRequire", lib.__esModule, lib.count, lib === entry.default.lib);
console.log("createRequire module.exports", require("./fixtures/esm-interop/module-exports.mjs")());
