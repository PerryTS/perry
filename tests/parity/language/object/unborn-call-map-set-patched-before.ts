// R-UNBORN-CALL: Map.prototype.set / Set.prototype.add replaced BEFORE
// `new Map(iterable)` / `new Set(iterable)`. The constructor's Get of the
// adder (ECMA-262 §24.1.1.1 / §24.2.2.1) reads the replacement, so each
// entry goes through it. Known gap until the DEC 250 replace refusal is
// removed: perry throws "Cannot replace built-in member Map.prototype.set".
const seen: string[] = [];
const origSet = Map.prototype.set;
const origAdd = Set.prototype.add;
Map.prototype.set = function (this: Map<unknown, unknown>, k: unknown, v: unknown) {
  seen.push("set " + String(k));
  return origSet.call(this, k, v);
};
Set.prototype.add = function (this: Set<unknown>, v: unknown) {
  seen.push("add " + String(v));
  return origAdd.call(this, v);
};
const m = new Map([[1, "a"], [2, "b"]]);
const s = new Set(["x", "y"]);
console.log(seen.join(","));
console.log(m.size, m.get(2), s.size, s.has("y"));
