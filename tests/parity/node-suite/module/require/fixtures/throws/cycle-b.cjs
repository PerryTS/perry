const a = require("./cycle-a.cjs");
globalThis.__bRuns = (globalThis.__bRuns || 0) + 1;
exports.name = "b saw " + Object.keys(a).join();
if (globalThis.__bRuns === 1) throw new Error("b throws");
