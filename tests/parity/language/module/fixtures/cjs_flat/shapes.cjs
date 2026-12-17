// Bodies whose top-level declarations meet the wrapper's own names or
// globals: flat they are module bindings, and they must mean what they mean
// in the CommonJS factory.
let made = 0;
// A reassigned class used as an extends parent: the subclass reads the
// replacement (the factory form's hoist guard keeps K after the write).
class P { who() { return "P"; } }
P = class Replacement { who() { return "Replacement"; } };
class K extends P { kind() { return "K:" + this.who(); } }
// Annex B: a function declared in a block is visible after it (sloppy).
{ function inBlock() { return "block"; } }
if (made === 0) { function inIf() { return "if"; } }
// A top-level `var` is no global (another module does not see it).
var shapesTop = 5;
// A top-level function named like a global shadows it in this module only.
function Promise(v) { this.v = v; }
// The wrapper's `exports` and the record's exports both rebound.
var exports = module.exports = {};
function report() {
  made++;
  return [typeof inBlock, typeof inIf, typeof shapesTop, new Promise(3).v, made].join(" ");
}
exports.K = K;
exports.P = P;
exports.report = report;
