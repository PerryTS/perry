// R-IMPORT-CONST: folding every read of an import leaves the import: the
// exporter still evaluates, once, at its place in the order.
import "./fixtures/import_const/side.ts";
import { USED } from "./fixtures/import_const/effects.ts";
import { read } from "./fixtures/import_const/effects_user.ts";
import { ARGS } from "./fixtures/import_const/keys.ts";
console.log("entry", USED, read(), ARGS);
