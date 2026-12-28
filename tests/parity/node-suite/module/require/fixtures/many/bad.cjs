exports.before = 1;
globalThis.badRuns = (globalThis.badRuns || 0) + 1;
if (globalThis.badRuns < 3) throw new Error('run ' + globalThis.badRuns);
exports.after = globalThis.badRuns;
