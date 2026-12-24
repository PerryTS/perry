// A required file that only has side effects runs when require() is called, not
// before the first line of the file that requires it.
import "./fixtures/runs-at-call/entry.cjs";
console.log("the importer runs last");
