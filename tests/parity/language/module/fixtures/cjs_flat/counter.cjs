'use strict';
// Counts its evaluations.
globalThis.__cjsFlatRuns = (globalThis.__cjsFlatRuns || 0) + 1;
class Box {}
const id = globalThis.__cjsFlatRuns;
exports.Box = Box;
exports.id = id;
exports.runs = () => globalThis.__cjsFlatRuns;
