if (globalThis.hoistSeen) { globalThis.hoistBrace = 1 } const table = { v: 'brace' };
class K { static make() { return table.v } }
module.exports = K;
