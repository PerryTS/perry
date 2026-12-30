globalThis.sameRuns = (globalThis.sameRuns || 0) + 1;
exports.run = globalThis.sameRuns;
const back = require("./" + "rerun_same_back.cjs");
exports.back = back.seen;
if (globalThis.sameRuns === 1) throw new Error("first");
exports.done = true;
