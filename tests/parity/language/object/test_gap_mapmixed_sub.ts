// @ts-nocheck
// MAPMIXED: a Map subclass (and a subclass of it) beside an object literal: each override runs.
class SubMap extends Map {
  get(k) { return "sm:" + super.get(k); }
  set(k, v) { super.set(k, v * 2); return "sm-set"; }
}
class Sub2 extends SubMap { get(k) { return "s2:" + super.get(k); } }
class Plain extends Map {}
const lit = { get(k) { return "lit:" + k; }, set(k, v) { return "lit-set"; } };
function run(rs) {
  const out = [];
  for (let i = 0; i < 9; i++) { const r = rs[i % rs.length]; out.push(String(r.set("k", i)), String(r.get("k"))); }
  return out.join(",");
}
function run2(rs) {
  const out = [];
  for (let i = 0; i < 6; i++) { const r = rs[i % rs.length]; out.push(String(r.set("q", i)), String(r.get("q"))); }
  return out.join(",");
}
function run3(rs) { return String(rs[0].set("q", 5)) + String(rs[0].get("q")) + String(rs[1].get("q")); }
const p = new Plain();
console.log(run([new SubMap(), lit, new Map()]));
console.log(run2([new Sub2(), lit, new Map()]));
console.log(run3([p, lit]));
console.log(p.get("q"), p.size, p instanceof Map);
