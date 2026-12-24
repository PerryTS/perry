// A file with side effects only that one file requires and a later import
// names runs at the require, once.
import "./fixtures/runs-at-call/requires-also-imported.cjs";
import "./fixtures/runs-at-call/also-imported.cjs";
console.log("the importer runs last");
