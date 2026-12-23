// R-EFFECT-READ: Set.prototype.union reads size, has and keys of its
// argument (GetSetRecord); each read is its own key's.
class P { lm = 7; }
class K { f: any = 0; g: any = 0; }
const k = new K();
const other = {
  size: 1,
  has(v: any) { return v === 1; },
  keys() { k.f = new P(); return [3][Symbol.iterator](); },
};
const u = new Set([1, 2]).union(other);
const i = new Set([1, 2]).intersection(other);
k.g = i.size;
console.log(u.size, k.f.lm, k.g);
