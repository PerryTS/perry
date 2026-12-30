globalThis.otherRuns = (globalThis.otherRuns || 0) + 1;
if (globalThis.otherRuns === 1) {
  exports.value = { kind: "first" }.kind;
  exports.first = 1;
} else {
  exports.value = [2, "second"];
  exports.only = () => "again";
}
const back = require("./" + "rerun_other_back.cjs");
exports.back = back.seen;
if (globalThis.otherRuns === 1) throw new Error("first");
