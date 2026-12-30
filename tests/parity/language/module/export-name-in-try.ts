// An export is the variable of the module, also where a `try` or the head of a
// `for` in that module declares the same name.
import * as ns from "./fixtures/export-name-in-try.ts";
import { bump, count, old, renamed, size, table } from "./fixtures/export-name-in-try.ts";

console.log(table.length, count, size(), renamed, old);
console.log(ns.table.length, ns.count, ns.size(), ns.renamed, ns.old);
bump();
console.log(count, ns.count);
const all: Record<string, unknown> = ns;
for (const name of Object.keys(ns)) {
  if (typeof all[name] !== "function") console.log(name, all[name]);
}
