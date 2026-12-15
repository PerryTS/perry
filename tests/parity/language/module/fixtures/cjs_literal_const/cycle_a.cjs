const A_K = 'a';
exports.early = A_K;
const b = require('./cycle_b.cjs');
class A { m() { return A_K + b.read(); } }
exports.A = A;
exports.fromB = b.sawEarly;
