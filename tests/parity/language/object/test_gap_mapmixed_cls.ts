// @ts-nocheck
// MAPMIXED: class instances (with and without a program parent) and Object.create objects beside a Map.
class Store {
  constructor() { this.d = {}; }
  get(k) { return "store:" + this.d[k]; }
  set(k, v) { this.d[k] = v; return this; }
  has(k) { return k in this.d; }
  delete(k) { const h = k in this.d; delete this.d[k]; return h; }
  clear() { this.d = {}; return "c"; }
}
class Sub extends Store { get(k) { return "sub:" + super.get(k); } }
const nullProto = Object.create(null);
nullProto.d = {};
nullProto.get = function (k) { return "np:" + this.d[k]; };
nullProto.set = function (k, v) { this.d[k] = v; return "np-set"; };
const viaProto = Object.create({ get(k) { return "vp:" + k; }, set(k, v) { return "vp-set"; } });
function one(rs) {
  const out = [];
  for (let i = 0; i < 12; i++) {
    const r = rs[i % rs.length];
    const x = r.set("a" + (i % 4), i);
    out.push(x === r ? "self" : String(x), String(r.get("a" + ((i + 1) % 4))));
  }
  return out.join(",");
}
function two(rs) {
  const out = [];
  for (let i = 0; i < 8; i++) {
    const r = rs[i % rs.length];
    r.set("b" + (i % 2), i);
    out.push(r.has("b1"), r.delete("b0"), String(r.get("b1")));
  }
  for (const r of rs) out.push(String(r.clear()));
  return out.join(",");
}
function three(rs) {
  const out = [];
  for (let i = 0; i < 6; i++) { const r = rs[i % rs.length]; out.push(String(r.set("c", i)), String(r.get("c"))); }
  return out.join(",");
}
const m1 = new Map(), m2 = new Map(), m3 = new Map();
console.log(one([new Store(), m1, new Sub()]));
console.log(two([new Sub(), m2]));
console.log(three([nullProto, m3, viaProto]));
console.log(m1.size, m2.size, m3.size, [...m1.keys()].join("|"));
