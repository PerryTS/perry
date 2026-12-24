// @ts-nocheck
// A class whose heritage names an import binding has, as its parent, the
// class declaration that binding resolves to (ECMA-262 16.2.1.6.3
// ResolveExport: an own export first, then the star sources), for as long as
// nothing assigns that declaration (15.7.15, 13.15.2). An assigned
// declaration, a variable, a default export and a replaced constructor
// prototype keep the value the heritage evaluated to (15.7.14), and a
// heritage read before its declaration ran throws (9.1.1.1.6).
import { run as forms } from "./fixtures/import_parent/forms.ts";
import { run as limits } from "./fixtures/import_parent/limits.ts";
import { report } from "./fixtures/import_parent/cyc_a.ts";

console.log(forms());
console.log(limits());
console.log(report());
try {
  await import("./fixtures/import_parent/cyc_top_a.ts");
  console.log("cycle: no throw");
} catch (e) {
  console.log("cycle:", e.constructor.name);
}
