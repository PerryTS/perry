// @ts-nocheck
// MAPMIXED: one call site whose receiver is an object literal or a Map, alternating per iteration.
const K = [];
for (let i = 0; i < 64; i++) K.push("k" + i);
const obj = {
  v: 0, n: 0,
  get(k) { this.n++; return this.v; },
  set(k, v) { this.v = v; return this; },
  has(k) { return k === "k1"; },
  delete(k) { return "del:" + k; },
  clear() { return "cleared"; },
};
const m = new Map();
const rs = [obj, m];
let s = 0, ids = 0, strs = 0, bools = 0;
for (let i = 0; i < 400; i++) {
  const r = rs[i & 1];
  const x = r.set(K[i & 63], i);
  if (x === r) ids++;
  s += r.get(K[(i * 7) & 63]) | 0;
  if (r.has(K[i & 3])) s += 1000;
  const d = r.delete(K[(i * 3) & 63]);
  if (typeof d === "string") strs++;
  else if (d === true) bools++;
}
console.log(s, ids, strs, bools, obj.n, m.size);
for (const r of rs) console.log(String(r.clear()), r.has("k1"), String(r.get("k5")));
console.log(m.size, m.set("z", 1) === m, m.get("z"));
// A Map key that is an object, NaN, -0 through the mixed site.
const ko = {};
const keys = [ko, NaN, -0, "s", 1];
for (let i = 0; i < 10; i++) { const r = rs[i & 1]; r.set(keys[i % 5], i); }
console.log(m.get(ko), m.get(NaN), m.get(0), m.has(-0), m.get("s"), m.get(1), obj.v);
