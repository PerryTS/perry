globalThis.__reloadRuns = (globalThis.__reloadRuns || 0) + 1;
exports.run = globalThis.__reloadRuns;
if (globalThis.__reloadRuns === 2) throw new Error("reload throws");
