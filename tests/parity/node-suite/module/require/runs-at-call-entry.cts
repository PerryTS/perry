// The same when the program's entry is the CommonJS file.
console.log("entry starts");
(globalThis as any).requireOrder = "set by entry";
require("./fixtures/runs-at-call/side.cjs");
console.log("between");
require("./fixtures/runs-at-call/outer.cjs");
require("./fixtures/runs-at-call/polyfill.cjs");
console.log("entry ends", (globalThis as any).requireOrder);
