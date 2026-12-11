// @ts-nocheck
// A proven hasOwnProperty.call site evaluates the receiver first, then the arguments left to right,
// then converts the key; getters and calls on the receiver path still run.
const log = (m, v) => { console.log(m); return v; };
const o = { a: 1 };
console.log((log("recv", Object.prototype.hasOwnProperty)).call(log("this", o), log("key", "a")));
function getHop() { console.log("get"); return Object.prototype.hasOwnProperty; }
console.log(getHop().call(o, "a"), getHop().call(o, "b"));
const h = Object.prototype.hasOwnProperty;
console.log(h.call(o, "a"), h.call([], "length"));
const k = { toString() { console.log("tostr"); return "a"; } };
console.log(Object.prototype.hasOwnProperty.call(log("t2", o), k));
class C { static has(x, y) { return Object.prototype.hasOwnProperty.call(x, y); } }
console.log(C.has(o, "a"), C.has(new C(), "constructor"));
const holder = { get p() { console.log("getter"); return Object.prototype; } };
console.log(holder.p.hasOwnProperty.call(o, "a"));
