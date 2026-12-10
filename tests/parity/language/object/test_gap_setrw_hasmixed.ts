// @ts-nocheck
// SETRW: the receiver holds a Map or an object with has/delete; a subclass overrides has/delete.
const fake = { has(k) { return "fake-has:" + k; }, delete(k) { return "fake-delete:" + k; } };
const pool = [new Map([["a", 1]]), fake];
for (let i = 0; i < 4; i++) {
  const m = pool[i & 1];
  console.log(m.has("a"), m.delete("b"));
}
class Sub extends Map {
  has(k) { return "sub-has:" + super.has(k); }
  delete(k) { return "sub-delete:" + super.delete(k); }
}
const s = new Sub([["a", 1]]);
console.log(s.has("a"), s.delete("a"), s.has("a"), s.size);
let r = new Map([["z", 0]]);
if (s.size === 0) r = new Set(["z"]);
console.log(r.has("z"), r.delete("z"), r.has("z"));
const w = new WeakMap(); const o = {};
w.set(o, 1);
const ws = [new Map(), w];
for (const x of ws) console.log(x.has(o), x.delete(o), x.has(o));
try { const n = null; n.has("x"); } catch (e) { console.log(e instanceof TypeError); }
