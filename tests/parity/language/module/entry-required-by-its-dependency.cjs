// The CommonJS form of the cycle: a dependency that requires the entry gets
// what the entry has exported so far, and import() gets the finished exports.
process.on("uncaughtException", (error) => console.log("caught", error.message));
exports.early = 1;
require("./fixtures/entry_import/requires_entry.cjs");
console.log("entry body");
exports.late = 2;
