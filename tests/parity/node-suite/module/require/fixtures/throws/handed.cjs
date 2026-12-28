globalThis.__handedRuns = (globalThis.__handedRuns || 0) + 1;
let count = 0;
module.exports = { run: globalThis.__handedRuns, next: () => ++count };
require("./peer.cjs").take(module.exports);
if (globalThis.__handedRuns === 1) throw new Error("handed out");
module.exports.end = true;
