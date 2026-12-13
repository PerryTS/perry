// R-UNBORN-CALL: a Map or Set built with another new.target reads its adder
// from that prototype while %Map.prototype% / %Set.prototype% are unborn.
function F() {}
F.prototype = { set(k: any, v: any) { console.log("F.set", k, v); return this; } };
const m: any = Reflect.construct(Map, [[[1, 2], [3, 4]]], F);
console.log(Object.getPrototypeOf(m) === F.prototype);
function G() {}
G.prototype = { add(v: any) { console.log("G.add", v); return this; } };
const s: any = Reflect.construct(Set, [["p", "q"]], G);
console.log(Object.getPrototypeOf(s) === G.prototype);
class M extends Map<any, any> {
  set(k: any, v: any) { console.log("M.set", k); return super.set(k, v); }
}
console.log(new M([["k", 1]]).get("k"));
const h = new Map([[5, 6]]);
console.log(h.get(5), Object.getPrototypeOf(h) === Map.prototype);
