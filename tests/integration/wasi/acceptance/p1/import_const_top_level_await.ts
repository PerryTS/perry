// In a program with top-level await, a module that reads an imported `const`
// as a literal starts once the exporter has finished, and not before.
import "../_helpers/import_const_loader.ts";
import { read } from "../_helpers/import_const_user.ts";
import cjs from "../_helpers/import_const_cjs.cjs";
import { EARLY_KEY, early } from "../_helpers/import_const_early.ts";
import { CYCLE_KEY, before } from "../_helpers/import_const_cycle_a.ts";
await Promise.resolve();
console.log(JSON.stringify(read({ key: 1 })), cjs.main);
console.log(EARLY_KEY, early);
console.log(CYCLE_KEY, before);
if (early === "nothing") await import("../_helpers/import_const_late.ts");
