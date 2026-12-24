// `new` over a named import constructs the export the import holds, which a
// store on the module object changes only at syncBuiltinESMExports().
import assert, { AssertionError } from "node:assert";
import { syncBuiltinESMExports } from "node:module";

const original = assert.AssertionError;
(assert as any).AssertionError = class {
  message = "replacement";
};
console.log(new AssertionError({ message: "own" }).message, new assert.AssertionError({}).message);
syncBuiltinESMExports();
console.log(new AssertionError({ message: "own" }).message);
(assert as any).AssertionError = original;
syncBuiltinESMExports();
console.log(new AssertionError({ message: "own" }).message);
