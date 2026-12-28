var a = { v: 4 }; function rd() { return a.v }
function
next() { return a.v + 1 }
class K { static make() { return rd() + next() } }
module.exports = K;
