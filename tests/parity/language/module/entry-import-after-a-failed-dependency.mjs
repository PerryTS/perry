// The error of a dependency is the error of the entry too: the entry never
// runs, and each import() of it fails with that error.
import "./fixtures/entry_import/failing.mjs";
console.log("entry body");
