const SEED = 'seed-1';
globalThis.__litconstReloads = (globalThis.__litconstReloads || 0) + 1;
class R { read() { return SEED; } }
const r = new R();
exports.read = () => r.read();
exports.count = globalThis.__litconstReloads;
