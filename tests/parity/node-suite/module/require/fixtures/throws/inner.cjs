globalThis.__innerRuns = (globalThis.__innerRuns || 0) + 1;
exports.half = globalThis.__innerRuns;
if (globalThis.__innerRuns < 3) throw new Error("inner " + globalThis.__innerRuns);
exports.done = true;
