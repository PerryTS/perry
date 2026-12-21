'use strict';
// R-CJS-FLAT cycle: b reads this module's partial exports, then this module
// replaces module.exports.
exports.early = 'a-early';
const b = require('./cyc_b.cjs');
class A { name() { return 'A'; } }
module.exports = { A, fromB: b.seen, bLater: () => b.later() };
