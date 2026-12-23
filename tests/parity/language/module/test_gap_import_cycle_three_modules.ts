// Three modules import each other; each calls the others' class factories.
import { fa } from "./fixtures/import_cycle/three_a.ts";
console.log("main", fa(1).m());
