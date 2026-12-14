// R-IMPORT-CONST: `createRequire` loads a CommonJS module, and through it an
// importer of the constant, after every other module has finished.
import { createRequire } from "node:module";
import { AFTER_KEY } from "./fixtures/import_const/after_key.ts";
const load = createRequire(import.meta.url);
console.log("entry", AFTER_KEY);
const tool = load("./fixtures/import_const/after_tool.cjs");
console.log("tool", tool.run({ "after key": "found" }));
setTimeout(() => console.log("again", load("./fixtures/import_const/after_tool.cjs") === tool), 0);
