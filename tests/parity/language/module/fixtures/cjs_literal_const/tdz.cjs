// A class declared after the const, calling a helper declared before it: the
// helper reads the const in its dead zone until the const's line, as in Node.
class Caller { read() { return lateHelper(); } }
let helperBefore;
try { helperBefore = new Caller().read(); } catch (e) { helperBefore = e.name; }
function lateHelper() { return LATER; }
const LATER = 6;
const helperAfter = new Caller().read();

module.exports = { helperBefore, helperAfter };
