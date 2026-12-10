// @ts-nocheck
// MAPRW: a Map with an own `get`/`set` at the same site as a plain Map: the own function runs.
const plain = new Map();
const owned = new Map();
owned.get = function (k) { return "own-get:" + k; };
owned.set = function (k, v) { Map.prototype.set.call(this, k, v * 10); return "own-set"; };
const both = [plain, owned];
for (let i = 0; i < 6; i++) {
  const m = both[i & 1];
  console.log(m.set("k" + i, i), m.get("k" + i));
}
console.log(Map.prototype.get.call(owned, "k1"), plain.get("k0"));
const later = new Map();
later.set("x", 1);
console.log(later.get("x"));
Object.defineProperty(later, "get", { value: () => "defined" });
console.log(later.get("x"));
