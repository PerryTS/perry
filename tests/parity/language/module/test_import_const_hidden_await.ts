// R-IMPORT-CONST: test_import_const_hidden.ts in a program with top-level
// await, whose modules evaluate through their async records.
import "./fixtures/import_const/hidden_load.ts";
import { HIDDEN_KEY, early } from "./fixtures/import_const/hidden_key.ts";
console.log("entry", await Promise.resolve(HIDDEN_KEY), early);
if (early === "nothing") await import("./fixtures/import_const/hidden_user.ts");
