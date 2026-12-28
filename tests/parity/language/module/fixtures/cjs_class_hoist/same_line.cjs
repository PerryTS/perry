globalThis.hoistSeen = 2; const table = { v: 'run' + globalThis.hoistSeen };
class K { static make() { return table.v } }
module.exports = K;
