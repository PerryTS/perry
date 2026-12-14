// @ts-nocheck
// MAPRW: a Map whose [[Prototype]] is replaced after the first calls: the new prototype method runs.
const m = new Map();
function step(i) { m.set("k", i); return m.get("k"); }
console.log(step(1), step(2));
const proto = Object.create(Map.prototype);
proto.get = function (k) { return "proto:" + Map.prototype.get.call(this, k); };
proto.set = function (k, v) { Map.prototype.set.call(this, k, v + 100); return "proto-set"; };
Object.setPrototypeOf(m, proto);
console.log(step(3), m.set("j", 1), m.get("j"));
Object.setPrototypeOf(m, Map.prototype);
console.log(step(4));
const n = new Map();
n.set("added", 1);
Map.prototype.extra = function () { return "extra:" + this.size; };
console.log(n.get("added"), n.extra());
