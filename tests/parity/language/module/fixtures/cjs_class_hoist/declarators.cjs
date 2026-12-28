var a = 1; let b = [a], table = { v: b[0] + 1 };
class K { static make() { return table.v + b.length } }
module.exports = K;
