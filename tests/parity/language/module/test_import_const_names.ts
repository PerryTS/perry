// R-IMPORT-CONST: names that only look like a loader (`self`, `require` as
// parameters, `globalThis.Number`, `.constructor`, `.cache`) change nothing.
import { look, make, Plain } from "./fixtures/import_const/names_user.ts";
console.log(look({ args: 1, "~lib/cont": { cache: 2 } }), make((name: string) => name + "!"));
console.log(new Plain().kind(), Plain.count(7));
