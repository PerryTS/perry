const B_K = 'b';
const a = require('./cycle_a.cjs');
class B { read() { return B_K; } }
exports.sawEarly = a.early + B_K;
exports.read = () => new B().read();
