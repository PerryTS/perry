// R-IMPORT-CONST: inside an import cycle a hoisted function can run before
// the exporter's `const` is initialised, and must throw.
import { KEY } from "./fixtures/import_const/cyc2_a.ts";
import { KEY3 } from "./fixtures/import_const/cyc3_a.ts";
import { late } from "./fixtures/import_const/cyc3_c.ts";
import { SELF } from "./fixtures/import_const/selfimp.ts";
console.log("entry", KEY, KEY3, late(), SELF);
