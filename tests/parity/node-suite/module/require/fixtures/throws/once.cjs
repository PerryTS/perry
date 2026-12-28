// Throws on its first run only.
exports.a = 1;
globalThis.__onceRuns = (globalThis.__onceRuns || 0) + 1;
if (globalThis.__onceRuns === 1) throw new Error("half way");
exports.b = globalThis.__onceRuns;
