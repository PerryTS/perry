// R-VAR-INIT: a module-scope var read by an exported function that a cyclic
// importer calls before this module's body ran holds undefined (module-scope
// vars are not candidates). The output must equal node's.
export function g() { return typeof x === "undefined" ? "undefined" : String(x); }
import "./fixtures/var_init_cycle/b.ts";
var x = 1;
console.log("after", g());
