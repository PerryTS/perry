// R-UNBORN-CALL: new Map(iterable) / new Set(iterable) with an unborn
// prototype run the declared set/add without the Get; the prototypes born
// later are the declared ones, and their adders are the builtins.
const m = new Map([[1, "a"], [2, "b"]]);
const s = new Set(["x", "y", "x"]);
console.log(m.size, m.get(2), s.size, [...s].join(","));
const m2 = new Map(new Map([[3, "c"]]));
const s2 = new Set(new Set([4, 5]));
console.log(m2.get(3), s2.has(5), [...m2.entries()].length);
console.log(Object.getPrototypeOf(m) === Map.prototype, m.set === Map.prototype.set, s.add === Set.prototype.add);
console.log(typeof Map.prototype.set, Map.prototype.set.length, Set.prototype.add.length);
const m3 = new Map([[6, "d"]]);
console.log(m3.get(6), Object.prototype.toString.call(m3), Object.prototype.toString.call(s));
