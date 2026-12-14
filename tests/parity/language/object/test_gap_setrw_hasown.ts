// @ts-nocheck
// SETRW: an own has/delete on one Map beside a plain one at the same site; prototype swapped on an instance.
const plain = new Map([["a", 1]]);
const owned = new Map([["a", 1]]);
owned.has = function (k) { return "own-has:" + k; };
owned.delete = function (k) { return "own-delete:" + k; };
const both = [plain, owned];
for (let i = 0; i < 4; i++) {
  const m = both[i & 1];
  console.log(m.has("a"), m.delete("zz"));
}
console.log(Map.prototype.has.call(owned, "a"), plain.has("a"));
const later = new Map([["x", 1]]);
console.log(later.has("x"));
Object.defineProperty(later, "has", { value: () => "defined" });
console.log(later.has("x"));
class P { has(k) { return "proto-has:" + k; } delete(k) { return "proto-delete:" + k; } }
const swapped = new Map([["y", 2]]);
Object.setPrototypeOf(swapped, P.prototype);
console.log(swapped.has("y"), swapped.delete("y"));
