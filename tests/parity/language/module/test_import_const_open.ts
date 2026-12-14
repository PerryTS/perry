// R-IMPORT-CONST: a module that can load what no edge names (a computed
// `import()`, `createRequire`) may reach the importer.
import { OPEN_KEY, early, load } from "./fixtures/import_const/open_key.ts";
import { MADE_KEY, made } from "./fixtures/import_const/made_key.ts";
console.log("entry", OPEN_KEY, early, MADE_KEY, made);
const user = await load("user");
console.log("late", user.openRead({ "open key": "found" }));
const direct = await import("./fixtures/import_const/made_user.ts");
console.log("made", direct.madeRead({ "made key": "found" }));
