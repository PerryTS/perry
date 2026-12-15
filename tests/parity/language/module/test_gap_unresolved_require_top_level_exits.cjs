// A top-level `require` of a module that is not installed ends the program
// with an uncaught MODULE_NOT_FOUND before the next statement runs (Node).
process.on("exit", (code) => console.log("exit", code));
console.log("before");
const missing = require("perry-parity-not-installed-unres2");
console.log("after", typeof missing);
