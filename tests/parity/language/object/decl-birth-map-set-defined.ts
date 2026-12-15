// DECLBIRTH1: a Map.prototype born on its declared layout proves the adder
// of new Map(iterable) while unwritten; Object.defineProperty replacing
// Map.prototype.set is a write (the prototype's shadow bit), so a later
// construction reads the replacement (ECMA-262 24.1.1.2 AddEntriesFromIterable).
// Known gap until the DEC 250 replace refusal is removed: perry throws
// "Cannot replace built-in member Map.prototype.set".
const seen: string[] = [];
const proto = Map.prototype;
const m1 = new Map([[1, "a"]]);
const origSet = proto.set;
Object.defineProperty(proto, "set", {
  value: function (this: Map<unknown, unknown>, k: unknown, v: unknown) {
    seen.push("set " + String(k));
    return origSet.call(this, k, v);
  },
  writable: true,
  configurable: true,
});
const m2 = new Map([[2, "b"], [3, "c"]]);
console.log(m1.size, seen.join(","));
console.log(m2.size, m2.get(3));
