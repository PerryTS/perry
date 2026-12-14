// R-UNBORN-CALL: `new Map(iterable)` / `new Set(iterable)` run first on the
// unborn prototypes (the declared adders), then Map.prototype.set /
// Set.prototype.add are replaced; a later construction reads the
// replacement (ECMA-262 §24.1.1.1 / §24.2.2.1), the earlier one did not.
// Known gap until the DEC 250 replace refusal is removed: perry throws
// "Cannot replace built-in member Map.prototype.set".
const seen: string[] = [];
const m1 = new Map([[1, "a"]]);
const s1 = new Set(["x"]);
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
console.log(seen.length, m1.size, s1.size);
const m2 = new Map([[2, "b"], [3, "c"]]);
const s2 = new Set(["y"]);
console.log(seen.join(","));
console.log(m2.size, m2.get(3), s2.has("y"));
