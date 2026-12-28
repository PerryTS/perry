exports.q = 1;
globalThis.__falsyRuns = (globalThis.__falsyRuns || 0) + 1;
if (globalThis.__falsyRuns === 1) throw undefined;
if (globalThis.__falsyRuns === 2) throw 0;
if (globalThis.__falsyRuns === 3) throw "";
