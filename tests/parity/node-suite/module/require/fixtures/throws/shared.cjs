// Throws on its first run only.
exports.a = 1;
globalThis.__sharedRuns = (globalThis.__sharedRuns || 0) + 1;
if (globalThis.__sharedRuns === 1) throw new Error("shared");
exports.b = globalThis.__sharedRuns;
